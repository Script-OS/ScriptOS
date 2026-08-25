//! ScriptOS formal-kernel Native ELF to load-ready page-template conversion.
//!
//! This is an offline host mechanism. It accepts only zero-based RV64 `ET_DYN` input with no
//! relocation, imports, page alias or W+X segment, normalizes every load segment to complete 4KiB
//! pages, and emits the canonical `KernelBootstrapPlan + KernelImageBytes` pair. HiveBase and SoS
//! never parse ELF at boot.

use shared::boot_kernel::{
    KernelBootstrapMappingKind, KernelBootstrapPlanView, KERNEL_BOOTSTRAP_MAX_MAPPINGS,
    KERNEL_PAGE_BYTES,
};

use crate::{
    elf_page_template::{build_rv64_pic_page_template, ElfPageTemplateError},
    kernel_bootstrap::{
        encode_kernel_bootstrap_plan, KernelBootstrapMappingSpec, KernelBootstrapPlanEncodeError,
        KernelBootstrapPlanSpec,
    },
};

const KERNEL_REVISION_DOMAIN: &[u8] = b"ScriptOS KernelElfPageTemplate v1\0";
const MIN_STACK_SYMBOL: &[u8] = b"SOS_BOOTSTRAP_MIN_STACK_BYTES";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelElfBuildPolicy {
    pub kernel_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub page_table_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelElfArtifact {
    pub plan: Vec<u8>,
    pub image: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelElfBuildError {
    MalformedElf,
    WrongFormat,
    FixedAddressImage,
    UnsupportedArchitecture,
    UnsupportedElfFlags,
    RuntimeRelocation,
    DynamicImport,
    UnsupportedProgramHeader,
    InvalidStackRequirement,
    InvalidPolicy,
    InvalidSegment,
    SegmentOverlap,
    InvalidEntry,
    SizeOverflow,
    Plan(KernelBootstrapPlanEncodeError),
}

impl From<KernelBootstrapPlanEncodeError> for KernelElfBuildError {
    fn from(error: KernelBootstrapPlanEncodeError) -> Self {
        Self::Plan(error)
    }
}

impl From<ElfPageTemplateError> for KernelElfBuildError {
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

/// Convert one formal ScriptOS kernel ELF into the two canonical bundle objects.
pub fn build_kernel_elf_artifact(
    elf: &[u8],
    policy: KernelElfBuildPolicy,
) -> Result<KernelElfArtifact, KernelElfBuildError> {
    if policy.stack_bytes < KERNEL_PAGE_BYTES
        || policy.stack_bytes % KERNEL_PAGE_BYTES != 0
        || policy.page_table_bytes < KERNEL_PAGE_BYTES
        || policy.page_table_bytes % KERNEL_PAGE_BYTES != 0
    {
        return Err(KernelElfBuildError::InvalidPolicy);
    }

    let template = build_rv64_pic_page_template(elf, Some(MIN_STACK_SYMBOL))?;
    let required_stack_bytes = template
        .required_absolute_symbol
        .ok_or(KernelElfBuildError::InvalidStackRequirement)?;
    if required_stack_bytes < KERNEL_PAGE_BYTES
        || required_stack_bytes % KERNEL_PAGE_BYTES != 0
        || policy.stack_bytes < required_stack_bytes
    {
        return Err(KernelElfBuildError::InvalidStackRequirement);
    }

    let mut mappings: Vec<_> = template
        .mappings
        .iter()
        .map(|mapping| KernelBootstrapMappingSpec {
            kind: if mapping.source_bytes == 0 {
                KernelBootstrapMappingKind::ZeroedPrivate
            } else if mapping.write {
                KernelBootstrapMappingKind::PrivateImage
            } else {
                KernelBootstrapMappingKind::SealedImage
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
    let stack_mapping_index = mappings.len();
    mappings.push(KernelBootstrapMappingSpec {
        kind: KernelBootstrapMappingKind::BootstrapStack,
        read: true,
        write: true,
        execute: false,
        placement_group: 1,
        relative_offset: KERNEL_PAGE_BYTES,
        memory_bytes: policy.stack_bytes,
        alignment: KERNEL_PAGE_BYTES,
        source_offset: 0,
        source_bytes: 0,
        guard_low_bytes: KERNEL_PAGE_BYTES,
        guard_high_bytes: KERNEL_PAGE_BYTES,
    });
    let page_table_mapping_index = mappings.len();
    mappings.push(KernelBootstrapMappingSpec {
        kind: KernelBootstrapMappingKind::BootstrapPageTables,
        read: true,
        write: true,
        execute: false,
        placement_group: 2,
        relative_offset: 0,
        memory_bytes: policy.page_table_bytes,
        alignment: KERNEL_PAGE_BYTES,
        source_offset: 0,
        source_bytes: 0,
        guard_low_bytes: 0,
        guard_high_bytes: 0,
    });
    if mappings.len() > KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize
        || template.image.is_empty()
        || template.image.len() as u64 % KERNEL_PAGE_BYTES != 0
    {
        return Err(KernelElfBuildError::InvalidPolicy);
    }

    let kernel_revision_digest = kernel_revision_digest(elf, policy);
    let plan = encode_kernel_bootstrap_plan(&KernelBootstrapPlanSpec {
        kernel_image_bytes_object: policy.kernel_image_bytes_object,
        entry_mapping_index: template.entry_mapping_index as u32,
        stack_mapping_index: stack_mapping_index as u32,
        page_table_mapping_index: page_table_mapping_index as u32,
        entry_offset: template.entry_offset,
        initial_sp_top_offset: policy.stack_bytes,
        kernel_revision_digest,
        mappings,
    })?;
    let view = KernelBootstrapPlanView::parse(&plan).map_err(|error| {
        KernelElfBuildError::Plan(KernelBootstrapPlanEncodeError::Decode(error))
    })?;
    view.validate_image_object(
        policy.kernel_image_bytes_object,
        template.image.len() as u64,
    )
    .map_err(|error| KernelElfBuildError::Plan(KernelBootstrapPlanEncodeError::Decode(error)))?;
    Ok(KernelElfArtifact {
        plan,
        image: template.image,
    })
}

fn kernel_revision_digest(elf: &[u8], policy: KernelElfBuildPolicy) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(KERNEL_REVISION_DOMAIN);
    hasher.update(&policy.stack_bytes.to_le_bytes());
    hasher.update(&policy.page_table_bytes.to_le_bytes());
    hasher.update(elf);
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::elf_page_template::{EXPECTED_RISCV_FLAGS, PF_R, PF_W, PF_X};

    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;

    fn fixture_elf() -> Vec<u8> {
        let mut elf = vec![0u8; 0x3300];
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
        put_u32(&mut elf, 48, EXPECTED_RISCV_FLAGS);
        put_u16(&mut elf, 52, ELF_HEADER_BYTES as u16);
        put_u16(&mut elf, 54, PROGRAM_HEADER_BYTES as u16);
        put_u16(&mut elf, 56, 3);
        put_u16(&mut elf, 58, 64);
        put_u16(&mut elf, 60, 4);
        put_u16(&mut elf, 62, 3);
        program_header(&mut elf, 0, PF_R | PF_X, 0x1000, 0, 4096, 4096);
        program_header(&mut elf, 1, PF_R, 0x2000, 0x1000, 4096, 4096);
        program_header(&mut elf, 2, PF_R | PF_W, 0x3000, 0x2000, 0, 4096);
        elf[0x1000..0x2000].fill(0x13);
        elf[0x2000..0x3000].fill(0x24);
        section_header(&mut elf, 1, 2, 0x3100, 48, 2, 1, 8, 24);
        let symbol_name = b"\0SOS_BOOTSTRAP_MIN_STACK_BYTES\0";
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
        put_u64(&mut elf, 0x3120, 64 * 1024);
        elf[0x3130..0x3130 + symbol_name.len()].copy_from_slice(symbol_name);
        elf[0x3160..0x3160 + section_names.len()].copy_from_slice(section_names);
        elf
    }

    fn policy() -> KernelElfBuildPolicy {
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 5,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        }
    }

    #[test]
    fn rv64_pie_becomes_page_complete_kernel_pair() {
        let elf = fixture_elf();
        object::File::parse(elf.as_slice()).unwrap();
        let artifact = build_kernel_elf_artifact(&elf, policy()).unwrap();
        assert_eq!(artifact.image.len(), 8192);
        let plan = KernelBootstrapPlanView::parse(&artifact.plan).unwrap();
        assert_eq!(plan.header().entry_offset, 0);
        assert_eq!(plan.header().mapping_count, 5);
        assert_eq!(
            plan.mapping(0).unwrap().kind,
            KernelBootstrapMappingKind::SealedImage
        );
        assert!(plan.mapping(0).unwrap().permissions.execute());
        assert_eq!(
            plan.mapping(1).unwrap().kind,
            KernelBootstrapMappingKind::SealedImage
        );
        assert!(!plan.mapping(1).unwrap().permissions.execute());
        assert_eq!(
            plan.mapping(2).unwrap().kind,
            KernelBootstrapMappingKind::ZeroedPrivate
        );
        assert_eq!(plan.expected_image_bytes(), artifact.image.len() as u64);
    }

    #[test]
    fn fixed_address_wx_and_page_alias_fail_closed() {
        let mut fixed = fixture_elf();
        put_u16(&mut fixed, 16, 2);
        assert_eq!(
            build_kernel_elf_artifact(&fixed, policy()).unwrap_err(),
            KernelElfBuildError::FixedAddressImage
        );

        let mut wx = fixture_elf();
        put_u32(&mut wx, ELF_HEADER_BYTES + 4, PF_R | PF_W | PF_X);
        assert_eq!(
            build_kernel_elf_artifact(&wx, policy()).unwrap_err(),
            KernelElfBuildError::InvalidSegment
        );

        let mut alias = fixture_elf();
        put_u64(&mut alias, ELF_HEADER_BYTES + PROGRAM_HEADER_BYTES + 16, 0);
        put_u64(&mut alias, ELF_HEADER_BYTES + PROGRAM_HEADER_BYTES + 24, 0);
        assert_eq!(
            build_kernel_elf_artifact(&alias, policy()).unwrap_err(),
            KernelElfBuildError::SegmentOverlap
        );

        let mut dynamic = fixture_elf();
        put_u32(&mut dynamic, ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES, 2);
        assert_eq!(
            build_kernel_elf_artifact(&dynamic, policy()).unwrap_err(),
            KernelElfBuildError::UnsupportedProgramHeader
        );

        let mut undersized = policy();
        undersized.stack_bytes = 4096;
        assert_eq!(
            build_kernel_elf_artifact(&fixture_elf(), undersized).unwrap_err(),
            KernelElfBuildError::InvalidStackRequirement
        );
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
        flags: u32,
        offset: u64,
        address: u64,
        file_bytes: u64,
        memory_bytes: u64,
    ) {
        let base = ELF_HEADER_BYTES + index * PROGRAM_HEADER_BYTES;
        put_u32(elf, base, 1);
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
