//! Ordinary Native ELF declarations, read exclusively through program headers.
//!
//! NativeElfDeclarations reads headers/notes and compares manifest declarations.
//! check_package_contents additionally composes the dynamic, load-recipe and
//! content-contract checks over the same immutable self objects. Neither API
//! admits target/profile support, ABI implementation, provenance or providers.
//! An unknown nonzero profile remains a declaration. No sealed LoadPlan or
//! verified-package fact is produced here.

use alloc::vec::Vec;
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use shared::native_notes::{self, AbiNote, ImportsNote};
use shared::package_manifest::{self, Format, PackageManifest};
use shared::package_service_requirements::{self, PackageServiceRequirements, ServiceRequirement};

pub const MAX_PROGRAM_HEADERS: u16 = 256;
const MAX_NOTE_BYTES: usize = 65_536;
const ENDIAN: LittleEndian = LittleEndian;
// RISC-V psABI §9.7; not yet named in object 0.36.
const PT_RISCV_ATTRIBUTES: u32 = 0x7000_0003;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    MalformedElf,
    UnsupportedHeader,
    UnsupportedProgramHeader,
    InvalidNoteSegment,
    MalformedNote,
    UnsupportedNote,
    DuplicateNote,
    MissingNote,
    InvalidDeclaration,
    ImportsDigestMismatch,
    ManifestMismatch,
    ObjectContent,
    UnsupportedFormat,
    DynamicMismatch,
    InvalidLoadRecipe,
    ContentContractMismatch,
    ExecutableRoleMismatch,
    Allocation,
}

/// Joint self-content inspection for a package whose executable variants are all
/// Native. Each reader consumes the same immutable objects in manifest order.
/// Success is consistency evidence, NOT target/profile/provenance admission,
/// provider selection, a sealed LoadPlan or permission to execute.
pub fn check_package_contents(
    manifest: &PackageManifest<'_>,
    objects: &[&[u8]],
) -> Result<(), Error> {
    use shared::content_abi_contract::ContentAbiContract;
    use shared::package_manifest::{ObjectKind, ROLE_ENTRY};
    use shared::package_requirements::RecordKind;

    if objects.len() != manifest.counts()[0] {
        return Err(Error::ObjectContent);
    }
    manifest
        .check_objects(|i| objects.get(i as usize).copied())
        .map_err(|_| Error::ObjectContent)?;
    let mut contracts = Vec::new();
    for (i, raw) in objects.iter().enumerate() {
        if manifest.object(i).unwrap().kind == ObjectKind::AbiContract {
            let contract =
                ContentAbiContract::parse(raw).map_err(|_| Error::ContentContractMismatch)?;
            contracts.try_reserve(1).map_err(|_| Error::Allocation)?;
            contracts.push((contract.digest(), contract));
        }
    }
    for i in 0..manifest.counts()[1] {
        let executable = manifest.executable(i).unwrap();
        if executable.format != Format::NativeElf {
            return Err(Error::UnsupportedFormat);
        }
        let raw = objects[executable.object as usize];
        let declarations = NativeElfDeclarations::parse(raw)?;
        declarations.check_manifest_declarations(manifest, i)?;
        let recipe =
            super::native_load::NativeLoadRecipe::parse(raw).map_err(|error| match error {
                super::native_load::Error::Allocation => Error::Allocation,
                _ => Error::InvalidLoadRecipe,
            })?;
        if (executable.roles & ROLE_ENTRY != 0) != recipe.entry().is_some() {
            return Err(Error::ExecutableRoleMismatch);
        }
        recipe
            .symbols()
            .check_imports_note(declarations.imports())
            .map_err(|_| Error::DynamicMismatch)?;
        for index in 0..declarations.imports().len() {
            let (ordinal, requirement) = declarations.imports().get(index).unwrap();
            let (_, contract) = contracts
                .iter()
                .find(|(digest, _)| *digest == requirement.abi_contract)
                .ok_or(Error::ContentContractMismatch)?;
            recipe
                .symbols()
                .check_import_contract(ordinal, contract)
                .map_err(|_| Error::ContentContractMismatch)?;
        }
        for index in 0..manifest.counts()[3] {
            let export = manifest.export(index).unwrap();
            let object = executable.object as usize;
            if export.kind == RecordKind::RuntimeCode
                && export.objects[object / 64] & (1u64 << (object % 64)) != 0
            {
                let (_, contract) = contracts
                    .iter()
                    .find(|(digest, _)| *digest == export.abi_contract)
                    .ok_or(Error::ContentContractMismatch)?;
                recipe
                    .check_export_contract(contract)
                    .map_err(|_| Error::ContentContractMismatch)?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProvenanceError {
    Contents(Error),
    Attestation(shared::build_provenance::BuildProvenanceError),
    AttestationOrder,
}

/// Verify detached provenance against the ordinary revision recomputed here.
/// The caller supplies current trust policy; neither the package nor attestation
/// chooses it. The returned fact proves signature/revision binding, not profile
/// admission, truth of build claims, publication, or permission to execute.
pub fn verify_package_provenance(
    manifest: &PackageManifest<'_>,
    objects: &[&[u8]],
    attestation: &[u8],
    expected_epoch: u64,
    trusted_keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Result<shared::build_provenance::VerifiedBuildProvenanceFact, ProvenanceError> {
    check_package_contents(manifest, objects).map_err(ProvenanceError::Contents)?;
    shared::build_provenance::verify_build_provenance_attestation(
        attestation,
        manifest.revision_digest(),
        expected_epoch,
        trusted_keys,
    )
    .map_err(ProvenanceError::Attestation)
}

/// Verify the complete canonical provenance set for these same package bytes.
/// The caller has already run the full self-content check (e.g. `check_package`)
/// over the same immutable manifest/objects; this entry repeats only the
/// attestation set. Every full attestation must be strictly ordered and valid
/// under the caller's current policy. Multiple histories from the same key are
/// allowed. Success is set consistency, not a single-attestation fact or runtime
/// authority.
pub fn verify_package_provenance_set(
    manifest: &PackageManifest<'_>,
    _objects: &[&[u8]],
    attestations: &[u8],
    expected_epoch: u64,
    trusted_keys: &[shared::build_provenance::TrustedProvenanceKey],
) -> Result<(), ProvenanceError> {
    use shared::build_provenance::{
        verify_build_provenance_attestation, BuildProvenanceError, BUILD_PROVENANCE_BYTES,
    };
    if attestations.is_empty() || attestations.len() % BUILD_PROVENANCE_BYTES != 0 {
        return Err(ProvenanceError::Attestation(
            BuildProvenanceError::InvalidLength,
        ));
    }
    let revision = manifest.revision_digest();
    let mut previous: Option<&[u8]> = None;
    for attestation in attestations.chunks_exact(BUILD_PROVENANCE_BYTES) {
        if previous.is_some_and(|prior| prior >= attestation) {
            return Err(ProvenanceError::AttestationOrder);
        }
        verify_build_provenance_attestation(attestation, revision, expected_epoch, trusted_keys)
            .map_err(ProvenanceError::Attestation)?;
        previous = Some(attestation);
    }
    Ok(())
}

pub struct NativeElfDeclarations<'a> {
    raw: &'a [u8],
    abi: AbiNote,
    imports: ImportsNote<'a>,
}

impl<'a> NativeElfDeclarations<'a> {
    pub const fn abi(&self) -> AbiNote {
        self.abi
    }

    pub const fn imports(&self) -> &ImportsNote<'a> {
        &self.imports
    }

    /// Check symbol requirements against these same raw ELF bytes. This adds
    /// dynamic facts, not relocation/profile/provenance or execution admission.
    pub fn check_dynamic_symbols(
        &self,
    ) -> Result<super::native_dynamic::DynamicSymbols<'a>, super::native_dynamic::Error> {
        let symbols = super::native_dynamic::DynamicSymbols::parse(self.raw)?;
        symbols.check_imports_note(&self.imports)?;
        Ok(symbols)
    }

    /// Read canonical RV64 ELF header and the two mandatory ScriptOS notes.
    /// Section headers are intentionally not consulted, including for counts.
    pub fn parse(raw: &'a [u8]) -> Result<Self, Error> {
        let header = rv64_header(raw)?;
        let headers = header
            .program_headers(ENDIAN, raw)
            .map_err(|_| Error::MalformedElf)?;
        let mut abi = None;
        let mut imports = None;
        let mut note_bytes = 0usize;
        for ph in headers {
            match ph.p_type(ENDIAN) {
                elf::PT_NOTE => {}
                // Their contents and interactions belong to subsequent admission
                // stages. Recognizing a type is not validation of that segment.
                elf::PT_NULL
                | elf::PT_LOAD
                | elf::PT_DYNAMIC
                | elf::PT_PHDR
                | elf::PT_TLS
                | elf::PT_GNU_EH_FRAME
                | elf::PT_GNU_STACK
                | elf::PT_GNU_RELRO
                | PT_RISCV_ATTRIBUTES => continue,
                _ => return Err(Error::UnsupportedProgramHeader),
            }
            let size =
                usize::try_from(ph.p_filesz(ENDIAN)).map_err(|_| Error::InvalidNoteSegment)?;
            note_bytes = note_bytes
                .checked_add(size)
                .ok_or(Error::InvalidNoteSegment)?;
            if note_bytes > MAX_NOTE_BYTES
                || size == 0
                || ph.p_align(ENDIAN) != 4
                || ph.p_offset(ENDIAN) % 4 != 0
                || ph.p_memsz(ENDIAN) != ph.p_filesz(ENDIAN)
                || ph.p_flags(ENDIAN) != elf::PF_R
            {
                return Err(Error::InvalidNoteSegment);
            }
            let mut bytes = ph
                .data(ENDIAN, raw)
                .map_err(|_| Error::InvalidNoteSegment)?;
            while !bytes.is_empty() {
                if bytes.len() < 12 {
                    return Err(Error::MalformedNote);
                }
                let namesz = read_u32(bytes, 0) as usize;
                let descsz = read_u32(bytes, 4) as usize;
                let kind = read_u32(bytes, 8);
                let name_end = 12usize.checked_add(namesz).ok_or(Error::MalformedNote)?;
                let desc_start = align4(name_end)?;
                let desc_end = desc_start.checked_add(descsz).ok_or(Error::MalformedNote)?;
                let next = align4(desc_end)?;
                if next > bytes.len()
                    || bytes[name_end..desc_start].iter().any(|&b| b != 0)
                    || bytes[desc_end..next].iter().any(|&b| b != 0)
                {
                    return Err(Error::MalformedNote);
                }
                let name = &bytes[12..name_end];
                let desc = &bytes[desc_start..desc_end];
                if name == native_notes::NOTE_OWNER {
                    match kind {
                        native_notes::NT_SOS_ABI => {
                            if abi.is_some() {
                                return Err(Error::DuplicateNote);
                            }
                            abi =
                                Some(AbiNote::parse(desc).map_err(|_| Error::InvalidDeclaration)?);
                        }
                        native_notes::NT_SOS_IMPORTS => {
                            if imports.is_some() {
                                return Err(Error::DuplicateNote);
                            }
                            imports = Some(
                                ImportsNote::parse(desc).map_err(|_| Error::InvalidDeclaration)?,
                            );
                        }
                        _ => return Err(Error::UnsupportedNote),
                    }
                } else if name != b"GNU\0" || kind != elf::NT_GNU_BUILD_ID || desc.is_empty() {
                    // Only the explicitly diagnostic build-id note is optional in
                    // this profile. GNU property notes must not be silently lost.
                    return Err(Error::UnsupportedNote);
                }
                bytes = &bytes[next..];
            }
        }
        let abi = abi.ok_or(Error::MissingNote)?;
        let imports = imports.ok_or(Error::MissingNote)?;
        if imports.digest() != abi.imports_digest {
            return Err(Error::ImportsDigestMismatch);
        }
        Ok(Self { raw, abi, imports })
    }

    /// Check this raw object's hash and its declarations against one manifest
    /// executable. Other objects and all deeper admission gates remain unchecked.
    pub fn check_manifest(
        &self,
        manifest: &PackageManifest<'_>,
        index: usize,
    ) -> Result<(), Error> {
        let executable = manifest.executable(index).ok_or(Error::ManifestMismatch)?;
        let object = manifest
            .object(executable.object as usize)
            .ok_or(Error::ManifestMismatch)?;
        if object.byte_length != self.raw.len() as u64
            || object.hash != package_manifest::object_hash(self.raw)
        {
            return Err(Error::ManifestMismatch);
        }
        self.check_manifest_declarations(manifest, index)
    }

    fn check_manifest_declarations(
        &self,
        manifest: &PackageManifest<'_>,
        index: usize,
    ) -> Result<(), Error> {
        let executable = manifest.executable(index).ok_or(Error::ManifestMismatch)?;
        let abi = &self.abi;
        if executable.format != Format::NativeElf
            || executable.roles != abi.roles
            || executable.target_profile != abi.target_profile
            || executable.required_features != abi.required_features
            || executable.native_abi != abi.native_abi
            || executable.kernel_abi != abi.kernel_abi
            || executable.trap_abi != abi.trap_abi
            || executable.startup_abi != abi.startup_abi
            || executable.entry_contract != abi.entry_contract
            || executable.loader_profile != abi.loader_profile
            || executable.abi_requirement != abi.abi_requirement
            || executable.derived_policy != abi.derived_policy
            || executable.content_requirements.count_ones() as usize != self.imports.len()
        {
            return Err(Error::ManifestMismatch);
        }
        let mut native_index = 0;
        for index in 0..manifest.content().len() {
            if executable.content_requirements & (1u64 << index) != 0 {
                let (_, requirement) = self
                    .imports
                    .get(native_index)
                    .ok_or(Error::ManifestMismatch)?;
                if Some(requirement) != manifest.content().get(index) {
                    return Err(Error::ManifestMismatch);
                }
                native_index += 1;
            }
        }
        // Fixed v1 bounds; no heap or alternate service digest encoding. These
        // are ordinary host packaging temporaries, not kernel stack workarounds.
        let mut services = [ServiceRequirement {
            interface_id: [0; 2],
            interface_revision: 0,
            contract_digest: [0; 32],
        }; package_service_requirements::MAX_RECORDS];
        let mut count = 0;
        for index in 0..manifest.services().len() {
            if executable.service_requirements & (1u64 << index) != 0 {
                services[count] = manifest
                    .services()
                    .get(index)
                    .ok_or(Error::ManifestMismatch)?;
                count += 1;
            }
        }
        let mut encoded = [0; package_service_requirements::MAX_BYTES];
        let len = package_service_requirements::encode(&services[..count], &mut encoded)
            .map_err(|_| Error::ManifestMismatch)?;
        let services = PackageServiceRequirements::parse(&encoded[..len])
            .map_err(|_| Error::ManifestMismatch)?;
        if native_notes::service_requirements_digest(&services) != abi.service_requirements_digest {
            return Err(Error::ManifestMismatch);
        }
        Ok(())
    }
}

fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn align4(value: usize) -> Result<usize, Error> {
    value
        .checked_add(3)
        .map(|v| v & !3)
        .ok_or(Error::MalformedNote)
}

/// Common carrier check; does not inspect notes or dynamic contents.
pub(super) fn rv64_header(raw: &[u8]) -> Result<&elf::FileHeader64<LittleEndian>, Error> {
    let header = elf::FileHeader64::<LittleEndian>::parse(raw).map_err(|_| Error::MalformedElf)?;
    let ident = header.e_ident();
    let count = header.e_phnum(ENDIAN);
    if ident.data != elf::ELFDATA2LSB
        || ident.os_abi != elf::ELFOSABI_NONE
        || ident.abi_version != 0
        || ident.padding != [0; 7]
        || header.e_type(ENDIAN) != elf::ET_DYN
        || header.e_machine(ENDIAN) != elf::EM_RISCV
        || header.e_version(ENDIAN) != u32::from(elf::EV_CURRENT)
        || header.e_flags(ENDIAN) != elf::EF_RISCV_RVC
        || header.e_ehsize(ENDIAN) != 64
        || header.e_phentsize(ENDIAN) != 56
        || header.e_phoff(ENDIAN) < 64
        || header.e_phoff(ENDIAN) % 8 != 0
        || count == 0
        || count > MAX_PROGRAM_HEADERS
    {
        return Err(Error::UnsupportedHeader);
    }
    Ok(header)
}
