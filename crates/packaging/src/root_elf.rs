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
    memory_security::MemorySecurityClass,
    startup_abi::{EntryContractId, STARTUP_DATA_HEADER_BYTES},
};

use crate::{
    boot_root::{
        encode_no_environment_startup_data, encode_root_image_plan, BootRootEncodeError,
        RootImageMappingSpec, RootImagePlanSpec,
    },
    elf_page_template::{build_rv64_pic_page_template, ElfPageTemplateError},
};

const DRIVER_DMA_START_SYMBOL: &[u8] = b"__scriptos_driver_dma_start";
const RAW_STORE_READ_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_raw_store_read_buffer_start";
const RAW_STORE_WRITE_BUFFER_START_SYMBOL: &[u8] = b"__scriptos_raw_store_write_buffer_start";
const RAW_STORE_STAGING_START_SYMBOL: &[u8] = b"__scriptos_raw_store_staging_start";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootElfBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub package_revision_digest: [u8; 32],
    pub entry_contract: EntryContractId,
    /// Require one dedicated zero-file-byte RW+NX load mapping of this many pages.
    pub driver_dma_page_count: Option<u32>,
    /// Require two distinct dedicated zero-file-byte RW+NX mappings of this many pages each.
    pub raw_store_bulk_buffer_page_count: Option<u32>,
    /// Require one additional provider-private zero-file-byte RW+NX staging mapping.
    pub raw_store_object_put_staging_page_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootElfArtifact {
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
    /// Build-time evidence only. The signed plan remains the runtime authority.
    pub driver_dma_mapping_index: Option<u32>,
    /// Build-time evidence only, ordered as block-read then block-write.
    pub raw_store_bulk_mapping_indices: Option<[u32; 2]>,
    /// Build-time evidence only. This mapping is provider-private and receives no MM profile.
    pub raw_store_object_put_staging_mapping_index: Option<u32>,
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
    InvalidDriverDmaWindow,
    InvalidRawStoreBulkWindows,
    InvalidRawStoreStagingWindow,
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
    let has_raw_store_bulk = policy.raw_store_bulk_buffer_page_count.is_some();
    let has_raw_store_staging = policy.raw_store_object_put_staging_page_count.is_some();
    if (policy.driver_dma_page_count.is_some() && (has_raw_store_bulk || has_raw_store_staging))
        || has_raw_store_bulk != has_raw_store_staging
    {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let required_symbols: &[&[u8]] = if policy.driver_dma_page_count.is_some() {
        &[DRIVER_DMA_START_SYMBOL]
    } else if policy.raw_store_bulk_buffer_page_count.is_some() {
        &[
            RAW_STORE_READ_BUFFER_START_SYMBOL,
            RAW_STORE_WRITE_BUFFER_START_SYMBOL,
            RAW_STORE_STAGING_START_SYMBOL,
        ]
    } else {
        &[]
    };
    let template = build_rv64_pic_page_template(elf, required_symbols)?;
    if !template.has_non_executable_stack_declaration {
        return Err(RootElfBuildError::UnsupportedProgramHeader);
    }
    if template.mappings.len().checked_add(2) > Some(MAX_ROOT_IMAGE_MAPPINGS) {
        return Err(RootElfBuildError::InvalidPolicy);
    }
    let driver_dma_mapping_index = match policy.driver_dma_page_count {
        None => None,
        Some(page_count) => {
            let expected_bytes = u64::from(page_count)
                .checked_mul(ROOT_PAGE_BYTES)
                .filter(|bytes| *bytes != 0)
                .ok_or(RootElfBuildError::InvalidPolicy)?;
            let declared_start = template.required_absolute_symbols[0]
                .ok_or(RootElfBuildError::InvalidDriverDmaWindow)?;
            let mut exact_mapping = None;
            for (index, mapping) in template.mappings.iter().enumerate() {
                let has_dma_shape = mapping.source_offset == 0
                    && mapping.source_bytes == 0
                    && mapping.read
                    && mapping.write
                    && !mapping.execute
                    && mapping.memory_bytes == expected_bytes
                    && mapping.alignment >= ROOT_PAGE_BYTES;
                if has_dma_shape {
                    if exact_mapping.replace(index).is_some() {
                        return Err(RootElfBuildError::InvalidDriverDmaWindow);
                    }
                }
            }
            let index = exact_mapping.ok_or(RootElfBuildError::InvalidDriverDmaWindow)?;
            if template.mappings[index].relative_offset != declared_start
                || index == template.entry_mapping_index
            {
                return Err(RootElfBuildError::InvalidDriverDmaWindow);
            }
            Some(u32::try_from(index).map_err(|_| RootElfBuildError::SizeOverflow)?)
        }
    };
    let raw_store_bulk_mapping_indices = match policy.raw_store_bulk_buffer_page_count {
        None => None,
        Some(page_count) => {
            let expected_bytes = u64::from(page_count)
                .checked_mul(ROOT_PAGE_BYTES)
                .filter(|bytes| *bytes != 0)
                .ok_or(RootElfBuildError::InvalidPolicy)?;
            let read_start = template.required_absolute_symbols[0]
                .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
            let write_start = template.required_absolute_symbols[1]
                .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
            let read_index = zeroed_rw_mapping_at(&template.mappings, read_start, expected_bytes)
                .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
            let write_index = zeroed_rw_mapping_at(&template.mappings, write_start, expected_bytes)
                .ok_or(RootElfBuildError::InvalidRawStoreBulkWindows)?;
            if read_index == write_index
                || read_index == template.entry_mapping_index
                || write_index == template.entry_mapping_index
            {
                return Err(RootElfBuildError::InvalidRawStoreBulkWindows);
            }
            Some([
                u32::try_from(read_index).map_err(|_| RootElfBuildError::SizeOverflow)?,
                u32::try_from(write_index).map_err(|_| RootElfBuildError::SizeOverflow)?,
            ])
        }
    };
    let raw_store_object_put_staging_mapping_index =
        match policy.raw_store_object_put_staging_page_count {
            None => None,
            Some(page_count) => {
                let expected_bytes = u64::from(page_count)
                    .checked_mul(ROOT_PAGE_BYTES)
                    .filter(|bytes| *bytes != 0)
                    .ok_or(RootElfBuildError::InvalidPolicy)?;
                let staging_start = template.required_absolute_symbols[2]
                    .ok_or(RootElfBuildError::InvalidRawStoreStagingWindow)?;
                let staging_index =
                    zeroed_rw_mapping_at(&template.mappings, staging_start, expected_bytes)
                        .ok_or(RootElfBuildError::InvalidRawStoreStagingWindow)?;
                let [read_index, write_index] =
                    raw_store_bulk_mapping_indices.ok_or(RootElfBuildError::InvalidPolicy)?;
                if staging_index == read_index as usize
                    || staging_index == write_index as usize
                    || staging_index == template.entry_mapping_index
                {
                    return Err(RootElfBuildError::InvalidRawStoreStagingWindow);
                }
                Some(u32::try_from(staging_index).map_err(|_| RootElfBuildError::SizeOverflow)?)
            }
        };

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
            security_class: MemorySecurityClass::Ordinary,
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
        security_class: MemorySecurityClass::Ordinary,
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
        security_class: MemorySecurityClass::Ordinary,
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

    Ok(RootElfArtifact {
        plan,
        image,
        driver_dma_mapping_index,
        raw_store_bulk_mapping_indices,
        raw_store_object_put_staging_mapping_index,
    })
}

fn zeroed_rw_mapping_at(
    mappings: &[crate::elf_page_template::ElfLoadMapping],
    declared_start: u64,
    expected_bytes: u64,
) -> Option<usize> {
    mappings.iter().position(|mapping| {
        mapping.relative_offset == declared_start
            && mapping.source_offset == 0
            && mapping.source_bytes == 0
            && mapping.read
            && mapping.write
            && !mapping.execute
            && mapping.memory_bytes == expected_bytes
            && mapping.alignment >= ROOT_PAGE_BYTES
    })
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
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_object_put_staging_page_count: None,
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

    #[test]
    fn driver_dma_mapping_requires_the_unique_declared_zeroed_load() {
        let mut driver_policy = policy();
        driver_policy.driver_dma_page_count = Some(2);
        let elf = driver_fixture_elf();
        let artifact = build_root_elf_artifact(&elf, driver_policy).unwrap();
        assert_eq!(artifact.driver_dma_mapping_index, Some(3));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        let dma = plan.mapping(3).unwrap();
        assert_eq!(dma.kind, RootImageMappingKind::ZeroedPrivate);
        assert!(dma.permissions.read());
        assert!(dma.permissions.write());
        assert!(!dma.permissions.execute());
        assert_eq!(dma.memory_bytes, 2 * ROOT_PAGE_BYTES);

        let mut wrong_size = driver_policy;
        wrong_size.driver_dma_page_count = Some(1);
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_size).unwrap_err(),
            RootElfBuildError::InvalidDriverDmaWindow
        );
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), driver_policy).unwrap_err(),
            RootElfBuildError::InvalidDriverDmaWindow
        );
    }

    #[test]
    fn raw_store_bulk_mappings_require_two_distinct_declared_zeroed_loads() {
        let mut raw_store_policy = policy();
        raw_store_policy.raw_store_bulk_buffer_page_count = Some(1);
        raw_store_policy.raw_store_object_put_staging_page_count = Some(256);
        let elf = raw_store_fixture_elf();
        let artifact = build_root_elf_artifact(&elf, raw_store_policy).unwrap();
        assert_eq!(artifact.raw_store_bulk_mapping_indices, Some([3, 4]));
        assert_eq!(artifact.raw_store_object_put_staging_mapping_index, Some(5));
        let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
        for index in [3, 4] {
            let mapping = plan.mapping(index).unwrap();
            assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
            assert!(mapping.permissions.read());
            assert!(mapping.permissions.write());
            assert!(!mapping.permissions.execute());
            assert_eq!(mapping.memory_bytes, ROOT_PAGE_BYTES);
        }
        let staging = plan.mapping(5).unwrap();
        assert_eq!(staging.kind, RootImageMappingKind::ZeroedPrivate);
        assert!(staging.permissions.read());
        assert!(staging.permissions.write());
        assert!(!staging.permissions.execute());
        assert_eq!(staging.memory_bytes, 256 * ROOT_PAGE_BYTES);
        assert_eq!(plan.header().mapping_count, MAX_ROOT_IMAGE_MAPPINGS as u32);

        let mut wrong_size = raw_store_policy;
        wrong_size.raw_store_bulk_buffer_page_count = Some(2);
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_size).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        let mut wrong_staging_size = raw_store_policy;
        wrong_staging_size.raw_store_object_put_staging_page_count = Some(255);
        assert_eq!(
            build_root_elf_artifact(&elf, wrong_staging_size).unwrap_err(),
            RootElfBuildError::InvalidRawStoreStagingWindow
        );
        assert_eq!(
            build_root_elf_artifact(&fixture_elf(), raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );
        let mut aliased_symbols = elf.clone();
        put_u64(&mut aliased_symbols, 0x3138, 0x3000);
        assert_eq!(
            build_root_elf_artifact(&aliased_symbols, raw_store_policy).unwrap_err(),
            RootElfBuildError::InvalidRawStoreBulkWindows
        );

        let mut conflicting = raw_store_policy;
        conflicting.driver_dma_page_count = Some(1);
        assert_eq!(
            build_root_elf_artifact(&elf, conflicting).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let mut missing_staging_policy = raw_store_policy;
        missing_staging_policy.raw_store_object_put_staging_page_count = None;
        assert_eq!(
            build_root_elf_artifact(&elf, missing_staging_policy).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
        let mut missing_bulk_policy = raw_store_policy;
        missing_bulk_policy.raw_store_bulk_buffer_page_count = None;
        assert_eq!(
            build_root_elf_artifact(&elf, missing_bulk_policy).unwrap_err(),
            RootElfBuildError::InvalidPolicy
        );
    }

    fn driver_fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3200];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, 0x3000);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 5);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0x3000, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_LOAD, PF_R | PF_W, 0, 0x3000, 0, 8192);
        program_header(&mut elf, 4, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);

        section_header(&mut elf, 1, 2, 0x3100, 48, 2, 1, 8, 24);
        let symbol_name = b"\0__scriptos_driver_dma_start\0";
        section_header(&mut elf, 2, 3, 0x3130, symbol_name.len() as u64, 0, 0, 1, 0);
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x3160,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        put_u32(&mut elf, 0x3040, 1);
        put_u32(&mut elf, 0x3080, 9);
        put_u32(&mut elf, 0x30c0, 17);
        put_u32(&mut elf, 0x3118, 1);
        elf[0x311c] = 0x11;
        put_u16(&mut elf, 0x311e, 0xfff1);
        put_u64(&mut elf, 0x3120, 0x3000);
        elf[0x3130..0x3130 + symbol_name.len()].copy_from_slice(symbol_name);
        elf[0x3160..0x3160 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    fn raw_store_fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x4300];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2;
        elf[5] = 1;
        elf[6] = 1;
        put_u16(&mut elf, 16, 3);
        put_u16(&mut elf, 18, 243);
        put_u32(&mut elf, 20, 1);
        put_u64(&mut elf, 24, 0);
        put_u64(&mut elf, 32, ELF_HEADER_BYTES as u64);
        put_u64(&mut elf, 40, 0x3000);
        put_u32(&mut elf, 48, 1);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 7);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PT_LOAD, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PT_LOAD, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PT_LOAD, PF_R | PF_W, 0, 0x2000, 0, 4096);
        program_header(&mut elf, 3, PT_LOAD, PF_R | PF_W, 0, 0x3000, 0, 4096);
        program_header(&mut elf, 4, PT_LOAD, PF_R | PF_W, 0, 0x4000, 0, 4096);
        program_header(&mut elf, 5, PT_LOAD, PF_R | PF_W, 0, 0x5000, 0, 256 * 4096);
        program_header(&mut elf, 6, PT_GNU_STACK, PF_R | PF_W, 0, 0, 0, 0);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);

        section_header(&mut elf, 1, 2, 0x3100, 96, 2, 1, 8, 24);
        let read_name = b"__scriptos_raw_store_read_buffer_start";
        let write_name = b"__scriptos_raw_store_write_buffer_start";
        let staging_name = b"__scriptos_raw_store_staging_start";
        let mut symbol_names = Vec::new();
        symbol_names.push(0);
        symbol_names.extend_from_slice(read_name);
        symbol_names.push(0);
        let write_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(write_name);
        symbol_names.push(0);
        let staging_name_offset = symbol_names.len() as u32;
        symbol_names.extend_from_slice(staging_name);
        symbol_names.push(0);
        section_header(
            &mut elf,
            2,
            3,
            0x3160,
            symbol_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        let section_names = b"\0.symtab\0.strtab\0.shstrtab\0";
        section_header(
            &mut elf,
            3,
            3,
            0x31e0,
            section_names.len() as u64,
            0,
            0,
            1,
            0,
        );
        put_u32(&mut elf, 0x3040, 1);
        put_u32(&mut elf, 0x3080, 9);
        put_u32(&mut elf, 0x30c0, 17);
        put_u32(&mut elf, 0x3118, 1);
        elf[0x311c] = 0x11;
        put_u16(&mut elf, 0x311e, 0xfff1);
        put_u64(&mut elf, 0x3120, 0x3000);
        put_u32(&mut elf, 0x3130, write_name_offset);
        elf[0x3134] = 0x11;
        put_u16(&mut elf, 0x3136, 0xfff1);
        put_u64(&mut elf, 0x3138, 0x4000);
        put_u32(&mut elf, 0x3148, staging_name_offset);
        elf[0x314c] = 0x11;
        put_u16(&mut elf, 0x314e, 0xfff1);
        put_u64(&mut elf, 0x3150, 0x5000);
        elf[0x3160..0x3160 + symbol_names.len()].copy_from_slice(&symbol_names);
        elf[0x31e0..0x31e0 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    #[allow(clippy::too_many_arguments)]
    fn section_header(
        elf: &mut [u8],
        index: usize,
        section_type: u32,
        offset: u64,
        size: u64,
        link: u32,
        info: u32,
        alignment: u64,
        entry_bytes: u64,
    ) {
        let base = 0x3000 + index * 64;
        put_u32(elf, base + 4, section_type);
        put_u64(elf, base + 24, offset);
        put_u64(elf, base + 32, size);
        put_u32(elf, base + 40, link);
        put_u32(elf, base + 44, info);
        put_u64(elf, base + 48, alignment);
        put_u64(elf, base + 56, entry_bytes);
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
