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

#[cfg(test)]
use shared::boot_bundle::{boot_object_digest, BootObjectKind};
#[cfg(test)]
use shared::boot_policy::M1WorkspaceBootPolicyProfile;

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

impl KernelElfBuildPolicy {
    pub(crate) fn is_well_formed(self) -> bool {
        [self.stack_bytes, self.page_table_bytes]
            .into_iter()
            .all(|bytes| {
                bytes >= KERNEL_PAGE_BYTES
                    && bytes % KERNEL_PAGE_BYTES == 0
                    && bytes <= MAX_BOOT_BUNDLE_BYTES as u64
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelElfArtifact {
    plan: Vec<u8>,
    image: Vec<u8>,
    kernel_revision_digest: [u8; 32],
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
    ApprovalMismatch,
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

    /// Revision digest bound at conversion time, over the original ELF and build policy.
    pub const fn kernel_revision_digest(&self) -> [u8; 32] {
        self.kernel_revision_digest
    }
}

/// Convert one formal ScriptOS kernel ELF into the two canonical bundle objects.
pub fn build_kernel_elf_artifact(
    elf: &[u8],
    policy: KernelElfBuildPolicy,
) -> Result<KernelElfArtifact, KernelElfBuildError> {
    if !policy.is_well_formed() {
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
        kernel_revision_digest,
    })
}

/// Rebuild the exact load-ready pair from the original ELF and match the machine-approved
/// local M1 kernel. The plan's self-reported revision alone is not an approval.
#[cfg(test)]
pub fn build_approved_m1_kernel_elf_artifact(
    elf: &[u8],
    stack_bytes: u64,
    page_table_bytes: u64,
    approved: M1WorkspaceBootPolicyProfile<'_>,
) -> Result<KernelElfArtifact, KernelElfBuildError> {
    let policy = KernelElfBuildPolicy {
        kernel_image_bytes_object: approved.kernel_image_object_index(),
        stack_bytes,
        page_table_bytes,
    };
    let artifact = build_kernel_elf_artifact(elf, policy)?;
    if artifact.kernel_revision_digest() != approved.kernel_revision_digest()
        || boot_object_digest(BootObjectKind::KernelBootstrapPlan, artifact.plan())
            != approved.kernel_plan_digest()
        || boot_object_digest(BootObjectKind::KernelImageBytes, artifact.image())
            != approved.kernel_image_digest()
    {
        return Err(KernelElfBuildError::ApprovalMismatch);
    }
    Ok(artifact)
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
    use shared::{
        boot_policy::{
            BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
            MachineBootRootMemoryPolicy, MachineBootRootProfile, MachineMemoryReserves,
        },
        kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
        resource_policy::MemoryPageLimits,
        startup_abi::EntryContractId,
    };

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

    fn normal_root(
        role: u64,
        dependency: u16,
        pm: bool,
        mm: bool,
    ) -> MachineBootRootProfile<'static> {
        MachineBootRootProfile {
            root_role_id: role,
            direct_dependency_mask: dependency,
            pm_genesis: pm,
            memory_handoff_recipient: mm,
            root_image_plan_digest: [1; 32],
            execution_context_digest: [2; 32],
            initial_handle_plan_digest: [3; 32],
            root_image_bytes_digest: [4; 32],
            package_revision_digest: [5; 32],
            ready_contract_digest: [6; 32],
            entry_contract: EntryContractId::new([7; 16]).unwrap(),
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: 1,
            loader_policy_revision: 1,
            system_workspace_id: 2,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            grant_policy_revision: 1,
            initial_handle_count: 0,
            launch_timeout_ticks: 100,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x8000_0000,
            max_stack_random_padding: 0x100,
            initial_handles: &[],
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        }
    }

    #[test]
    fn m1_approval_rebuilds_exact_elf_pair_and_rejects_changes() {
        let elf = fixture_elf();
        let roots = [
            normal_root(1, 0, true, false),
            normal_root(2, 1, false, true),
            normal_root(3, 1 << 1, false, false),
            normal_root(4, 1 << 2, false, false),
        ];
        let limits = MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let root_memory: [MachineBootRootMemoryPolicy; 4] =
            core::array::from_fn(|index| MachineBootRootMemoryPolicy {
                root_role_id: roots[index].root_role_id,
                limits,
            });
        let memory = BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            reserves: MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 128,
                reclaim_pages: 64,
            },
            roots: &root_memory,
        };
        let root_set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &memory).unwrap();
        let build_policy = KernelElfBuildPolicy {
            kernel_image_bytes_object: 17,
            ..policy()
        };
        let artifact = build_kernel_elf_artifact(&elf, build_policy).unwrap();
        let revision = KernelBootstrapPlanView::parse(artifact.plan())
            .unwrap()
            .header()
            .kernel_revision_digest;
        let plan_digest = boot_object_digest(BootObjectKind::KernelBootstrapPlan, artifact.plan());
        let image_digest = boot_object_digest(BootObjectKind::KernelImageBytes, artifact.image());
        let approved =
            M1WorkspaceBootPolicyProfile::new(false, root_set, revision, plan_digest, image_digest)
                .unwrap();
        assert_eq!(approved.kernel_plan_object_index(), 16);
        assert_eq!(
            build_approved_m1_kernel_elf_artifact(
                &elf,
                build_policy.stack_bytes,
                build_policy.page_table_bytes,
                approved,
            ),
            Ok(artifact.clone())
        );

        let mut changed_elf = elf.clone();
        changed_elf[0x1001] ^= 1;
        assert_eq!(
            build_approved_m1_kernel_elf_artifact(
                &changed_elf,
                build_policy.stack_bytes,
                build_policy.page_table_bytes,
                approved,
            ),
            Err(KernelElfBuildError::ApprovalMismatch)
        );
        assert_eq!(
            build_approved_m1_kernel_elf_artifact(
                &elf,
                build_policy.stack_bytes + KERNEL_PAGE_BYTES,
                build_policy.page_table_bytes,
                approved,
            ),
            Err(KernelElfBuildError::ApprovalMismatch)
        );
        assert_eq!(
            build_approved_m1_kernel_elf_artifact(
                &elf,
                build_policy.stack_bytes,
                build_policy.page_table_bytes + KERNEL_PAGE_BYTES,
                approved,
            ),
            Err(KernelElfBuildError::ApprovalMismatch)
        );
        let mut changed_non_load_bytes = elf.clone();
        *changed_non_load_bytes.last_mut().unwrap() ^= 1;
        assert_eq!(
            build_approved_m1_kernel_elf_artifact(
                &changed_non_load_bytes,
                build_policy.stack_bytes,
                build_policy.page_table_bytes,
                approved,
            ),
            Err(KernelElfBuildError::ApprovalMismatch)
        );
        for mismatched in [
            M1WorkspaceBootPolicyProfile::new(false, root_set, [9; 32], plan_digest, image_digest),
            M1WorkspaceBootPolicyProfile::new(false, root_set, revision, [9; 32], image_digest),
            M1WorkspaceBootPolicyProfile::new(false, root_set, revision, plan_digest, [9; 32]),
        ] {
            assert_eq!(
                build_approved_m1_kernel_elf_artifact(
                    &elf,
                    build_policy.stack_bytes,
                    build_policy.page_table_bytes,
                    mismatched.unwrap(),
                ),
                Err(KernelElfBuildError::ApprovalMismatch)
            );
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
    #[ignore = "requires SCRIPTOS_M1_KERNEL_ELF from the actual D1 kernel build"]
    fn actual_m1_kernel_zeroed_arena_fits_original_storage_bundle() {
        let elf = std::fs::read(std::env::var("SCRIPTOS_M1_KERNEL_ELF").unwrap()).unwrap();
        let artifact = build_kernel_elf_artifact(
            &elf,
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 37,
                stack_bytes: crate::qemu_virt_m1_c3::M1_KERNEL_STACK_BYTES,
                page_table_bytes: crate::qemu_virt_m1_c3::M1_KERNEL_PAGE_TABLE_BYTES,
            },
        )
        .unwrap();
        let plan = KernelBootstrapPlanView::parse(artifact.plan()).unwrap();
        assert!((0..plan.header().mapping_count as usize).any(|index| {
            let mapping = plan.mapping(index).unwrap();
            mapping.kind == KernelBootstrapMappingKind::ZeroedPrivate
                && mapping.memory_bytes > MAX_BOOT_BUNDLE_BYTES as u64
                && mapping.source_bytes == 0
        }));
        assert!(artifact.image().len() <= MAX_BOOT_BUNDLE_BYTES);
        assert_eq!(plan.expected_image_bytes(), artifact.image().len() as u64);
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
