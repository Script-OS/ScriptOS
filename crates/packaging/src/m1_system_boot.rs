//! QEMU M1 SYSTEM artifact production before either kernel ELF exists.
//!
//! Compose the original nine owners from one deployment, RawStore/Catalog input and provenance
//! roster. This produces no manifest, generation, grants or runtime admission. The caller must
//! join explicit memory policy, build both kernels and reconcile the complete approved source.

use crate::{
    assembler_root::{
        build_m1_system_assembler_root_artifact, AssemblerRootArtifact, AssemblerRootBuildPolicy,
    },
    c3_generation::BootBundleAssemblyError,
    c3_system_boot::{
        build_audit_root_artifact, build_c4_block_driver_root_artifact,
        build_c4_rng_driver_root_artifact, build_m1_entropy_root_artifact,
        build_m1_mm_root_artifact, build_m1_pm_root_artifact, build_m1_raw_store_root_artifact,
        C3SystemRootArtifact, C3SystemRootBuildPolicy,
    },
    entropy_root::{EntropyRootArtifact, EntropyRootBuildPolicy},
    package_root::{build_m1_package_root_artifact, PackageRootArtifact, PackageRootBuildPolicy},
    system_root_package::SystemRootBuildProvenance,
};
use shared::{
    boot_policy::{
        BootServiceSetPolicyProfile, M1RawStoreCaller, M1RawStoreRootBuildProfile,
        MachineBootRootProfile, M1_SYSTEM_ROOT_COUNT,
    },
    boot_root::{RootImagePlanView, ROOT_PAGE_BYTES},
    bootstrap_catalog::CatalogBinding,
    build_provenance::{
        verify_build_provenance_attestation, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES,
    },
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
    raw_profile: M1RawStoreRootBuildProfile,
}

/// Produce all SYSTEM artifacts from the same pre-kernel provisioning inputs.
/// Block/RNG reuse the C4 local contract because their actual roles, MM v3 operations, DMA,
/// handles and Ready are identical in M1; this entry fixes their local placement with all others.
pub fn build_m1_system_root_artifacts(
    elfs: [&[u8]; M1_SYSTEM_ROOT_COUNT as usize],
    policies: [C3SystemRootBuildPolicy; M1_SYSTEM_ROOT_COUNT as usize],
    provenance: [SystemRootBuildProvenance<'_>; M1_SYSTEM_ROOT_COUNT as usize],
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    raw_profile: M1RawStoreRootBuildProfile,
) -> Result<M1SystemRootArtifacts, BootBundleAssemblyError> {
    let epoch = provenance[0].trust_policy_epoch;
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
    // The existing M1 MM runtime table and driver clients select these actual QEMU roles.
    // A valid standalone nonordinal RawStore profile is insufficient for this joint producer.
    for (caller, legacy_role_index, operations) in [
        (M1RawStoreCaller::SystemAudit, 2, None),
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
    let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
    let [pm, mm, audit, block, rng, raw, entropy, package, assembler] = provenance;
    let core = [
        build_m1_pm_root_artifact(elfs[0], policies[0], pm, true).map_err(|_| invalid(0))?,
        build_m1_mm_root_artifact(elfs[1], policies[1], mm, true).map_err(|_| invalid(1))?,
        build_audit_root_artifact(elfs[2], policies[2], audit).map_err(|_| invalid(2))?,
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
    let assembler = build_m1_system_assembler_root_artifact(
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
        raw_profile,
    )
    .map_err(|_| invalid(8))?;
    let group = M1SystemRootArtifacts {
        core,
        entropy,
        package,
        assembler,
        raw_profile,
    };
    group.root_profiles()?;
    group.verify_provenance(epoch, provenance_keys)?;
    Ok(group)
}

impl M1SystemRootArtifacts {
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
        self.raw_profile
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
                .machine_boot_root_profile()
                .map_err(|_| invalid(2))?,
            self.core[3]
                .c4_block_driver_machine_boot_root_profile()
                .map_err(|_| invalid(3))?,
            self.core[4]
                .c4_rng_driver_machine_boot_root_profile()
                .map_err(|_| invalid(4))?,
            self.core[5]
                .m1_raw_store_machine_boot_root_profile(self.raw_profile)
                .map_err(|_| invalid(5))?,
            self.entropy
                .m1_machine_boot_root_profile()
                .map_err(|_| invalid(6))?,
            self.package
                .m1_machine_boot_root_profile(self.raw_profile)
                .map_err(|_| invalid(7))?,
            self.assembler
                .m1_system_machine_boot_root_profile(self.raw_profile)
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
