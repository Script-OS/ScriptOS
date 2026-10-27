//! QEMU M1 SYSTEM artifact production before either kernel ELF exists.
//!
//! Compose the original nine owners from one deployment, RawStore/Catalog input and provenance
//! roster and explicit memory policy. This checks necessary startup demand before a kernel build,
//! and produces no manifest, generation, grants or runtime admission. The caller must still close
//! complete resource demand, build both kernels and reconcile the complete approved source.

use crate::{
    assembler_root::{
        build_m1_assembler_root_artifact, AssemblerRootArtifact, AssemblerRootBuildPolicy,
    },
    boot_native_source::CheckedBootNativeSource,
    c3_generation::BootBundleAssemblyError,
    c3_system_boot::{
        build_c4_block_driver_root_artifact, build_c4_rng_driver_root_artifact,
        build_m1_audit_root_artifact, build_m1_entropy_root_artifact, build_m1_mm_root_artifact,
        build_m1_pm_root_artifact, build_m1_raw_store_root_artifact,
        validate_c3_system_root_policy, C3SystemRootArtifact, C3SystemRootBuildPolicy,
    },
    entropy_root::{EntropyRootArtifact, EntropyRootBuildPolicy},
    package_root::{build_m1_package_root_artifact, PackageRootArtifact, PackageRootBuildPolicy},
    system_root_package::SystemRootBuildProvenance,
};
use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1AssemblerRootBuildProfile, M1BootEntryRole, M1RawStoreCaller, M1RawStoreRootBuildProfile,
        M1WorkspaceBootPolicyProfile, MachineBootRootProfile, MachineBulkBufferWindowProfile,
        MachineDriverDmaWindowProfile, MachineInitialHandlePolicy, M1_SYSTEM_ROOT_COUNT,
    },
    boot_root::{RootImagePlanView, ROOT_PAGE_BYTES},
    bootstrap_catalog::CatalogBinding,
    build_provenance::{
        verify_build_provenance_attestation, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES,
    },
    resource_policy::MemoryPageLimits,
    startup_abi::InitialBlueprintSelectionObjectId,
    system_boot::{
        ASSEMBLER_RAW_OPERATIONS, PACKAGE_RAW_READ_OPERATIONS, QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

/// One owned composition of the existing artifact types in canonical SYSTEM order.
/// Root profiles, startup memory demand and Package provisioning facts are parsed and
/// validated exactly once at construction; the public projections serve that cache.
#[derive(Clone, Debug)]
pub struct M1SystemRootArtifacts {
    core: [C3SystemRootArtifact; 6],
    entropy: EntropyRootArtifact,
    package: PackageRootArtifact,
    assembler: AssemblerRootArtifact,
    assembler_profile: M1AssemblerRootBuildProfile,
    ordinary_provider_instances: Option<(u16, u16)>,
    ordinary_uart_target: Option<([u8; 32], u16)>,
    verified: SystemRootVerifiedFacts,
}

/// Verified facts derived once from the exact owned artifacts at construction. The cached
/// root profiles are stored borrow-free; `root_profiles` rebuilds their borrowed views.
#[derive(Clone, Debug)]
struct SystemRootVerifiedFacts {
    roots: [CachedRootProfile; M1_SYSTEM_ROOT_COUNT as usize],
    /// Per-root, role-augmented necessary startup memory demand from the validated plans.
    startup_memory_usage: [MemoryPageLimits; M1_SYSTEM_ROOT_COUNT as usize],
    /// Package startup provisioning facts validated at construction.
    package_trust_epoch: u64,
    package_trust_roster: Vec<u8>,
}

/// One validated root profile with its borrowed declaration tables owned, so the validated
/// facts survive without re-deriving or re-parsing any artifact bytes.
#[derive(Clone, Debug)]
struct CachedRootProfile {
    profile: MachineBootRootProfile<'static>,
    initial_handles: Vec<MachineInitialHandlePolicy>,
    driver_dma_windows: Vec<MachineDriverDmaWindowProfile>,
    bulk_buffer_windows: Vec<MachineBulkBufferWindowProfile>,
}

impl CachedRootProfile {
    fn new(profile: MachineBootRootProfile<'_>) -> Self {
        Self {
            initial_handles: profile.initial_handles.to_vec(),
            driver_dma_windows: profile.driver_dma_windows.to_vec(),
            bulk_buffer_windows: profile.bulk_buffer_windows.to_vec(),
            profile: MachineBootRootProfile {
                initial_handles: &[],
                driver_dma_windows: &[],
                bulk_buffer_windows: &[],
                ..profile
            },
        }
    }

    fn rebuild(&self) -> MachineBootRootProfile<'_> {
        MachineBootRootProfile {
            initial_handles: &self.initial_handles,
            driver_dma_windows: &self.driver_dma_windows,
            bulk_buffer_windows: &self.bulk_buffer_windows,
            ..self.profile
        }
    }
}

/// Produce all SYSTEM artifacts from the same pre-kernel provisioning inputs.
/// Block/RNG reuse the C4 local contract because their actual roles, MM v3 operations, DMA,
/// handles and Ready are identical in M1; this entry fixes their local placement with all others.
/// The optional Selection ObjectId is a locator; the assembler runtime verifies the selected bytes.
pub fn build_m1_system_root_artifacts(
    elfs: [&[u8]; M1_SYSTEM_ROOT_COUNT as usize],
    policies: [C3SystemRootBuildPolicy; M1_SYSTEM_ROOT_COUNT as usize],
    provenance: [SystemRootBuildProvenance<'_>; M1_SYSTEM_ROOT_COUNT as usize],
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    assembler_profile: M1AssemblerRootBuildProfile,
    checked_source: Option<&CheckedBootNativeSource>,
    memory: &BootServiceSetMemoryPolicyProfile<'_>,
    arguments: &[&str],
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
) -> Result<M1SystemRootArtifacts, BootBundleAssemblyError> {
    let epochs: [u64; M1_SYSTEM_ROOT_COUNT as usize] =
        std::array::from_fn(|index| provenance[index].trust_policy_epoch);
    let epoch = epochs[0];
    let raw_profile = assembler_profile.raw_store_profile();
    if !assembler_profile.system() {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    if let Err(root_index) = validate_m1_root_policy_set(&policies, Some(&epochs)) {
        return Err(BootBundleAssemblyError::InvalidArtifact { root_index });
    }
    check_qemu_m1_raw_profile(raw_profile)?;
    let (raw_startup, entropy_startup, ordinary_provider_instances, ordinary_uart_target) =
        ordinary_source_startups(assembler_profile, checked_source)?;
    let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
    let [pm, mm, audit, block, rng, raw, entropy, package, assembler] = provenance;
    let core = [
        build_m1_pm_root_artifact(elfs[0], policies[0], pm, true).map_err(|_| invalid(0))?,
        build_m1_mm_root_artifact(
            elfs[1],
            policies[1],
            mm,
            true,
            catalog,
            provenance_keys,
            assembler_profile.source_selection(),
        )
        .map_err(|_| invalid(1))?,
        build_m1_audit_root_artifact(elfs[2], policies[2], audit, raw_profile)
            .map_err(|_| invalid(2))?,
        build_c4_block_driver_root_artifact(elfs[3], policies[3], block).map_err(|_| invalid(3))?,
        build_c4_rng_driver_root_artifact(elfs[4], policies[4], rng).map_err(|_| invalid(4))?,
        build_m1_raw_store_root_artifact(
            elfs[5],
            policies[5],
            raw,
            raw_profile,
            raw_startup.as_deref(),
        )
        .map_err(|_| invalid(5))?,
    ];
    let p = policies[6];
    let entropy = build_m1_entropy_root_artifact(
        elfs[6],
        EntropyRootBuildPolicy {
            root_image_bytes_object: p.root_image_bytes_object,
            stack_bytes: p.stack_bytes,
            system_workspace_id: p.system_workspace_id,
            workspace_generation: p.workspace_generation,
            identity_policy_revision: p.identity_policy_revision,
            charge_policy_revision: p.charge_policy_revision,
        },
        entropy,
        entropy_startup.as_deref(),
    )
    .map_err(|_| invalid(6))?;
    let p = policies[7];
    let package = build_m1_package_root_artifact(
        elfs[7],
        PackageRootBuildPolicy {
            root_image_bytes_object: p.root_image_bytes_object,
            stack_bytes: p.stack_bytes,
            system_workspace_id: p.system_workspace_id,
            workspace_generation: p.workspace_generation,
            identity_policy_revision: p.identity_policy_revision,
            charge_policy_revision: p.charge_policy_revision,
        },
        package,
        catalog,
        provenance_keys,
        raw_profile,
    )
    .map_err(|_| invalid(7))?;
    let p = policies[8];
    let assembler = build_m1_assembler_root_artifact(
        elfs[8],
        AssemblerRootBuildPolicy {
            root_image_bytes_object: p.root_image_bytes_object,
            stack_bytes: p.stack_bytes,
            system_workspace_id: p.system_workspace_id,
            workspace_generation: p.workspace_generation,
            identity_policy_revision: p.identity_policy_revision,
            charge_policy_revision: p.charge_policy_revision,
        },
        assembler,
        catalog,
        provenance_keys,
        assembler_profile,
        arguments,
        initial_selection,
    )
    .map_err(|_| invalid(8))?;
    let verified = verified_system_root_facts(
        &core,
        &entropy,
        &package,
        &assembler,
        assembler_profile,
        ordinary_provider_instances,
        ordinary_uart_target,
    )?;
    let group = M1SystemRootArtifacts {
        core,
        entropy,
        package,
        assembler,
        assembler_profile,
        ordinary_provider_instances,
        ordinary_uart_target,
        verified,
    };
    group.verify_provenance(epoch, provenance_keys)?;
    group.check_minimum_startup_memory(memory)?;
    Ok(group)
}

/// Validate one M1 root-policy set before any artifact owner runs: canonical local image
/// placement, per-policy base validity, cross-root workspace consistency and a shared nonzero
/// trust-policy epoch. `trust_policy_epochs` carries one epoch per root, or `None` while the
/// checked input carries no provenance. Returns the first invalid root index.
pub(crate) fn validate_m1_root_policy_set(
    policies: &[C3SystemRootBuildPolicy],
    trust_policy_epochs: Option<&[u64]>,
) -> Result<(), usize> {
    for (root_index, policy) in policies.iter().enumerate() {
        let epoch_consistent = match trust_policy_epochs {
            Some(epochs) => epochs[0] != 0 && epochs[root_index] == epochs[0],
            None => true,
        };
        if policy.root_image_bytes_object != root_index as u32 * 4 + 3
            || policy.system_workspace_id != policies[0].system_workspace_id
            || policy.workspace_generation != policies[0].workspace_generation
            || !epoch_consistent
            || validate_c3_system_root_policy(*policy).is_err()
        {
            return Err(root_index);
        }
    }
    Ok(())
}

/// Parse and validate the exact nine local owners once, deriving every fact the public
/// projections serve later. Rejected artifacts never become `M1SystemRootArtifacts`.
#[allow(clippy::too_many_arguments)]
fn verified_system_root_facts(
    core: &[C3SystemRootArtifact; 6],
    entropy: &EntropyRootArtifact,
    package: &PackageRootArtifact,
    assembler: &AssemblerRootArtifact,
    assembler_profile: M1AssemblerRootBuildProfile,
    ordinary_provider_instances: Option<(u16, u16)>,
    ordinary_uart_target: Option<([u8; 32], u16)>,
) -> Result<SystemRootVerifiedFacts, BootBundleAssemblyError> {
    let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
    if package.catalog_binding() != assembler.catalog_binding() {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    let raw_profile = assembler_profile.raw_store_profile();
    let roots = [
        core[0]
            .m1_pm_machine_boot_root_profile(true)
            .map_err(|_| invalid(0))?,
        core[1]
            .m1_mm_machine_boot_root_profile(true)
            .map_err(|_| invalid(1))?,
        core[2]
            .m1_audit_machine_boot_root_profile(raw_profile)
            .map_err(|_| invalid(2))?,
        core[3]
            .c4_block_driver_machine_boot_root_profile()
            .map_err(|_| invalid(3))?,
        core[4]
            .c4_rng_driver_machine_boot_root_profile()
            .map_err(|_| invalid(4))?,
        core[5]
            .m1_raw_store_machine_boot_root_profile(raw_profile)
            .map_err(|_| invalid(5))?,
        entropy
            .m1_machine_boot_root_profile()
            .map_err(|_| invalid(6))?,
        package
            .m1_machine_boot_root_profile(raw_profile)
            .map_err(|_| invalid(7))?,
        assembler
            .m1_machine_boot_root_profile(assembler_profile)
            .map_err(|_| invalid(8))?,
    ];
    check_ordinary_source_startups(
        &core[5],
        entropy,
        assembler_profile,
        ordinary_provider_instances,
        ordinary_uart_target,
    )?;
    let root_objects = root_objects(core, entropy, package, assembler);
    for (root_index, objects) in root_objects.iter().enumerate() {
        let plan = RootImagePlanView::parse(objects[0]).map_err(|_| invalid(root_index))?;
        if plan.header().root_image_bytes_object != root_index as u32 * 4 + 3 {
            return Err(invalid(root_index));
        }
    }
    BootServiceSetPolicyProfile::new(&roots)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let mut startup_memory_usage = [MemoryPageLimits {
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
    }; M1_SYSTEM_ROOT_COUNT as usize];
    for (root_index, objects) in root_objects.iter().enumerate() {
        let plan = RootImagePlanView::parse(objects[0]).map_err(|_| invalid(root_index))?;
        let startup = plan
            .validate_image_bytes(root_index as u32 * 4 + 3, objects[3])
            .map_err(|_| invalid(root_index))?;
        let mut usage = plan.memory_page_usage().map_err(|_| invalid(root_index))?;
        // These are the two typed preparation artifacts in this owner's canonical order.
        // The other seven Entries have no allocation floor in this bounded preflight.
        let role = match root_index {
            7 => Some(M1BootEntryRole::Package),
            8 => Some(M1BootEntryRole::Assembler),
            _ => None,
        };
        if let Some(role) = role {
            usage = crate::m1_boot_source::minimum_startup_memory_usage(true, role, usage, startup)
                .map_err(|_| invalid(root_index))?;
        }
        startup_memory_usage[root_index] = usage;
    }
    let package_startup = RootImagePlanView::parse(package.plan())
        .and_then(|plan| plan.validate_image_bytes(31, package.image()))
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 7 })?;
    let package_provisioning = package_startup
        .package_boot_provisioning()
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 7 })?;
    Ok(SystemRootVerifiedFacts {
        roots: roots.map(CachedRootProfile::new),
        startup_memory_usage,
        package_trust_epoch: package_provisioning.trust_policy_epoch(),
        package_trust_roster: package_provisioning.trust_roster().to_vec(),
    })
}

fn ordinary_source_startups(
    profile: M1AssemblerRootBuildProfile,
    checked_source: Option<&CheckedBootNativeSource>,
) -> Result<
    (
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<(u16, u16)>,
        Option<([u8; 32], u16)>,
    ),
    BootBundleAssemblyError,
> {
    let selection = match (profile.source_selection(), checked_source) {
        (None, None) => return Ok((None, None, None, None)),
        (Some(selection), Some(source)) if source.selection() == selection => selection,
        _ => return Err(BootBundleAssemblyError::InvalidArtifactProfile),
    };
    let identity_instance = checked_source
        .and_then(|source| source.deployment_instance("identity").ok())
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let credential_instance = checked_source
        .and_then(|source| source.deployment_instance("credential").ok())
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let uart_instance = checked_source
        .and_then(|source| source.deployment_instance("uart").ok())
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let source_id = selection.action().source_object_id;
    let identity = shared::caller_source::CallerSource::new(source_id, identity_instance)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let credential = shared::caller_source::CallerSource::new(source_id, credential_instance)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let mut rows = vec![
        shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::SystemIdentity,
            source: identity,
        },
        shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::SystemCredential,
            source: credential,
        },
    ];
    if let Some(source) = shared::caller_source::CallerSource::new(
        crate::qemu_virt_m1_c3::M1_NORMAL_ORDINARY_SOURCE_ID,
        crate::qemu_virt_m1_c3::M1_NORMAL_VFS_INSTANCE,
    ) {
        rows.push(shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::NormalVfs,
            source,
        });
    }
    if let Some(source) = shared::caller_source::CallerSource::new(
        crate::qemu_virt_m1_c3::M1_NORMAL_ORDINARY_SOURCE_ID,
        crate::qemu_virt_m1_c3::M1_NORMAL_ENVIRONMENT_INSTANCE,
    ) {
        rows.push(shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::NormalEnvironment,
            source,
        });
    }
    let mut raw_configuration = [0; shared::raw_store_caller_bindings::MAX_BYTES];
    let raw_bytes = shared::raw_store_caller_bindings::encode(&rows, &mut raw_configuration)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let raw_startup = service_startup(
        shared::system_boot::RAW_STORE_ENTRY_CONTRACT_ID,
        &raw_configuration[..raw_bytes],
    )?;
    let entropy_startup = service_startup(
        shared::system_boot::ENTROPY_ENTRY_CONTRACT_ID,
        &credential.encode(),
    )?;
    Ok((
        Some(raw_startup),
        Some(entropy_startup),
        Some((identity_instance, credential_instance)),
        Some((source_id, uart_instance)),
    ))
}

fn service_startup(
    entry: shared::startup_abi::EntryContractId,
    configuration: &[u8],
) -> Result<Vec<u8>, BootBundleAssemblyError> {
    let mut bytes = vec![0; ROOT_PAGE_BYTES as usize];
    let length = shared::startup_abi::encode_no_environment_service_arguments(
        entry,
        &[],
        configuration,
        &mut bytes,
    )
    .map_err(|_| BootBundleAssemblyError::InvalidArtifactProfile)?;
    bytes.truncate(length);
    Ok(bytes)
}

/// Both joint QEMU producers must use the same actual SYSTEM provider roles and preparation
/// masks. A valid standalone nonordinal profile alone is insufficient for either composition.
pub(crate) fn check_qemu_m1_raw_profile(
    raw_profile: M1RawStoreRootBuildProfile,
) -> Result<(), BootBundleAssemblyError> {
    for (caller, legacy_role_index, operations) in [
        (
            M1RawStoreCaller::SystemAudit,
            2,
            Some(shared::system_boot::M1_AUDIT_RAW_OPERATIONS.as_slice()),
        ),
        (
            M1RawStoreCaller::NormalAudit,
            2,
            Some(shared::system_boot::M1_AUDIT_RAW_OPERATIONS.as_slice()),
        ),
        (
            M1RawStoreCaller::SystemPackage,
            7,
            Some(PACKAGE_RAW_READ_OPERATIONS.as_slice()),
        ),
        (
            M1RawStoreCaller::SystemAssembler,
            10,
            Some(ASSEMBLER_RAW_OPERATIONS.as_slice()),
        ),
    ] {
        let binding = raw_profile.boot_binding(caller).unwrap();
        if binding.root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[legacy_role_index]
            || operations.is_some_and(|ops| {
                Some(binding.operation_mask)
                    != shared::raw_store_service::raw_store_boot_operation_mask(ops)
            })
        {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
    }
    if raw_profile.root_role_id() != QEMU_VIRT_M1_ROOT_ROLE_IDS[5] {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    Ok(())
}

impl M1SystemRootArtifacts {
    /// Reject insufficient caller-supplied memory before compiling either kernel.
    ///
    /// This uses the same necessary Entry demand as the final approved-source encoder, from
    /// the per-root usage validated at construction. It does not certify verifier peaks, MM
    /// import reclamation, physical reserves or ordinary headroom.
    pub fn check_minimum_startup_memory(
        &self,
        memory: &BootServiceSetMemoryPolicyProfile<'_>,
    ) -> Result<MemoryPageLimits, BootBundleAssemblyError> {
        let roots = self.root_profiles()?;
        let set = BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, memory)
            .and_then(|set| M1WorkspaceBootPolicyProfile::check_local_roots(true, set))
            .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
        let memory = set.runtime_memory().unwrap();
        let mut total = MemoryPageLimits {
            virtual_pages: 0,
            preserve_pages: 0,
            resident_pages: 0,
        };
        for (root_index, usage) in self.verified.startup_memory_usage.iter().enumerate() {
            if !usage.fits_within(memory.roots[root_index].limits) {
                return Err(BootBundleAssemblyError::InvalidArtifact { root_index });
            }
            let add = |left: u64, right: u64| {
                left.checked_add(right)
                    .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)
            };
            total.virtual_pages = add(total.virtual_pages, usage.virtual_pages)?;
            total.preserve_pages = add(total.preserve_pages, usage.preserve_pages)?;
            total.resident_pages = add(total.resident_pages, usage.resident_pages)?;
        }
        if !total.fits_within(memory.workspace) {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        Ok(total)
    }

    pub fn core_roots(&self) -> &[C3SystemRootArtifact; 6] {
        &self.core
    }
    pub fn entropy(&self) -> &EntropyRootArtifact {
        &self.entropy
    }
    pub fn package(&self) -> &PackageRootArtifact {
        &self.package
    }
    pub fn assembler(&self) -> &AssemblerRootArtifact {
        &self.assembler
    }
    pub fn raw_profile(&self) -> M1RawStoreRootBuildProfile {
        self.assembler_profile.raw_store_profile()
    }
    pub fn ordinary_bulk_windows(
        &self,
    ) -> Vec<shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile> {
        self.assembler_profile
            .source_selection()
            .map(|selection| selection.ordinary_bulk_windows().collect())
            .unwrap_or_default()
    }
    pub fn ordinary_memory_profiles(
        &self,
    ) -> Vec<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile> {
        self.assembler_profile
            .source_selection()
            .map(|selection| selection.ordinary_memory_profiles().collect())
            .unwrap_or_default()
    }
    pub fn assembler_profile(&self) -> M1AssemblerRootBuildProfile {
        self.assembler_profile
    }

    /// The exact nine local owners as machine boot profiles. Parsing, artifact validation and
    /// the joint profile checks happened once at construction; this rebuilds the borrowed
    /// views from that cache without re-reading any artifact bytes.
    pub fn root_profiles(
        &self,
    ) -> Result<[MachineBootRootProfile<'_>; M1_SYSTEM_ROOT_COUNT as usize], BootBundleAssemblyError>
    {
        Ok(core::array::from_fn(|index| {
            self.verified.roots[index].rebuild()
        }))
    }

    /// The exact Identity deployment already validated against RawStore caller provisioning.
    pub fn ordinary_identity_target(&self) -> Option<([u8; 32], u16)> {
        Some((
            self.assembler_profile
                .source_selection()?
                .action()
                .source_object_id,
            self.ordinary_provider_instances?.0,
        ))
    }

    /// The validated ordinary UART target selected from this checked source deployment.
    pub const fn ordinary_uart_target(&self) -> Option<([u8; 32], u16)> {
        self.ordinary_uart_target
    }

    /// Original plan/context/handles/image object order for canonical local bundle construction.
    pub fn root_objects(&self) -> [[&[u8]; 4]; M1_SYSTEM_ROOT_COUNT as usize] {
        root_objects(&self.core, &self.entropy, &self.package, &self.assembler)
    }
    pub fn provenance_attestations(
        &self,
    ) -> [&[u8; BUILD_PROVENANCE_BYTES]; M1_SYSTEM_ROOT_COUNT as usize] {
        [
            self.core[0].build_provenance_attestation(),
            self.core[1].build_provenance_attestation(),
            self.core[2].build_provenance_attestation(),
            self.core[3].build_provenance_attestation(),
            self.core[4].build_provenance_attestation(),
            self.core[5].build_provenance_attestation(),
            self.entropy.build_provenance_attestation(),
            self.package.build_provenance_attestation(),
            self.assembler.build_provenance_attestation(),
        ]
    }
    /// Check detached records with the caller's independent roster. The final Manifest/source
    /// repeats this check; an artifact's signing key never chooses its own trust approval.
    /// Package provisioning facts come from the construction-time validation.
    pub fn verify_provenance(
        &self,
        epoch: u64,
        keys: &[TrustedProvenanceKey],
    ) -> Result<(), BootBundleAssemblyError> {
        let roots = self.root_profiles()?;
        let roster = self.verified.package_trust_roster.as_slice();
        if self.verified.package_trust_epoch != epoch
            || self.assembler.provenance_trust_epoch() != epoch
            || self.assembler.trust_roster() != roster
            || roster.len() != keys.len() * 64
            || keys
                .windows(2)
                .any(|pair| pair[0].key_id() >= pair[1].key_id())
            || keys
                .iter()
                .zip(roster.chunks_exact(64))
                .any(|(key, row)| row[..32] != key.key_id() || row[32..] != key.public_key())
        {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        for (root_index, (root, bytes)) in roots
            .into_iter()
            .zip(self.provenance_attestations())
            .enumerate()
        {
            verify_build_provenance_attestation(bytes, root.package_revision_digest, epoch, keys)
                .map_err(|error| BootBundleAssemblyError::InvalidProvenance { root_index, error })?;
        }
        Ok(())
    }
}

/// Original plan/context/handles/image object order for canonical local bundle construction.
fn root_objects<'a>(
    core: &'a [C3SystemRootArtifact; 6],
    entropy: &'a EntropyRootArtifact,
    package: &'a PackageRootArtifact,
    assembler: &'a AssemblerRootArtifact,
) -> [[&'a [u8]; 4]; M1_SYSTEM_ROOT_COUNT as usize] {
    let core_root = |index: usize| {
        let a = &core[index];
        [
            a.plan(),
            a.execution_context(),
            a.initial_handle_plan(),
            a.image(),
        ]
    };
    [
        core_root(0),
        core_root(1),
        core_root(2),
        core_root(3),
        core_root(4),
        core_root(5),
        [
            entropy.plan(),
            entropy.execution_context(),
            entropy.initial_handle_plan(),
            entropy.image(),
        ],
        [
            package.plan(),
            package.execution_context(),
            package.initial_handle_plan(),
            package.image(),
        ],
        [
            assembler.plan(),
            assembler.execution_context(),
            assembler.initial_handle_plan(),
            assembler.image(),
        ],
    ]
}

fn check_ordinary_source_startups(
    raw: &C3SystemRootArtifact,
    entropy: &EntropyRootArtifact,
    assembler_profile: M1AssemblerRootBuildProfile,
    ordinary_provider_instances: Option<(u16, u16)>,
    ordinary_uart_target: Option<([u8; 32], u16)>,
) -> Result<(), BootBundleAssemblyError> {
    let raw_plan = RootImagePlanView::parse(raw.plan())
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 5 })?;
    let raw_startup = raw_plan
        .validate_image_bytes(23, raw.image())
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 5 })?;
    let entropy_plan = RootImagePlanView::parse(entropy.plan())
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 6 })?;
    let entropy_startup = entropy_plan
        .validate_image_bytes(27, entropy.image())
        .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 6 })?;
    let Some(selection) = assembler_profile.source_selection() else {
        if ordinary_provider_instances.is_some() || ordinary_uart_target.is_some() {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        if raw_startup.require_absent_provisioning().is_err()
            || entropy_startup.require_absent_provisioning().is_err()
        {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        return Ok(());
    };
    let source_id = selection.action().source_object_id;
    let (identity_instance, credential_instance) =
        ordinary_provider_instances.ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    if ordinary_uart_target.map(|(id, _)| id) != Some(source_id) {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    let expected_identity = shared::caller_source::CallerSource::new(source_id, identity_instance)
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let expected_credential =
        shared::caller_source::CallerSource::new(source_id, credential_instance)
            .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
    let raw_rows = raw_startup
        .service_provisioning()
        .ok()
        .and_then(shared::raw_store_caller_bindings::CallerBindings::parse)
        .map(|bindings| bindings.rows().collect::<Vec<_>>())
        .ok_or(BootBundleAssemblyError::InvalidArtifact { root_index: 5 })?;
    let mut expected_raw_rows = vec![
        shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::SystemIdentity,
            source: expected_identity,
        },
        shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::SystemCredential,
            source: expected_credential,
        },
    ];
    if let Some(source) = shared::caller_source::CallerSource::new(
        crate::qemu_virt_m1_c3::M1_NORMAL_ORDINARY_SOURCE_ID,
        crate::qemu_virt_m1_c3::M1_NORMAL_VFS_INSTANCE,
    ) {
        expected_raw_rows.push(shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::NormalVfs,
            source,
        });
    }
    if let Some(source) = shared::caller_source::CallerSource::new(
        crate::qemu_virt_m1_c3::M1_NORMAL_ORDINARY_SOURCE_ID,
        crate::qemu_virt_m1_c3::M1_NORMAL_ENVIRONMENT_INSTANCE,
    ) {
        expected_raw_rows.push(shared::raw_store_caller_bindings::CallerBinding {
            caller: M1RawStoreCaller::NormalEnvironment,
            source,
        });
    }
    if raw_rows != expected_raw_rows {
        return Err(BootBundleAssemblyError::InvalidArtifact { root_index: 5 });
    }
    let entropy_source = entropy_startup
        .service_provisioning()
        .ok()
        .and_then(shared::caller_source::CallerSource::decode)
        .ok_or(BootBundleAssemblyError::InvalidArtifact { root_index: 6 })?;
    if entropy_source != expected_credential {
        return Err(BootBundleAssemblyError::InvalidArtifact { root_index: 6 });
    }
    Ok(())
}

#[cfg(test)]
#[path = "m1_system_boot_tests.rs"]
mod tests;
