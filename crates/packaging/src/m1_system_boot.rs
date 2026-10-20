//! QEMU M1 SYSTEM artifact production before either kernel ELF exists.
//!
//! Compose the original nine owners from one deployment, RawStore/Catalog input and provenance
//! roster and explicit memory policy. This checks necessary startup demand before a kernel build,
//! and produces no manifest, generation, grants or runtime admission. The caller must still close
//! complete resource demand, build both kernels and reconcile the complete approved source.

use crate::{
    assembler_root::{
        build_m1_assembler_root_artifact,
        AssemblerRootArtifact, AssemblerRootBuildPolicy,
    },
    c3_generation::BootBundleAssemblyError,
    c3_system_boot::{
        build_c4_block_driver_root_artifact, build_c4_rng_driver_root_artifact,
        build_m1_audit_root_artifact, build_m1_entropy_root_artifact, build_m1_mm_root_artifact,
        build_m1_pm_root_artifact, build_m1_raw_store_root_artifact, C3SystemRootArtifact,
        C3SystemRootBuildPolicy,
    },
    entropy_root::{EntropyRootArtifact, EntropyRootBuildPolicy},
    package_root::{build_m1_package_root_artifact, PackageRootArtifact, PackageRootBuildPolicy},
    system_root_package::SystemRootBuildProvenance,
};
use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1AssemblerRootBuildProfile, M1BootEntryRole, M1RawStoreCaller, M1RawStoreRootBuildProfile,
        M1WorkspaceBootPolicyProfile, MachineBootRootProfile, M1_SYSTEM_ROOT_COUNT,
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
/// No profile or trust approval is cached; all projections revalidate the original owners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct M1SystemRootArtifacts {
    core: [C3SystemRootArtifact; 6],
    entropy: EntropyRootArtifact,
    package: PackageRootArtifact,
    assembler: AssemblerRootArtifact,
    assembler_profile: M1AssemblerRootBuildProfile,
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
    memory: &BootServiceSetMemoryPolicyProfile<'_>,
    arguments: &[&str],
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
) -> Result<M1SystemRootArtifacts, BootBundleAssemblyError> {
    let epoch = provenance[0].trust_policy_epoch;
    let raw_profile = assembler_profile.raw_store_profile();
    if !assembler_profile.system() {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    for (root_index, policy) in policies.iter().enumerate() {
        if policy.root_image_bytes_object != root_index as u32 * 4 + 3
            || policy.stack_bytes < ROOT_PAGE_BYTES
            || policy.stack_bytes % ROOT_PAGE_BYTES != 0
            || policy.system_workspace_id == 0
            || policy.workspace_generation == 0
            || policy.identity_policy_revision == 0
            || policy.charge_policy_revision == 0
            || policy.system_workspace_id != policies[0].system_workspace_id
            || policy.workspace_generation != policies[0].workspace_generation
            || epoch == 0
            || provenance[root_index].trust_policy_epoch != epoch
        {
            return Err(BootBundleAssemblyError::InvalidArtifact { root_index });
        }
    }
    check_qemu_m1_raw_profile(raw_profile)?;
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
        build_m1_raw_store_root_artifact(elfs[5], policies[5], raw, raw_profile)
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
    let group = M1SystemRootArtifacts {
        core,
        entropy,
        package,
        assembler,
        assembler_profile,
    };
    group.root_profiles()?;
    group.verify_provenance(epoch, provenance_keys)?;
    group.check_minimum_startup_memory(memory)?;
    Ok(group)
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
    /// This uses the same necessary Entry demand as the final approved-source encoder. It does
    /// not certify verifier peaks, MM import reclamation, physical reserves or ordinary headroom.
    /// Nothing is cached: final Manifest/source admission repeats its own checks.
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
        for (root_index, objects) in self.root_objects().into_iter().enumerate() {
            let invalid = || BootBundleAssemblyError::InvalidArtifact { root_index };
            let plan = RootImagePlanView::parse(objects[0]).map_err(|_| invalid())?;
            let startup = plan
                .validate_image_bytes(root_index as u32 * 4 + 3, objects[3])
                .map_err(|_| invalid())?;
            let mut usage = plan.memory_page_usage().map_err(|_| invalid())?;
            // These are the two typed preparation artifacts in this owner's canonical order.
            // The other seven Entries have no allocation floor in this bounded preflight.
            let role = match root_index {
                7 => Some(M1BootEntryRole::Package),
                8 => Some(M1BootEntryRole::Assembler),
                _ => None,
            };
            if let Some(role) = role {
                usage =
                    crate::m1_boot_source::minimum_startup_memory_usage(true, role, usage, startup)
                        .map_err(|_| invalid())?;
            }
            if !usage.fits_within(memory.roots[root_index].limits) {
                return Err(invalid());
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
    pub fn assembler_profile(&self) -> M1AssemblerRootBuildProfile {
        self.assembler_profile
    }

    /// Revalidate the exact nine local owners, placements, Catalog and shared deployment.
    /// The caller joins explicit memory with these facts and repeats M1 check_local_roots;
    /// no memory budget, kernel digest or machine approval is inferred here.
    pub fn root_profiles(
        &self,
    ) -> Result<[MachineBootRootProfile<'_>; M1_SYSTEM_ROOT_COUNT as usize], BootBundleAssemblyError>
    {
        let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
        if self.package.catalog_binding() != self.assembler.catalog_binding() {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        let roots = [
            self.core[0]
                .m1_pm_machine_boot_root_profile(true)
                .map_err(|_| invalid(0))?,
            self.core[1]
                .m1_mm_machine_boot_root_profile(true)
                .map_err(|_| invalid(1))?,
            self.core[2]
                .m1_audit_machine_boot_root_profile(self.raw_profile())
                .map_err(|_| invalid(2))?,
            self.core[3]
                .c4_block_driver_machine_boot_root_profile()
                .map_err(|_| invalid(3))?,
            self.core[4]
                .c4_rng_driver_machine_boot_root_profile()
                .map_err(|_| invalid(4))?,
            self.core[5]
                .m1_raw_store_machine_boot_root_profile(self.raw_profile())
                .map_err(|_| invalid(5))?,
            self.entropy
                .m1_machine_boot_root_profile()
                .map_err(|_| invalid(6))?,
            self.package
                .m1_machine_boot_root_profile(self.raw_profile())
                .map_err(|_| invalid(7))?,
            self.assembler
                .m1_machine_boot_root_profile(self.assembler_profile)
                .map_err(|_| invalid(8))?,
        ];
        for (root_index, objects) in self.root_objects().into_iter().enumerate() {
            let plan = RootImagePlanView::parse(objects[0]).map_err(|_| invalid(root_index))?;
            if plan.header().root_image_bytes_object != root_index as u32 * 4 + 3 {
                return Err(invalid(root_index));
            }
        }
        BootServiceSetPolicyProfile::new(&roots)
            .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?;
        Ok(roots)
    }

    /// Original plan/context/handles/image object order for canonical local bundle construction.
    pub fn root_objects(&self) -> [[&[u8]; 4]; M1_SYSTEM_ROOT_COUNT as usize] {
        let core = |index: usize| {
            let a = &self.core[index];
            [
                a.plan(),
                a.execution_context(),
                a.initial_handle_plan(),
                a.image(),
            ]
        };
        [
            core(0),
            core(1),
            core(2),
            core(3),
            core(4),
            core(5),
            [
                self.entropy.plan(),
                self.entropy.execution_context(),
                self.entropy.initial_handle_plan(),
                self.entropy.image(),
            ],
            [
                self.package.plan(),
                self.package.execution_context(),
                self.package.initial_handle_plan(),
                self.package.image(),
            ],
            [
                self.assembler.plan(),
                self.assembler.execution_context(),
                self.assembler.initial_handle_plan(),
                self.assembler.image(),
            ],
        ]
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
    pub fn verify_provenance(
        &self,
        epoch: u64,
        keys: &[TrustedProvenanceKey],
    ) -> Result<(), BootBundleAssemblyError> {
        let roots = self.root_profiles()?;
        let startup = RootImagePlanView::parse(self.package.plan())
            .and_then(|plan| plan.validate_image_bytes(31, self.package.image()))
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 7 })?;
        let package = startup
            .package_boot_provisioning()
            .map_err(|_| BootBundleAssemblyError::InvalidArtifact { root_index: 7 })?;
        let roster = package.trust_roster();
        if package.trust_policy_epoch() != epoch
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

#[cfg(test)]
#[path = "m1_system_boot_tests.rs"]
mod tests;
