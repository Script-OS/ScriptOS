//! QEMU M1 NORMAL artifact composition before either kernel ELF exists.
//!
//! The existing PM/MM/Audit and Assembler owners are joined with explicit deployment, trust
//! and memory inputs. This produces construction facts, not imports, a manifest or admission.

use crate::{
    assembler_root::{
        build_m1_assembler_root_artifact, AssemblerRootArtifact, AssemblerRootBuildPolicy,
    },
    c3_generation::BootBundleAssemblyError,
    c3_system_boot::{
        build_m1_audit_root_artifact, build_m1_mm_root_artifact, build_m1_pm_root_artifact,
        C3SystemRootArtifact, C3SystemRootBuildPolicy,
    },
    m1_system_boot::check_qemu_m1_raw_profile,
    system_root_package::SystemRootBuildProvenance,
};
use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1AssemblerRootBuildProfile, M1BootEntryRole, M1WorkspaceBootPolicyProfile,
        MachineBootRootProfile, M1_NORMAL_ROOT_COUNT,
    },
    boot_root::{RootImagePlanView, ROOT_PAGE_BYTES},
    bootstrap_catalog::CatalogBinding,
    build_provenance::{
        verify_build_provenance_attestation, TrustedProvenanceKey, BUILD_PROVENANCE_BYTES,
    },
    resource_policy::MemoryPageLimits,
    system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS,
};

/// A composition of four existing artifact owners in canonical NORMAL order.
/// No trust or resource approval is cached; each projection revalidates its original owners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct M1NormalRootArtifacts {
    foundation: [C3SystemRootArtifact; 3],
    assembler: AssemblerRootArtifact,
    assembler_profile: M1AssemblerRootBuildProfile,
}

/// Produce PM/MM/Audit/Assembler from one explicit pre-kernel provisioning input.
/// The final machine producer must join the same SYSTEM providers, Catalog and trust roster,
/// build both kernels, and reconcile the full source. This function creates no runtime grants.
pub fn build_m1_normal_root_artifacts(
    elfs: [&[u8]; M1_NORMAL_ROOT_COUNT as usize],
    policies: [C3SystemRootBuildPolicy; M1_NORMAL_ROOT_COUNT as usize],
    provenance: [SystemRootBuildProvenance<'_>; M1_NORMAL_ROOT_COUNT as usize],
    catalog: CatalogBinding,
    provenance_keys: &[TrustedProvenanceKey],
    assembler_profile: M1AssemblerRootBuildProfile,
    memory: &BootServiceSetMemoryPolicyProfile<'_>,
) -> Result<M1NormalRootArtifacts, BootBundleAssemblyError> {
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
    if assembler_profile.system()
        || assembler_profile.root_role_id() != QEMU_VIRT_M1_ROOT_ROLE_IDS[10]
    {
        return Err(BootBundleAssemblyError::InvalidArtifactProfile);
    }
    check_qemu_m1_raw_profile(assembler_profile.raw_store_profile())?;
    let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
    let [pm, mm, audit, assembler] = provenance;
    let foundation = [
        build_m1_pm_root_artifact(elfs[0], policies[0], pm, false).map_err(|_| invalid(0))?,
        build_m1_mm_root_artifact(
            elfs[1],
            policies[1],
            mm,
            false,
            catalog,
            provenance_keys,
            assembler_profile.source_selection(),
        )
        .map_err(|_| invalid(1))?,
        build_m1_audit_root_artifact(
            elfs[2],
            policies[2],
            audit,
            assembler_profile.raw_store_profile(),
        )
        .map_err(|_| invalid(2))?,
    ];
    let policy = policies[3];
    let assembler = build_m1_assembler_root_artifact(
        elfs[3],
        AssemblerRootBuildPolicy {
            root_image_bytes_object: policy.root_image_bytes_object,
            stack_bytes: policy.stack_bytes,
            system_workspace_id: policy.system_workspace_id,
            workspace_generation: policy.workspace_generation,
            identity_policy_revision: policy.identity_policy_revision,
            charge_policy_revision: policy.charge_policy_revision,
        },
        assembler,
        catalog,
        provenance_keys,
        assembler_profile,
        &[],
        None,
    )
    .map_err(|_| invalid(3))?;
    let group = M1NormalRootArtifacts {
        foundation,
        assembler,
        assembler_profile,
    };
    group.root_profiles()?;
    group.verify_provenance(epoch, provenance_keys)?;
    group.check_minimum_startup_memory(memory)?;
    Ok(group)
}

impl M1NormalRootArtifacts {
    pub fn foundation(&self) -> &[C3SystemRootArtifact; 3] {
        &self.foundation
    }

    pub fn assembler(&self) -> &AssemblerRootArtifact {
        &self.assembler
    }

    pub fn assembler_profile(&self) -> M1AssemblerRootBuildProfile {
        self.assembler_profile
    }

    /// Exact original objects for canonical local bundle construction, not source approval.
    pub fn root_objects(&self) -> [[&[u8]; 4]; M1_NORMAL_ROOT_COUNT as usize] {
        let core = |index: usize| {
            let root = &self.foundation[index];
            [
                root.plan(),
                root.execution_context(),
                root.initial_handle_plan(),
                root.image(),
            ]
        };
        [
            core(0),
            core(1),
            core(2),
            [
                self.assembler.plan(),
                self.assembler.execution_context(),
                self.assembler.initial_handle_plan(),
                self.assembler.image(),
            ],
        ]
    }

    pub fn root_profiles(
        &self,
    ) -> Result<[MachineBootRootProfile<'_>; M1_NORMAL_ROOT_COUNT as usize], BootBundleAssemblyError>
    {
        let invalid = |root_index| BootBundleAssemblyError::InvalidArtifact { root_index };
        let roots = [
            self.foundation[0]
                .m1_pm_machine_boot_root_profile(false)
                .map_err(|_| invalid(0))?,
            self.foundation[1]
                .m1_mm_machine_boot_root_profile(false)
                .map_err(|_| invalid(1))?,
            self.foundation[2]
                .m1_audit_machine_boot_root_profile(self.assembler_profile.raw_store_profile())
                .map_err(|_| invalid(2))?,
            self.assembler
                .m1_machine_boot_root_profile(self.assembler_profile)
                .map_err(|_| invalid(3))?,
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

    pub fn provenance_attestations(
        &self,
    ) -> [&[u8; BUILD_PROVENANCE_BYTES]; M1_NORMAL_ROOT_COUNT as usize] {
        [
            self.foundation[0].build_provenance_attestation(),
            self.foundation[1].build_provenance_attestation(),
            self.foundation[2].build_provenance_attestation(),
            self.assembler.build_provenance_attestation(),
        ]
    }

    /// The caller supplies the independent trust roster; records never choose their own key.
    pub fn verify_provenance(
        &self,
        epoch: u64,
        keys: &[TrustedProvenanceKey],
    ) -> Result<(), BootBundleAssemblyError> {
        let roster = self.assembler.trust_roster();
        if self.assembler.provenance_trust_epoch() != epoch
            || roster.len() != keys.len() * 64
            || keys
                .iter()
                .zip(roster.chunks_exact(64))
                .any(|(key, row)| row[..32] != key.key_id() || row[32..] != key.public_key())
            || keys
                .windows(2)
                .any(|pair| pair[0].key_id() >= pair[1].key_id())
        {
            return Err(BootBundleAssemblyError::InvalidArtifactProfile);
        }
        for (root_index, (root, bytes)) in self
            .root_profiles()?
            .into_iter()
            .zip(self.provenance_attestations())
            .enumerate()
        {
            verify_build_provenance_attestation(bytes, root.package_revision_digest, epoch, keys)
                .map_err(|error| BootBundleAssemblyError::InvalidProvenance { root_index, error })?;
        }
        Ok(())
    }

    /// Necessary Entry demand only; no verifier peak, refund or physical freeze is certified.
    pub fn check_minimum_startup_memory(
        &self,
        memory: &BootServiceSetMemoryPolicyProfile<'_>,
    ) -> Result<MemoryPageLimits, BootBundleAssemblyError> {
        let roots = self.root_profiles()?;
        let set = BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, memory)
            .and_then(|set| M1WorkspaceBootPolicyProfile::check_local_roots(false, set))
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
            let usage = crate::m1_boot_source::minimum_startup_memory_usage(
                false,
                [
                    M1BootEntryRole::ProcessManager,
                    M1BootEntryRole::MemoryManager,
                    M1BootEntryRole::Audit,
                    M1BootEntryRole::Assembler,
                ][root_index],
                plan.memory_page_usage().map_err(|_| invalid())?,
                startup,
            )
            .map_err(|_| invalid())?;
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
}

#[cfg(test)]
#[path = "m1_normal_boot_tests.rs"]
mod tests;
