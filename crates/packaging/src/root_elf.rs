//! ScriptOS BootServiceSet Native ELF to canonical root page-template conversion.
//!
//! This is an offline host mechanism. It does not select a package, role, workspace, grants or
//! authority. It accepts one already-selected, relocation-free RV64 PIE and emits only the
//! `RootImagePlan + RootImageBytes` pair consumed by the signed boot bundle. SoS never parses ELF.

use shared::{
    boot_root::{
        RootImageMappingKind, RootImagePlanView, MAX_ROOT_IMAGE_MAPPINGS, NO_MAPPING_INDEX,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    kernel_abi::{TrapAbiClass, KERNEL_ABI_REVISION},
    startup_abi::{EntryContractId, STARTUP_DATA_HEADER_BYTES},
};

use crate::{
    boot_root::{
        encode_no_environment_startup_data, encode_root_image_plan, BootRootEncodeError,
        RootImageMappingSpec, RootImagePlanSpec,
    },
    elf_page_template::{build_rv64_pic_page_template, ElfPageTemplateError},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootElfBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub package_revision_digest: [u8; 32],
    pub entry_contract: EntryContractId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootElfArtifact {
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootElfBuildError {
    MalformedElf,
    WrongFormat,
    FixedAddressImage,
    UnsupportedArchitecture,
    UnsupportedElfFlags,
    RuntimeRelocation,
    DynamicImport,
    UnsupportedProgramHeader,
    InvalidPolicy,
    InvalidSegment,
    SegmentOverlap,
    InvalidEntry,
    SizeOverflow,
    Plan(BootRootEncodeError),
}

impl From<ElfPageTemplateError> for RootElfBuildError {
    fn from(error: ElfPageTemplateError) -> Self {
        match error {
            ElfPageTemplateError::MalformedElf => Self::MalformedElf,
            ElfPageTemplateError::WrongFormat => Self::WrongFormat,
            ElfPageTemplateError::FixedAddressImage => Self::FixedAddressImage,
            ElfPageTemplateError::UnsupportedArchitecture => Self::UnsupportedArchitecture,
            ElfPageTemplateError::UnsupportedElfFlags => Self::UnsupportedElfFlags,
            ElfPageTemplateError::RuntimeRelocation => Self::RuntimeRelocation,
            ElfPageTemplateError::DynamicImport => Self::DynamicImport,
            ElfPageTemplateError::UnsupportedProgramHeader => Self::UnsupportedProgramHeader,
            ElfPageTemplateError::InvalidSegment => Self::InvalidSegment,
            ElfPageTemplateError::SegmentOverlap => Self::SegmentOverlap,
            ElfPageTemplateError::InvalidEntry => Self::InvalidEntry,
            ElfPageTemplateError::SizeOverflow => Self::SizeOverflow,
        }
    }
}

impl From<BootRootEncodeError> for RootElfBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Plan(error)
    }
}

/// Convert one closed-world BootServiceSet root ELF into its canonical signed-bundle objects.
pub fn build_root_elf_artifact(
    elf: &[u8],
    policy: RootElfBuildPolicy,
) -> Result<RootElfArtifact, RootElfBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.package_revision_digest == [0; 32]
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let template = build_rv64_pic_page_template(elf, None)?;
    if !template.has_non_executable_stack_declaration {
        return Err(RootElfBuildError::UnsupportedProgramHeader);
    }
    if template.mappings.len().checked_add(2) > Some(MAX_ROOT_IMAGE_MAPPINGS) {
        return Err(RootElfBuildError::InvalidPolicy);
    }

    let mut mappings: Vec<_> = template
        .mappings
        .iter()
        .map(|mapping| RootImageMappingSpec {
            kind: if mapping.source_bytes == 0 {
                RootImageMappingKind::ZeroedPrivate
            } else if mapping.write {
                RootImageMappingKind::PrivateImage
            } else {
                RootImageMappingKind::SealedImage
            },
            read: mapping.read,
            write: mapping.write,
            execute: mapping.execute,
            placement_group: 0,
            relative_offset: mapping.relative_offset,
            memory_bytes: mapping.memory_bytes,
            alignment: mapping.alignment,
            source_offset: mapping.source_offset,
            source_bytes: mapping.source_bytes,
            guard_low_bytes: 0,
            guard_high_bytes: 0,
        })
        .collect();
    let startup_mapping_index = mappings.len();
    let startup_data = encode_no_environment_startup_data(policy.entry_contract)?;
    let startup_source_offset =
        u64::try_from(template.image.len()).map_err(|_| RootElfBuildError::SizeOverflow)?;
    mappings.push(RootImageMappingSpec {
        kind: RootImageMappingKind::SealedImage,
        read: true,
        write: false,
        execute: false,
        placement_group: 1,
        relative_offset: 0,
        memory_bytes: ROOT_PAGE_BYTES,
        alignment: ROOT_PAGE_BYTES,
        source_offset: startup_source_offset,
        source_bytes: ROOT_PAGE_BYTES,
        guard_low_bytes: 0,
        guard_high_bytes: 0,
    });
    let stack_mapping_index = mappings.len();
    mappings.push(RootImageMappingSpec {
        kind: RootImageMappingKind::Stack,
        read: true,
        write: true,
        execute: false,
        placement_group: 2,
        relative_offset: ROOT_PAGE_BYTES,
        memory_bytes: policy.stack_bytes,
        alignment: ROOT_PAGE_BYTES,
        source_offset: 0,
        source_bytes: 0,
        guard_low_bytes: ROOT_PAGE_BYTES,
        guard_high_bytes: ROOT_PAGE_BYTES,
    });

    let initial_sp_top_offset = policy
        .stack_bytes
        .checked_sub(16)
        .ok_or(RootElfBuildError::InvalidPolicy)?;
    let plan = encode_root_image_plan(&RootImagePlanSpec {
        kernel_abi_revision: KERNEL_ABI_REVISION,
        trap_abi_class: TrapAbiClass::ScriptOsNative,
        startup_abi_revision: ROOT_STARTUP_ABI_REVISION,
        loader_policy_revision: ROOT_LOADER_POLICY_REVISION,
        root_image_bytes_object: policy.root_image_bytes_object,
        entry_mapping_index: template.entry_mapping_index as u32,
        stack_mapping_index: stack_mapping_index as u32,
        tls_mapping_index: NO_MAPPING_INDEX,
        entry_offset: template.entry_offset,
        initial_sp_top_offset,
        tls_offset: 0,
        startup_mapping_index: startup_mapping_index as u32,
        env_mapping_index: NO_MAPPING_INDEX,
        startup_data_offset: 0,
        startup_data_bytes: STARTUP_DATA_HEADER_BYTES as u32,
        package_revision_digest: policy.package_revision_digest,
        mappings,
    })?;
    let mut image = template.image;
    let page_start = image.len();
    image.resize(
        page_start
            .checked_add(ROOT_PAGE_BYTES as usize)
            .ok_or(RootElfBuildError::SizeOverflow)?,
        0,
    );
    image[page_start..page_start + startup_data.len()].copy_from_slice(&startup_data);
    let view = RootImagePlanView::parse(&plan)
        .map_err(|error| RootElfBuildError::Plan(BootRootEncodeError::Decode(error)))?;
    view.validate_image_bytes(policy.root_image_bytes_object, &image)
        .map_err(|error| RootElfBuildError::Plan(BootRootEncodeError::Decode(error)))?;

    Ok(RootElfArtifact { plan, image })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf_page_template::{PF_R, PF_W, PF_X};

    const PT_LOAD: u32 = 1;
    const PT_GNU_STACK: u32 = 0x6474_e551;

    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;

    fn fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3000];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 4);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0x3000, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);
        elf
    }

    fn policy() -> RootElfBuildPolicy {
        RootElfBuildPolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA5; 32],
            entry_contract: EntryContractId::new([0xC3; 16]).unwrap(),
        }
    }

    #[test]
    fn rv64_pie_becomes_canonical_wired_root_pair() {
        let artifact = build_root_elf_artifact(&fixture_elf(), policy()).unwrap();
        assert_eq!(artifact.image.len(), 3 * ROOT_PAGE_BYTES as usize);
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        assert_eq!(plan.header().kernel_abi_revision, KERNEL_ABI_REVISION);
        assert_eq!(
            plan.header().startup_abi_revision,
            ROOT_STARTUP_ABI_REVISION
        );
        assert_eq!(
            plan.header().loader_policy_revision,
            ROOT_LOADER_POLICY_REVISION
        );
        assert_eq!(plan.header().mapping_count, 5);
        assert_eq!(
            plan.mapping(0).unwrap().kind,
            RootImageMappingKind::SealedImage
        );
        assert_eq!(
            plan.mapping(2).unwrap().kind,
            RootImageMappingKind::ZeroedPrivate
        );
        assert_eq!(
            plan.mapping(3).unwrap().kind,
            RootImageMappingKind::SealedImage
        );
        assert!(!plan.mapping(3).unwrap().permissions.execute());
        assert_eq!(plan.mapping(4).unwrap().kind, RootImageMappingKind::Stack);
        assert_eq!(
            plan.validate_image_bytes(policy().root_image_bytes_object, &artifact.image)
                .unwrap()
                .header()
                .entry_contract,
            EntryContractId::new([0xC3; 16]).unwrap()
        );
        assert_eq!(plan.expected_image_bytes(), artifact.image.len() as u64);
    }

    #[test]
    fn dynamic_tls_unknown_headers_and_zero_package_fail_closed() {
        for header_type in [2, 3, 7, 0x6474_e550, 0x6000_0000] {
            let mut elf = fixture_elf();
            put_u32(
                &mut elf,
                ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES,
                header_type,
            );
            assert_eq!(
                build_root_elf_artifact(&elf, policy()).unwrap_err(),
                RootElfBuildError::UnsupportedProgramHeader
            );
        }

        let mut executable_stack = fixture_elf();
        put_u32(
            &mut executable_stack,
            ELF_HEADER_BYTES + 3 * PROGRAM_HEADER_BYTES + 4,
            PF_R | PF_W | PF_X,
        );
        assert_eq!(
            build_root_elf_artifact(&executable_stack, policy()).unwrap_err(),
            RootElfBuildError::UnsupportedProgramHeader
        );

        let mut missing_stack_declaration = fixture_elf();
        put_u16(&mut missing_stack_declaration, 56, 3);
        assert_eq!(
            build_root_elf_artifact(&missing_stack_declaration, policy()).unwrap_err(),
            RootElfBuildError::UnsupportedProgramHeader
        );

        let mut invalid = policy();
        invalid.package_revision_digest = [0; 32];
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), invalid).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn program_header(
        elf: &mut [u8],
        index: usize,
        header_type: u32,
        flags: u32,
        offset: u64,
        address: u64,
        file_bytes: u64,
        memory_bytes: u64,
    ) {
        let base = ELF_HEADER_BYTES + index * PROGRAM_HEADER_BYTES;
        put_u32(elf, base, header_type);
        put_u32(elf, base + 4, flags);
        put_u64(elf, base + 8, offset);
        put_u64(elf, base + 16, address);
        put_u64(elf, base + 24, address);
        put_u64(elf, base + 32, file_bytes);
        put_u64(elf, base + 40, memory_bytes);
        put_u64(elf, base + 48, 4096);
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
}
