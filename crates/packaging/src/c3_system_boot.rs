//! Offline C3 SYSTEM root artifact producers backed by real root contracts.
//!
//! This module emits the ordinary C3 root artifacts. It does not update a manifest, assemble a
//! bundle, sign a BootGeneration or claim raw-boot reachability.

use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_policy::{
        M1RawStoreRootBuildProfile, MachineBootRootProfile, MachineBulkBufferWindowProfile,
        MachineDriverDmaWindowProfile, MachineInitialHandlePolicy,
    },
    boot_root::{
        BootExecutionContextPlan, InitialHandlePlanView, RootImagePlanView,
        ROOT_LOADER_POLICY_REVISION, ROOT_PAGE_BYTES, ROOT_STARTUP_ABI_REVISION,
    },
    build_provenance::{BuildProvenanceView, BUILD_PROVENANCE_BYTES},
    kernel_abi::{ExecutionClass, TrapAbiClass, KERNEL_ABI_REVISION},
    system_boot::{
        audit_ready_contract_digest, block_driver_ready_contract_digest,
        c4_block_driver_ready_contract_digest, c4_entropy_ready_contract_digest,
        c4_mm_ready_contract_digest, c4_raw_store_ready_contract_digest,
        c4_rng_driver_ready_contract_digest, entropy_ready_contract_digest,
        mm_ready_contract_digest, pm_ready_contract_digest, raw_store_ready_contract_digest,
        rng_driver_ready_contract_digest, AUDIT_ENTRY_CONTRACT_ID, BLOCK_DRIVER_DMA_PAGE_COUNT,
        BLOCK_DRIVER_ENTRY_CONTRACT_ID, BLOCK_DRIVER_INITIAL_HANDLE_COUNT, C3_AUDIT_ROOT_INDEX,
        C3_BLOCK_DRIVER_ROOT_INDEX, C3_ENTROPY_ROOT_INDEX, C3_MM_ROOT_INDEX,
        C3_RAW_STORE_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX, C3_ROOT_ROLE_IDS, C3_SYSTEM_ROOT_COUNT,
        ENTROPY_GRANT_POLICY_REVISION, MM_ENTRY_CONTRACT_ID, PM_BOOT_CLOCK_SLOT,
        PM_ENTRY_CONTRACT_ID, RAW_STORE_BLOCK_BUFFER_PAGE_COUNT, RAW_STORE_ENTRY_CONTRACT_ID,
        RAW_STORE_INITIAL_HANDLE_COUNT, RNG_DRIVER_DMA_PAGE_COUNT, RNG_DRIVER_ENTRY_CONTRACT_ID,
        RNG_DRIVER_INITIAL_HANDLE_COUNT,
    },
};

use crate::{
    boot_root::{encode_initial_handle_plan, BootRootEncodeError},
    entropy_root::{
        build_entropy_root_objects, EntropyRootArtifact, EntropyRootBuildError,
        EntropyRootBuildPolicy,
    },
    qemu_virt_m1_c3,
    system_root_package::{
        build_m1_audit_root_package_artifact, build_m1_pm_root_package_artifact,
        build_m1_raw_store_root_package_artifact, build_system_root_package_artifact,
        SystemRootBuildProvenance, SystemRootPackageBuildError, SystemRootPackagePolicy,
    },
};

/// Deployment inputs which are intentionally limited to the caller-owned workspace and build
/// records. Root role, Entry/Ready contracts, grants and launch timeout are selected below from
/// the canonical shared contract and QEMU machine source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct C3SystemRootBuildPolicy {
    pub root_image_bytes_object: u32,
    pub stack_bytes: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub identity_policy_revision: u32,
    pub charge_policy_revision: u32,
}

/// Owned, authority-free offline artifact for one C3 SYSTEM root. The profile conversion borrows
/// these bytes and revalidates every cross-object binding; it never creates runtime authority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct C3SystemRootArtifact {
    package_revision_digest: [u8; 32],
    plan: Vec<u8>,
    image: Vec<u8>,
    execution_context: Vec<u8>,
    initial_handle_plan: Vec<u8>,
    build_provenance_attestation: [u8; BUILD_PROVENANCE_BYTES],
    root_role_id: u64,
    direct_dependency_mask: u16,
    pm_genesis: bool,
    memory_handoff_recipient: bool,
    ready_contract_digest: [u8; 32],
    launch_timeout_ticks: u64,
    entry_contract: shared::startup_abi::EntryContractId,
    machine_handles: Vec<MachineInitialHandlePolicy>,
    driver_dma_windows: Vec<MachineDriverDmaWindowProfile>,
    bulk_buffer_windows: Vec<MachineBulkBufferWindowProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum C3SystemRootBuildError {
    InvalidPolicy,
    InvalidMachineProfile,
    InvalidPlan,
    InvalidHandlePlan,
    InvalidProvenance,
    Root(BootRootEncodeError),
    Package(SystemRootPackageBuildError),
    ZeroObjectDigest,
}

impl From<BootRootEncodeError> for C3SystemRootBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Root(error)
    }
}

impl From<SystemRootPackageBuildError> for C3SystemRootBuildError {
    fn from(error: SystemRootPackageBuildError) -> Self {
        Self::Package(error)
    }
}

/// Selector for the six non-Entropy C3 SYSTEM root artifact contracts.
///
/// The exact-seven C3 roster deliberately keeps Entropy in its dedicated
/// [`EntropyRootArtifact`] producer; adding an `Entropy` variant here would blur the distinction
/// between the first six system root artifacts and the seventh root's specialized writable-page
/// contract.
#[derive(Clone, Copy)]
enum C3SystemRootKind {
    Pm,
    Mm,
    Audit,
    BlockDriver,
    RngDriver,
    RawStore,
}

impl C3SystemRootKind {
    const fn root_index(self) -> u32 {
        match self {
            Self::Pm => 0,
            Self::Mm => C3_MM_ROOT_INDEX,
            Self::Audit => C3_AUDIT_ROOT_INDEX,
            Self::BlockDriver => C3_BLOCK_DRIVER_ROOT_INDEX,
            Self::RngDriver => C3_RNG_DRIVER_ROOT_INDEX,
            Self::RawStore => C3_RAW_STORE_ROOT_INDEX,
        }
    }

    const fn entry_contract(self) -> shared::startup_abi::EntryContractId {
        match self {
            Self::Pm => PM_ENTRY_CONTRACT_ID,
            Self::Mm => MM_ENTRY_CONTRACT_ID,
            Self::Audit => AUDIT_ENTRY_CONTRACT_ID,
            Self::BlockDriver => BLOCK_DRIVER_ENTRY_CONTRACT_ID,
            Self::RngDriver => RNG_DRIVER_ENTRY_CONTRACT_ID,
            Self::RawStore => RAW_STORE_ENTRY_CONTRACT_ID,
        }
    }

    fn ready_contract_digest(self) -> [u8; 32] {
        match self {
            Self::Pm => pm_ready_contract_digest(),
            Self::Mm => mm_ready_contract_digest(),
            Self::Audit => audit_ready_contract_digest(),
            Self::BlockDriver => block_driver_ready_contract_digest(),
            Self::RngDriver => rng_driver_ready_contract_digest(),
            Self::RawStore => raw_store_ready_contract_digest(),
        }
    }

    const fn grant_policy_revision(self) -> u32 {
        match self {
            Self::Pm => qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION,
            Self::Mm => qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION,
            Self::Audit => qemu_virt_m1_c3::AUDIT_GRANT_POLICY_REVISION,
            Self::BlockDriver => qemu_virt_m1_c3::BLOCK_DRIVER_GRANT_POLICY_REVISION,
            Self::RngDriver => qemu_virt_m1_c3::RNG_DRIVER_GRANT_POLICY_REVISION,
            Self::RawStore => qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION,
        }
    }

    const fn direct_dependency_mask(self) -> u16 {
        match self {
            Self::Pm => 0,
            Self::Mm => 1u16 << 0,
            Self::Audit => 1u16 << C3_MM_ROOT_INDEX,
            Self::BlockDriver => 1u16 << C3_AUDIT_ROOT_INDEX,
            Self::RngDriver => 1u16 << C3_AUDIT_ROOT_INDEX,
            Self::RawStore => 1u16 << C3_BLOCK_DRIVER_ROOT_INDEX,
        }
    }

    const fn pm_genesis(self) -> bool {
        matches!(self, Self::Pm)
    }

    const fn memory_handoff_recipient(self) -> bool {
        matches!(self, Self::Mm)
    }

    const fn driver_dma_page_count(self) -> Option<u32> {
        match self {
            Self::BlockDriver => Some(BLOCK_DRIVER_DMA_PAGE_COUNT),
            Self::RngDriver => Some(RNG_DRIVER_DMA_PAGE_COUNT),
            _ => None,
        }
    }

    const fn raw_store_bulk_page_count(self) -> Option<u32> {
        match self {
            Self::RawStore => Some(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT),
            _ => None,
        }
    }

    const fn audit_spool(self) -> bool {
        matches!(self, Self::Audit)
    }
}

// Keep the ordinary-kind boundary aligned with the shared exact-seven roster. The full seven-root
// dependency tuple is revalidated by `c3_profile::emit_exact_seven_profile_source` and
// `c3_generation::assemble_exact_seven_c3_boot_bundle`; this local assertion only prevents a future
// ordinary-kind edit from silently moving one of the first six indices.
const _: () = {
    assert!(C3SystemRootKind::Pm.root_index() == 0);
    assert!(C3SystemRootKind::Mm.root_index() == 1);
    assert!(C3SystemRootKind::Audit.root_index() == 2);
    assert!(C3SystemRootKind::BlockDriver.root_index() == 3);
    assert!(C3SystemRootKind::RngDriver.root_index() == 4);
    assert!(C3SystemRootKind::RawStore.root_index() == 5);
    assert!(C3_ENTROPY_ROOT_INDEX == 6);
    assert!(C3_SYSTEM_ROOT_COUNT == 7);
};

fn mapping_is_exact_zeroed_rw(
    mapping: shared::boot_root::RootImageMapping,
    page_count: u64,
    security_class: shared::memory_security::MemorySecurityClass,
) -> bool {
    mapping.kind == shared::boot_root::RootImageMappingKind::ZeroedPrivate
        && mapping.security_class == security_class
        && mapping.permissions.read()
        && mapping.permissions.write()
        && !mapping.permissions.execute()
        && mapping.memory_bytes == page_count * ROOT_PAGE_BYTES
        && mapping.alignment >= ROOT_PAGE_BYTES
        && mapping.source_offset == 0
        && mapping.source_bytes == 0
        && mapping.guard_low_bytes == 0
        && mapping.guard_high_bytes == 0
}

fn block_driver_plan_has_exact_security_classes(
    plan: RootImagePlanView<'_>,
    dma_mapping_index: u32,
) -> bool {
    let stack_mapping_index = plan.header().stack_mapping_index;
    if dma_mapping_index == stack_mapping_index {
        return false;
    }
    for index in 0..plan.header().mapping_count {
        let Ok(mapping) = plan.mapping(index as usize) else {
            return false;
        };
        let expected = if index == dma_mapping_index || index == stack_mapping_index {
            shared::memory_security::MemorySecurityClass::SystemSecret
        } else {
            shared::memory_security::MemorySecurityClass::Ordinary
        };
        if mapping.security_class != expected {
            return false;
        }
    }
    true
}

/// Build the canonical PM root artifact (root index 0, the only PM genesis).
pub fn build_pm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    build_c3_system_root_artifact(elf, policy, provenance, C3SystemRootKind::Pm)
}

/// Construction input only. Live [`build_pm_root_artifact`] stays on grant revision 2
/// and eight slots. Ten child permits and the relocated clock use
/// [`qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION`]. Ready digest stays v1. 5.6
/// generation replaces the live producer atomically. This is not a C3/C4 runtime probe.
pub fn build_c4_pm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    validate_c3_system_root_policy(policy)?;
    let kind = C3SystemRootKind::Pm;
    let ready_contract_digest = kind.ready_contract_digest();
    if ready_contract_digest == [0; 32] {
        return Err(C3SystemRootBuildError::InvalidMachineProfile);
    }
    let package = build_system_root_package_artifact(
        elf,
        SystemRootPackagePolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            entry_contract: kind.entry_contract(),
            ready_contract_digest,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
            audit_spool: false,
        },
        provenance,
    )?;
    let root_role_id = C3_ROOT_ROLE_IDS[kind.root_index() as usize];
    let execution_context = crate::boot_root::encode_execution_context(BootExecutionContextPlan {
        root_role_id,
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest: package.package_revision_digest,
    })?;
    let initial_handle_plan = encode_initial_handle_plan(
        qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS,
    )?;
    let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &initial_handle_plan);
    let machine_handles = qemu_virt_m1_c3::c4_pm_initial_handle_policies(digest)
        .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?
        .to_vec();
    let artifact = C3SystemRootArtifact {
        package_revision_digest: package.package_revision_digest,
        plan: package.plan,
        image: package.image,
        execution_context,
        initial_handle_plan,
        build_provenance_attestation: package.build_provenance_attestation,
        root_role_id,
        direct_dependency_mask: kind.direct_dependency_mask(),
        pm_genesis: kind.pm_genesis(),
        memory_handoff_recipient: kind.memory_handoff_recipient(),
        ready_contract_digest,
        launch_timeout_ticks: qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
        entry_contract: kind.entry_contract(),
        machine_handles,
        driver_dma_windows: Vec::new(),
        bulk_buffer_windows: Vec::new(),
    };
    artifact.c4_pm_machine_boot_root_profile()?;
    Ok(artifact)
}

/// Build the PM root for one approved M1 local roster from the same PM ELF.
pub fn build_m1_pm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    system: bool,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    validate_c3_system_root_policy(policy)?;
    if policy.root_image_bytes_object != 3 {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let ready_contract_digest = pm_ready_contract_digest();
    let package = build_m1_pm_root_package_artifact(
        elf,
        SystemRootPackagePolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            entry_contract: PM_ENTRY_CONTRACT_ID,
            ready_contract_digest,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: None,
            raw_store_staging_page_count: 0,
            audit_spool: false,
        },
        provenance,
        system,
    )?;
    let root_role_id = C3_ROOT_ROLE_IDS[0];
    let execution_context = crate::boot_root::encode_execution_context(BootExecutionContextPlan {
        root_role_id,
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest: package.package_revision_digest,
    })?;
    let intents = qemu_virt_m1_c3::m1_pm_initial_handle_intents(system);
    let initial_handle_plan =
        encode_initial_handle_plan(qemu_virt_m1_c3::M1_PM_GRANT_POLICY_REVISION, intents)?;
    let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &initial_handle_plan);
    let machine_handles = m1_pm_machine_handles(digest, system)?;
    let artifact = C3SystemRootArtifact {
        package_revision_digest: package.package_revision_digest,
        plan: package.plan,
        image: package.image,
        execution_context,
        initial_handle_plan,
        build_provenance_attestation: package.build_provenance_attestation,
        root_role_id,
        direct_dependency_mask: 0,
        pm_genesis: true,
        memory_handoff_recipient: false,
        ready_contract_digest,
        launch_timeout_ticks: qemu_virt_m1_c3::M1_PM_LAUNCH_TIMEOUT_TICKS,
        entry_contract: PM_ENTRY_CONTRACT_ID,
        machine_handles,
        driver_dma_windows: Vec::new(),
        bulk_buffer_windows: Vec::new(),
    };
    artifact.m1_pm_machine_boot_root_profile(system)?;
    Ok(artifact)
}

fn m1_pm_machine_handles(
    digest: [u8; 32],
    system: bool,
) -> Result<Vec<MachineInitialHandlePolicy>, C3SystemRootBuildError> {
    (0..qemu_virt_m1_c3::m1_pm_initial_handle_intents(system).len())
        .map(|index| {
            qemu_virt_m1_c3::m1_pm_initial_handle_policy(digest, system, index as u32)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)
        })
        .collect()
}

/// Build the canonical SYSTEM MM root artifact (root index 1, directly after PM).
pub fn build_mm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: shared::bootstrap_catalog::CatalogBinding,
    provenance_keys: &[shared::build_provenance::TrustedProvenanceKey],
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    validate_c3_system_root_policy(policy)?;
    if source.is_some_and(|source| {
        source.workspace() != policy.system_workspace_id
            || source.workspace_generation() != policy.workspace_generation
    }) {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let trust = crate::boot_root::encode_provenance_trust_preimage(
        provenance.trust_policy_epoch,
        provenance_keys,
    )?;
    let startup = crate::boot_root::encode_mm_boot_provisioning_with_source(
        MM_ENTRY_CONTRACT_ID,
        catalog,
        source,
        &trust,
    )?;
    assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::Mm,
        mm_ready_contract_digest(),
        false,
        None,
        Some(&startup),
    )
}

/// Construction input only. Live [`build_mm_root_artifact`] stays on the seven-root v5
/// Ready digest. C4 hashes the eleven-root MM client roster as Ready v6. Handle table
/// and grant revision stay live MM. 5.6 generation replaces the live producer atomically.
/// This is not a C3/C4 runtime probe.
pub fn build_c4_mm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    catalog: shared::bootstrap_catalog::CatalogBinding,
    provenance_keys: &[shared::build_provenance::TrustedProvenanceKey],
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    validate_c3_system_root_policy(policy)?;
    if source.is_some_and(|source| {
        source.workspace() != policy.system_workspace_id
            || source.workspace_generation() != policy.workspace_generation
    }) {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let trust = crate::boot_root::encode_provenance_trust_preimage(
        provenance.trust_policy_epoch,
        provenance_keys,
    )?;
    let startup = crate::boot_root::encode_mm_boot_provisioning_with_source(
        MM_ENTRY_CONTRACT_ID,
        catalog,
        source,
        &trust,
    )?;
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::Mm,
        c4_mm_ready_contract_digest(),
        true,
        None,
        Some(&startup),
    )?;
    artifact.c4_mm_machine_boot_root_profile()?;
    Ok(artifact)
}

/// Build one M1 local MM artifact. Its unchanged five grants use MemoryControl v4/SystemMemory
/// v3; its distinct Ready binds the exact four/nine-root local client contract.
pub fn build_m1_mm_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    system: bool,
    catalog: shared::bootstrap_catalog::CatalogBinding,
    provenance_keys: &[shared::build_provenance::TrustedProvenanceKey],
    source: Option<shared::boot_native_source::BootNativeSourceSelection>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    if policy.root_image_bytes_object != 7
        || source.is_some_and(|source| {
            source.workspace() != policy.system_workspace_id
                || source.workspace_generation() != policy.workspace_generation
        })
    {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let trust = crate::boot_root::encode_provenance_trust_preimage(
        provenance.trust_policy_epoch,
        provenance_keys,
    )?;
    let startup = crate::boot_root::encode_mm_boot_provisioning_with_source(
        MM_ENTRY_CONTRACT_ID,
        catalog,
        source,
        &trust,
    )?;
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::Mm,
        shared::system_boot::m1_mm_ready_contract_digest(system),
        true,
        None,
        Some(&startup),
    )?;
    artifact.m1_mm_machine_boot_root_profile(system)?;
    Ok(artifact)
}

/// Build the canonical startup Audit collector root artifact (root index 2).
pub fn build_audit_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    build_c3_system_root_artifact(elf, policy, provenance, C3SystemRootKind::Audit)
}

/// SYSTEM Audit keeps collecting Ready independent of the later RawStore sink.
pub fn build_m1_audit_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    profile: M1RawStoreRootBuildProfile,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::Audit,
        shared::system_boot::m1_audit_ready_contract_digest(
            profile,
            policy.system_workspace_id != profile.normal_workspace_id(),
        ),
        true,
        Some(profile),
        None,
    )?;
    artifact.m1_audit_machine_boot_root_profile(profile)?;
    Ok(artifact)
}

/// Produce the two M1 Foundation groups in SYSTEM/normal order, each in PM/MM/Audit order.
/// The three ELF inputs are shared across the VMs; deployment and detached build records remain
/// explicit per artifact. Fixed local image indices and workspace consistency are checked before
/// building either group. Audit uses its existing collector/spool contract in both VMs.
///
/// These six artifacts are pre-kernel construction inputs, not an approved M1 root set. The full
/// producer must add the WorkspaceSeeds, derive the actual kernel pair, and reconcile all nine/
/// four roots and attestations with the same final machine manifest before encoding a source.
#[cfg(test)]
pub fn build_m1_foundation_root_artifacts(
    elfs: [&[u8]; 3],
    policies: [[C3SystemRootBuildPolicy; 3]; 2],
    provenance: [[SystemRootBuildProvenance<'_>; 3]; 2],
    catalog: shared::bootstrap_catalog::CatalogBinding,
    provenance_keys: &[shared::build_provenance::TrustedProvenanceKey],
    source: [Option<shared::boot_native_source::BootNativeSourceSelection>; 2],
) -> Result<[[C3SystemRootArtifact; 3]; 2], C3SystemRootBuildError> {
    for group in &policies {
        for (index, policy) in group.iter().copied().enumerate() {
            validate_c3_system_root_policy(policy)?;
            if policy.root_image_bytes_object != index as u32 * 4 + 3
                || policy.system_workspace_id != group[0].system_workspace_id
                || policy.workspace_generation != group[0].workspace_generation
            {
                return Err(C3SystemRootBuildError::InvalidPolicy);
            }
        }
    }
    if policies[0][0].system_workspace_id == policies[1][0].system_workspace_id {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let [system_provenance, normal_provenance] = provenance;
    let build_group = |policies: [C3SystemRootBuildPolicy; 3],
                       provenance: [SystemRootBuildProvenance<'_>; 3],
                       system,
                       source|
     -> Result<[C3SystemRootArtifact; 3], C3SystemRootBuildError> {
        let [pm, mm, audit] = provenance;
        Ok([
            build_m1_pm_root_artifact(elfs[0], policies[0], pm, system)?,
            build_m1_mm_root_artifact(
                elfs[1],
                policies[1],
                mm,
                system,
                catalog,
                provenance_keys,
                source,
            )?,
            build_audit_root_artifact(elfs[2], policies[2], audit)?,
        ])
    };
    Ok([
        build_group(policies[0], system_provenance, true, source[0])?,
        build_group(policies[1], normal_provenance, false, source[1])?,
    ])
}

/// Build the canonical VirtIO block-driver SYSTEM root artifact (root index 3).
pub fn build_block_driver_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    build_c3_system_root_artifact(elf, policy, provenance, C3SystemRootKind::BlockDriver)
}

pub fn build_c4_block_driver_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::BlockDriver,
        c4_block_driver_ready_contract_digest(),
        true,
        None,
        None,
    )?;
    artifact.c4_block_driver_machine_boot_root_profile()?;
    Ok(artifact)
}

/// Build the canonical VirtIO RNG-driver SYSTEM root artifact (root index 4).
pub fn build_rng_driver_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    build_c3_system_root_artifact(elf, policy, provenance, C3SystemRootKind::RngDriver)
}

pub fn build_c4_rng_driver_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::RngDriver,
        c4_rng_driver_ready_contract_digest(),
        true,
        None,
        None,
    )?;
    artifact.c4_rng_driver_machine_boot_root_profile()?;
    Ok(artifact)
}

/// Build the canonical persistent raw-store SYSTEM root artifact (root index 5).
pub fn build_raw_store_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    build_c3_system_root_artifact(elf, policy, provenance, C3SystemRootKind::RawStore)
}

/// Construction input only. Live [`build_raw_store_root_artifact`] stays on the empty-table
/// v4 Ready digest. C4 hashes four exclusive domains and 256 staging pages as Ready v5.
/// Handle table and grant revision stay live raw. 5.6 generation replaces the live
/// producer atomically. This is not a C3/C4 runtime probe.
pub fn build_c4_raw_store_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::RawStore,
        c4_raw_store_ready_contract_digest(),
        true,
        None,
        None,
    )?;
    artifact.c4_raw_store_machine_boot_root_profile()?;
    Ok(artifact)
}

/// Produce the SYSTEM M1 RawStore seed from its checked pre-ELF compile input.
/// This does not grant ordinary/normal callers or approve the complete machine topology.
pub fn build_m1_raw_store_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    profile: M1RawStoreRootBuildProfile,
    startup_data: Option<&[u8]>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    if policy.root_image_bytes_object != C3_RAW_STORE_ROOT_INDEX * 4 + 3 {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        C3SystemRootKind::RawStore,
        shared::system_boot::m1_raw_store_ready_contract_digest(profile),
        true,
        Some(profile),
        startup_data,
    )?;
    artifact.m1_raw_store_machine_boot_root_profile(profile)?;
    Ok(artifact)
}

fn build_c3_system_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    kind: C3SystemRootKind,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    let artifact = assemble_c3_system_root_artifact(
        elf,
        policy,
        provenance,
        kind,
        kind.ready_contract_digest(),
        false,
        None,
        None,
    )?;
    artifact.machine_boot_root_profile()?;
    Ok(artifact)
}

fn assemble_c3_system_root_artifact(
    elf: &[u8],
    policy: C3SystemRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    kind: C3SystemRootKind,
    ready_contract_digest: [u8; 32],
    c4: bool,
    m1_raw_store: Option<M1RawStoreRootBuildProfile>,
    startup_override: Option<&[u8]>,
) -> Result<C3SystemRootArtifact, C3SystemRootBuildError> {
    if c4
        && !matches!(
            kind,
            C3SystemRootKind::Mm
                | C3SystemRootKind::BlockDriver
                | C3SystemRootKind::RngDriver
                | C3SystemRootKind::RawStore
                | C3SystemRootKind::Audit
        )
    {
        return Err(C3SystemRootBuildError::InvalidMachineProfile);
    }
    if m1_raw_store.is_some()
        && (!c4 || !matches!(kind, C3SystemRootKind::RawStore | C3SystemRootKind::Audit))
    {
        return Err(C3SystemRootBuildError::InvalidMachineProfile);
    }
    let m1_audit = matches!(kind, C3SystemRootKind::Audit) && m1_raw_store.is_some();
    let audit_system = m1_raw_store
        .is_none_or(|profile| policy.system_workspace_id != profile.normal_workspace_id());
    if c4 && matches!(kind, C3SystemRootKind::Audit) && !m1_audit {
        return Err(C3SystemRootBuildError::InvalidMachineProfile);
    }
    let entry_contract = if m1_audit {
        shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID
    } else {
        kind.entry_contract()
    };
    validate_c3_system_root_policy(policy)?;
    if ready_contract_digest == [0; 32] {
        return Err(C3SystemRootBuildError::InvalidMachineProfile);
    }
    let package_policy = SystemRootPackagePolicy {
        root_image_bytes_object: policy.root_image_bytes_object,
        stack_bytes: policy.stack_bytes,
        entry_contract,
        ready_contract_digest,
        driver_dma_page_count: kind.driver_dma_page_count(),
        raw_store_bulk_buffer_page_count: kind.raw_store_bulk_page_count(),
        raw_store_staging_page_count: if matches!(kind, C3SystemRootKind::RawStore)
            && m1_raw_store.is_some()
        {
            M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT
        } else if c4 && matches!(kind, C3SystemRootKind::RawStore) {
            shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT
        } else {
            0
        },
        audit_spool: kind.audit_spool(),
    };
    let package = if let Some(startup) = startup_override {
        if matches!(kind, C3SystemRootKind::Mm) {
            crate::system_root_package::build_m1_mm_root_package_artifact(
                elf,
                package_policy,
                provenance,
                startup,
            )?
        } else if let Some(profile) =
            m1_raw_store.filter(|_| matches!(kind, C3SystemRootKind::RawStore))
        {
            build_m1_raw_store_root_package_artifact(
                elf,
                package_policy,
                provenance,
                profile,
                Some(startup),
            )?
        } else {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
    } else {
        match m1_raw_store {
            Some(profile) if m1_audit => build_m1_audit_root_package_artifact(
                elf,
                package_policy,
                provenance,
                profile,
                audit_system,
            )?,
            Some(profile) => build_m1_raw_store_root_package_artifact(
                elf,
                package_policy,
                provenance,
                profile,
                None,
            )?,
            None => build_system_root_package_artifact(elf, package_policy, provenance)?,
        }
    };
    let root_role_id = m1_raw_store
        .map(|profile| {
            if m1_audit {
                profile
                    .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAudit)
                    .unwrap()
                    .root_role_id
            } else {
                profile.root_role_id()
            }
        })
        .unwrap_or(
            *C3_ROOT_ROLE_IDS
                .get(kind.root_index() as usize)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?,
        );
    let execution_context = crate::boot_root::encode_execution_context(BootExecutionContextPlan {
        root_role_id,
        system_workspace_id: policy.system_workspace_id,
        workspace_generation: policy.workspace_generation,
        identity_policy_revision: policy.identity_policy_revision,
        charge_policy_revision: policy.charge_policy_revision,
        package_revision_digest: package.package_revision_digest,
    })?;
    let (initial_handle_plan, machine_handles) = match kind {
        C3SystemRootKind::Pm => {
            let bytes = encode_initial_handle_plan(
                qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION,
                &qemu_virt_m1_c3::PM_INITIAL_HANDLE_INTENTS,
            )?;
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = qemu_virt_m1_c3::pm_initial_handle_policies(digest)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles.to_vec())
        }
        C3SystemRootKind::Mm => {
            let bytes = encode_initial_handle_plan(
                if c4 {
                    qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION
                } else {
                    qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION
                },
                if c4 {
                    &qemu_virt_m1_c3::C4_MM_INITIAL_HANDLE_INTENTS
                } else {
                    &qemu_virt_m1_c3::MM_INITIAL_HANDLE_INTENTS
                },
            )?;
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = if c4 {
                qemu_virt_m1_c3::c4_mm_initial_handle_policies(digest)
            } else {
                qemu_virt_m1_c3::mm_initial_handle_policies(digest)
            }
            .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles.to_vec())
        }
        C3SystemRootKind::Audit => {
            let bytes = if m1_audit {
                encode_initial_handle_plan(
                    shared::system_boot::M1_AUDIT_GRANT_POLICY_REVISION,
                    &qemu_virt_m1_c3::m1_audit_initial_handle_intents(audit_system),
                )?
            } else {
                encode_initial_handle_plan(
                    qemu_virt_m1_c3::AUDIT_GRANT_POLICY_REVISION,
                    &qemu_virt_m1_c3::AUDIT_INITIAL_HANDLE_INTENTS,
                )?
            };
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = if m1_audit {
                qemu_virt_m1_c3::m1_audit_initial_handle_policies(digest, audit_system)
                    .map(|h| h.to_vec())
            } else {
                qemu_virt_m1_c3::audit_initial_handle_policies(digest).map(|h| h.to_vec())
            }
            .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles)
        }
        C3SystemRootKind::BlockDriver => {
            let bytes = encode_initial_handle_plan(
                qemu_virt_m1_c3::BLOCK_DRIVER_GRANT_POLICY_REVISION,
                if c4 {
                    &qemu_virt_m1_c3::C4_BLOCK_DRIVER_INITIAL_HANDLE_INTENTS
                } else {
                    &qemu_virt_m1_c3::BLOCK_DRIVER_INITIAL_HANDLE_INTENTS
                },
            )?;
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = qemu_virt_m1_c3::block_driver_initial_handle_policies(digest)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles.to_vec())
        }
        C3SystemRootKind::RngDriver => {
            let bytes = encode_initial_handle_plan(
                qemu_virt_m1_c3::RNG_DRIVER_GRANT_POLICY_REVISION,
                if c4 {
                    &qemu_virt_m1_c3::C4_RNG_DRIVER_INITIAL_HANDLE_INTENTS
                } else {
                    &qemu_virt_m1_c3::RNG_DRIVER_INITIAL_HANDLE_INTENTS
                },
            )?;
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = qemu_virt_m1_c3::rng_driver_initial_handle_policies(digest)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles.to_vec())
        }
        C3SystemRootKind::RawStore => {
            let bytes = encode_initial_handle_plan(
                qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION,
                if c4 {
                    &qemu_virt_m1_c3::C4_RAW_STORE_INITIAL_HANDLE_INTENTS
                } else {
                    &qemu_virt_m1_c3::RAW_STORE_INITIAL_HANDLE_INTENTS
                },
            )?;
            let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
            let handles = qemu_virt_m1_c3::raw_store_initial_handle_policies(digest)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (bytes, handles.to_vec())
        }
    };
    let (driver_dma_windows, bulk_buffer_windows) = match kind {
        C3SystemRootKind::BlockDriver => {
            let mapping_index = package
                .driver_dma_mapping_index
                .ok_or(C3SystemRootBuildError::InvalidPlan)?;
            let profile = qemu_virt_m1_c3::block_driver_dma_window_profile(mapping_index)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (vec![profile], Vec::new())
        }
        C3SystemRootKind::RngDriver => {
            let mapping_index = package
                .driver_dma_mapping_index
                .ok_or(C3SystemRootBuildError::InvalidPlan)?;
            let profile = qemu_virt_m1_c3::rng_driver_dma_window_profile(mapping_index)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (vec![profile], Vec::new())
        }
        C3SystemRootKind::RawStore => {
            let [read_mapping_index, write_mapping_index] = package
                .raw_store_bulk_mapping_indices
                .ok_or(C3SystemRootBuildError::InvalidPlan)?;
            let profiles = qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(
                read_mapping_index,
                write_mapping_index,
            )
            .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (Vec::new(), profiles.to_vec())
        }
        C3SystemRootKind::Audit if m1_audit => {
            let index = package
                .audit_raw_mapping_index
                .ok_or(C3SystemRootBuildError::InvalidPlan)?;
            let profile = qemu_virt_m1_c3::m1_audit_raw_bulk_profile(index)
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
            (Vec::new(), vec![profile])
        }
        C3SystemRootKind::Pm | C3SystemRootKind::Mm | C3SystemRootKind::Audit => {
            (Vec::new(), Vec::new())
        }
    };
    let artifact = C3SystemRootArtifact {
        package_revision_digest: package.package_revision_digest,
        plan: package.plan,
        image: package.image,
        execution_context,
        initial_handle_plan,
        build_provenance_attestation: package.build_provenance_attestation,
        root_role_id,
        direct_dependency_mask: kind.direct_dependency_mask()
            | if m1_raw_store.is_some() && matches!(kind, C3SystemRootKind::RawStore) {
                1 << C3_AUDIT_ROOT_INDEX
            } else {
                0
            },
        pm_genesis: kind.pm_genesis(),
        memory_handoff_recipient: kind.memory_handoff_recipient(),
        ready_contract_digest,
        launch_timeout_ticks: qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
        entry_contract,
        machine_handles,
        driver_dma_windows,
        bulk_buffer_windows,
    };
    Ok(artifact)
}

fn validate_c3_system_root_policy(
    policy: C3SystemRootBuildPolicy,
) -> Result<(), C3SystemRootBuildError> {
    if policy.stack_bytes < ROOT_PAGE_BYTES
        || policy.stack_bytes % ROOT_PAGE_BYTES != 0
        || policy.system_workspace_id == 0
        || policy.workspace_generation == 0
        || policy.identity_policy_revision == 0
        || policy.charge_policy_revision == 0
    {
        return Err(C3SystemRootBuildError::InvalidPolicy);
    }
    Ok(())
}

impl C3SystemRootArtifact {
    pub fn package_revision_digest(&self) -> [u8; 32] {
        self.package_revision_digest
    }

    pub fn plan(&self) -> &[u8] {
        &self.plan
    }

    pub fn image(&self) -> &[u8] {
        &self.image
    }

    pub fn execution_context(&self) -> &[u8] {
        &self.execution_context
    }

    pub fn initial_handle_plan(&self) -> &[u8] {
        &self.initial_handle_plan
    }

    pub fn build_provenance_attestation(&self) -> &[u8; BUILD_PROVENANCE_BYTES] {
        &self.build_provenance_attestation
    }

    pub const fn root_role_id(&self) -> u64 {
        self.root_role_id
    }

    pub const fn direct_dependency_mask(&self) -> u16 {
        self.direct_dependency_mask
    }

    pub const fn pm_genesis(&self) -> bool {
        self.pm_genesis
    }

    pub const fn memory_handoff_recipient(&self) -> bool {
        self.memory_handoff_recipient
    }

    pub const fn ready_contract_digest(&self) -> [u8; 32] {
        self.ready_contract_digest
    }

    pub const fn entry_contract(&self) -> shared::startup_abi::EntryContractId {
        self.entry_contract
    }

    pub const fn launch_timeout_ticks(&self) -> u64 {
        self.launch_timeout_ticks
    }

    pub fn machine_handles(&self) -> &[MachineInitialHandlePolicy] {
        &self.machine_handles
    }

    pub fn driver_dma_windows(&self) -> &[MachineDriverDmaWindowProfile] {
        &self.driver_dma_windows
    }

    pub fn bulk_buffer_windows(&self) -> &[MachineBulkBufferWindowProfile] {
        &self.bulk_buffer_windows
    }

    /// Borrow this immutable artifact as the existing machine-policy profile. Every object
    /// digest, canonical field, handle record and machine publication is checked again here.
    pub fn machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        let kind = match self.root_role_id {
            role if role == C3_ROOT_ROLE_IDS[0] => C3SystemRootKind::Pm,
            role if role == C3_ROOT_ROLE_IDS[C3_MM_ROOT_INDEX as usize] => C3SystemRootKind::Mm,
            role if role == C3_ROOT_ROLE_IDS[shared::system_boot::C3_AUDIT_ROOT_INDEX as usize] => {
                C3SystemRootKind::Audit
            }
            role if role == C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize] => {
                C3SystemRootKind::BlockDriver
            }
            role if role == C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize] => {
                C3SystemRootKind::RngDriver
            }
            role if role == C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize] => {
                C3SystemRootKind::RawStore
            }
            _ => return Err(C3SystemRootBuildError::InvalidMachineProfile),
        };
        self.machine_boot_root_profile_for(kind, kind.ready_contract_digest(), false, None)
    }

    /// Construction input only. Live [`Self::machine_boot_root_profile`] still requires
    /// the seven-root v5 Ready digest, so a C4 MM artifact cannot enter exact-seven
    /// assembly by accident.
    pub fn c4_mm_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        if self.root_role_id != C3_ROOT_ROLE_IDS[C3_MM_ROOT_INDEX as usize] {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            C3SystemRootKind::Mm,
            c4_mm_ready_contract_digest(),
            true,
            None,
        )
    }

    pub fn m1_mm_machine_boot_root_profile(
        &self,
        system: bool,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        let profile = self.machine_boot_root_profile_for(
            C3SystemRootKind::Mm,
            shared::system_boot::m1_mm_ready_contract_digest(system),
            true,
            None,
        )?;
        let plan = RootImagePlanView::parse(&self.plan)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let startup = plan
            .validate_image_bytes(7, &self.image)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        if startup.header().argv_count != 0
            || startup.header().environment
                != shared::startup_abi::StartupEnvironment::NoEnvironment
        {
            return Err(C3SystemRootBuildError::InvalidPlan);
        }
        Ok(profile)
    }

    /// Construction input only. Live [`Self::machine_boot_root_profile`] still requires
    /// the empty-table v4 Ready digest, so a C4 raw artifact cannot enter exact-seven
    /// assembly by accident.
    pub fn c4_raw_store_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        if self.root_role_id != C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize] {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            C3SystemRootKind::RawStore,
            c4_raw_store_ready_contract_digest(),
            true,
            None,
        )
    }

    /// Revalidate the M1 RawStore artifact against the same pre-ELF profile.
    pub fn m1_raw_store_machine_boot_root_profile(
        &self,
        profile: M1RawStoreRootBuildProfile,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        self.machine_boot_root_profile_for(
            C3SystemRootKind::RawStore,
            shared::system_boot::m1_raw_store_ready_contract_digest(profile),
            true,
            Some(profile),
        )
    }

    pub fn m1_audit_machine_boot_root_profile(
        &self,
        profile: M1RawStoreRootBuildProfile,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let system = context.system_workspace_id != profile.normal_workspace_id();
        let binding = profile
            .boot_binding(if system {
                shared::boot_policy::M1RawStoreCaller::SystemAudit
            } else {
                shared::boot_policy::M1RawStoreCaller::NormalAudit
            })
            .unwrap();
        if Some(binding.operation_mask)
            != shared::raw_store_service::raw_store_boot_operation_mask(
                &shared::system_boot::M1_AUDIT_RAW_OPERATIONS,
            )
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        self.machine_boot_root_profile_for(
            C3SystemRootKind::Audit,
            shared::system_boot::m1_audit_ready_contract_digest(profile, system),
            true,
            Some(profile),
        )
    }

    pub fn c4_block_driver_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        self.machine_boot_root_profile_for(
            C3SystemRootKind::BlockDriver,
            c4_block_driver_ready_contract_digest(),
            true,
            None,
        )
    }

    pub fn c4_rng_driver_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        self.machine_boot_root_profile_for(
            C3SystemRootKind::RngDriver,
            c4_rng_driver_ready_contract_digest(),
            true,
            None,
        )
    }

    fn machine_boot_root_profile_for(
        &self,
        kind: C3SystemRootKind,
        expected_ready: [u8; 32],
        c4: bool,
        m1_raw_store: Option<M1RawStoreRootBuildProfile>,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        if c4
            && !matches!(
                kind,
                C3SystemRootKind::Mm
                    | C3SystemRootKind::BlockDriver
                    | C3SystemRootKind::RngDriver
                    | C3SystemRootKind::RawStore
                    | C3SystemRootKind::Audit
            )
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        if m1_raw_store.is_some()
            && (!c4 || !matches!(kind, C3SystemRootKind::RawStore | C3SystemRootKind::Audit))
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        let m1_audit = matches!(kind, C3SystemRootKind::Audit) && m1_raw_store.is_some();
        if c4 && matches!(kind, C3SystemRootKind::Audit) && !m1_audit {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        let expected_entry = if m1_audit {
            shared::system_boot::M1_AUDIT_ENTRY_CONTRACT_ID
        } else {
            kind.entry_contract()
        };
        let expected_role = m1_raw_store
            .map(|profile| {
                if m1_audit {
                    profile
                        .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAudit)
                        .unwrap()
                        .root_role_id
                } else {
                    profile.root_role_id()
                }
            })
            .unwrap_or(C3_ROOT_ROLE_IDS[kind.root_index() as usize]);
        let expected_dependencies = kind.direct_dependency_mask()
            | if m1_raw_store.is_some() && matches!(kind, C3SystemRootKind::RawStore) {
                1 << C3_AUDIT_ROOT_INDEX
            } else {
                0
            };
        let plan = RootImagePlanView::parse(&self.plan)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let audit_system = m1_raw_store
            .is_none_or(|profile| context.system_workspace_id != profile.normal_workspace_id());
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| C3SystemRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| C3SystemRootBuildError::InvalidProvenance)?;
        let plan_digest = boot_object_digest(BootObjectKind::RootImagePlan, &self.plan);
        let context_digest =
            boot_object_digest(BootObjectKind::ExecutionContext, &self.execution_context);
        let handle_digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        let image_digest = boot_object_digest(BootObjectKind::RootImageBytes, &self.image);
        if [plan_digest, context_digest, handle_digest, image_digest]
            .iter()
            .any(|digest| *digest == [0; 32])
            || self.package_revision_digest == [0; 32]
            || self.ready_contract_digest == [0; 32]
            || self.root_role_id != expected_role
            || self.entry_contract != expected_entry
            || self.ready_contract_digest != expected_ready
            || self.direct_dependency_mask != expected_dependencies
            || self.pm_genesis != kind.pm_genesis()
            || self.memory_handoff_recipient != kind.memory_handoff_recipient()
            || self.launch_timeout_ticks != qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS
            || self.machine_handles.len()
                != match kind {
                    C3SystemRootKind::Pm => PM_BOOT_CLOCK_SLOT as usize + 1,
                    C3SystemRootKind::Mm => 5,
                    C3SystemRootKind::Audit => {
                        if m1_audit {
                            shared::system_boot::M1_AUDIT_INITIAL_HANDLE_COUNT
                        } else {
                            shared::system_boot::AUDIT_INITIAL_HANDLE_COUNT
                        }
                    }
                    C3SystemRootKind::BlockDriver => BLOCK_DRIVER_INITIAL_HANDLE_COUNT,
                    C3SystemRootKind::RngDriver => RNG_DRIVER_INITIAL_HANDLE_COUNT,
                    C3SystemRootKind::RawStore => RAW_STORE_INITIAL_HANDLE_COUNT,
                }
            || handles.header().entry_count as usize != self.machine_handles.len()
            || handles.header().grant_policy_revision
                != if c4 && matches!(kind, C3SystemRootKind::Mm) {
                    qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION
                } else {
                    if m1_audit {
                        shared::system_boot::M1_AUDIT_GRANT_POLICY_REVISION
                    } else {
                        kind.grant_policy_revision()
                    }
                }
            || plan.header().package_revision_digest != self.package_revision_digest
            || plan.header().kernel_abi_revision != KERNEL_ABI_REVISION
            || plan.header().trap_abi_class != TrapAbiClass::ScriptOsNative
            || plan.header().startup_abi_revision != ROOT_STARTUP_ABI_REVISION
            || plan.header().loader_policy_revision != ROOT_LOADER_POLICY_REVISION
            || context.package_revision_digest != self.package_revision_digest
            || provenance.payload().package_revision_digest != self.package_revision_digest
            || self.direct_dependency_mask & !((1u16 << kind.root_index()) - 1) != 0
            || qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS == 0
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        let startup = plan
            .validate_image_bytes(plan.header().root_image_bytes_object, &self.image)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let provisioning_valid = if matches!(kind, C3SystemRootKind::Mm) {
            startup.mm_boot_provisioning().is_ok()
        } else if matches!(kind, C3SystemRootKind::RawStore) && m1_raw_store.is_some() {
            startup.service_provisioning().ok().is_some_and(|bytes| {
                shared::raw_store_caller_bindings::CallerBindings::parse(bytes).is_some()
            }) || startup.require_absent_provisioning().is_ok()
        } else {
            startup.require_absent_provisioning().is_ok()
        };
        if startup.header().entry_contract != self.entry_contract || !provisioning_valid {
            return Err(C3SystemRootBuildError::InvalidPlan);
        }
        let audit_intents = qemu_virt_m1_c3::m1_audit_initial_handle_intents(audit_system);
        let expected_intents = match kind {
            C3SystemRootKind::Pm => &qemu_virt_m1_c3::PM_INITIAL_HANDLE_INTENTS[..],
            C3SystemRootKind::Mm => {
                if c4 {
                    &qemu_virt_m1_c3::C4_MM_INITIAL_HANDLE_INTENTS[..]
                } else {
                    &qemu_virt_m1_c3::MM_INITIAL_HANDLE_INTENTS[..]
                }
            }
            C3SystemRootKind::Audit => {
                if m1_audit {
                    &audit_intents[..]
                } else {
                    &qemu_virt_m1_c3::AUDIT_INITIAL_HANDLE_INTENTS[..]
                }
            }
            C3SystemRootKind::BlockDriver => {
                if c4 {
                    &qemu_virt_m1_c3::C4_BLOCK_DRIVER_INITIAL_HANDLE_INTENTS[..]
                } else {
                    &qemu_virt_m1_c3::BLOCK_DRIVER_INITIAL_HANDLE_INTENTS[..]
                }
            }
            C3SystemRootKind::RngDriver => {
                if c4 {
                    &qemu_virt_m1_c3::C4_RNG_DRIVER_INITIAL_HANDLE_INTENTS[..]
                } else {
                    &qemu_virt_m1_c3::RNG_DRIVER_INITIAL_HANDLE_INTENTS[..]
                }
            }
            C3SystemRootKind::RawStore => {
                if c4 {
                    &qemu_virt_m1_c3::C4_RAW_STORE_INITIAL_HANDLE_INTENTS[..]
                } else {
                    &qemu_virt_m1_c3::RAW_STORE_INITIAL_HANDLE_INTENTS[..]
                }
            }
        };
        if expected_intents.len() != handles.header().entry_count as usize {
            return Err(C3SystemRootBuildError::InvalidHandlePlan);
        }
        let expected_machine_handles = match kind {
            C3SystemRootKind::Pm => qemu_virt_m1_c3::pm_initial_handle_policies(handle_digest)
                .map(|handles| handles.to_vec()),
            C3SystemRootKind::Mm => {
                if c4 {
                    qemu_virt_m1_c3::c4_mm_initial_handle_policies(handle_digest)
                        .map(|handles| handles.to_vec())
                } else {
                    qemu_virt_m1_c3::mm_initial_handle_policies(handle_digest)
                        .map(|handles| handles.to_vec())
                }
            }
            C3SystemRootKind::Audit => {
                if m1_audit {
                    qemu_virt_m1_c3::m1_audit_initial_handle_policies(handle_digest, audit_system)
                        .map(|h| h.to_vec())
                } else {
                    qemu_virt_m1_c3::audit_initial_handle_policies(handle_digest)
                        .map(|h| h.to_vec())
                }
            }
            C3SystemRootKind::BlockDriver => {
                qemu_virt_m1_c3::block_driver_initial_handle_policies(handle_digest)
                    .map(|handles| handles.to_vec())
            }
            C3SystemRootKind::RngDriver => {
                qemu_virt_m1_c3::rng_driver_initial_handle_policies(handle_digest)
                    .map(|handles| handles.to_vec())
            }
            C3SystemRootKind::RawStore => {
                qemu_virt_m1_c3::raw_store_initial_handle_policies(handle_digest)
                    .map(|handles| handles.to_vec())
            }
        }
        .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
        if self.machine_handles != expected_machine_handles {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        for (index, expected) in expected_intents.iter().enumerate() {
            if handles
                .intent(index)
                .map_err(|_| C3SystemRootBuildError::InvalidHandlePlan)?
                != *expected
                || self.machine_handles[index].handle_index != index as u32
                || self.machine_handles[index].initial_handle_plan_digest != handle_digest
                || self.machine_handles[index].deadline_window_ticks == 0
            {
                return Err(C3SystemRootBuildError::InvalidMachineProfile);
            }
        }
        if context.root_role_id != self.root_role_id
            || context.system_workspace_id == 0
            || context.workspace_generation == 0
            || context.identity_policy_revision == 0
            || context.charge_policy_revision == 0
        {
            return Err(C3SystemRootBuildError::InvalidPlan);
        }
        match kind {
            C3SystemRootKind::BlockDriver => {
                let profile = self
                    .driver_dma_windows
                    .first()
                    .copied()
                    .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
                if self.driver_dma_windows.len() != 1
                    || !self.bulk_buffer_windows.is_empty()
                    || profile.page_count != BLOCK_DRIVER_DMA_PAGE_COUNT
                    || profile.allowed_direction
                        != shared::device_gateway::DmaDirection::Bidirectional
                    || profile.mapping_index >= plan.header().mapping_count
                    || profile.mapping_index == plan.header().entry_mapping_index
                    || profile.mapping_index == plan.header().stack_mapping_index
                {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let mapping = plan
                    .mapping(profile.mapping_index as usize)
                    .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
                if !mapping_is_exact_zeroed_rw(
                    mapping,
                    u64::from(BLOCK_DRIVER_DMA_PAGE_COUNT),
                    shared::memory_security::MemorySecurityClass::SystemSecret,
                ) || !block_driver_plan_has_exact_security_classes(plan, profile.mapping_index)
                {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let expected =
                    qemu_virt_m1_c3::block_driver_dma_window_profile(profile.mapping_index)
                        .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
                if self.driver_dma_windows != [expected] {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
            }
            C3SystemRootKind::RngDriver => {
                let profile = self
                    .driver_dma_windows
                    .first()
                    .copied()
                    .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
                if self.driver_dma_windows.len() != 1
                    || !self.bulk_buffer_windows.is_empty()
                    || profile.page_count != RNG_DRIVER_DMA_PAGE_COUNT
                    || profile.allowed_direction
                        != shared::device_gateway::DmaDirection::DeviceWrites
                    || profile.mapping_index >= plan.header().mapping_count
                    || profile.mapping_index == plan.header().entry_mapping_index
                    || profile.mapping_index == plan.header().stack_mapping_index
                {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let mapping = plan
                    .mapping(profile.mapping_index as usize)
                    .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
                if !mapping_is_exact_zeroed_rw(
                    mapping,
                    u64::from(RNG_DRIVER_DMA_PAGE_COUNT),
                    shared::memory_security::MemorySecurityClass::Ordinary,
                ) {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let expected =
                    qemu_virt_m1_c3::rng_driver_dma_window_profile(profile.mapping_index)
                        .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
                if self.driver_dma_windows != [expected] {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
            }
            C3SystemRootKind::RawStore => {
                if !self.driver_dma_windows.is_empty() || self.bulk_buffer_windows.len() != 2 {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let read = self.bulk_buffer_windows[0];
                let write = self.bulk_buffer_windows[1];
                if read.mode != shared::system_boot::RAW_STORE_BLOCK_BUFFER_MODE
                    || write.mode != shared::system_boot::RAW_STORE_BLOCK_BUFFER_MODE
                    || read.page_count != RAW_STORE_BLOCK_BUFFER_PAGE_COUNT
                    || write.page_count != RAW_STORE_BLOCK_BUFFER_PAGE_COUNT
                    || read.owner_mapping_index == write.owner_mapping_index
                    || read.owner_mapping_index >= plan.header().mapping_count
                    || write.owner_mapping_index >= plan.header().mapping_count
                    || read.owner_mapping_index == plan.header().entry_mapping_index
                    || write.owner_mapping_index == plan.header().entry_mapping_index
                    || read.owner_mapping_index == plan.header().stack_mapping_index
                    || write.owner_mapping_index == plan.header().stack_mapping_index
                {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                for index in [read.owner_mapping_index, write.owner_mapping_index] {
                    let mapping = plan
                        .mapping(index as usize)
                        .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
                    if !mapping_is_exact_zeroed_rw(
                        mapping,
                        u64::from(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT),
                        shared::memory_security::MemorySecurityClass::SystemSecret,
                    ) {
                        return Err(C3SystemRootBuildError::InvalidMachineProfile);
                    }
                }
                if !shared::system_boot::raw_store_storage_security_classes_match(
                    plan,
                    [read.owner_mapping_index, write.owner_mapping_index],
                ) {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let expected = qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(
                    read.owner_mapping_index,
                    write.owner_mapping_index,
                )
                .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
                if self.bulk_buffer_windows != expected {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
            }
            C3SystemRootKind::Audit if m1_audit => {
                if !self.driver_dma_windows.is_empty() || self.bulk_buffer_windows.len() != 1 {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let bulk = self.bulk_buffer_windows[0];
                if Some(bulk)
                    != qemu_virt_m1_c3::m1_audit_raw_bulk_profile(bulk.owner_mapping_index)
                    || bulk.owner_mapping_index == plan.header().entry_mapping_index
                    || bulk.owner_mapping_index == plan.header().stack_mapping_index
                {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let mapping = plan
                    .mapping(bulk.owner_mapping_index as usize)
                    .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
                if !mapping_is_exact_zeroed_rw(
                    mapping,
                    u64::from(shared::system_boot::M1_AUDIT_RAW_PAGE_COUNT),
                    shared::memory_security::MemorySecurityClass::Ordinary,
                ) {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
                let mut spool_count = 0;
                for index in 0..plan.header().mapping_count {
                    let mapping = plan
                        .mapping(index as usize)
                        .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
                    if mapping_is_exact_zeroed_rw(
                        mapping,
                        shared::system_boot::M1_AUDIT_SPOOL_BYTES / ROOT_PAGE_BYTES,
                        shared::memory_security::MemorySecurityClass::Ordinary,
                    ) {
                        spool_count += 1;
                    }
                }
                if spool_count != 1 {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
            }
            C3SystemRootKind::Pm | C3SystemRootKind::Mm | C3SystemRootKind::Audit => {
                if !self.driver_dma_windows.is_empty() || !self.bulk_buffer_windows.is_empty() {
                    return Err(C3SystemRootBuildError::InvalidMachineProfile);
                }
            }
        }
        Ok(MachineBootRootProfile {
            root_role_id: self.root_role_id,
            direct_dependency_mask: self.direct_dependency_mask,
            pm_genesis: self.pm_genesis,
            memory_handoff_recipient: self.memory_handoff_recipient,
            root_image_plan_digest: plan_digest,
            execution_context_digest: context_digest,
            initial_handle_plan_digest: handle_digest,
            root_image_bytes_digest: image_digest,
            package_revision_digest: self.package_revision_digest,
            ready_contract_digest: self.ready_contract_digest,
            entry_contract: self.entry_contract,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: plan.header().kernel_abi_revision,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: plan.header().startup_abi_revision,
            loader_policy_revision: plan.header().loader_policy_revision,
            system_workspace_id: context.system_workspace_id,
            workspace_generation: context.workspace_generation,
            identity_policy_revision: context.identity_policy_revision,
            charge_policy_revision: context.charge_policy_revision,
            grant_policy_revision: handles.header().grant_policy_revision,
            initial_handle_count: self.machine_handles.len() as u32,
            launch_timeout_ticks: self.launch_timeout_ticks,
            layout_window_start: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_START,
            layout_window_end: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_END,
            max_stack_random_padding: qemu_virt_m1_c3::C3_MAX_STACK_RANDOM_PADDING,
            initial_handles: &self.machine_handles,
            driver_dma_windows: &self.driver_dma_windows,
            bulk_buffer_windows: &self.bulk_buffer_windows,
        })
    }

    /// Construction input only. Live [`Self::machine_boot_root_profile`] still requires
    /// grant revision 2 and eight slots, so a C4 PM artifact cannot enter exact-seven
    /// assembly by accident.
    pub fn c4_pm_machine_boot_root_profile(
        &self,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        let digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        let policies = qemu_virt_m1_c3::c4_pm_initial_handle_policies(digest)
            .ok_or(C3SystemRootBuildError::InvalidMachineProfile)?;
        self.pm_machine_boot_root_profile_for(
            &qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS,
            &policies,
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION,
            qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
            None,
        )
    }

    /// Recheck the signed local PM argument and exact four/nine-root machine grant window.
    pub fn m1_pm_machine_boot_root_profile(
        &self,
        system: bool,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        let digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        let intents = qemu_virt_m1_c3::m1_pm_initial_handle_intents(system);
        let policies = m1_pm_machine_handles(digest, system)?;
        let argument = if system {
            shared::system_boot::M1_PM_SYSTEM_ARGUMENT
        } else {
            shared::system_boot::M1_PM_NORMAL_ARGUMENT
        };
        self.pm_machine_boot_root_profile_for(
            intents,
            &policies,
            qemu_virt_m1_c3::M1_PM_GRANT_POLICY_REVISION,
            qemu_virt_m1_c3::M1_PM_LAUNCH_TIMEOUT_TICKS,
            Some(argument),
        )
    }

    fn pm_machine_boot_root_profile_for(
        &self,
        expected_intents: &[shared::boot_root::InitialHandleIntent],
        expected_machine_handles: &[MachineInitialHandlePolicy],
        expected_grant_revision: u32,
        expected_launch_timeout_ticks: u64,
        expected_argument: Option<&str>,
    ) -> Result<MachineBootRootProfile<'_>, C3SystemRootBuildError> {
        if self.root_role_id != C3_ROOT_ROLE_IDS[0]
            || self.entry_contract != PM_ENTRY_CONTRACT_ID
            || self.ready_contract_digest != pm_ready_contract_digest()
            || self.direct_dependency_mask != 0
            || !self.pm_genesis
            || self.memory_handoff_recipient
            || self.launch_timeout_ticks != expected_launch_timeout_ticks
            || self.machine_handles.len() != expected_intents.len()
            || !self.driver_dma_windows.is_empty()
            || !self.bulk_buffer_windows.is_empty()
            || expected_launch_timeout_ticks == 0
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        let plan = RootImagePlanView::parse(&self.plan)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let context = BootExecutionContextPlan::parse(&self.execution_context)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        let handles = InitialHandlePlanView::parse(&self.initial_handle_plan)
            .map_err(|_| C3SystemRootBuildError::InvalidHandlePlan)?;
        let provenance = BuildProvenanceView::parse(&self.build_provenance_attestation)
            .map_err(|_| C3SystemRootBuildError::InvalidProvenance)?;
        let plan_digest = boot_object_digest(BootObjectKind::RootImagePlan, &self.plan);
        let context_digest =
            boot_object_digest(BootObjectKind::ExecutionContext, &self.execution_context);
        let handle_digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &self.initial_handle_plan);
        let image_digest = boot_object_digest(BootObjectKind::RootImageBytes, &self.image);
        if [plan_digest, context_digest, handle_digest, image_digest]
            .iter()
            .any(|digest| *digest == [0; 32])
            || self.package_revision_digest == [0; 32]
            || self.ready_contract_digest == [0; 32]
            || handles.header().entry_count as usize != expected_intents.len()
            || handles.header().grant_policy_revision != expected_grant_revision
            || plan.header().package_revision_digest != self.package_revision_digest
            || (expected_argument.is_some() && plan.header().root_image_bytes_object != 3)
            || plan.header().kernel_abi_revision != KERNEL_ABI_REVISION
            || plan.header().trap_abi_class != TrapAbiClass::ScriptOsNative
            || plan.header().startup_abi_revision != ROOT_STARTUP_ABI_REVISION
            || plan.header().loader_policy_revision != ROOT_LOADER_POLICY_REVISION
            || context.package_revision_digest != self.package_revision_digest
            || provenance.payload().package_revision_digest != self.package_revision_digest
        {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        let startup = plan
            .validate_image_bytes(plan.header().root_image_bytes_object, &self.image)
            .map_err(|_| C3SystemRootBuildError::InvalidPlan)?;
        if startup.header().entry_contract != self.entry_contract
            || startup.require_absent_provisioning().is_err()
            || expected_argument.is_some_and(|argument| {
                startup.header().argv_count != 1
                    || startup.header().environment
                        != shared::startup_abi::StartupEnvironment::NoEnvironment
                    || startup.argument(0).ok() != Some(argument)
            })
        {
            return Err(C3SystemRootBuildError::InvalidPlan);
        }
        if expected_intents.len() != handles.header().entry_count as usize {
            return Err(C3SystemRootBuildError::InvalidHandlePlan);
        }
        if self.machine_handles != expected_machine_handles {
            return Err(C3SystemRootBuildError::InvalidMachineProfile);
        }
        for (index, expected) in expected_intents.iter().enumerate() {
            if handles
                .intent(index)
                .map_err(|_| C3SystemRootBuildError::InvalidHandlePlan)?
                != *expected
                || self.machine_handles[index].handle_index != index as u32
                || self.machine_handles[index].initial_handle_plan_digest != handle_digest
                || self.machine_handles[index].deadline_window_ticks == 0
            {
                return Err(C3SystemRootBuildError::InvalidMachineProfile);
            }
        }
        if context.root_role_id != self.root_role_id
            || context.system_workspace_id == 0
            || context.workspace_generation == 0
            || context.identity_policy_revision == 0
            || context.charge_policy_revision == 0
        {
            return Err(C3SystemRootBuildError::InvalidPlan);
        }
        Ok(MachineBootRootProfile {
            root_role_id: self.root_role_id,
            direct_dependency_mask: self.direct_dependency_mask,
            pm_genesis: self.pm_genesis,
            memory_handoff_recipient: self.memory_handoff_recipient,
            root_image_plan_digest: plan_digest,
            execution_context_digest: context_digest,
            initial_handle_plan_digest: handle_digest,
            root_image_bytes_digest: image_digest,
            package_revision_digest: self.package_revision_digest,
            ready_contract_digest: self.ready_contract_digest,
            entry_contract: self.entry_contract,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: plan.header().kernel_abi_revision,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: plan.header().startup_abi_revision,
            loader_policy_revision: plan.header().loader_policy_revision,
            system_workspace_id: context.system_workspace_id,
            workspace_generation: context.workspace_generation,
            identity_policy_revision: context.identity_policy_revision,
            charge_policy_revision: context.charge_policy_revision,
            grant_policy_revision: handles.header().grant_policy_revision,
            initial_handle_count: self.machine_handles.len() as u32,
            launch_timeout_ticks: self.launch_timeout_ticks,
            layout_window_start: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_START,
            layout_window_end: qemu_virt_m1_c3::C3_LAYOUT_WINDOW_END,
            max_stack_random_padding: qemu_virt_m1_c3::C3_MAX_STACK_RANDOM_PADDING,
            initial_handles: &self.machine_handles,
            driver_dma_windows: &self.driver_dma_windows,
            bulk_buffer_windows: &self.bulk_buffer_windows,
        })
    }
}

/// Build the seventh (Entropy) root in the exact-seven C3 roster.
///
/// Entropy has a five-slot initial-handle contract; that handle count is independent of the
/// seven-root roster count. This function is not called by the generic single-root CLI and does not
/// publish or start the root.
pub fn build_entropy_root_artifact(
    elf: &[u8],
    policy: EntropyRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<EntropyRootArtifact, EntropyRootBuildError> {
    build_entropy_root_artifact_with_ready(
        elf,
        policy,
        provenance,
        entropy_ready_contract_digest(),
        1u16 << C3_RNG_DRIVER_ROOT_INDEX,
        None,
    )
}

/// Construct the C4 Entropy root with its explicit SystemMemory revision in package/provenance.
pub fn build_c4_entropy_root_artifact(
    elf: &[u8],
    policy: EntropyRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
) -> Result<EntropyRootArtifact, EntropyRootBuildError> {
    build_entropy_root_artifact_with_ready(
        elf,
        policy,
        provenance,
        c4_entropy_ready_contract_digest(),
        1u16 << C3_RNG_DRIVER_ROOT_INDEX,
        None,
    )
}

/// Build the QEMU SYSTEM M1 Entropy seed with its canonical object and Audit/RNG dependencies.
/// Its MM client and service payload keep the same C4 Ready; the complete M1 machine/source
/// must still approve this local artifact together with its actual MM, grants and other roots.
pub fn build_m1_entropy_root_artifact(
    elf: &[u8],
    policy: EntropyRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    startup_data: Option<&[u8]>,
) -> Result<EntropyRootArtifact, EntropyRootBuildError> {
    if policy.root_image_bytes_object != C3_ENTROPY_ROOT_INDEX * 4 + 3 {
        return Err(EntropyRootBuildError::InvalidPolicy);
    }
    let artifact = build_entropy_root_artifact_with_ready(
        elf,
        policy,
        provenance,
        c4_entropy_ready_contract_digest(),
        (1u16 << C3_AUDIT_ROOT_INDEX) | (1u16 << C3_RNG_DRIVER_ROOT_INDEX),
        startup_data,
    )?;
    artifact.m1_machine_boot_root_profile()?;
    Ok(artifact)
}

fn build_entropy_root_artifact_with_ready(
    elf: &[u8],
    policy: EntropyRootBuildPolicy,
    provenance: SystemRootBuildProvenance<'_>,
    ready_contract_digest: [u8; 32],
    start_after_mask: u16,
    startup_data: Option<&[u8]>,
) -> Result<EntropyRootArtifact, EntropyRootBuildError> {
    let intents = if ready_contract_digest == c4_entropy_ready_contract_digest() {
        &qemu_virt_m1_c3::C4_ENTROPY_INITIAL_HANDLE_INTENTS
    } else {
        &qemu_virt_m1_c3::ENTROPY_INITIAL_HANDLE_INTENTS
    };
    let initial_handle_plan = encode_initial_handle_plan(ENTROPY_GRANT_POLICY_REVISION, intents)
        .map_err(EntropyRootBuildError::Encode)?;
    let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &initial_handle_plan);
    let handles = qemu_virt_m1_c3::entropy_initial_handle_policies(digest)
        .ok_or(EntropyRootBuildError::InvalidMachineProfile)?;
    let source_profile = qemu_virt_m1_c3::entropy_source_bulk_profile(0)
        .ok_or(EntropyRootBuildError::InvalidMachineProfile)?;
    build_entropy_root_objects(
        elf,
        policy,
        intents,
        handles,
        source_profile,
        qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS,
        provenance,
        ready_contract_digest,
        start_after_mask,
        startup_data,
    )
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct C3MmInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; 5],
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct C3PmInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; PM_BOOT_CLOCK_SLOT as usize + 1],
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct C3BlockDriverInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; BLOCK_DRIVER_INITIAL_HANDLE_COUNT],
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct C3RngDriverInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; 5],
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
struct C3RawStoreInitialHandleArtifact {
    pub bytes: Vec<u8>,
    pub object_digest: [u8; 32],
    pub machine_handles: [MachineInitialHandlePolicy; RAW_STORE_INITIAL_HANDLE_COUNT],
}

#[cfg(test)]
fn test_root_policy() -> C3SystemRootBuildPolicy {
    C3SystemRootBuildPolicy {
        root_image_bytes_object: 3,
        stack_bytes: 64 * 1024,
        system_workspace_id: 9,
        workspace_generation: 7,
        identity_policy_revision: 2,
        charge_policy_revision: 3,
    }
}

#[cfg(test)]
fn test_root_provenance<'a>(
    signing_key: &'a ed25519_dalek::SigningKey,
) -> SystemRootBuildProvenance<'a> {
    SystemRootBuildProvenance {
        source_revision_digest: [0x81; 32],
        source_content_digest: [0x82; 32],
        native_build: crate::system_root_package::NativeBuildContract {
            compiler: b"rustc exact",
            target_spec: b"target exact",
            cargo: b"cargo exact",
            codegen: b"codegen exact",
            linker_script: b"link exact",
        },
        build_environment_digest: [0x83; 32],
        builder_identity: [0x84; 32],
        trust_policy_epoch: 7,
        signing_key,
    }
}

#[cfg(test)]
fn build_pm_initial_handle_artifact() -> Result<C3PmInitialHandleArtifact, C3SystemBootBuildError> {
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[0x41; 32]);
    let artifact = build_pm_root_artifact(
        &crate::root_elf::tests::fixture_elf(),
        test_root_policy(),
        test_root_provenance(&signing_key),
    )
    .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    let bytes = artifact.initial_handle_plan().to_vec();
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = artifact
        .machine_boot_root_profile()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?
        .initial_handles
        .try_into()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3PmInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
fn build_block_driver_initial_handle_artifact(
) -> Result<C3BlockDriverInitialHandleArtifact, C3SystemBootBuildError> {
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[0x42; 32]);
    let artifact = build_block_driver_root_artifact(
        &crate::root_elf::tests::driver_fixture_elf(),
        test_root_policy(),
        test_root_provenance(&signing_key),
    )
    .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    let bytes = artifact.initial_handle_plan().to_vec();
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = artifact
        .machine_boot_root_profile()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?
        .initial_handles
        .try_into()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3BlockDriverInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
fn build_rng_driver_initial_handle_artifact(
) -> Result<C3RngDriverInitialHandleArtifact, C3SystemBootBuildError> {
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[0x43; 32]);
    let artifact = build_rng_driver_root_artifact(
        &crate::root_elf::tests::driver_fixture_elf(),
        test_root_policy(),
        test_root_provenance(&signing_key),
    )
    .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    let bytes = artifact.initial_handle_plan().to_vec();
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = artifact
        .machine_boot_root_profile()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?
        .initial_handles
        .try_into()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3RngDriverInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
fn build_raw_store_initial_handle_artifact(
) -> Result<C3RawStoreInitialHandleArtifact, C3SystemBootBuildError> {
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[0x44; 32]);
    let artifact = build_raw_store_root_artifact(
        &crate::root_elf::tests::raw_store_fixture_elf(),
        test_root_policy(),
        test_root_provenance(&signing_key),
    )
    .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    let bytes = artifact.initial_handle_plan().to_vec();
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = artifact
        .machine_boot_root_profile()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?
        .initial_handles
        .try_into()
        .map_err(|_| C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3RawStoreInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
enum C3SystemBootBuildError {
    Root(BootRootEncodeError),
    ZeroObjectDigest,
}

#[cfg(test)]
impl From<BootRootEncodeError> for C3SystemBootBuildError {
    fn from(error: BootRootEncodeError) -> Self {
        Self::Root(error)
    }
}

/// Produce the exact `mm-v4.1` signed-plan bytes and matching QEMU C3 machine-owned handle policy.
#[cfg(test)]
fn build_mm_initial_handle_artifact() -> Result<C3MmInitialHandleArtifact, C3SystemBootBuildError> {
    let bytes = encode_initial_handle_plan(
        qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION,
        &qemu_virt_m1_c3::MM_INITIAL_HANDLE_INTENTS,
    )?;
    let object_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
    let machine_handles = qemu_virt_m1_c3::mm_initial_handle_policies(object_digest)
        .ok_or(C3SystemBootBuildError::ZeroObjectDigest)?;
    Ok(C3MmInitialHandleArtifact {
        bytes,
        object_digest,
        machine_handles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use shared::{
        boot_bundle::{boot_object_digest, BootObjectKind},
        boot_policy::{MachineBulkBufferMode, MachineHandlePublicationProfile},
        boot_root::{BootHandleSourceKind, InitialHandlePlanView},
        invocation_policy::{invocation_policy_rules_are_canonical, InvocationCallKind},
        kernel_abi::{
            HandleType, InvokeMode, BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID, BUFFER_RIGHT_READ,
            BUFFER_RIGHT_WRITE, ENDPOINT_RIGHT_RECEIVE, ENDPOINT_RIGHT_WAIT_RECEIVE,
            PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER, PROCESS_SELF_INTERFACE_ID,
            PROCESS_SELF_INTERFACE_REVISION,
        },
        memory_service::{
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
        },
        system_boot::{
            BLOCK_DRIVER_BOOT_CLOCK_SLOT, BLOCK_DRIVER_DEVICE_SLOT,
            BLOCK_DRIVER_INITIAL_HANDLE_COUNT, BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT,
            BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT, C3_AUDIT_ROOT_INDEX, C3_BLOCK_DRIVER_ROOT_INDEX,
            C3_MM_ROOT_INDEX, C3_RAW_STORE_ROOT_INDEX, C3_RNG_DRIVER_ROOT_INDEX,
            C3_SYSTEM_ROOT_COUNT, C4_PM_BOOT_CLOCK_SLOT, C4_PM_INITIAL_HANDLE_COUNT,
            C4_SYSTEM_ROOT_COUNT, MM_MEMORY_CONTROL_SLOT, MM_PROCESS_SELF_SLOT,
            MM_SYSTEM_MEMORY_ENDPOINT_SLOT, MM_SYSTEM_MEMORY_PROVIDER_RIGHTS, PM_BOOT_CLOCK_SLOT,
            PM_PROCESS_SELF_SLOT, RAW_STORE_BLOCK_ENDPOINT_SLOT, RAW_STORE_BLOCK_READ_PROFILE_KEY,
            RAW_STORE_BLOCK_WRITE_PROFILE_KEY, RAW_STORE_BOOT_CLOCK_SLOT,
            RAW_STORE_INITIAL_HANDLE_COUNT, RAW_STORE_MEMORY_ENDPOINT_SLOT,
            RAW_STORE_PROCESS_SELF_RIGHTS, RAW_STORE_SERVICE_ENDPOINT_SLOT,
            RNG_DRIVER_BOOT_CLOCK_SLOT, RNG_DRIVER_DEVICE_SLOT, RNG_DRIVER_MEMORY_ENDPOINT_SLOT,
            RNG_DRIVER_SOURCE_ENDPOINT_SLOT,
        },
    };

    fn root_policy() -> C3SystemRootBuildPolicy {
        C3SystemRootBuildPolicy {
            root_image_bytes_object: 3,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        }
    }

    fn root_provenance<'a>(signing_key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x71; 32],
            source_content_digest: [0x72; 32],
            native_build: crate::system_root_package::NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen: b"codegen exact",
                linker_script: b"link exact",
            },
            build_environment_digest: [0x73; 32],
            builder_identity: [0x74; 32],
            trust_policy_epoch: 7,
            signing_key,
        }
    }

    fn m1_foundation_policies() -> [[C3SystemRootBuildPolicy; 3]; 2] {
        std::array::from_fn(|vm| {
            std::array::from_fn(|root| C3SystemRootBuildPolicy {
                root_image_bytes_object: root as u32 * 4 + 3,
                system_workspace_id: root_policy().system_workspace_id + vm as u64,
                ..root_policy()
            })
        })
    }

    fn m1_foundation_provenance(signing: &SigningKey) -> [[SystemRootBuildProvenance<'_>; 3]; 2] {
        std::array::from_fn(|_| std::array::from_fn(|_| root_provenance(signing)))
    }

    #[test]
    fn m1_foundation_groups_bind_all_six_local_artifacts() {
        check_m1_foundation_groups([
            &fixture_elf(),
            &crate::root_elf::tests::mm_fixture_elf(),
            &crate::root_elf::tests::audit_fixture_elf(),
        ]);
    }

    #[test]
    fn m1_foundation_groups_reject_mixed_local_policies_before_building() {
        let signing = SigningKey::from_bytes(&[0x76; 32]);
        let valid = m1_foundation_policies();
        for vm in 0..2 {
            for root in 0..3 {
                for field in 0..3 {
                    let mut wrong = valid;
                    let policy = &mut wrong[vm][root];
                    match field {
                        0 => policy.root_image_bytes_object += 4,
                        1 => policy.system_workspace_id += 2,
                        _ => policy.workspace_generation += 1,
                    }
                    assert_eq!(
                        build_m1_foundation_root_artifacts(
                            [&[]; 3],
                            wrong,
                            m1_foundation_provenance(&signing),
                            qemu_virt_m1_c3::bootstrap_catalog_binding(),
                            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                            [None; 2]
                        ),
                        Err(C3SystemRootBuildError::InvalidPolicy),
                        "VM {vm}, root {root}, field {field}",
                    );
                }
            }
        }
        let mut same_workspace = valid;
        for policy in &mut same_workspace[1] {
            policy.system_workspace_id = valid[0][0].system_workspace_id;
        }
        assert_eq!(
            build_m1_foundation_root_artifacts(
                [&[]; 3],
                same_workspace,
                m1_foundation_provenance(&signing),
                qemu_virt_m1_c3::bootstrap_catalog_binding(),
                &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                [None; 2]
            ),
            Err(C3SystemRootBuildError::InvalidPolicy),
        );
    }

    #[test]
    fn m1_foundation_groups_propagate_original_elf_and_provenance_rejections() {
        let signing = SigningKey::from_bytes(&[0x76; 32]);
        let ordinary = fixture_elf();
        let audit = crate::root_elf::tests::audit_fixture_elf();
        let mm = crate::root_elf::tests::mm_fixture_elf();
        let elfs = [&ordinary[..], &mm[..], &audit[..]];
        for root in 0..3 {
            let mut wrong = elfs;
            wrong[root] = &[];
            assert!(matches!(
                build_m1_foundation_root_artifacts(
                    wrong,
                    m1_foundation_policies(),
                    m1_foundation_provenance(&signing),
                    qemu_virt_m1_c3::bootstrap_catalog_binding(),
                    &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                    [None; 2]
                ),
                Err(C3SystemRootBuildError::Package(
                    SystemRootPackageBuildError::Root(_)
                )),
            ));
        }
        for vm in 0..2 {
            for root in 0..3 {
                let mut wrong = m1_foundation_provenance(&signing);
                wrong[vm][root].trust_policy_epoch = 0;
                assert!(matches!(
                    build_m1_foundation_root_artifacts(
                        elfs,
                        m1_foundation_policies(),
                        wrong,
                        qemu_virt_m1_c3::bootstrap_catalog_binding(),
                        &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                        [None; 2]
                    ),
                    Err(C3SystemRootBuildError::Package(
                        SystemRootPackageBuildError::InvalidProvenance(_)
                    )) | Err(C3SystemRootBuildError::Root(_)),
                ));
            }
        }
    }

    #[test]
    #[ignore = "requires pinned M1 PM/MM/Audit ELFs via SCRIPTOS_M1_{PM,MM,AUDIT}_ELF"]
    fn m1_foundation_real_elfs_build_both_local_groups() {
        let elfs = ["PM", "MM", "AUDIT"].map(|role| {
            let path = std::env::var(format!("SCRIPTOS_M1_{role}_ELF"))
                .expect("actual M1 Foundation ELF path is required");
            std::fs::read(path).expect("actual M1 Foundation ELF must be readable")
        });
        let artifacts = check_m1_foundation_groups(elfs.each_ref().map(Vec::as_slice));
        if let Some(path) = std::env::var_os("SCRIPTOS_M1_FOUNDATION_ARTIFACT_DIR") {
            let directory = std::path::Path::new(&path);
            std::fs::create_dir_all(directory).unwrap();
            for (vm, group) in ["system", "normal"].into_iter().zip(&artifacts) {
                for (role, artifact) in ["pm", "mm", "audit"].into_iter().zip(group) {
                    for (kind, bytes) in [
                        ("plan", artifact.plan()),
                        ("image", artifact.image()),
                        ("context", artifact.execution_context()),
                        ("handles", artifact.initial_handle_plan()),
                        (
                            "provenance",
                            artifact.build_provenance_attestation().as_slice(),
                        ),
                    ] {
                        std::fs::write(directory.join(format!("{vm}-{role}.{kind}")), bytes)
                            .unwrap();
                    }
                }
            }
        }
    }

    fn check_m1_foundation_groups(elfs: [&[u8]; 3]) -> [[C3SystemRootArtifact; 3]; 2] {
        let signing = SigningKey::from_bytes(&[0x76; 32]);
        let policies = m1_foundation_policies();
        let artifacts = build_m1_foundation_root_artifacts(
            elfs,
            policies,
            m1_foundation_provenance(&signing),
            qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            [None; 2],
        )
        .unwrap();
        for (vm, group) in artifacts.iter().enumerate() {
            let system = vm == 0;
            let profiles = [
                group[0].m1_pm_machine_boot_root_profile(system).unwrap(),
                group[1].m1_mm_machine_boot_root_profile(system).unwrap(),
                group[2].machine_boot_root_profile().unwrap(),
            ];
            for (root, (artifact, profile)) in group.iter().zip(profiles).enumerate() {
                assert_eq!(profile.root_role_id, C3_ROOT_ROLE_IDS[root]);
                assert_eq!(profile.direct_dependency_mask, [0, 1, 2][root]);
                assert_eq!(profile.pm_genesis, root == 0);
                assert_eq!(profile.memory_handoff_recipient, root == 1);
                assert_eq!(
                    profile.system_workspace_id,
                    policies[vm][root].system_workspace_id
                );
                assert_eq!(
                    profile.workspace_generation,
                    policies[vm][root].workspace_generation
                );
                let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
                assert_eq!(plan.header().root_image_bytes_object, root as u32 * 4 + 3);
                assert_eq!(
                    BuildProvenanceView::parse(artifact.build_provenance_attestation())
                        .unwrap()
                        .payload()
                        .package_revision_digest,
                    artifact.package_revision_digest(),
                );
                assert!(profile.driver_dma_windows.is_empty());
                assert!(profile.bulk_buffer_windows.is_empty());
                assert!(profile.initial_handles.iter().all(|handle| !matches!(
                    handle.publication,
                    shared::boot_policy::MachineHandlePublicationProfile::Device(_)
                )));
            }
            // A Foundation prefix does not satisfy either complete nine/four-root M1 admission.
            let prefix = shared::boot_policy::BootServiceSetPolicyProfile::new(&profiles).unwrap();
            assert!(
                shared::boot_policy::M1WorkspaceBootPolicyProfile::check_local_roots(
                    system, prefix
                )
                .is_none()
            );
            assert!(group[0].m1_pm_machine_boot_root_profile(!system).is_err());
            assert!(group[1].m1_mm_machine_boot_root_profile(!system).is_err());
        }
        assert_eq!(
            artifacts[0][0].package_revision_digest(),
            artifacts[1][0].package_revision_digest()
        );
        assert_ne!(artifacts[0][0].image(), artifacts[1][0].image());
        assert_ne!(
            artifacts[0][1].package_revision_digest(),
            artifacts[1][1].package_revision_digest()
        );
        assert_eq!(
            artifacts[0][2].package_revision_digest(),
            artifacts[1][2].package_revision_digest()
        );
        assert_eq!(artifacts[0][2].plan(), artifacts[1][2].plan());
        assert_eq!(artifacts[0][2].image(), artifacts[1][2].image());
        for root in 0..3 {
            assert_ne!(
                artifacts[0][root].execution_context(),
                artifacts[1][root].execution_context()
            );
        }
        artifacts
    }

    fn fixture_elf() -> Vec<u8> {
        crate::root_elf::tests::fixture_elf()
    }

    #[test]
    fn pm_and_mm_are_complete_two_root_artifacts_with_exact_dag() {
        let signing_key = SigningKey::from_bytes(&[0x75; 32]);
        let pm =
            build_pm_root_artifact(&fixture_elf(), root_policy(), root_provenance(&signing_key))
                .unwrap();
        let mm = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let pm_profile = pm.machine_boot_root_profile().unwrap();
        let mm_profile = mm.machine_boot_root_profile().unwrap();
        assert_eq!(pm_profile.root_role_id, C3_ROOT_ROLE_IDS[0]);
        assert_eq!(pm_profile.direct_dependency_mask, 0);
        assert!(pm_profile.pm_genesis);
        assert!(!pm_profile.memory_handoff_recipient);
        assert_eq!(
            pm_profile.initial_handles.len(),
            PM_BOOT_CLOCK_SLOT as usize + 1
        );
        assert_eq!(
            mm_profile.root_role_id,
            C3_ROOT_ROLE_IDS[C3_MM_ROOT_INDEX as usize]
        );
        assert_eq!(mm_profile.direct_dependency_mask, 1);
        assert!(!mm_profile.pm_genesis);
        assert!(mm_profile.memory_handoff_recipient);
        assert_eq!(mm_profile.initial_handles.len(), 5);
        assert!(mm_profile.driver_dma_windows.is_empty());
        assert!(mm_profile.bulk_buffer_windows.is_empty());
        assert!(
            shared::boot_policy::BootServiceSetPolicyProfile::new(&[pm_profile, mm_profile])
                .is_some()
        );
        assert_ne!(pm.package_revision_digest(), mm.package_revision_digest());
        assert_eq!(pm.ready_contract_digest(), pm_ready_contract_digest());
        assert_eq!(mm.ready_contract_digest(), mm_ready_contract_digest());
        assert_eq!(
            pm.launch_timeout_ticks(),
            qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS
        );
        assert_eq!(
            mm.launch_timeout_ticks(),
            qemu_virt_m1_c3::SYSTEM_ROOT_LAUNCH_TIMEOUT_TICKS
        );
        assert_eq!(pm.entry_contract(), PM_ENTRY_CONTRACT_ID);
        assert_eq!(mm.entry_contract(), MM_ENTRY_CONTRACT_ID);
        assert_eq!(pm.machine_handles().len(), PM_BOOT_CLOCK_SLOT as usize + 1);
        assert_eq!(mm.machine_handles().len(), 5);
    }

    #[test]
    fn ordinary_driver_and_raw_store_builders_bind_only_canonical_shapes() {
        let signing_key = SigningKey::from_bytes(&[0x79; 32]);
        let block = build_block_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let block_profile = block.machine_boot_root_profile().unwrap();
        assert_eq!(
            block_profile.root_role_id,
            C3_ROOT_ROLE_IDS[C3_BLOCK_DRIVER_ROOT_INDEX as usize]
        );
        assert_eq!(
            block_profile.direct_dependency_mask,
            1 << C3_AUDIT_ROOT_INDEX
        );
        assert_eq!(block_profile.entry_contract, BLOCK_DRIVER_ENTRY_CONTRACT_ID);
        assert_eq!(
            block_profile.ready_contract_digest,
            block_driver_ready_contract_digest()
        );
        assert_eq!(block_profile.initial_handles.len(), 5);
        assert_eq!(block_profile.driver_dma_windows.len(), 1);
        assert_eq!(block_profile.driver_dma_windows[0].mapping_index, 3);
        assert_eq!(
            block_profile.driver_dma_windows[0].allowed_direction,
            shared::device_gateway::DmaDirection::Bidirectional
        );
        assert!(block_profile.bulk_buffer_windows.is_empty());

        let rng = build_rng_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let rng_profile = rng.machine_boot_root_profile().unwrap();
        assert_eq!(
            rng_profile.root_role_id,
            C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize]
        );
        assert_eq!(rng_profile.direct_dependency_mask, 1 << C3_AUDIT_ROOT_INDEX);
        assert_eq!(rng_profile.entry_contract, RNG_DRIVER_ENTRY_CONTRACT_ID);
        assert_eq!(
            rng_profile.ready_contract_digest,
            rng_driver_ready_contract_digest()
        );
        assert_eq!(rng_profile.initial_handles.len(), 5);
        assert_eq!(rng_profile.driver_dma_windows.len(), 1);
        assert_eq!(rng_profile.driver_dma_windows[0].mapping_index, 3);
        assert_eq!(
            rng_profile.driver_dma_windows[0].allowed_direction,
            shared::device_gateway::DmaDirection::DeviceWrites
        );
        assert!(rng_profile.bulk_buffer_windows.is_empty());

        let raw = build_raw_store_root_artifact(
            &crate::root_elf::tests::raw_store_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let raw_profile = raw.machine_boot_root_profile().unwrap();
        assert_eq!(
            raw_profile.root_role_id,
            C3_ROOT_ROLE_IDS[C3_RAW_STORE_ROOT_INDEX as usize]
        );
        assert_eq!(
            raw_profile.direct_dependency_mask,
            1 << C3_BLOCK_DRIVER_ROOT_INDEX
        );
        assert_eq!(raw_profile.entry_contract, RAW_STORE_ENTRY_CONTRACT_ID);
        assert_eq!(
            raw_profile.ready_contract_digest,
            raw_store_ready_contract_digest()
        );
        assert_eq!(raw_profile.initial_handles.len(), 5);
        assert!(raw_profile.driver_dma_windows.is_empty());
        assert_eq!(raw_profile.bulk_buffer_windows.len(), 2);
        assert_ne!(
            raw_profile.bulk_buffer_windows[0].owner_mapping_index,
            raw_profile.bulk_buffer_windows[1].owner_mapping_index
        );
        assert_eq!(
            raw_profile.bulk_buffer_windows[0].mode,
            MachineBulkBufferMode::WriteTransferred
        );
        assert_eq!(
            raw_profile.bulk_buffer_windows[1].mode,
            MachineBulkBufferMode::WriteTransferred
        );
    }

    #[test]
    fn block_driver_rejects_manual_security_class_downgrades_and_upgrades() {
        let signing_key = SigningKey::from_bytes(&[0x7a; 32]);
        let artifact = build_block_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let dma_index = 3u32;
        let stack_index = plan.header().stack_mapping_index;
        assert!(artifact.machine_boot_root_profile().is_ok());

        for (mapping_index, class) in [(dma_index, 0), (stack_index, 0), (2, 1)] {
            let mut changed = artifact.clone();
            let offset = shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
                + mapping_index as usize * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES;
            // The high byte is class; retain the low-byte RW permissions. Mapping 2 is the
            // original ordinary zero-backed control page, so upgrading it is generally legal.
            changed.plan[offset + 3] = class;
            let changed_plan = RootImagePlanView::parse(changed.plan()).unwrap();
            changed_plan
                .validate_image_bytes(
                    changed_plan.header().root_image_bytes_object,
                    changed.image(),
                )
                .unwrap();
            assert_eq!(
                changed.machine_boot_root_profile().unwrap_err(),
                C3SystemRootBuildError::InvalidMachineProfile
            );
        }
        let rng = build_rng_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        rng.machine_boot_root_profile().unwrap();
        let rng_plan = RootImagePlanView::parse(rng.plan()).unwrap();
        for index in 0..rng_plan.header().mapping_count {
            assert_eq!(
                rng_plan.mapping(index as usize).unwrap().security_class,
                shared::memory_security::MemorySecurityClass::Ordinary
            );
        }
    }

    #[test]
    #[ignore = "requires the separately built formal Native block ELF"]
    fn formal_block_driver_elf_is_classified_and_revalidated() {
        let path = std::env::var("SCRIPTOS_BLOCK_ROOT_ELF")
            .expect("SCRIPTOS_BLOCK_ROOT_ELF must name the formal block Native ELF");
        let elf = std::fs::read(&path).expect("read SCRIPTOS_BLOCK_ROOT_ELF");
        let signing_key = SigningKey::from_bytes(&[0x7b; 32]);
        let mut policy = root_policy();
        policy.root_image_bytes_object = 15;
        let artifact =
            build_block_driver_root_artifact(&elf, policy, root_provenance(&signing_key))
                .expect("build formal block root artifact");
        let profile = artifact
            .machine_boot_root_profile()
            .expect("revalidate formal block root profile");
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let dma_index = profile.driver_dma_windows[0].mapping_index;
        for index in 0..plan.header().mapping_count {
            let expected = if index == dma_index || index == plan.header().stack_mapping_index {
                shared::memory_security::MemorySecurityClass::SystemSecret
            } else {
                shared::memory_security::MemorySecurityClass::Ordinary
            };
            assert_eq!(
                plan.mapping(index as usize).unwrap().security_class,
                expected
            );
        }
        println!(
            "formal block ELF={} plan={} image={} dma_index={} package_revision={:02x?}",
            elf.len(),
            artifact.plan().len(),
            artifact.image().len(),
            dma_index,
            artifact.package_revision_digest()
        );
    }

    #[test]
    fn raw_store_rejects_storage_security_class_drift() {
        let signing_key = SigningKey::from_bytes(&[0x7c; 32]);
        let artifact = build_raw_store_root_artifact(
            &crate::root_elf::tests::raw_store_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        assert!(artifact.machine_boot_root_profile().is_ok());
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        // Change only the class byte; every downgraded plan and image remain generically valid.
        let mut protected = 0;
        for index in 0..plan.header().mapping_count {
            if plan.mapping(index as usize).unwrap().security_class
                != shared::memory_security::MemorySecurityClass::SystemSecret
            {
                continue;
            }
            protected += 1;
            let mut downgraded = artifact.clone();
            let offset = shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
                + index as usize * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES;
            downgraded.plan[offset + 3] = 0;
            let valid = RootImagePlanView::parse(downgraded.plan()).unwrap();
            valid
                .validate_image_bytes(valid.header().root_image_bytes_object, downgraded.image())
                .unwrap();
            assert_eq!(
                downgraded.machine_boot_root_profile().unwrap_err(),
                C3SystemRootBuildError::InvalidMachineProfile
            );
        }
        assert_eq!(protected, 4);
    }

    #[test]
    #[ignore = "requires separately built C3/C4 raw-store ELFs via SCRIPTOS_{,C4_}RAW_STORE_ROOT_ELF"]
    fn formal_raw_store_elf_is_classified_and_revalidated() {
        let path = std::env::var("SCRIPTOS_RAW_STORE_ROOT_ELF")
            .expect("SCRIPTOS_RAW_STORE_ROOT_ELF must name the formal raw-store Native ELF");
        let elf = std::fs::read(&path).expect("read SCRIPTOS_RAW_STORE_ROOT_ELF");
        let signing_key = SigningKey::from_bytes(&[0x7d; 32]);
        let mut policy = root_policy();
        policy.root_image_bytes_object = 23;
        policy.stack_bytes = 512 * 1024;
        let artifact = build_raw_store_root_artifact(&elf, policy, root_provenance(&signing_key))
            .expect("build formal raw-store root artifact");
        let profile = artifact
            .machine_boot_root_profile()
            .expect("revalidate formal raw-store root profile");
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        assert!(
            shared::system_boot::raw_store_storage_security_classes_match(
                plan,
                [
                    profile.bulk_buffer_windows[0].owner_mapping_index,
                    profile.bulk_buffer_windows[1].owner_mapping_index,
                ]
            )
        );
        assert_eq!(plan.header().mapping_count, 8);
        assert_eq!(
            (0..plan.header().mapping_count)
                .filter(|index| {
                    plan.mapping(*index as usize).unwrap().security_class
                        == shared::memory_security::MemorySecurityClass::SystemSecret
                })
                .count(),
            4
        );
        println!(
            "formal raw-store ELF={} plan={} image={} package_revision={:02x?}",
            elf.len(),
            artifact.plan().len(),
            artifact.image().len(),
            artifact.package_revision_digest()
        );

        let c4_path = std::env::var("SCRIPTOS_C4_RAW_STORE_ROOT_ELF")
            .expect("SCRIPTOS_C4_RAW_STORE_ROOT_ELF must name the C4 raw-store Native ELF");
        let c4_elf = std::fs::read(c4_path).expect("read SCRIPTOS_C4_RAW_STORE_ROOT_ELF");
        let c4 = build_c4_raw_store_root_artifact(&c4_elf, policy, root_provenance(&signing_key))
            .expect("build formal C4 raw-store root artifact with exact 256-page staging");
        let c4_profile = c4.c4_raw_store_machine_boot_root_profile().unwrap();
        assert_eq!(
            profile.ready_contract_digest,
            raw_store_ready_contract_digest()
        );
        assert_eq!(
            c4_profile.ready_contract_digest,
            c4_raw_store_ready_contract_digest()
        );
        assert_eq!(
            c4_profile.grant_policy_revision,
            profile.grant_policy_revision
        );
        assert_eq!(c4_profile.initial_handles.len(), 5);
        assert_eq!(c4_profile.bulk_buffer_windows.len(), 2);
        assert!(c4.machine_boot_root_profile().is_err());
        assert!(artifact.c4_raw_store_machine_boot_root_profile().is_err());
        assert!(
            build_raw_store_root_artifact(&c4_elf, policy, root_provenance(&signing_key)).is_err()
        );
        assert!(
            build_c4_raw_store_root_artifact(&elf, policy, root_provenance(&signing_key)).is_err()
        );
        let c4_plan = RootImagePlanView::parse(c4.plan()).unwrap();
        assert_eq!(c4_plan.header().mapping_count, 8);
        assert!(
            shared::system_boot::raw_store_storage_security_classes_match(
                c4_plan,
                [
                    c4_profile.bulk_buffer_windows[0].owner_mapping_index,
                    c4_profile.bulk_buffer_windows[1].owner_mapping_index,
                ],
            )
        );
        let mapped_bytes = |view: RootImagePlanView<'_>| {
            (0..view.header().mapping_count)
                .map(|index| view.mapping(index as usize).unwrap().memory_bytes)
                .sum::<u64>()
        };
        println!(
            "formal C4 raw-store ELF={} plan={} image={} mapped_bytes={} C3_mapped_bytes={} staging_pages={} package_revision={:02x?}",
            c4_elf.len(), c4.plan().len(), c4.image().len(), mapped_bytes(c4_plan),
            mapped_bytes(plan), shared::system_boot::C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT,
            c4.package_revision_digest()
        );
        if let Some(path) = std::env::var_os("SCRIPTOS_RAW_STORE_ARTIFACT_DIR") {
            let directory = std::path::Path::new(&path);
            std::fs::create_dir_all(directory).unwrap();
            for (profile, artifact) in [("c3", &artifact), ("c4", &c4)] {
                for (kind, bytes) in [
                    ("plan", artifact.plan()),
                    ("image", artifact.image()),
                    ("context", artifact.execution_context()),
                    ("handles", artifact.initial_handle_plan()),
                    (
                        "provenance",
                        artifact.build_provenance_attestation().as_slice(),
                    ),
                ] {
                    std::fs::write(directory.join(format!("{profile}-raw-store.{kind}")), bytes)
                        .unwrap();
                }
            }
        }
    }

    #[test]
    #[ignore = "requires the generated M1 profile and separately built C3/C4/M1 Native ELFs"]
    fn m1_raw_store_elf_binds_checked_compile_input_and_complete_artifact() {
        use crate::{
            root_elf::RootElfBuildError, system_root_package::SystemRootPackageBuildError,
        };
        use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol};
        use shared::boot_policy::M1RawStorePolicyProfile;

        let compiled = crate::c3_profile::m1_raw_store_test_profile();
        let elf = std::fs::read(std::env::var("SCRIPTOS_M1_RAW_STORE_ROOT_ELF").unwrap()).unwrap();
        let signing_key = SigningKey::from_bytes(&[0x7d; 32]);
        let mut policy = root_policy();
        policy.root_image_bytes_object = 23;
        policy.stack_bytes = 512 * 1024;
        let build = |bytes: &[u8], input| {
            build_m1_raw_store_root_artifact(
                bytes,
                policy,
                root_provenance(&signing_key),
                input,
                None,
            )
        };
        let artifact = build(&elf, compiled).unwrap();
        let profile = artifact
            .m1_raw_store_machine_boot_root_profile(compiled)
            .unwrap();
        assert_eq!(profile.root_role_id, 77);
        assert_eq!(
            profile.direct_dependency_mask,
            (1 << C3_AUDIT_ROOT_INDEX) | (1 << C3_BLOCK_DRIVER_ROOT_INDEX)
        );
        assert_eq!(
            profile.ready_contract_digest,
            shared::system_boot::m1_raw_store_ready_contract_digest(compiled)
        );
        assert_eq!(profile.initial_handles.len(), 5);
        assert_eq!(profile.bulk_buffer_windows.len(), 2);
        assert_eq!(
            profile.grant_policy_revision,
            qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION
        );
        let context = BootExecutionContextPlan::parse(artifact.execution_context()).unwrap();
        assert_eq!(context.root_role_id, compiled.root_role_id());
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        assert_eq!(plan.header().root_image_bytes_object, 23);
        assert_eq!(plan.header().mapping_count, 8);
        assert!(
            shared::system_boot::raw_store_storage_security_classes_match(
                plan,
                [
                    profile.bulk_buffer_windows[0].owner_mapping_index,
                    profile.bulk_buffer_windows[1].owner_mapping_index,
                ]
            )
        );
        let file = object::File::parse(elf.as_slice()).unwrap();
        let address = |name: &str| {
            file.symbols()
                .find(|s| s.name().ok() == Some(name))
                .unwrap()
                .address()
        };
        let start = address("__scriptos_raw_store_staging_start");
        let end = address("__scriptos_raw_store_staging_end");
        assert_eq!(
            end - start,
            u64::from(M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT) * ROOT_PAGE_BYTES
        );
        let scratch = (0..plan.header().mapping_count)
            .map(|i| plan.mapping(i as usize).unwrap())
            .find(|mapping| {
                mapping.relative_offset == address("__scriptos_raw_store_scratch_start")
            })
            .unwrap();
        assert_eq!(scratch.relative_offset + scratch.memory_bytes, end);
        assert!(start > scratch.relative_offset);
        assert_eq!(scratch.source_bytes, 0);
        assert_eq!(
            scratch.security_class,
            shared::memory_security::MemorySecurityClass::SystemSecret
        );
        assert!(artifact.machine_boot_root_profile().is_err());
        assert!(artifact.c4_raw_store_machine_boot_root_profile().is_err());
        assert!(
            build_raw_store_root_artifact(&elf, policy, root_provenance(&signing_key)).is_err()
        );
        assert!(
            build_c4_raw_store_root_artifact(&elf, policy, root_provenance(&signing_key)).is_err()
        );
        for env in [
            "SCRIPTOS_RAW_STORE_ROOT_ELF",
            "SCRIPTOS_C4_RAW_STORE_ROOT_ELF",
        ] {
            let older = std::fs::read(std::env::var(env).unwrap()).unwrap();
            assert!(build(&older, compiled).is_err());
        }
        let rejected = C3SystemRootBuildError::Package(SystemRootPackageBuildError::Root(
            RootElfBuildError::InvalidRawStoreBuildProfile,
        ));
        for roles in [
            [78, 83, 19, 41],
            [77, 84, 19, 41],
            [77, 83, 20, 41],
            [77, 83, 19, 42],
        ] {
            let changed = M1RawStoreRootBuildProfile::new(
                compiled.raw_store(),
                roles[0],
                roles[1],
                roles[2],
                roles[3],
                2,
                11,
            )
            .unwrap();
            assert_eq!(build(&elf, changed).unwrap_err(), rejected);
            assert!(artifact
                .m1_raw_store_machine_boot_root_profile(changed)
                .is_err());
        }
        for index in 0..9 {
            for change_mask in [false, true] {
                let mut rows = compiled.raw_store().bindings();
                if change_mask {
                    rows[index].operation_mask ^= 1;
                } else {
                    rows[index].domain =
                        shared::raw_store::RawStoreDomainId::new(1000 + index as u64).unwrap();
                }
                let changed = M1RawStoreRootBuildProfile::new(
                    M1RawStorePolicyProfile::new(&rows).unwrap(),
                    77,
                    83,
                    19,
                    41,
                    2,
                    11,
                )
                .unwrap();
                assert_eq!(build(&elf, changed).unwrap_err(), rejected);
                assert!(artifact
                    .m1_raw_store_machine_boot_root_profile(changed)
                    .is_err());
            }
        }
        let symbol = file
            .symbols()
            .find(|s| s.name().ok() == Some("__scriptos_m1_raw_store_build_profile"))
            .unwrap();
        let segment = file
            .segments()
            .find(|s| {
                s.data_range(symbol.address(), symbol.size())
                    .unwrap()
                    .is_some()
            })
            .unwrap();
        let metadata_offset =
            (segment.file_range().0 + symbol.address() - segment.address()) as usize;
        for byte in 0..M1RawStoreRootBuildProfile::ELF_METADATA_BYTES {
            let mut changed = elf.clone();
            changed[metadata_offset + byte] ^= 1;
            assert_eq!(
                build(&changed, compiled).unwrap_err(),
                rejected,
                "metadata byte {byte}"
            );
        }
        let shoff = u64::from_le_bytes(elf[40..48].try_into().unwrap()) as usize;
        let section_header = shoff + symbol.section_index().unwrap().0 * 64;
        let flags = u64::from_le_bytes(
            elf[section_header + 8..section_header + 16]
                .try_into()
                .unwrap(),
        );
        for changed_flags in [flags & !2, flags | 1, flags | 4] {
            let mut changed = elf.clone();
            changed[section_header + 8..section_header + 16]
                .copy_from_slice(&changed_flags.to_le_bytes());
            assert_eq!(build(&changed, compiled).unwrap_err(), rejected);
        }
        let mut wrong_abi = elf.clone();
        wrong_abi[7] = 3;
        assert_eq!(
            build(&wrong_abi, compiled).unwrap_err(),
            C3SystemRootBuildError::Package(SystemRootPackageBuildError::Root(
                RootElfBuildError::UnsupportedElfFlags
            ),)
        );
        let table = file
            .section_by_name(".symtab")
            .unwrap()
            .file_range()
            .unwrap()
            .0 as usize;
        let symbol_offset = table + symbol.index().0 * 24;
        let mut size = elf.clone();
        size[symbol_offset + 16..symbol_offset + 24].copy_from_slice(&199u64.to_le_bytes());
        assert_eq!(build(&size, compiled).unwrap_err(), rejected);
        let mut missing = elf.clone();
        missing[symbol_offset..symbol_offset + 4].fill(0);
        assert_eq!(build(&missing, compiled).unwrap_err(), rejected);
        let mut duplicate = elf.clone();
        let other = table + if symbol.index().0 == 1 { 2 } else { 1 } * 24;
        duplicate[other..other + 24].copy_from_slice(&elf[symbol_offset..symbol_offset + 24]);
        assert_eq!(build(&duplicate, compiled).unwrap_err(), rejected);
        let phoff = u64::from_le_bytes(elf[32..40].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes(elf[56..58].try_into().unwrap()) as usize;
        for index in 0..count {
            let header = phoff + index * 56;
            if u32::from_le_bytes(elf[header..header + 4].try_into().unwrap()) == 1
                && u64::from_le_bytes(elf[header + 8..header + 16].try_into().unwrap())
                    == segment.file_range().0
            {
                let mut writable = elf.clone();
                writable[header + 4..header + 8].copy_from_slice(&6u32.to_le_bytes());
                assert_eq!(build(&writable, compiled).unwrap_err(), rejected);
            }
        }
        let package_policy = SystemRootPackagePolicy {
            root_image_bytes_object: 23,
            stack_bytes: policy.stack_bytes,
            entry_contract: RAW_STORE_ENTRY_CONTRACT_ID,
            ready_contract_digest: profile.ready_contract_digest,
            driver_dma_page_count: None,
            raw_store_bulk_buffer_page_count: Some(1),
            raw_store_staging_page_count: M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT,
            audit_spool: false,
        };
        for (ready, pages) in [
            (raw_store_ready_contract_digest(), 576),
            (profile.ready_contract_digest, 256),
        ] {
            let changed = SystemRootPackagePolicy {
                ready_contract_digest: ready,
                raw_store_staging_page_count: pages,
                ..package_policy
            };
            assert_eq!(
                build_m1_raw_store_root_package_artifact(
                    &elf,
                    changed,
                    root_provenance(&signing_key),
                    compiled,
                    None,
                )
                .unwrap_err(),
                SystemRootPackageBuildError::InvalidReadyContract
            );
        }
        let mapped = (0..plan.header().mapping_count)
            .map(|i| plan.mapping(i as usize).unwrap().memory_bytes)
            .sum::<u64>();
        println!("M1 RawStore ELF={} plan={} image={} mapped_bytes={} staging_pages=576 metadata_bytes=216 scratch_bytes={} stack_bytes={} role={} ready={:02x?}",
            elf.len(), artifact.plan().len(), artifact.image().len(), mapped, scratch.memory_bytes,
            policy.stack_bytes, profile.root_role_id, profile.ready_contract_digest);
        if let Some(directory) = std::env::var_os("SCRIPTOS_RAW_STORE_ARTIFACT_DIR") {
            let directory = std::path::Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            for (kind, bytes) in [
                ("plan", artifact.plan()),
                ("image", artifact.image()),
                ("context", artifact.execution_context()),
                ("handles", artifact.initial_handle_plan()),
                (
                    "provenance",
                    artifact.build_provenance_attestation().as_slice(),
                ),
            ] {
                std::fs::write(directory.join(format!("m1-raw-store.{kind}")), bytes).unwrap();
            }
        }
    }

    #[test]
    fn ordinary_root_profile_revalidation_rejects_kind_direction_and_bulk_drift() {
        let signing_key = SigningKey::from_bytes(&[0x7a; 32]);
        let block = build_block_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let mut wrong_direction = block.clone();
        wrong_direction.driver_dma_windows[0].allowed_direction =
            shared::device_gateway::DmaDirection::DeviceWrites;
        assert!(wrong_direction.machine_boot_root_profile().is_err());
        let mut wrong_kind = block.clone();
        wrong_kind.root_role_id = C3_ROOT_ROLE_IDS[C3_RNG_DRIVER_ROOT_INDEX as usize];
        assert!(wrong_kind.machine_boot_root_profile().is_err());
        let mut wrong_ready = block.clone();
        wrong_ready.ready_contract_digest[0] ^= 1;
        assert!(wrong_ready.machine_boot_root_profile().is_err());
        let mut wrong_dependency = block.clone();
        wrong_dependency.direct_dependency_mask = 1 << C3_BLOCK_DRIVER_ROOT_INDEX;
        assert!(wrong_dependency.machine_boot_root_profile().is_err());

        let raw = build_raw_store_root_artifact(
            &crate::root_elf::tests::raw_store_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let mut aliased_bulk = raw.clone();
        aliased_bulk.bulk_buffer_windows[1].owner_mapping_index =
            aliased_bulk.bulk_buffer_windows[0].owner_mapping_index;
        assert!(aliased_bulk.machine_boot_root_profile().is_err());
        for index in 0..2 {
            let mut wrong_bulk_mode = raw.clone();
            wrong_bulk_mode.bulk_buffer_windows[index].mode = MachineBulkBufferMode::ReadBorrowed;
            assert!(wrong_bulk_mode.machine_boot_root_profile().is_err());
        }

        let raw = build_raw_store_root_artifact(
            &crate::root_elf::tests::raw_store_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
        )
        .unwrap();
        let raw_plan = RootImagePlanView::parse(raw.plan()).unwrap();
        let entry_mapping_index = raw_plan.header().entry_mapping_index;
        let stack_mapping_index = raw_plan.header().stack_mapping_index;
        let mut entry_alias = raw.clone();
        entry_alias.bulk_buffer_windows[0].owner_mapping_index = entry_mapping_index;
        assert!(entry_alias.machine_boot_root_profile().is_err());
        let mut stack_alias = raw;
        stack_alias.bulk_buffer_windows[1].owner_mapping_index = stack_mapping_index;
        assert!(stack_alias.machine_boot_root_profile().is_err());
    }

    #[test]
    fn root_artifact_digests_context_plan_image_and_provenance() {
        let signing_key = SigningKey::from_bytes(&[0x76; 32]);
        let artifact =
            build_pm_root_artifact(&fixture_elf(), root_policy(), root_provenance(&signing_key))
                .unwrap();
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let context = BootExecutionContextPlan::parse(artifact.execution_context()).unwrap();
        let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
        assert_eq!(
            plan.header().package_revision_digest,
            artifact.package_revision_digest()
        );
        assert_eq!(
            context.package_revision_digest,
            artifact.package_revision_digest()
        );
        assert_eq!(
            boot_object_digest(BootObjectKind::RootImagePlan, artifact.plan()),
            artifact
                .machine_boot_root_profile()
                .unwrap()
                .root_image_plan_digest
        );
        assert_eq!(
            boot_object_digest(
                BootObjectKind::ExecutionContext,
                artifact.execution_context()
            ),
            artifact
                .machine_boot_root_profile()
                .unwrap()
                .execution_context_digest
        );
        assert_eq!(
            boot_object_digest(
                BootObjectKind::InitialHandlePlan,
                artifact.initial_handle_plan()
            ),
            artifact
                .machine_boot_root_profile()
                .unwrap()
                .initial_handle_plan_digest
        );
        assert_eq!(
            boot_object_digest(BootObjectKind::RootImageBytes, artifact.image()),
            artifact
                .machine_boot_root_profile()
                .unwrap()
                .root_image_bytes_digest
        );
        let provenance =
            BuildProvenanceView::parse(artifact.build_provenance_attestation()).unwrap();
        assert_eq!(
            provenance.payload().package_revision_digest,
            artifact.package_revision_digest()
        );
        assert_eq!(handles.header().entry_count, PM_BOOT_CLOCK_SLOT + 1);
    }

    #[test]
    fn object_index_zero_is_a_valid_root_image_reference() {
        let signing_key = SigningKey::from_bytes(&[0x78; 32]);
        let mut policy = root_policy();
        policy.root_image_bytes_object = 0;
        let artifact = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            policy,
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        assert_eq!(plan.header().root_image_bytes_object, 0);
        plan.validate_image_bytes(0, artifact.image()).unwrap();
        assert!(artifact.machine_boot_root_profile().is_ok());
    }

    #[test]
    fn root_policy_rejects_zero_workspace_stack_and_provenance() {
        let signing_key = SigningKey::from_bytes(&[0x77; 32]);
        let elf = fixture_elf();
        let mut policy = root_policy();
        policy.system_workspace_id = 0;
        assert!(matches!(
            build_pm_root_artifact(&elf, policy, root_provenance(&signing_key)),
            Err(C3SystemRootBuildError::InvalidPolicy)
        ));
        let mut policy = root_policy();
        policy.stack_bytes = 0;
        assert!(matches!(
            build_mm_root_artifact(
                &elf,
                policy,
                root_provenance(&signing_key),
                crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
                &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                None,
            ),
            Err(C3SystemRootBuildError::InvalidPolicy)
        ));
        let mut provenance = root_provenance(&signing_key);
        provenance.source_content_digest = [0; 32];
        assert!(build_pm_root_artifact(&elf, root_policy(), provenance).is_err());
    }

    #[test]
    fn mm_v4_plan_and_machine_policy_are_one_exact_product() {
        let artifact = build_mm_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, 5);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::BootMemoryHandoff,
            BootHandleSourceKind::MemoryControl,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::EndpointProvider,
        ];
        for index in 0..5 {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            assert_eq!(intent.source_kind, expected_kinds[index]);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
            assert_ne!(artifact.machine_handles[index].deadline_window_ticks, 0);
        }

        let process = plan.intent(0).unwrap();
        assert_eq!(process.source_kind, BootHandleSourceKind::ProcessSelf);
        assert_eq!(process.interface_id, PROCESS_SELF_INTERFACE_ID);
        assert_eq!(process.interface_revision, PROCESS_SELF_INTERFACE_REVISION);

        let endpoint = plan.intent(4).unwrap();
        assert_eq!(endpoint.source_kind, BootHandleSourceKind::EndpointProvider);
        assert_eq!(endpoint.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(endpoint.rights, MM_SYSTEM_MEMORY_PROVIDER_RIGHTS);
        assert_eq!(
            endpoint.rights,
            ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE
        );
        assert_eq!(
            endpoint.resource_units,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_QUEUE_UNITS
        );

        for index in 0..3 {
            assert_eq!(
                artifact.machine_handles[index].publication,
                MachineHandlePublicationProfile::None
            );
        }
        let MachineHandlePublicationProfile::MachineFacet(clock) =
            artifact.machine_handles[3].publication
        else {
            panic!("slot 3 must publish the BootMonotonic machine facet");
        };
        assert_eq!(
            clock.operation_set_id,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        );

        let MachineHandlePublicationProfile::Endpoint(profile) =
            artifact.machine_handles[4].publication
        else {
            panic!("slot 4 must publish the SystemMemory Endpoint");
        };
        assert!(invocation_policy_rules_are_canonical(profile.rules));
        assert_eq!(profile.rules.len(), 4);
        assert_eq!(
            profile.rules[0].operation,
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[1].operation,
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
        );
        assert_eq!(
            profile.rules[2].operation,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
        );
        assert_eq!(
            profile.rules[3].operation,
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        );
        for rule in profile.rules {
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.minimum_inline_words, 2);
            assert_eq!(rule.maximum_inline_words, 2);
            assert_eq!(rule.minimum_descriptor_words, 0);
            assert_eq!(rule.maximum_descriptor_words, 0);
            assert_eq!(rule.attachment_count, 0);
            assert_eq!(rule.decision.operation_units, 1);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
        }
    }

    #[test]
    fn machine_policy_rejects_an_unbound_plan_digest() {
        assert!(qemu_virt_m1_c3::mm_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::pm_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::block_driver_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::rng_driver_initial_handle_policies([0; 32]).is_none());
        assert!(qemu_virt_m1_c3::raw_store_initial_handle_policies([0; 32]).is_none());
    }

    #[test]
    fn block_driver_plan_binds_service_device_clock_and_mm_client() {
        let artifact = build_block_driver_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(
            plan.header().entry_count as usize,
            BLOCK_DRIVER_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::BLOCK_DRIVER_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::Device,
            BootHandleSourceKind::EndpointClient,
        ];
        for index in 0..BLOCK_DRIVER_INITIAL_HANDLE_COUNT {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            assert_eq!(intent.source_kind, expected_kinds[index]);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }

        let provider = plan
            .intent(BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_BLOCK_DRIVER_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_SERVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[BLOCK_DRIVER_SERVICE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish SOSBLOCK/v2");
        };
        assert_eq!(endpoint_policy.rules.len(), 4);
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        for (index, rule) in endpoint_policy.rules.iter().enumerate() {
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.decision.operation_units, 1);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
            if index < 2 {
                assert_eq!(rule.minimum_inline_words, 2);
                assert_eq!(rule.maximum_inline_words, 2);
                assert_eq!(rule.minimum_descriptor_words, 1);
                assert_eq!(rule.maximum_descriptor_words, 1);
                assert_eq!(rule.attachment_count, 1);
                assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
                assert!(rule.attachments[0]
                    .transfer_modes
                    .contains(shared::kernel_abi::TransferMode::Borrow));
            } else {
                assert_eq!(rule.minimum_inline_words, 0);
                assert_eq!(rule.maximum_inline_words, 0);
                assert_eq!(rule.attachment_count, 0);
            }
        }
        assert_eq!(
            endpoint_policy.rules[0].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );
        assert_eq!(
            endpoint_policy.rules[1].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[BLOCK_DRIVER_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let device = plan.intent(BLOCK_DRIVER_DEVICE_SLOT as usize).unwrap();
        assert_eq!(
            device.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_DEVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Device(device_policy) =
            artifact.machine_handles[BLOCK_DRIVER_DEVICE_SLOT as usize].publication
        else {
            panic!("slot 3 must publish the boot block Device");
        };
        assert_eq!(
            device_policy.platform_resource_digest,
            qemu_virt_m1_c3::boot_block_resource_digest()
        );
        assert_eq!(
            device_policy.device_class,
            shared::device_gateway::DeviceClass::Block
        );
        assert_eq!(
            device_policy.isolation,
            shared::device_gateway::DmaIsolation::NoIommuBounce
        );

        let memory = plan
            .intent(BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_kind, BootHandleSourceKind::EndpointClient);
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );
        assert_eq!(
            artifact.machine_handles[BLOCK_DRIVER_MEMORY_ENDPOINT_SLOT as usize].publication,
            MachineHandlePublicationProfile::None
        );

        let dma = qemu_virt_m1_c3::block_driver_dma_window_profile(3).unwrap();
        assert_eq!(dma.mapping_index, 3);
        assert_eq!(
            dma.page_count,
            shared::system_boot::BLOCK_DRIVER_DMA_PAGE_COUNT
        );
        assert_eq!(
            dma.profile_key,
            shared::system_boot::BLOCK_DRIVER_DMA_PROFILE_KEY
        );
        assert_eq!(
            dma.kind,
            shared::device_gateway::PinnedDmaKind::DriverPrivateBounce
        );
        assert_eq!(
            dma.allowed_direction,
            shared::device_gateway::DmaDirection::Bidirectional
        );
        assert!(qemu_virt_m1_c3::block_driver_dma_window_profile(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32
        )
        .is_none());
    }

    #[test]
    fn rng_driver_plan_binds_source_device_clock_and_mm_client() {
        let artifact = build_rng_driver_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, 5);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::RNG_DRIVER_GRANT_POLICY_REVISION
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::Device,
            BootHandleSourceKind::EndpointClient,
        ];
        for (index, expected_kind) in expected_kinds.into_iter().enumerate() {
            assert_eq!(plan.intent(index).unwrap().source_kind, expected_kind);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }
        assert_eq!(
            plan.intent(0).unwrap().rights,
            PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
        );

        let provider = plan
            .intent(RNG_DRIVER_SOURCE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_RNG_DRIVER_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::RNG_DRIVER_SOURCE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[RNG_DRIVER_SOURCE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish the entropy-source endpoint");
        };
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        assert_eq!(endpoint_policy.rules.len(), 1);
        let rule = endpoint_policy.rules[0];
        assert_eq!(rule.minimum_inline_words, 0);
        assert_eq!(rule.maximum_inline_words, 0);
        assert_eq!(rule.minimum_descriptor_words, 1);
        assert_eq!(rule.maximum_descriptor_words, 1);
        assert_eq!(rule.attachment_count, 1);
        assert_eq!(rule.attachments[0].kind, HandleType::Buffer);
        assert_eq!(
            rule.attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[RNG_DRIVER_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let MachineHandlePublicationProfile::Device(device_policy) =
            artifact.machine_handles[RNG_DRIVER_DEVICE_SLOT as usize].publication
        else {
            panic!("slot 3 must publish the entropy Device");
        };
        assert_eq!(
            device_policy.platform_resource_digest,
            qemu_virt_m1_c3::rng_resource_digest()
        );
        assert_eq!(
            device_policy.device_class,
            shared::device_gateway::DeviceClass::Entropy
        );
        assert_eq!(device_policy.normal_block_start_lba, 0);
        assert_eq!(device_policy.logical_block_bytes, 0);

        let memory = plan
            .intent(RNG_DRIVER_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );

        let dma = qemu_virt_m1_c3::rng_driver_dma_window_profile(4).unwrap();
        assert_eq!(dma.mapping_index, 4);
        assert_eq!(
            dma.profile_key,
            shared::system_boot::RNG_DRIVER_DMA_PROFILE_KEY
        );
        assert_eq!(
            dma.page_count,
            shared::system_boot::RNG_DRIVER_DMA_PAGE_COUNT
        );
        assert!(qemu_virt_m1_c3::rng_driver_dma_window_profile(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32
        )
        .is_none());
    }

    #[test]
    fn raw_store_plan_binds_provider_block_clock_mm_and_directional_buffers() {
        let artifact = build_raw_store_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(
            plan.header().entry_count as usize,
            RAW_STORE_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION
        );
        let expected_kinds = [
            BootHandleSourceKind::ProcessSelf,
            BootHandleSourceKind::EndpointProvider,
            BootHandleSourceKind::BootMonotonicClock,
            BootHandleSourceKind::EndpointClient,
            BootHandleSourceKind::EndpointClient,
        ];
        for (index, expected_kind) in expected_kinds.into_iter().enumerate() {
            assert_eq!(plan.intent(index).unwrap().source_kind, expected_kind);
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
        }
        assert_eq!(
            plan.intent(0).unwrap().rights,
            RAW_STORE_PROCESS_SELF_RIGHTS
        );

        let provider = plan
            .intent(RAW_STORE_SERVICE_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(provider.source_root_index, C3_RAW_STORE_ROOT_INDEX);
        assert_eq!(
            provider.resource_key,
            qemu_virt_m1_c3::RAW_STORE_SERVICE_RESOURCE_KEY
        );
        let MachineHandlePublicationProfile::Endpoint(endpoint_policy) =
            artifact.machine_handles[RAW_STORE_SERVICE_ENDPOINT_SLOT as usize].publication
        else {
            panic!("slot 1 must publish SOSRAWST/v1");
        };
        assert!(invocation_policy_rules_are_canonical(endpoint_policy.rules));
        assert_eq!(
            endpoint_policy.rules.len(),
            shared::raw_store_service::RAW_STORE_SERVICE_OPERATIONS.len()
        );
        for (rule, operation) in endpoint_policy
            .rules
            .iter()
            .zip(shared::raw_store_service::RAW_STORE_SERVICE_OPERATIONS)
        {
            assert_eq!(rule.operation, operation);
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(rule.call_kind, InvocationCallKind::Own);
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
            assert_eq!(rule.decision.maximum_delegation_depth, 0);
        }
        assert_eq!(endpoint_policy.rules[0].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[1].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[2].attachment_count, 1);
        assert_eq!(endpoint_policy.rules[5].attachment_count, 1);
        // §433: WriteObjectChunk rides the WriteTransferred raw window, so its attachment
        // maximum is the custody-matched Read|Write (a Read-only maximum was rejected by
        // the kernel bulk custody gate with OperationDenied).
        assert_eq!(
            endpoint_policy.rules[5].attachments[0].maximum_rights,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        );
        assert_eq!(endpoint_policy.rules[9].minimum_inline_words, 1);
        assert_eq!(endpoint_policy.rules[9].maximum_inline_words, 1);
        assert_eq!(endpoint_policy.rules[9].minimum_descriptor_words, 4);
        assert_eq!(endpoint_policy.rules[9].maximum_descriptor_words, 4);
        assert_eq!(endpoint_policy.rules[9].attachment_count, 0);

        let MachineHandlePublicationProfile::MachineFacet(_) =
            artifact.machine_handles[RAW_STORE_BOOT_CLOCK_SLOT as usize].publication
        else {
            panic!("slot 2 must publish BootMonotonic");
        };
        let block = plan.intent(RAW_STORE_BLOCK_ENDPOINT_SLOT as usize).unwrap();
        assert_eq!(block.source_root_index, C3_BLOCK_DRIVER_ROOT_INDEX);
        assert_eq!(
            block.resource_key,
            qemu_virt_m1_c3::BLOCK_DRIVER_SERVICE_RESOURCE_KEY
        );
        let memory = plan
            .intent(RAW_STORE_MEMORY_ENDPOINT_SLOT as usize)
            .unwrap();
        assert_eq!(memory.source_root_index, C3_MM_ROOT_INDEX);
        assert_eq!(
            memory.resource_key,
            qemu_virt_m1_c3::MM_SYSTEM_MEMORY_RESOURCE_KEY
        );

        let bulk = qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 4).unwrap();
        assert_eq!(bulk[0].profile_key, RAW_STORE_BLOCK_READ_PROFILE_KEY);
        assert_eq!(bulk[0].owner_mapping_index, 3);
        assert_eq!(bulk[0].endpoint_client_slot, RAW_STORE_BLOCK_ENDPOINT_SLOT);
        assert_eq!(bulk[0].mode, MachineBulkBufferMode::WriteTransferred);
        assert_eq!(bulk[1].profile_key, RAW_STORE_BLOCK_WRITE_PROFILE_KEY);
        assert_eq!(bulk[1].owner_mapping_index, 4);
        assert_eq!(bulk[1].mode, MachineBulkBufferMode::WriteTransferred);
        assert!(qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 3).is_none());
        assert!(qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(
            shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32,
            4,
        )
        .is_none());
    }

    #[test]
    fn pm_plan_has_exact_root_permit_shape_and_clock_policy() {
        let artifact = build_pm_initial_handle_artifact().unwrap();
        let plan = InitialHandlePlanView::parse(&artifact.bytes).unwrap();
        assert_eq!(plan.header().entry_count, PM_BOOT_CLOCK_SLOT + 1);
        assert_eq!(
            plan.header().grant_policy_revision,
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            artifact.object_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &artifact.bytes)
        );
        for index in 0..PM_BOOT_CLOCK_SLOT as usize {
            let intent = plan.intent(index).unwrap();
            assert_eq!(intent.target_slot, index as u32);
            if index == PM_PROCESS_SELF_SLOT as usize {
                assert_eq!(intent.source_kind, BootHandleSourceKind::ProcessSelf);
                assert_eq!(intent.rights, PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER);
                assert_eq!(intent.operation_budget, 1);
            } else {
                assert_eq!(intent.source_kind, BootHandleSourceKind::RootStartPermit);
                assert_eq!(intent.source_root_index, index as u32);
                assert_eq!(intent.resource_key, 0);
                assert_eq!(intent.interface_revision, 0);
                assert_eq!(intent.rights, 0);
                assert_eq!(intent.operation_budget, 0);
                assert_eq!(intent.delegation_depth, 0);
                assert_eq!(intent.resource_units, 0);
                assert_eq!(intent.interface_id, [0, 0]);
            }
            assert_eq!(
                artifact.machine_handles[index].publication,
                MachineHandlePublicationProfile::None
            );
            assert_eq!(artifact.machine_handles[index].handle_index, index as u32);
            assert_eq!(
                artifact.machine_handles[index].initial_handle_plan_digest,
                artifact.object_digest
            );
            assert_ne!(artifact.machine_handles[index].deadline_window_ticks, 0);
        }
        let clock = plan.intent(PM_BOOT_CLOCK_SLOT as usize).unwrap();
        assert_eq!(clock.source_kind, BootHandleSourceKind::BootMonotonicClock);
        assert_eq!(clock.rights, shared::kernel_abi::CLOCK_RIGHT_READ_NOW);
        assert_eq!(clock.operation_budget, 1);
        let clock_policy = artifact.machine_handles[PM_BOOT_CLOCK_SLOT as usize];
        assert_eq!(clock_policy.handle_index, PM_BOOT_CLOCK_SLOT);
        assert_eq!(
            clock_policy.initial_handle_plan_digest,
            artifact.object_digest
        );
        assert_ne!(clock_policy.deadline_window_ticks, 0);
        let MachineHandlePublicationProfile::MachineFacet(clock_facet) = clock_policy.publication
        else {
            panic!("the PM boot clock must publish the canonical machine facet");
        };
        assert_eq!(
            clock_facet.operation_set_id,
            BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID
        );
        assert_eq!(
            clock_facet.facet_policy_id,
            qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID
        );
        assert_eq!(C3_SYSTEM_ROOT_COUNT, PM_BOOT_CLOCK_SLOT);

        let mm_artifact = build_mm_initial_handle_artifact().unwrap();
        assert_ne!(artifact.object_digest, mm_artifact.object_digest);
    }

    #[test]
    fn c4_pm_initial_handles_extend_ten_permits_without_replacing_live_plan() {
        assert_eq!(
            qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS.len(),
            C4_PM_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            &qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS[..PM_BOOT_CLOCK_SLOT as usize],
            &qemu_virt_m1_c3::PM_INITIAL_HANDLE_INTENTS[..PM_BOOT_CLOCK_SLOT as usize]
        );
        for root_index in C3_SYSTEM_ROOT_COUNT..C4_SYSTEM_ROOT_COUNT {
            let intent = qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS[root_index as usize];
            assert_eq!(intent.target_slot, root_index);
            assert_eq!(intent.source_kind, BootHandleSourceKind::RootStartPermit);
            assert_eq!(intent.source_root_index, root_index);
            assert_eq!(intent.rights, 0);
            assert_eq!(intent.interface_id, [0, 0]);
        }
        let clock = qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS[C4_PM_BOOT_CLOCK_SLOT as usize];
        assert_eq!(clock.target_slot, C4_PM_BOOT_CLOCK_SLOT);
        assert_eq!(clock.source_kind, BootHandleSourceKind::BootMonotonicClock);
        assert_eq!(clock.rights, shared::kernel_abi::CLOCK_RIGHT_READ_NOW);
        assert_ne!(C4_PM_BOOT_CLOCK_SLOT, PM_BOOT_CLOCK_SLOT);

        assert!(qemu_virt_m1_c3::c4_pm_initial_handle_policies([0; 32]).is_none());
        let policies = qemu_virt_m1_c3::c4_pm_initial_handle_policies([1; 32]).unwrap();
        assert_eq!(policies.len(), C4_PM_INITIAL_HANDLE_COUNT);
        assert_eq!(
            policies[C4_PM_BOOT_CLOCK_SLOT as usize].handle_index,
            C4_PM_BOOT_CLOCK_SLOT
        );
        assert!(matches!(
            policies[C4_PM_BOOT_CLOCK_SLOT as usize].publication,
            MachineHandlePublicationProfile::MachineFacet(_)
        ));

        let live = build_pm_initial_handle_artifact().unwrap();
        let live_plan = InitialHandlePlanView::parse(&live.bytes).unwrap();
        assert_eq!(live_plan.header().entry_count, PM_BOOT_CLOCK_SLOT + 1);
        assert_eq!(live.machine_handles.len(), PM_BOOT_CLOCK_SLOT as usize + 1);
        assert_eq!(
            live_plan.header().grant_policy_revision,
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION
        );

        assert_eq!(qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION, 3);
        assert_ne!(
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION,
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION
        );
        let c4_bytes = encode_initial_handle_plan(
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION,
            &qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS,
        )
        .unwrap();
        let c4_plan = InitialHandlePlanView::parse(&c4_bytes).unwrap();
        assert_eq!(
            c4_plan.header().entry_count,
            C4_PM_INITIAL_HANDLE_COUNT as u32
        );
        assert_eq!(
            c4_plan.header().grant_policy_revision,
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION
        );
        for index in 0..C4_PM_INITIAL_HANDLE_COUNT {
            assert_eq!(
                c4_plan.intent(index).unwrap(),
                qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS[index]
            );
        }
        let c4_digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &c4_bytes);
        assert_ne!(c4_digest, live.object_digest);
        let same_table_old_revision = encode_initial_handle_plan(
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION,
            &qemu_virt_m1_c3::C4_PM_INITIAL_HANDLE_INTENTS,
        )
        .unwrap();
        assert_ne!(
            c4_digest,
            boot_object_digest(BootObjectKind::InitialHandlePlan, &same_table_old_revision)
        );
        let c4_policies = qemu_virt_m1_c3::c4_pm_initial_handle_policies(c4_digest).unwrap();
        assert_eq!(c4_policies.len(), C4_PM_INITIAL_HANDLE_COUNT);
        assert_eq!(
            c4_policies[C4_PM_BOOT_CLOCK_SLOT as usize].initial_handle_plan_digest,
            c4_digest
        );
    }

    #[test]
    fn c4_pm_root_artifact_encodes_twelve_handles_without_replacing_live_pm() {
        let signing_key = SigningKey::from_bytes(&[0x75; 32]);
        let live =
            build_pm_root_artifact(&fixture_elf(), root_policy(), root_provenance(&signing_key))
                .unwrap();
        let c4 =
            build_c4_pm_root_artifact(&fixture_elf(), root_policy(), root_provenance(&signing_key))
                .unwrap();

        let live_profile = live.machine_boot_root_profile().unwrap();
        assert_eq!(
            live_profile.initial_handles.len(),
            PM_BOOT_CLOCK_SLOT as usize + 1
        );
        assert_eq!(
            live_profile.grant_policy_revision,
            qemu_virt_m1_c3::PM_GRANT_POLICY_REVISION
        );
        assert!(c4.machine_boot_root_profile().is_err());
        assert!(live.c4_pm_machine_boot_root_profile().is_err());

        let c4_profile = c4.c4_pm_machine_boot_root_profile().unwrap();
        assert_eq!(c4_profile.initial_handles.len(), C4_PM_INITIAL_HANDLE_COUNT);
        assert_eq!(
            c4_profile.grant_policy_revision,
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            c4_profile.initial_handle_count,
            C4_PM_INITIAL_HANDLE_COUNT as u32
        );
        assert_eq!(
            c4_profile.ready_contract_digest,
            live_profile.ready_contract_digest
        );
        assert_eq!(c4.package_revision_digest(), live.package_revision_digest());
        assert_ne!(
            c4_profile.initial_handle_plan_digest,
            live_profile.initial_handle_plan_digest
        );
        assert_eq!(
            c4_profile.initial_handles[C4_PM_BOOT_CLOCK_SLOT as usize].handle_index,
            C4_PM_BOOT_CLOCK_SLOT
        );
        assert!(c4_profile.pm_genesis);
    }

    #[test]
    fn m1_pm_artifacts_bind_their_own_roster_and_startup_argument() {
        check_m1_pm_artifacts(&fixture_elf());
    }

    #[test]
    #[ignore = "requires SCRIPTOS_M1_PM_ELF from the pinned RV64 M1 PM build"]
    fn m1_pm_real_elf_builds_both_complete_root_artifacts() {
        let path = std::env::var("SCRIPTOS_M1_PM_ELF").expect("real M1 PM ELF path is required");
        let elf = std::fs::read(path).expect("real M1 PM ELF must be readable");
        check_m1_pm_artifacts(&elf);
    }

    fn check_m1_pm_artifacts(elf: &[u8]) {
        let signing_key = SigningKey::from_bytes(&[0x76; 32]);
        let system =
            build_m1_pm_root_artifact(elf, root_policy(), root_provenance(&signing_key), true)
                .unwrap();
        let normal =
            build_m1_pm_root_artifact(elf, root_policy(), root_provenance(&signing_key), false)
                .unwrap();
        for (artifact, system, count) in [
            (&system, true, shared::boot_policy::M1_SYSTEM_ROOT_COUNT),
            (&normal, false, shared::boot_policy::M1_NORMAL_ROOT_COUNT),
        ] {
            let profile = artifact.m1_pm_machine_boot_root_profile(system).unwrap();
            assert_eq!(profile.initial_handle_count, count + 2);
            assert_eq!(
                profile.grant_policy_revision,
                qemu_virt_m1_c3::M1_PM_GRANT_POLICY_REVISION
            );
            assert_eq!(
                profile.launch_timeout_ticks,
                qemu_virt_m1_c3::M1_PM_LAUNCH_TIMEOUT_TICKS
            );
            assert_eq!(profile.initial_handles[count as usize].handle_index, count);
            let plan = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
            let provider = plan.intent_at_slot(count + 1).unwrap();
            assert_eq!(provider.source_kind, BootHandleSourceKind::EndpointProvider);
            assert_eq!(provider.source_root_index, 0);
            assert_eq!(provider.interface_id, shared::process_service::INTERFACE_ID);
            assert_eq!(
                profile.initial_handles[count as usize + 1].publication,
                MachineHandlePublicationProfile::Endpoint(
                    &qemu_virt_m1_c3::PM_START_ENDPOINT_POLICY
                )
            );
            assert!(artifact.m1_pm_machine_boot_root_profile(!system).is_err());
            assert!(artifact.machine_boot_root_profile().is_err());
            assert!(artifact.c4_pm_machine_boot_root_profile().is_err());
        }
        assert_eq!(
            system.package_revision_digest(),
            normal.package_revision_digest()
        );
        assert_ne!(system.image(), normal.image());
        assert_ne!(system.initial_handle_plan(), normal.initial_handle_plan());

        let mut wrong_argument = system.clone();
        wrong_argument.plan = normal.plan.clone();
        wrong_argument.image = normal.image.clone();
        assert!(wrong_argument
            .m1_pm_machine_boot_root_profile(true)
            .is_err());

        let mut wrong_revision = normal.clone();
        wrong_revision.initial_handle_plan = encode_initial_handle_plan(
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION,
            qemu_virt_m1_c3::m1_pm_initial_handle_intents(false),
        )
        .unwrap();
        let digest = boot_object_digest(
            BootObjectKind::InitialHandlePlan,
            &wrong_revision.initial_handle_plan,
        );
        wrong_revision.machine_handles = m1_pm_machine_handles(digest, false).unwrap();
        assert!(wrong_revision
            .m1_pm_machine_boot_root_profile(false)
            .is_err());

        let mut wrong_deadline = normal.clone();
        wrong_deadline.machine_handles[0].deadline_window_ticks += 1;
        assert!(wrong_deadline
            .m1_pm_machine_boot_root_profile(false)
            .is_err());

        let mut wrong_slot = root_policy();
        wrong_slot.root_image_bytes_object = 7;
        assert_eq!(
            build_m1_pm_root_artifact(elf, wrong_slot, root_provenance(&signing_key), false),
            Err(C3SystemRootBuildError::InvalidPolicy)
        );
    }

    #[test]
    fn m1_mm_artifacts_bind_their_complete_local_client_ready_contract() {
        check_m1_mm_artifacts(&crate::root_elf::tests::mm_fixture_elf());
    }

    #[test]
    #[ignore = "requires SCRIPTOS_M1_MM_ELF from the pinned RV64 M1 MM build"]
    fn m1_mm_real_elf_builds_both_complete_root_artifacts() {
        let path = std::env::var("SCRIPTOS_M1_MM_ELF").expect("real M1 MM ELF path is required");
        check_m1_mm_artifacts(&std::fs::read(path).expect("real M1 MM ELF must be readable"));
    }

    fn check_m1_mm_artifacts(elf: &[u8]) {
        let signing_key = SigningKey::from_bytes(&[0x76; 32]);
        let mut policy = root_policy();
        policy.root_image_bytes_object = 7;
        let system = build_m1_mm_root_artifact(
            elf,
            policy,
            root_provenance(&signing_key),
            true,
            qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        policy.system_workspace_id += 1;
        policy.workspace_generation += 1;
        let normal = build_m1_mm_root_artifact(
            elf,
            policy,
            root_provenance(&signing_key),
            false,
            qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        for (artifact, system) in [(&system, true), (&normal, false)] {
            let profile = artifact.m1_mm_machine_boot_root_profile(system).unwrap();
            assert_eq!(profile.initial_handle_count, 5);
            assert_eq!(
                profile.grant_policy_revision,
                qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION
            );
            assert_eq!(
                profile.ready_contract_digest,
                shared::system_boot::m1_mm_ready_contract_digest(system)
            );
            assert!(profile.memory_handoff_recipient);
            assert!(!profile.pm_genesis);
            assert_eq!(profile.direct_dependency_mask, 1);
            assert!(artifact.m1_mm_machine_boot_root_profile(!system).is_err());
            assert!(artifact.machine_boot_root_profile().is_err());
            assert!(artifact.c4_mm_machine_boot_root_profile().is_err());
        }
        assert_ne!(
            system.package_revision_digest(),
            normal.package_revision_digest()
        );
        assert_eq!(system.initial_handle_plan(), normal.initial_handle_plan());
        let mut wrong_deadline = normal.clone();
        wrong_deadline.machine_handles[4].deadline_window_ticks += 1;
        assert!(wrong_deadline
            .m1_mm_machine_boot_root_profile(false)
            .is_err());
        let source = crate::qemu_virt_m1_c3::m1_system_native_source_selection();
        let source_policy = C3SystemRootBuildPolicy {
            system_workspace_id: source.workspace(),
            workspace_generation: source.workspace_generation(),
            ..policy
        };
        let selected = build_m1_mm_root_artifact(
            elf,
            source_policy,
            root_provenance(&signing_key),
            true,
            qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            Some(source),
        )
        .unwrap();
        let plan = RootImagePlanView::parse(selected.plan()).unwrap();
        let approved = plan
            .validate_image_bytes(7, selected.image())
            .unwrap()
            .mm_boot_provisioning()
            .unwrap();
        assert_eq!(approved.source_selection(), Some(source));
        let mut wrong_scope = source_policy;
        wrong_scope.workspace_generation += 1;
        assert_eq!(
            build_m1_mm_root_artifact(
                elf,
                wrong_scope,
                root_provenance(&signing_key),
                true,
                qemu_virt_m1_c3::bootstrap_catalog_binding(),
                &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                Some(source)
            ),
            Err(C3SystemRootBuildError::InvalidPolicy)
        );
        policy.root_image_bytes_object = 3;
        assert_eq!(
            build_m1_mm_root_artifact(
                elf,
                policy,
                root_provenance(&signing_key),
                false,
                qemu_virt_m1_c3::bootstrap_catalog_binding(),
                &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
                None
            ),
            Err(C3SystemRootBuildError::InvalidPolicy)
        );
    }

    #[test]
    fn c4_mm_root_artifact_binds_v6_ready_without_replacing_live_mm() {
        let signing_key = SigningKey::from_bytes(&[0x76; 32]);
        let live = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let c4 = build_c4_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();

        let live_profile = live.machine_boot_root_profile().unwrap();
        assert_eq!(
            live_profile.ready_contract_digest,
            mm_ready_contract_digest()
        );
        assert_eq!(
            live_profile.grant_policy_revision,
            qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION
        );
        assert_eq!(live_profile.initial_handles.len(), 5);
        assert!(c4.machine_boot_root_profile().is_err());
        assert!(live.c4_mm_machine_boot_root_profile().is_err());
        assert!(c4.c4_pm_machine_boot_root_profile().is_err());

        let c4_profile = c4.c4_mm_machine_boot_root_profile().unwrap();
        assert_eq!(
            c4_profile.ready_contract_digest,
            c4_mm_ready_contract_digest()
        );
        assert_ne!(
            c4_profile.ready_contract_digest,
            live_profile.ready_contract_digest
        );
        assert_eq!(
            c4_profile.grant_policy_revision,
            qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION
        );
        assert_eq!(c4_profile.initial_handles.len(), 5);
        assert_ne!(
            c4_profile.initial_handle_plan_digest,
            live_profile.initial_handle_plan_digest
        );
        assert_ne!(c4.package_revision_digest(), live.package_revision_digest());
        assert!(c4_profile.memory_handoff_recipient);
        assert!(!c4_profile.pm_genesis);
    }

    #[test]
    fn mm_c3_and_c4_initial_facts_are_explicit_and_disjoint() {
        let signing_key = SigningKey::from_bytes(&[0x78; 32]);
        let live = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let c4 = build_c4_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(),
            root_provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let live_view = InitialHandlePlanView::parse(live.initial_handle_plan()).unwrap();
        let c4_view = InitialHandlePlanView::parse(c4.initial_handle_plan()).unwrap();
        let c3 = &qemu_virt_m1_c3::MM_INITIAL_HANDLE_INTENTS;
        let c4 = &qemu_virt_m1_c3::C4_MM_INITIAL_HANDLE_INTENTS;
        assert_eq!(qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION, 4);
        assert_eq!(qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION, 5);
        assert_eq!(
            live_view.header().grant_policy_revision,
            qemu_virt_m1_c3::MM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            c4_view.header().grant_policy_revision,
            qemu_virt_m1_c3::C4_MM_GRANT_POLICY_REVISION
        );
        let c3_self = live_view.intent(MM_PROCESS_SELF_SLOT as usize).unwrap();
        let c4_self = c4_view.intent(MM_PROCESS_SELF_SLOT as usize).unwrap();
        assert_eq!(c3_self, c3[MM_PROCESS_SELF_SLOT as usize]);
        assert_eq!(c4_self, c4[MM_PROCESS_SELF_SLOT as usize]);
        assert_eq!(
            c3_self.operation_budget,
            (shared::kernel_abi::C3_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * 8) as u64
        );
        assert_eq!(
            c4_self.operation_budget,
            (shared::kernel_abi::C4_MEMORY_CONTROL_DESCRIPTOR_MAX_WORDS * 8) as u64
        );
        assert_eq!(
            live_view
                .intent(MM_MEMORY_CONTROL_SLOT as usize)
                .unwrap()
                .interface_id,
            shared::kernel_abi::C3_MEMORY_CONTROL_INTERFACE_ID
        );
        assert_eq!(
            c4_view
                .intent(MM_MEMORY_CONTROL_SLOT as usize)
                .unwrap()
                .interface_id,
            shared::kernel_abi::C4_MEMORY_CONTROL_INTERFACE_ID
        );
        assert_eq!(
            live_view
                .intent(MM_SYSTEM_MEMORY_ENDPOINT_SLOT as usize)
                .unwrap()
                .interface_revision,
            shared::memory_service::C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION
        );
        assert_eq!(
            c4_view
                .intent(MM_SYSTEM_MEMORY_ENDPOINT_SLOT as usize)
                .unwrap()
                .interface_revision,
            shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
        );
        assert_eq!(
            c4_view
                .intent(MM_MEMORY_CONTROL_SLOT as usize)
                .unwrap()
                .operation_budget,
            1 << 26
        );
        let c3_control = live_view.intent(MM_MEMORY_CONTROL_SLOT as usize).unwrap();
        let c4_control = c4_view.intent(MM_MEMORY_CONTROL_SLOT as usize).unwrap();
        assert_eq!(
            (c3_control.interface_revision, c3_control.rights),
            (3, 0x3f)
        );
        assert_eq!(
            (c4_control.interface_revision, c4_control.rights),
            (8, 0x1ff)
        );
    }

    #[test]
    fn c4_raw_store_root_artifact_binds_v5_ready_and_exact_staging() {
        let signing_key = SigningKey::from_bytes(&[0x77; 32]);
        let elf = crate::root_elf::tests::raw_store_fixture_elf();
        let live =
            build_raw_store_root_artifact(&elf, root_policy(), root_provenance(&signing_key))
                .unwrap();
        let c4_elf = crate::root_elf::tests::c4_raw_store_fixture_elf();
        let c4 =
            build_c4_raw_store_root_artifact(&c4_elf, root_policy(), root_provenance(&signing_key))
                .unwrap();
        assert!(build_c4_raw_store_root_artifact(
            &elf,
            root_policy(),
            root_provenance(&signing_key)
        )
        .is_err());
        assert!(build_raw_store_root_artifact(
            &c4_elf,
            root_policy(),
            root_provenance(&signing_key)
        )
        .is_err());

        let live_profile = live.machine_boot_root_profile().unwrap();
        assert_eq!(
            live_profile.ready_contract_digest,
            raw_store_ready_contract_digest()
        );
        assert_eq!(
            live_profile.grant_policy_revision,
            qemu_virt_m1_c3::RAW_STORE_GRANT_POLICY_REVISION
        );
        assert_eq!(live_profile.initial_handles.len(), 5);
        assert_eq!(live_profile.bulk_buffer_windows.len(), 2);
        assert!(c4.machine_boot_root_profile().is_err());
        assert!(live.c4_raw_store_machine_boot_root_profile().is_err());
        assert!(c4.c4_mm_machine_boot_root_profile().is_err());
        assert!(c4.c4_pm_machine_boot_root_profile().is_err());

        let c4_profile = c4.c4_raw_store_machine_boot_root_profile().unwrap();
        let live_plan = InitialHandlePlanView::parse(live.initial_handle_plan()).unwrap();
        let c4_plan = InitialHandlePlanView::parse(c4.initial_handle_plan()).unwrap();
        assert_eq!(
            c4_profile.ready_contract_digest,
            c4_raw_store_ready_contract_digest()
        );
        assert_ne!(
            c4_profile.ready_contract_digest,
            live_profile.ready_contract_digest
        );
        assert_eq!(
            c4_profile.grant_policy_revision,
            live_profile.grant_policy_revision
        );
        assert_eq!(c4_profile.initial_handles.len(), 5);
        for index in 0..RAW_STORE_INITIAL_HANDLE_COUNT {
            let mut expected = live_plan.intent(index).unwrap();
            if index == RAW_STORE_MEMORY_ENDPOINT_SLOT as usize {
                expected.interface_revision =
                    shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
            }
            assert_eq!(c4_plan.intent(index).unwrap(), expected);
        }
        assert_ne!(
            c4_profile.initial_handle_plan_digest,
            live_profile.initial_handle_plan_digest
        );
        assert_eq!(c4_profile.bulk_buffer_windows.len(), 2);
        assert_ne!(c4.package_revision_digest(), live.package_revision_digest());
        assert!(!c4_profile.pm_genesis);
        assert!(!c4_profile.memory_handoff_recipient);
    }
    #[test]
    #[ignore = "requires the actual SYSTEM M1 Audit ELF in SCRIPTOS_M1_SYSTEM_ELF_DIR"]
    fn formal_m1_audit_elf_binds_profile_window_and_local_side() {
        use crate::root_elf::RootElfBuildError;
        use object::{Object, ObjectSegment, ObjectSymbol};
        let directory = std::env::var("SCRIPTOS_M1_SYSTEM_ELF_DIR").unwrap();
        let elf = std::fs::read(std::path::Path::new(&directory).join("audit.elf")).unwrap();
        let compiled = qemu_virt_m1_c3::m1_raw_store_root_profile();
        let signing = SigningKey::from_bytes(&[0x76; 32]);
        let policy = C3SystemRootBuildPolicy {
            root_image_bytes_object: 11,
            ..root_policy()
        };
        let build = |bytes: &[u8]| {
            build_m1_audit_root_artifact(bytes, policy, root_provenance(&signing), compiled)
        };
        let artifact = build(&elf).unwrap();
        let profile = artifact
            .m1_audit_machine_boot_root_profile(compiled)
            .unwrap();
        assert_eq!(
            profile.root_role_id,
            compiled
                .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAudit)
                .unwrap()
                .root_role_id
        );
        assert_eq!(profile.direct_dependency_mask, 1 << C3_MM_ROOT_INDEX);
        assert_eq!(
            profile.initial_handles.len(),
            shared::system_boot::M1_AUDIT_INITIAL_HANDLE_COUNT
        );
        assert_eq!(profile.bulk_buffer_windows.len(), 1);
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let owner_index = profile.bulk_buffer_windows[0].owner_mapping_index;
        let owner = plan.mapping(owner_index as usize).unwrap();
        assert!(mapping_is_exact_zeroed_rw(
            owner,
            u64::from(shared::system_boot::M1_AUDIT_RAW_PAGE_COUNT),
            shared::memory_security::MemorySecurityClass::Ordinary
        ));
        assert!(artifact.machine_boot_root_profile().is_err());
        assert!(build_audit_root_artifact(&elf, policy, root_provenance(&signing)).is_err());
        let mut changed = artifact.clone();
        changed.direct_dependency_mask |= 1 << C3_AUDIT_ROOT_INDEX;
        assert!(changed
            .m1_audit_machine_boot_root_profile(compiled)
            .is_err());
        let mut changed = artifact.clone();
        changed.bulk_buffer_windows[0].endpoint_client_slot =
            shared::system_boot::M1_AUDIT_MEMORY_CLIENT_SLOT;
        assert!(changed
            .m1_audit_machine_boot_root_profile(compiled)
            .is_err());

        let file = object::File::parse(elf.as_slice()).unwrap();
        let metadata = file
            .symbols()
            .find(|symbol| symbol.name().ok() == Some("__scriptos_m1_audit_build_profile"))
            .unwrap();
        let segment = file
            .segments()
            .find(|segment| {
                segment
                    .data_range(metadata.address(), metadata.size())
                    .unwrap()
                    .is_some()
            })
            .unwrap();
        let offset = (segment.file_range().0 + metadata.address() - segment.address()) as usize;
        let rejected = C3SystemRootBuildError::Package(SystemRootPackageBuildError::Root(
            RootElfBuildError::InvalidRawStoreBuildProfile,
        ));
        for byte in 0..M1RawStoreRootBuildProfile::ELF_METADATA_BYTES {
            let mut changed = elf.clone();
            changed[offset + byte] ^= 1;
            assert_eq!(
                build(&changed).unwrap_err(),
                rejected,
                "profile byte {byte}"
            );
        }
        let mut writable = elf.clone();
        let shoff = u64::from_le_bytes(elf[40..48].try_into().unwrap()) as usize;
        let section = shoff + metadata.section_index().unwrap().0 * 64;
        let flags = u64::from_le_bytes(elf[section + 8..section + 16].try_into().unwrap());
        writable[section + 8..section + 16].copy_from_slice(&(flags | 1).to_le_bytes());
        assert_eq!(build(&writable).unwrap_err(), rejected);

        let raw = file
            .symbols()
            .find(|symbol| symbol.name().ok() == Some("__scriptos_m1_audit_raw_start"))
            .unwrap()
            .address();
        let phoff = u64::from_le_bytes(elf[32..40].try_into().unwrap()) as usize;
        let phnum = u16::from_le_bytes(elf[56..58].try_into().unwrap()) as usize;
        let header = (0..phnum)
            .map(|index| phoff + index * 56)
            .find(|offset| {
                u32::from_le_bytes(elf[*offset..*offset + 4].try_into().unwrap()) == 1
                    && u64::from_le_bytes(elf[*offset + 16..*offset + 24].try_into().unwrap())
                        == raw
            })
            .unwrap();
        // Actual compiled window: reject shortened, enlarged, executable, read-only or
        // file-backed variants before approving the exact owner mapping.
        for (field, value, length) in [
            (40, 4096u64, 8usize),
            (
                40,
                shared::system_boot::M1_AUDIT_RAW_WINDOW_BYTES as u64 + 4096,
                8,
            ),
            (4, 7, 4),
            (4, 4, 4),
            (32, 1, 8),
        ] {
            let mut changed = elf.clone();
            changed[header + field..header + field + length]
                .copy_from_slice(&value.to_le_bytes()[..length]);
            assert!(
                build(&changed).is_err(),
                "Raw page field {field} value {value}"
            );
        }
    }
    #[test]
    #[ignore = "requires actual durable Audit ELF in SCRIPTOS_M1_NORMAL_AUDIT_ELF"]
    fn native_m1_audit_same_consumer_has_workspace_bound_raw_domain_and_peer_window() {
        use shared::{
            boot_policy::{M1RawStoreCaller, MachineHandlePublicationProfile},
            kernel_abi::*,
            system_boot as boot,
        };
        let elf = std::fs::read(std::env::var_os("SCRIPTOS_M1_NORMAL_AUDIT_ELF").unwrap()).unwrap();
        let compiled = qemu_virt_m1_c3::m1_raw_store_root_profile();
        let signing = SigningKey::from_bytes(&[0x76; 32]);
        let system_policy = C3SystemRootBuildPolicy {
            root_image_bytes_object: 11,
            ..root_policy()
        };
        let normal_policy = C3SystemRootBuildPolicy {
            system_workspace_id: compiled.normal_workspace_id(),
            ..system_policy
        };
        let system =
            build_m1_audit_root_artifact(&elf, system_policy, root_provenance(&signing), compiled)
                .unwrap();
        let normal =
            build_m1_audit_root_artifact(&elf, normal_policy, root_provenance(&signing), compiled)
                .unwrap();
        let local = system.m1_audit_machine_boot_root_profile(compiled).unwrap();
        let peer = normal.m1_audit_machine_boot_root_profile(compiled).unwrap();
        assert_ne!(local.ready_contract_digest, peer.ready_contract_digest);
        assert_eq!(peer.initial_handles.len(), 5);
        assert_eq!(peer.bulk_buffer_windows.len(), 1);
        assert_eq!(peer.bulk_buffer_windows[0].page_count, 16);
        let system_handles = InitialHandlePlanView::parse(system.initial_handle_plan()).unwrap();
        let normal_handles = InitialHandlePlanView::parse(normal.initial_handle_plan()).unwrap();
        assert_eq!(
            system_handles.intent_at_slot(3).unwrap().source_kind,
            shared::boot_root::BootHandleSourceKind::EndpointClient
        );
        assert_eq!(
            normal_handles.intent_at_slot(3).unwrap().source_kind,
            shared::boot_root::BootHandleSourceKind::M1SystemEndpointClient
        );
        assert_eq!(
            normal_handles.intent_at_slot(4).unwrap().source_root_index,
            boot::C3_MM_ROOT_INDEX
        );
        let mask = shared::raw_store_service::raw_store_boot_operation_mask(
            &boot::M1_AUDIT_RAW_OPERATIONS,
        )
        .unwrap();
        assert_eq!(
            peer.initial_handles[3].publication,
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: mask
            }
        );
        assert!(boot::QEMU_M1_NORMAL_MM_CLIENTS[2].operations.contains(
            &shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        ));
        let origin = ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 5,
            subject_role: 3,
            workspace_id: compiled.normal_workspace_id(),
            package_instance_id: 8,
            issuer_revision: 5,
        };
        let mut request = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION,
            operation: shared::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            inline_count: 0,
            descriptor_word_count: 0,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 1),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin,
            current_sender: origin,
            inline_words: [0; 2],
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        // Provider selection consumes sealed Received origin; fields here are only Host facts.
        assert_eq!(
            compiled.authorize_request(request, 5, system_policy.system_workspace_id),
            Some(
                compiled
                    .boot_binding(M1RawStoreCaller::NormalAudit)
                    .unwrap()
                    .domain
            )
        );
        request.origin.workspace_id = system_policy.system_workspace_id;
        request.current_sender = request.origin;
        assert_eq!(
            compiled.authorize_request(request, 5, system_policy.system_workspace_id),
            Some(
                compiled
                    .boot_binding(M1RawStoreCaller::SystemAudit)
                    .unwrap()
                    .domain
            )
        );
        request.origin.workspace_id = 99;
        request.current_sender = request.origin;
        assert_eq!(
            compiled.authorize_request(request, 5, system_policy.system_workspace_id),
            None
        );
    }
}
