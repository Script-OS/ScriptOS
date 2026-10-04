//! ScriptOS formal-kernel Native ELF to load-ready page-template conversion.
//!
//! This is an offline host mechanism. It accepts only zero-based RV64 `ET_DYN` input with the
//! formal kernel's sealed self-relative RELA policy, no imports, page alias or W+X segment,
//! normalizes every load segment to complete 4KiB pages, and emits the canonical
//! `KernelBootstrapPlan + KernelImageBytes` pair. HiveBase and SoS never parse ELF at boot.

use shared::{
    boot_bundle::MAX_BOOT_BUNDLE_BYTES,
    boot_kernel::{
        KernelBootstrapMappingKind, KernelBootstrapPlanView, KERNEL_BOOTSTRAP_MAX_MAPPINGS,
        KERNEL_PAGE_BYTES,
    },
};

use crate::{
    elf_page_template::{
        build_rv64_pic_page_template, ElfPageTemplateError, ElfRelocationPolicy, PageTemplateBudget,
    },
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
    plan: Vec<u8>,
    image: Vec<u8>,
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
    InvalidRelocation,
    InvalidDynamicMetadata,
    InvalidGotMetadata,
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
            ElfPageTemplateError::InvalidRelocation => Self::InvalidRelocation,
            ElfPageTemplateError::InvalidDynamicMetadata => Self::InvalidDynamicMetadata,
            ElfPageTemplateError::InvalidGotMetadata => Self::InvalidGotMetadata,
            ElfPageTemplateError::UnsupportedProgramHeader => Self::UnsupportedProgramHeader,
            ElfPageTemplateError::InvalidSegment => Self::InvalidSegment,
            ElfPageTemplateError::SegmentOverlap => Self::SegmentOverlap,
            ElfPageTemplateError::InvalidEntry => Self::InvalidEntry,
            ElfPageTemplateError::MappingLimitExceeded
            | ElfPageTemplateError::ResourceLimitExceeded => Self::InvalidPolicy,
            ElfPageTemplateError::SizeOverflow => Self::SizeOverflow,
        }
    }
}

impl KernelElfArtifact {
    pub fn plan(&self) -> &[u8] {
        &self.plan
    }

    pub fn image(&self) -> &[u8] {
        &self.image
    }
}

/// Convert one formal ScriptOS kernel ELF into the two canonical bundle objects.
pub fn build_kernel_elf_artifact(
    elf: &[u8],
    policy: KernelElfBuildPolicy,
) -> Result<KernelElfArtifact, KernelElfBuildError> {
    if policy.stack_bytes < KERNEL_PAGE_BYTES
        || policy.stack_bytes % KERNEL_PAGE_BYTES != 0
        || policy.stack_bytes > MAX_BOOT_BUNDLE_BYTES as u64
        || policy.page_table_bytes < KERNEL_PAGE_BYTES
        || policy.page_table_bytes % KERNEL_PAGE_BYTES != 0
        || policy.page_table_bytes > MAX_BOOT_BUNDLE_BYTES as u64
    {
        return Err(KernelElfBuildError::InvalidPolicy);
    }

    let template = build_rv64_pic_page_template(
        elf,
        &[MIN_STACK_SYMBOL],
        ElfRelocationPolicy::FormalKernelSelfRelative,
        PageTemplateBudget {
            final_mapping_limit: KERNEL_BOOTSTRAP_MAX_MAPPINGS as usize,
            additional_mapping_count: 2,
            additional_source_bytes: 0,
        },
    )?;
    let required_stack_bytes = template.required_absolute_symbols[0]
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
    use crate::elf_page_template::{PF_R, PF_W, PF_X};

    const ELF_HEADER_BYTES: usize = 64;
    const PROGRAM_HEADER_BYTES: usize = 56;

    fn fixture_elf() -> Vec<u8> {
        crate::elf_page_template::tests::formal_fixture()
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
        assert_eq!(artifact.image.len(), 32768);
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
            KernelBootstrapMappingKind::PrivateImage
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
            KernelElfBuildError::InvalidDynamicMetadata
        );

        let mut dynamic = fixture_elf();
        put_u32(&mut dynamic, ELF_HEADER_BYTES + 2 * PROGRAM_HEADER_BYTES, 2);
        assert_eq!(
            build_kernel_elf_artifact(&dynamic, policy()).unwrap_err(),
            KernelElfBuildError::InvalidDynamicMetadata
        );

        let mut undersized = policy();
        undersized.stack_bytes = 4096;
        assert_eq!(
            build_kernel_elf_artifact(&fixture_elf(), undersized).unwrap_err(),
            KernelElfBuildError::InvalidStackRequirement
        );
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
