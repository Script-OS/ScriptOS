//! Eleven-root BootServiceSet projection and complete generation trust checks.
//!
//! Independent producers and catalog input precede the checked manifest. Assembly must recheck
//! the exact artifacts and their complete provenance roster against that same v5 manifest.

use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile, MachineBootRootProfile,
    },
    boot_root::RootImagePlanView,
    bootstrap_catalog::CatalogBinding,
    build_provenance::{BuildProvenanceError, MAX_TRUSTED_PROVENANCE_KEYS},
    machine_generation::MachineGenerationManifest,
    startup_abi::{STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES},
    system_boot::{
        ASSEMBLER_ROOT_INDEX, C4_DIRECT_DEPENDENCY_MASKS, C4_ROOT_IMAGE_OBJECT_INDICES,
        C4_START_AFTER_EDGE_COUNT, C4_SYSTEM_ROOT_COUNT, PACKAGE_ROOT_INDEX,
        QEMU_VIRT_M1_ROOT_ROLE_IDS,
    },
};

use crate::{
    assembler_root::AssemblerRootArtifact, c3_system_boot::C3SystemRootArtifact,
    credential_root::CredentialRootArtifact, entropy_root::EntropyRootArtifact,
    identity_root::IdentityRootArtifact, package_root::PackageRootArtifact,
};

const C4_ROOT_COUNT: usize = C4_SYSTEM_ROOT_COUNT as usize;

/// Failure while projecting eleven C4 artifacts or joining them to the completed manifest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C4ProfileError {
    InvalidArtifact {
        root_index: usize,
    },
    InvalidRootIdentity {
        root_index: usize,
    },
    InvalidDependencyGraph {
        root_index: usize,
    },
    InvalidCatalogBinding,
    InvalidProfile,
    InvalidManifest,
    ManifestProfileMismatch {
        root_index: usize,
    },
    InvalidProvenancePolicy,
    InvalidProvenance {
        root_index: usize,
        error: BuildProvenanceError,
    },
}

/// Revalidate the canonical C4 root-table order into eleven machine profiles.
///
/// PM/MM/raw must be the eleven-root producers. `catalog` is the independent machine
/// provisioning source; Package and assembler StartupData must match it exactly.
#[allow(clippy::too_many_arguments)]
pub fn c4_root_profiles<'a>(
    pm: &'a C3SystemRootArtifact,
    mm: &'a C3SystemRootArtifact,
    audit: &'a C3SystemRootArtifact,
    block: &'a C3SystemRootArtifact,
    rng: &'a C3SystemRootArtifact,
    raw_store: &'a C3SystemRootArtifact,
    entropy: &'a EntropyRootArtifact,
    package: &'a PackageRootArtifact,
    identity: &'a IdentityRootArtifact,
    credential: &'a CredentialRootArtifact,
    assembler: &'a AssemblerRootArtifact,
    catalog: CatalogBinding,
) -> Result<[MachineBootRootProfile<'a>; C4_ROOT_COUNT], C4ProfileError> {
    if package.catalog_binding() != catalog || assembler.catalog_binding() != catalog {
        return Err(C4ProfileError::InvalidCatalogBinding);
    }

    let profiles = [
        pm.c4_pm_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 0 })?,
        mm.c4_mm_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 1 })?,
        audit
            .machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 2 })?,
        block
            .c4_block_driver_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 3 })?,
        rng.c4_rng_driver_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 4 })?,
        raw_store
            .c4_raw_store_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 5 })?,
        entropy
            .c4_machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 6 })?,
        package
            .machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 7 })?,
        identity
            .machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 8 })?,
        credential
            .machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 9 })?,
        assembler
            .machine_boot_root_profile()
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index: 10 })?,
    ];

    let plans = [
        pm.plan(),
        mm.plan(),
        audit.plan(),
        block.plan(),
        rng.plan(),
        raw_store.plan(),
        entropy.plan(),
        package.plan(),
        identity.plan(),
        credential.plan(),
        assembler.plan(),
    ];
    for (root_index, bytes) in plans.into_iter().enumerate() {
        let plan = RootImagePlanView::parse(bytes)
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index })?;
        if plan.header().root_image_bytes_object != C4_ROOT_IMAGE_OBJECT_INDICES[root_index] {
            return Err(C4ProfileError::InvalidArtifact { root_index });
        }
    }

    validate_c4_roster(&profiles)?;
    BootServiceSetPolicyProfile::new(&profiles).ok_or(C4ProfileError::InvalidProfile)?;
    Ok(profiles)
}

/// Join artifact-derived root facts with the explicit memory component from the same machine
/// construction source. No default page budget is inferred from artifacts, IPC limits or DTB.
/// The complete policy is required by the C4 machine digest; resource admission still has to
/// prove boot usage, protected reserves and physical capacity against the actual inventory.
pub fn c4_boot_service_set_policy<'a>(
    roots: &'a [MachineBootRootProfile<'a>; C4_ROOT_COUNT],
    memory: &'a BootServiceSetMemoryPolicyProfile<'a>,
) -> Result<BootServiceSetPolicyProfile<'a>, C4ProfileError> {
    validate_c4_roster(roots)?;
    BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory)
        .ok_or(C4ProfileError::InvalidProfile)
}

/// Join all original C4 artifacts and their provisioning to the completed machine manifest.
///
/// Artifacts precede the manifest in the build graph. Re-read their original StartupData here,
/// after the manifest has selected its sole provenance policy; neither a cached selector nor an
/// artifact's own signing key chooses the trust roster. Every exact root profile and attestation
/// must match that same manifest before its digest is returned. Physical capacity, kernel/bundle
/// assembly and runtime publication remain separate admission gates.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub fn c4_machine_policy_digest(
    manifest: MachineGenerationManifest<'_, '_>,
    pm: &C3SystemRootArtifact,
    mm: &C3SystemRootArtifact,
    audit: &C3SystemRootArtifact,
    block: &C3SystemRootArtifact,
    rng: &C3SystemRootArtifact,
    raw_store: &C3SystemRootArtifact,
    entropy: &EntropyRootArtifact,
    package: &PackageRootArtifact,
    identity: &IdentityRootArtifact,
    credential: &CredentialRootArtifact,
    assembler: &AssemblerRootArtifact,
    catalog: CatalogBinding,
) -> Result<[u8; 32], C4ProfileError> {
    validate_c4_generation_inputs(
        manifest, pm, mm, audit, block, rng, raw_store, entropy, package, identity, credential,
        assembler, catalog,
    )
    .map(|(digest, _)| digest)
}

// The assembler retains these already verified signing-role facts in its original opaque
// output. The public projection and assembly therefore consume the same complete trust gate.
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_c4_generation_inputs(
    manifest: MachineGenerationManifest<'_, '_>,
    pm: &C3SystemRootArtifact,
    mm: &C3SystemRootArtifact,
    audit: &C3SystemRootArtifact,
    block: &C3SystemRootArtifact,
    rng: &C3SystemRootArtifact,
    raw_store: &C3SystemRootArtifact,
    entropy: &EntropyRootArtifact,
    package: &PackageRootArtifact,
    identity: &IdentityRootArtifact,
    credential: &CredentialRootArtifact,
    assembler: &AssemblerRootArtifact,
    catalog: CatalogBinding,
) -> Result<([u8; 32], [[u8; 32]; C4_ROOT_COUNT]), C4ProfileError> {
    manifest
        .validate()
        .map_err(|_| C4ProfileError::InvalidManifest)?;
    if manifest.bootstrap_catalog_binding() != catalog {
        return Err(C4ProfileError::InvalidCatalogBinding);
    }
    let manifest_profile = manifest
        .boot_service_set_policy()
        .ok_or(C4ProfileError::InvalidProfile)?;
    if manifest_profile.runtime_memory().is_none() {
        return Err(C4ProfileError::InvalidProfile);
    }
    let roots: &[MachineBootRootProfile<'_>; C4_ROOT_COUNT] =
        manifest_profile
            .roots()
            .try_into()
            .map_err(|_| C4ProfileError::InvalidProfile)?;
    validate_c4_roster(roots)?;
    let profiles = c4_root_profiles(
        pm, mm, audit, block, rng, raw_store, entropy, package, identity, credential, assembler,
        catalog,
    )?;
    for (root_index, profile) in profiles.iter().copied().enumerate() {
        if !crate::c3_generation::root_profiles_equal(roots[root_index], profile) {
            return Err(C4ProfileError::ManifestProfileMismatch { root_index });
        }
    }
    let startup = |root_index: usize, plan, image| {
        RootImagePlanView::parse(plan)
            .and_then(|plan| {
                plan.validate_image_bytes(C4_ROOT_IMAGE_OBJECT_INDICES[root_index], image)
            })
            .map_err(|_| C4ProfileError::InvalidArtifact { root_index })
    };
    let package_startup = startup(PACKAGE_ROOT_INDEX, package.plan(), package.image())?;
    let package_input = package_startup.package_boot_provisioning().map_err(|_| {
        C4ProfileError::InvalidArtifact {
            root_index: PACKAGE_ROOT_INDEX,
        }
    })?;
    let assembler_startup = startup(ASSEMBLER_ROOT_INDEX, assembler.plan(), assembler.image())?;
    let assembler_input = assembler_startup
        .assembler_boot_provisioning()
        .map_err(|_| C4ProfileError::InvalidArtifact {
            root_index: ASSEMBLER_ROOT_INDEX,
        })?;
    if package_input.binding() != catalog || assembler_input.binding() != catalog {
        return Err(C4ProfileError::InvalidCatalogBinding);
    }
    let policy = manifest.provenance_policy();
    let mut expected = [0; STARTUP_PROVENANCE_TRUST_HEADER_BYTES
        + MAX_TRUSTED_PROVENANCE_KEYS * STARTUP_PROVENANCE_TRUST_KEY_BYTES];
    let len = policy
        .write_preimage_component(&mut expected)
        .map_err(|_| C4ProfileError::InvalidProvenancePolicy)?;
    for input in [package_input, assembler_input.package_inputs()] {
        if input.trust_policy_epoch() != policy.epoch()
            || input.trust_roster() != &expected[STARTUP_PROVENANCE_TRUST_HEADER_BYTES..len]
        {
            return Err(C4ProfileError::InvalidProvenancePolicy);
        }
    }
    let attestations = [
        pm.build_provenance_attestation(),
        mm.build_provenance_attestation(),
        audit.build_provenance_attestation(),
        block.build_provenance_attestation(),
        rng.build_provenance_attestation(),
        raw_store.build_provenance_attestation(),
        entropy.build_provenance_attestation(),
        package.build_provenance_attestation(),
        identity.build_provenance_attestation(),
        credential.build_provenance_attestation(),
        assembler.build_provenance_attestation(),
    ];
    let mut signing_key_ids = [[0; 32]; C4_ROOT_COUNT];
    for (root_index, (attestation, profile)) in attestations.into_iter().zip(profiles).enumerate() {
        signing_key_ids[root_index] = policy
            .verify(attestation, profile.package_revision_digest)
            .map_err(|error| C4ProfileError::InvalidProvenance { root_index, error })?
            .signing_key_id();
    }
    let digest = manifest.policy_digest();
    Ok((digest, signing_key_ids))
}

fn validate_c4_roster(
    profiles: &[MachineBootRootProfile<'_>; C4_ROOT_COUNT],
) -> Result<(), C4ProfileError> {
    let mut edge_count = 0u32;
    for (index, profile) in profiles.iter().copied().enumerate() {
        if profile.root_role_id != QEMU_VIRT_M1_ROOT_ROLE_IDS[index]
            || (index == 0) != profile.pm_genesis
            || (index == 1) != profile.memory_handoff_recipient
        {
            return Err(C4ProfileError::InvalidRootIdentity { root_index: index });
        }
        if profile.direct_dependency_mask != C4_DIRECT_DEPENDENCY_MASKS[index] {
            return Err(C4ProfileError::InvalidDependencyGraph { root_index: index });
        }
        edge_count += u32::from(profile.direct_dependency_mask.count_ones());
    }
    if edge_count as usize != C4_START_AFTER_EDGE_COUNT {
        return Err(C4ProfileError::InvalidProfile);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use shared::{
        boot_policy::{
            BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
            MachineBootRootMemoryPolicy, MachineHandlePublicationProfile,
        },
        boot_root::{BootHandleSourceKind, InitialHandlePlanView},
        build_provenance::{
            TrustedProvenanceKey, MAX_TRUSTED_PROVENANCE_KEYS as MAX_PROVENANCE_KEYS,
        },
        machine_generation::MachineGenerationManifest,
        system_boot::{
            c4_block_driver_ready_contract_digest, c4_entropy_ready_contract_digest,
            c4_mm_ready_contract_digest, c4_raw_store_ready_contract_digest,
            c4_rng_driver_ready_contract_digest, C4_FLATTENED_START_AFTER, C4_PM_BOOT_CLOCK_SLOT,
            C4_PM_INITIAL_HANDLE_COUNT,
        },
    };

    use crate::{
        assembler_root::{build_assembler_root_artifact, AssemblerRootBuildPolicy},
        c3_system_boot::{
            build_audit_root_artifact, build_block_driver_root_artifact,
            build_c4_block_driver_root_artifact, build_c4_entropy_root_artifact,
            build_c4_mm_root_artifact, build_c4_pm_root_artifact, build_c4_raw_store_root_artifact,
            build_c4_rng_driver_root_artifact, build_pm_root_artifact,
            build_rng_driver_root_artifact, C3SystemRootBuildPolicy,
        },
        credential_root::{build_credential_root_artifact, CredentialRootBuildPolicy},
        entropy_root::EntropyRootBuildPolicy,
        identity_root::{build_identity_root_artifact, IdentityRootBuildPolicy},
        package_root::{build_package_root_artifact, PackageRootBuildPolicy},
        qemu_virt_m1_c3,
        system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
    };

    fn catalog() -> CatalogBinding {
        CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
    }

    fn c3_policy(root_image_bytes_object: u32) -> C3SystemRootBuildPolicy {
        C3SystemRootBuildPolicy {
            root_image_bytes_object,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        }
    }

    fn provenance<'a>(signing_key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x71; 32],
            source_content_digest: [0x72; 32],
            native_build: NativeBuildContract {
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

    fn keys(signing_key: &SigningKey) -> [TrustedProvenanceKey; 1] {
        [TrustedProvenanceKey::from_public_key(signing_key.verifying_key().to_bytes()).unwrap()]
    }

    struct Artifacts {
        pm: C3SystemRootArtifact,
        mm: C3SystemRootArtifact,
        audit: C3SystemRootArtifact,
        block: C3SystemRootArtifact,
        rng: C3SystemRootArtifact,
        raw_store: C3SystemRootArtifact,
        entropy: EntropyRootArtifact,
        package: PackageRootArtifact,
        identity: IdentityRootArtifact,
        credential: CredentialRootArtifact,
        assembler: AssemblerRootArtifact,
    }

    fn artifacts() -> Artifacts {
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let catalog = catalog();
        Artifacts {
            pm: build_c4_pm_root_artifact(
                &crate::root_elf::tests::fixture_elf(),
                c3_policy(3),
                provenance(&signing_key),
            )
            .unwrap(),
            mm: build_c4_mm_root_artifact(
                &crate::root_elf::tests::mm_fixture_elf(),
                c3_policy(7),
                provenance(&signing_key),
                catalog,
                &keys(&signing_key),
                None,
            )
            .unwrap(),
            audit: build_audit_root_artifact(
                &crate::root_elf::tests::audit_fixture_elf(),
                c3_policy(11),
                provenance(&signing_key),
            )
            .unwrap(),
            block: build_c4_block_driver_root_artifact(
                &crate::root_elf::tests::driver_fixture_elf(),
                c3_policy(15),
                provenance(&signing_key),
            )
            .unwrap(),
            rng: build_c4_rng_driver_root_artifact(
                &crate::root_elf::tests::driver_fixture_elf(),
                c3_policy(19),
                provenance(&signing_key),
            )
            .unwrap(),
            raw_store: build_c4_raw_store_root_artifact(
                &crate::root_elf::tests::c4_raw_store_fixture_elf(),
                c3_policy(23),
                provenance(&signing_key),
            )
            .unwrap(),
            entropy: build_c4_entropy_root_artifact(
                &crate::root_elf::tests::entropy_fixture_elf(),
                EntropyRootBuildPolicy {
                    root_image_bytes_object: 27,
                    stack_bytes: 64 * 1024,
                    system_workspace_id: 9,
                    workspace_generation: 7,
                    identity_policy_revision: 2,
                    charge_policy_revision: 3,
                },
                provenance(&signing_key),
            )
            .unwrap(),
            package: build_package_root_artifact(
                &crate::root_elf::tests::package_fixture_elf(),
                PackageRootBuildPolicy {
                    root_image_bytes_object: 31,
                    stack_bytes: 256 * 1024,
                    system_workspace_id: 9,
                    workspace_generation: 7,
                    identity_policy_revision: 2,
                    charge_policy_revision: 3,
                },
                provenance(&signing_key),
                catalog,
                &keys(&signing_key),
            )
            .unwrap(),
            identity: build_identity_root_artifact(
                &crate::root_elf::tests::identity_fixture_elf(),
                IdentityRootBuildPolicy {
                    root_image_bytes_object: 35,
                    stack_bytes: 256 * 1024,
                    system_workspace_id: 9,
                    workspace_generation: 7,
                    identity_policy_revision: 2,
                    charge_policy_revision: 3,
                },
                provenance(&signing_key),
            )
            .unwrap(),
            credential: build_credential_root_artifact(
                &crate::root_elf::tests::credential_fixture_elf(),
                CredentialRootBuildPolicy {
                    root_image_bytes_object: 39,
                    stack_bytes: 256 * 1024,
                    system_workspace_id: 9,
                    workspace_generation: 7,
                    identity_policy_revision: 2,
                    charge_policy_revision: 3,
                },
                provenance(&signing_key),
            )
            .unwrap(),
            assembler: build_assembler_root_artifact(
                &crate::root_elf::tests::assembler_fixture_elf(),
                AssemblerRootBuildPolicy {
                    root_image_bytes_object: 43,
                    stack_bytes: 256 * 1024,
                    system_workspace_id: 9,
                    workspace_generation: 7,
                    identity_policy_revision: 2,
                    charge_policy_revision: 3,
                },
                provenance(&signing_key),
                catalog,
                &keys(&signing_key),
            )
            .unwrap(),
        }
    }

    fn profiles_of(artifacts: &Artifacts) -> [MachineBootRootProfile<'_>; C4_ROOT_COUNT] {
        c4_root_profiles(
            &artifacts.pm,
            &artifacts.mm,
            &artifacts.audit,
            &artifacts.block,
            &artifacts.rng,
            &artifacts.raw_store,
            &artifacts.entropy,
            &artifacts.package,
            &artifacts.identity,
            &artifacts.credential,
            &artifacts.assembler,
            catalog(),
        )
        .unwrap()
    }

    fn package_with_roster(
        signing_key: &SigningKey,
        trust_roster: &[TrustedProvenanceKey],
        charge_policy_revision: u32,
    ) -> PackageRootArtifact {
        build_package_root_artifact(
            &crate::root_elf::tests::package_fixture_elf(),
            PackageRootBuildPolicy {
                root_image_bytes_object: 31,
                stack_bytes: 256 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision,
            },
            provenance(signing_key),
            catalog(),
            trust_roster,
        )
        .unwrap()
    }

    fn max_provenance_roster() -> [TrustedProvenanceKey; MAX_PROVENANCE_KEYS] {
        let mut roster = core::array::from_fn(|index| {
            let seed = 0x92u8 + index as u8;
            let signing_key = SigningKey::from_bytes(&[seed; 32]);
            TrustedProvenanceKey::from_public_key(signing_key.verifying_key().to_bytes()).unwrap()
        });
        roster.sort_unstable_by_key(|key| key.key_id());
        roster
    }

    fn with_manifest<R>(
        artifacts: &Artifacts,
        provenance_epoch: u64,
        provenance_keys: &[TrustedProvenanceKey],
        block_resource_digest: [u8; 32],
        test: impl for<'keys, 'roots> FnOnce(MachineGenerationManifest<'keys, 'roots>) -> R,
    ) -> R {
        let profiles = profiles_of(artifacts);
        let child = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let root_memory = profiles.map(|root| MachineBootRootMemoryPolicy {
            root_role_id: root.root_role_id,
            limits: child,
        });
        let memory = BootServiceSetMemoryPolicyProfile {
            workspace: child,
            reserves: shared::boot_policy::MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 512,
                reclaim_pages: 512,
            },
            roots: &root_memory,
        };
        let set = c4_boot_service_set_policy(&profiles, &memory).unwrap();
        let manifest = MachineGenerationManifest::new(
            qemu_virt_m1_c3::MACHINE_POLICY_EPOCH,
            qemu_virt_m1_c3::BOOT_BLOCK_RESOURCE,
            block_resource_digest,
            qemu_virt_m1_c3::LOGICAL_BLOCK_BYTES,
            qemu_virt_m1_c3::CONTROL_PAGES,
            qemu_virt_m1_c3::BOOT_SLOTS,
            qemu_virt_m1_c3::KERNEL_BOOTSTRAP_PROFILE,
            qemu_virt_m1_c3::KERNEL_DEVICE_APERTURE,
            qemu_virt_m1_c3::CANDIDATE_ATTEMPT_CEILING,
            &qemu_virt_m1_c3::TRUSTED_KEYS,
            provenance_epoch,
            provenance_keys,
            set,
            catalog(),
        )
        .unwrap();
        test(manifest)
    }

    #[allow(clippy::too_many_arguments)]
    fn machine_policy_digest_with(
        manifest: MachineGenerationManifest<'_, '_>,
        pm: &C3SystemRootArtifact,
        mm: &C3SystemRootArtifact,
        audit: &C3SystemRootArtifact,
        block: &C3SystemRootArtifact,
        rng: &C3SystemRootArtifact,
        raw_store: &C3SystemRootArtifact,
        entropy: &EntropyRootArtifact,
        package: &PackageRootArtifact,
        identity: &IdentityRootArtifact,
        credential: &CredentialRootArtifact,
        assembler: &AssemblerRootArtifact,
    ) -> Result<[u8; 32], C4ProfileError> {
        c4_machine_policy_digest(
            manifest,
            pm,
            mm,
            audit,
            block,
            rng,
            raw_store,
            entropy,
            package,
            identity,
            credential,
            assembler,
            catalog(),
        )
    }

    fn machine_policy_digest(
        manifest: MachineGenerationManifest<'_, '_>,
        artifacts: &Artifacts,
    ) -> Result<[u8; 32], C4ProfileError> {
        machine_policy_digest_with(
            manifest,
            &artifacts.pm,
            &artifacts.mm,
            &artifacts.audit,
            &artifacts.block,
            &artifacts.rng,
            &artifacts.raw_store,
            &artifacts.entropy,
            &artifacts.package,
            &artifacts.identity,
            &artifacts.credential,
            &artifacts.assembler,
        )
    }

    fn roster_with_different_nonfirst_key(
        roster: [TrustedProvenanceKey; MAX_PROVENANCE_KEYS],
        signer: TrustedProvenanceKey,
    ) -> [TrustedProvenanceKey; MAX_PROVENANCE_KEYS] {
        let index = roster
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, key)| **key != signer)
            .unwrap()
            .0;
        let mut seed = 0u16;
        while seed <= u16::from(u8::MAX) {
            let signing_key = SigningKey::from_bytes(&[seed as u8; 32]);
            let candidate =
                TrustedProvenanceKey::from_public_key(signing_key.verifying_key().to_bytes())
                    .unwrap();
            let collides = qemu_virt_m1_c3::TRUSTED_KEYS.iter().any(|boot| {
                boot.key_id() == candidate.key_id() || boot.public_key() == candidate.public_key()
            });
            if !collides
                && candidate.key_id() > roster[index - 1].key_id()
                && candidate.key_id() < roster[index].key_id()
                && !roster.iter().any(|key| *key == candidate)
            {
                let mut changed = roster;
                changed[index] = candidate;
                return changed;
            }
            seed += 1;
        }
        panic!("fixture must provide a key identity between adjacent roster keys")
    }

    #[test]
    fn c4_assembly_rechecks_all_46_objects_and_cannot_publish_as_the_live_generation() {
        use crate::c3_generation::{assemble_c4_boot_bundle, BootBundleAssemblyError};
        use crate::kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy};
        use shared::boot_bundle::{BootBundleView, BootObjectKind};

        let mut artifacts = artifacts();
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let kernel_policy = KernelElfBuildPolicy {
            kernel_image_bytes_object: shared::system_boot::C4_KERNEL_IMAGE_OBJECT_INDEX,
            stack_bytes: 65536,
            page_table_bytes: 16384,
        };
        let kernel = build_kernel_elf_artifact(
            &crate::elf_page_template::tests::formal_fixture(),
            kernel_policy,
        )
        .unwrap();
        fn assemble(
            manifest: MachineGenerationManifest<'_, '_>,
            a: &Artifacts,
            binding: CatalogBinding,
            kernel: &crate::kernel_elf::KernelElfArtifact,
        ) -> Result<crate::c3_generation::BootBundleAssembly, BootBundleAssemblyError> {
            assemble_c4_boot_bundle(
                manifest,
                &a.pm,
                &a.mm,
                &a.audit,
                &a.block,
                &a.rng,
                &a.raw_store,
                &a.entropy,
                &a.package,
                &a.identity,
                &a.credential,
                &a.assembler,
                binding,
                kernel,
                17,
            )
        }
        with_manifest(
            &artifacts,
            7,
            &keys(&signing_key),
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                let assembly = assemble(manifest, &artifacts, catalog(), &kernel).unwrap();
                let view = BootBundleView::parse(assembly.bytes()).unwrap();
                assert_eq!(view.header().root_count, 11);
                assert_eq!(view.header().dependency_count, 12);
                assert_eq!(view.header().object_count, 46);
                assert_eq!(view.header().generation_sequence, 17);
                assert_eq!(assembly.generation_sequence(), 17);
                assert_eq!(
                    assembly.machine_policy_digest(),
                    machine_policy_digest(manifest, &artifacts).unwrap()
                );
                assert_eq!(
                    assembly.bundle_digest(),
                    shared::boot_bundle::boot_bundle_digest(assembly.bytes())
                );
                for (index, expected) in C4_FLATTENED_START_AFTER.iter().enumerate() {
                    assert_eq!(view.dependency(index).unwrap(), u32::from(*expected));
                }
                let objects = [
                    [
                        artifacts.pm.plan(),
                        artifacts.pm.execution_context(),
                        artifacts.pm.initial_handle_plan(),
                        artifacts.pm.image(),
                    ],
                    [
                        artifacts.mm.plan(),
                        artifacts.mm.execution_context(),
                        artifacts.mm.initial_handle_plan(),
                        artifacts.mm.image(),
                    ],
                    [
                        artifacts.audit.plan(),
                        artifacts.audit.execution_context(),
                        artifacts.audit.initial_handle_plan(),
                        artifacts.audit.image(),
                    ],
                    [
                        artifacts.block.plan(),
                        artifacts.block.execution_context(),
                        artifacts.block.initial_handle_plan(),
                        artifacts.block.image(),
                    ],
                    [
                        artifacts.rng.plan(),
                        artifacts.rng.execution_context(),
                        artifacts.rng.initial_handle_plan(),
                        artifacts.rng.image(),
                    ],
                    [
                        artifacts.raw_store.plan(),
                        artifacts.raw_store.execution_context(),
                        artifacts.raw_store.initial_handle_plan(),
                        artifacts.raw_store.image(),
                    ],
                    [
                        artifacts.entropy.plan(),
                        artifacts.entropy.execution_context(),
                        artifacts.entropy.initial_handle_plan(),
                        artifacts.entropy.image(),
                    ],
                    [
                        artifacts.package.plan(),
                        artifacts.package.execution_context(),
                        artifacts.package.initial_handle_plan(),
                        artifacts.package.image(),
                    ],
                    [
                        artifacts.identity.plan(),
                        artifacts.identity.execution_context(),
                        artifacts.identity.initial_handle_plan(),
                        artifacts.identity.image(),
                    ],
                    [
                        artifacts.credential.plan(),
                        artifacts.credential.execution_context(),
                        artifacts.credential.initial_handle_plan(),
                        artifacts.credential.image(),
                    ],
                    [
                        artifacts.assembler.plan(),
                        artifacts.assembler.execution_context(),
                        artifacts.assembler.initial_handle_plan(),
                        artifacts.assembler.image(),
                    ],
                ];
                let kinds = [
                    BootObjectKind::RootImagePlan,
                    BootObjectKind::ExecutionContext,
                    BootObjectKind::InitialHandlePlan,
                    BootObjectKind::RootImageBytes,
                ];
                for (root_index, bytes) in objects.iter().enumerate() {
                    let root = view.root(root_index).unwrap();
                    assert_eq!(root.root_role_id, QEMU_VIRT_M1_ROOT_ROLE_IDS[root_index]);
                    assert_eq!(root.root_image_plan_object, (root_index * 4) as u32);
                    assert_eq!(root.execution_context_object, (root_index * 4 + 1) as u32);
                    assert_eq!(root.initial_handle_plan_object, (root_index * 4 + 2) as u32);
                    for index in 0..4 {
                        let object = root_index * 4 + index;
                        assert_eq!(view.object(object).unwrap().kind, kinds[index]);
                        assert_eq!(view.object_bytes(object).unwrap(), bytes[index]);
                    }
                }
                assert_eq!(
                    view.object(44).unwrap().kind,
                    BootObjectKind::KernelBootstrapPlan
                );
                assert_eq!(view.object_bytes(44).unwrap(), kernel.plan());
                assert_eq!(
                    view.object(45).unwrap().kind,
                    BootObjectKind::KernelImageBytes
                );
                assert_eq!(view.object_bytes(45).unwrap(), kernel.image());

                // The construction digest cannot cross the existing publication gate, even
                // before a signer is opened or a temporary output can be created.
                let path = std::path::Path::new("unused-c4-construction-path");
                assert!(matches!(
                    crate::raw_image::write_machine_raw_image(
                        &assembly,
                        path,
                        path,
                        96 * 1024 * 1024,
                        &[],
                        &[],
                    ),
                    Err(crate::raw_image::RawImageBuildError::MachinePolicyMismatch)
                ));
                let other = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
                assert!(matches!(
                    assemble(manifest, &artifacts, other, &kernel),
                    Err(BootBundleAssemblyError::C4Profile(
                        C4ProfileError::InvalidCatalogBinding
                    ))
                ));
                let wrong_kernel = build_kernel_elf_artifact(
                    &crate::elf_page_template::tests::formal_fixture(),
                    KernelElfBuildPolicy {
                        kernel_image_bytes_object: 29,
                        ..kernel_policy
                    },
                )
                .unwrap();
                assert!(matches!(
                    assemble(manifest, &artifacts, catalog(), &wrong_kernel),
                    Err(BootBundleAssemblyError::InvalidKernelPlan(_))
                ));
            },
        );

        // Only the final attestation changes; the root's exact semantic profile is unchanged.
        // The complete assembly must still reject this signer at index 10.
        let unknown = SigningKey::from_bytes(&[0x95; 32]);
        artifacts.assembler = build_assembler_root_artifact(
            &crate::root_elf::tests::assembler_fixture_elf(),
            AssemblerRootBuildPolicy {
                root_image_bytes_object: 43,
                stack_bytes: 256 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&unknown),
            catalog(),
            &keys(&signing_key),
        )
        .unwrap();
        with_manifest(
            &artifacts,
            7,
            &keys(&signing_key),
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert!(matches!(
                    assemble(manifest, &artifacts, catalog(), &kernel),
                    Err(BootBundleAssemblyError::C4Profile(
                        C4ProfileError::InvalidProvenance {
                            root_index: 10,
                            error: BuildProvenanceError::UnknownSigningKey,
                        }
                    ))
                ));
            },
        );
    }

    #[test]
    fn generated_c4_profile_executes_with_exact_nested_policy_and_distinct_memory() {
        use shared::{boot_policy::MachineMemoryReserves, resource_policy::MemoryPageLimits};
        use std::{
            fs,
            path::PathBuf,
            process::Command,
            time::{SystemTime, UNIX_EPOCH},
        };

        let artifacts = artifacts();
        let profiles = profiles_of(&artifacts);
        let roots: [_; C4_ROOT_COUNT] = core::array::from_fn(|index| MachineBootRootMemoryPolicy {
            root_role_id: profiles[index].root_role_id,
            limits: MemoryPageLimits {
                virtual_pages: 1024 + index as u64 * 3,
                preserve_pages: 512 + index as u64 * 2,
                resident_pages: 256 + index as u64,
            },
        });
        let memory = BootServiceSetMemoryPolicyProfile {
            workspace: MemoryPageLimits {
                virtual_pages: 4096,
                preserve_pages: 3072,
                resident_pages: 2048,
            },
            reserves: MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 1024,
                pager_pages: 1536,
                reclaim_pages: 2048,
            },
            roots: &roots,
        };
        let profile = c4_boot_service_set_policy(&profiles, &memory).unwrap();
        let source = crate::c3_profile::emit_boot_service_set_profile_source(profile).unwrap();
        assert_eq!(
            source,
            crate::c3_profile::emit_boot_service_set_profile_source(profile).unwrap()
        );
        // Compile and execute the emitted Rust, then compare both its canonical digest and the
        // complete typed projection, including nested rules/handles and all independent ceilings.
        // This tests serialization; the values remain fixtures, not a physical admission claim.
        let expected = format!("{:?}\n{:?}\n", profile.policy_digest(), profile);
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "scriptos-c4-profile-roundtrip-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(directory.join("src")).unwrap();
        let shared_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../shared")
            .canonicalize()
            .unwrap();
        fs::write(directory.join("Cargo.toml"), format!(
            "[workspace]\n[package]\nname = \"c4-profile-roundtrip\"\nversion = \"0.0.0\"\nedition = \"2021\"\n[dependencies]\nshared = {{ path = {:?}, features = [\"boot-handoff\"] }}\n", shared_path
        )).unwrap();
        fs::write(directory.join("src/main.rs"), format!(
            "{source}\nfn main() {{ let value = profile(); println!(\"{{:?}}\\n{{:?}}\", value.policy_digest(), value); }}\n"
        )).unwrap();
        let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(&directory)
            .env("CARGO_NET_OFFLINE", "true")
            .args(["run", "--quiet", "--offline"])
            .output();
        let _ = fs::remove_dir_all(&directory);
        let output = output.unwrap();
        assert!(
            output.status.success(),
            "generated source rejected: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    }

    #[test]
    fn c4_machine_policy_digest_accepts_joint_profiles_and_fixture_provenance() {
        let artifacts = artifacts();
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let provenance_keys = keys(&signing_key);
        with_manifest(
            &artifacts,
            7,
            &provenance_keys,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                let expected = manifest.policy_digest();
                assert_eq!(machine_policy_digest(manifest, &artifacts), Ok(expected));
            },
        );
    }

    #[test]
    fn c4_machine_policy_digest_rejects_invalid_manifest_and_provenance_epoch() {
        let artifacts = artifacts();
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let provenance_keys = keys(&signing_key);
        with_manifest(
            &artifacts,
            8,
            &provenance_keys,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest(manifest, &artifacts),
                    Err(C4ProfileError::InvalidProvenancePolicy)
                );
            },
        );
        with_manifest(&artifacts, 7, &provenance_keys, [0x44; 32], |manifest| {
            assert_eq!(
                machine_policy_digest(manifest, &artifacts),
                Err(C4ProfileError::InvalidManifest)
            );
        });
    }

    #[test]
    fn c4_machine_policy_digest_rejects_provenance_roster_subset_superset_and_nonfirst_change() {
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let full_roster = max_provenance_roster();
        let mut full = artifacts();
        full.package = package_with_roster(&signing_key, &full_roster, 3);
        full.assembler = build_assembler_root_artifact(
            &crate::root_elf::tests::assembler_fixture_elf(),
            AssemblerRootBuildPolicy {
                root_image_bytes_object: 43,
                stack_bytes: 256 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
            catalog(),
            &full_roster,
        )
        .unwrap();
        with_manifest(
            &full,
            7,
            &full_roster,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                let expected = manifest.policy_digest();
                assert_eq!(machine_policy_digest(manifest, &full), Ok(expected));
            },
        );

        let subset = keys(&signing_key);
        with_manifest(
            &full,
            7,
            &subset,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest(manifest, &full),
                    Err(C4ProfileError::InvalidProvenancePolicy)
                );
            },
        );
        with_manifest(
            &artifacts(),
            7,
            &full_roster,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                let original = artifacts();
                assert_eq!(
                    machine_policy_digest(manifest, &original),
                    Err(C4ProfileError::InvalidProvenancePolicy)
                );
            },
        );
        let changed = roster_with_different_nonfirst_key(full_roster, subset[0]);
        assert_eq!(changed[0], full_roster[0]);
        assert!(changed.contains(&subset[0]));
        with_manifest(
            &full,
            7,
            &changed,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest(manifest, &full),
                    Err(C4ProfileError::InvalidProvenancePolicy)
                );
            },
        );
    }

    #[test]
    fn c4_machine_policy_digest_rejects_full_profile_mismatch_and_untrusted_signer() {
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let provenance_keys = keys(&signing_key);
        let artifacts = artifacts();

        let mut pm_policy = c3_policy(3);
        pm_policy.charge_policy_revision = 4;
        let altered_pm = build_c4_pm_root_artifact(
            &crate::root_elf::tests::fixture_elf(),
            pm_policy,
            provenance(&signing_key),
        )
        .unwrap();
        with_manifest(
            &artifacts,
            7,
            &provenance_keys,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest_with(
                        manifest,
                        &altered_pm,
                        &artifacts.mm,
                        &artifacts.audit,
                        &artifacts.block,
                        &artifacts.rng,
                        &artifacts.raw_store,
                        &artifacts.entropy,
                        &artifacts.package,
                        &artifacts.identity,
                        &artifacts.credential,
                        &artifacts.assembler,
                    ),
                    Err(C4ProfileError::ManifestProfileMismatch { root_index: 0 })
                );
            },
        );

        let altered_package = package_with_roster(&signing_key, &provenance_keys, 4);
        with_manifest(
            &artifacts,
            7,
            &provenance_keys,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest_with(
                        manifest,
                        &artifacts.pm,
                        &artifacts.mm,
                        &artifacts.audit,
                        &artifacts.block,
                        &artifacts.rng,
                        &artifacts.raw_store,
                        &artifacts.entropy,
                        &altered_package,
                        &artifacts.identity,
                        &artifacts.credential,
                        &artifacts.assembler,
                    ),
                    Err(C4ProfileError::ManifestProfileMismatch { root_index: 7 })
                );
            },
        );

        let altered_assembler = build_assembler_root_artifact(
            &crate::root_elf::tests::assembler_fixture_elf(),
            AssemblerRootBuildPolicy {
                root_image_bytes_object: 43,
                stack_bytes: 256 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 4,
            },
            provenance(&signing_key),
            catalog(),
            &keys(&signing_key),
        )
        .unwrap();
        with_manifest(
            &artifacts,
            7,
            &provenance_keys,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            |manifest| {
                assert_eq!(
                    machine_policy_digest_with(
                        manifest,
                        &artifacts.pm,
                        &artifacts.mm,
                        &artifacts.audit,
                        &artifacts.block,
                        &artifacts.rng,
                        &artifacts.raw_store,
                        &artifacts.entropy,
                        &artifacts.package,
                        &artifacts.identity,
                        &artifacts.credential,
                        &altered_assembler,
                    ),
                    Err(C4ProfileError::ManifestProfileMismatch { root_index: 10 })
                );
            },
        );

        let untrusted = SigningKey::from_bytes(&[0x93; 32]);
        let untrusted_pm = build_c4_pm_root_artifact(
            &crate::root_elf::tests::fixture_elf(),
            c3_policy(3),
            provenance(&untrusted),
        )
        .unwrap();
        let untrusted_package = package_with_roster(&untrusted, &provenance_keys, 3);
        let untrusted_assembler = build_assembler_root_artifact(
            &crate::root_elf::tests::assembler_fixture_elf(),
            AssemblerRootBuildPolicy {
                root_image_bytes_object: 43,
                stack_bytes: 256 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&untrusted),
            catalog(),
            &provenance_keys,
        )
        .unwrap();
        for root_index in [0, PACKAGE_ROOT_INDEX, ASSEMBLER_ROOT_INDEX] {
            with_manifest(
                &artifacts,
                7,
                &provenance_keys,
                qemu_virt_m1_c3::boot_block_resource_digest(),
                |manifest| {
                    assert_eq!(
                        machine_policy_digest_with(
                            manifest,
                            if root_index == 0 {
                                &untrusted_pm
                            } else {
                                &artifacts.pm
                            },
                            &artifacts.mm,
                            &artifacts.audit,
                            &artifacts.block,
                            &artifacts.rng,
                            &artifacts.raw_store,
                            &artifacts.entropy,
                            if root_index == PACKAGE_ROOT_INDEX {
                                &untrusted_package
                            } else {
                                &artifacts.package
                            },
                            &artifacts.identity,
                            &artifacts.credential,
                            if root_index == ASSEMBLER_ROOT_INDEX {
                                &untrusted_assembler
                            } else {
                                &artifacts.assembler
                            },
                        ),
                        Err(C4ProfileError::InvalidProvenance {
                            root_index,
                            error: BuildProvenanceError::UnknownSigningKey
                        })
                    );
                },
            );
        }
    }

    #[test]
    fn c4_initial_endpoint_clients_match_each_provider_contract_across_eleven_roots() {
        let artifacts = artifacts();
        let profiles = profiles_of(&artifacts);
        let plans = [
            InitialHandlePlanView::parse(artifacts.pm.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.mm.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.audit.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.block.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.rng.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.raw_store.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.entropy.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.package.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.identity.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.credential.initial_handle_plan()).unwrap(),
            InitialHandlePlanView::parse(artifacts.assembler.initial_handle_plan()).unwrap(),
        ];

        let mut client_count = 0;
        for plan in plans.iter().copied() {
            for handle_index in 0..plan.header().entry_count as usize {
                let client = plan.intent(handle_index).unwrap();
                if client.source_kind != BootHandleSourceKind::EndpointClient {
                    continue;
                }
                client_count += 1;
                let provider_root = client.source_root_index as usize;
                assert!(provider_root < C4_ROOT_COUNT);
                let provider_plan = plans[provider_root];
                let mut provider_slot = None;
                for provider_index in 0..provider_plan.header().entry_count as usize {
                    let provider = provider_plan.intent(provider_index).unwrap();
                    if provider.source_kind == BootHandleSourceKind::EndpointProvider
                        && provider.resource_key == client.resource_key
                    {
                        assert!(provider_slot.replace(provider.target_slot).is_none());
                        assert_eq!(provider.source_root_index, provider_root as u32);
                        assert_eq!(provider.resource_key, client.resource_key);
                        assert_eq!(provider.interface_id, client.interface_id);
                        assert_eq!(provider.interface_revision, client.interface_revision);
                        assert_eq!(provider.resource_units, client.resource_units);
                    }
                }
                let provider_slot = provider_slot.expect("EndpointClient must name a provider");
                let provider_policy = profiles[provider_root]
                    .initial_handles
                    .get(provider_slot as usize)
                    .expect("provider slot must be present in its root profile");
                assert!(matches!(
                    provider_policy.publication,
                    MachineHandlePublicationProfile::Endpoint(_)
                ));
                assert_eq!(provider_policy.handle_index, provider_slot);
                assert_eq!(
                    provider_policy.initial_handle_plan_digest,
                    profiles[provider_root].initial_handle_plan_digest
                );
            }
        }
        assert_eq!(client_count, 16);

        let mut provider_count = 0;
        for plan in plans.iter().copied() {
            for handle_index in 0..plan.header().entry_count as usize {
                if plan.intent(handle_index).unwrap().source_kind
                    == BootHandleSourceKind::EndpointProvider
                {
                    provider_count += 1;
                }
            }
        }
        assert_eq!(provider_count, 7);
    }

    #[test]
    fn c4_root_profiles_bind_the_live_eleven_root_order() {
        let artifacts = artifacts();
        let profiles = profiles_of(&artifacts);
        let set = BootServiceSetPolicyProfile::new(&profiles).unwrap();
        assert_eq!(set.roots().len(), C4_ROOT_COUNT);
        assert_eq!(
            qemu_virt_m1_c3::manifest()
                .boot_service_set_policy()
                .expect("the canonical machine manifest has a single-kernel C4 profile")
                .roots()
                .len(),
            C4_ROOT_COUNT
        );

        let mut edges = [0u32; C4_START_AFTER_EDGE_COUNT];
        let mut written = 0;
        for profile in profiles {
            for bit in 0..16u32 {
                if profile.direct_dependency_mask & (1u16 << bit) != 0 {
                    edges[written] = bit;
                    written += 1;
                }
            }
        }
        assert_eq!(written, C4_START_AFTER_EDGE_COUNT);
        assert_eq!(edges, C4_FLATTENED_START_AFTER);

        assert_eq!(
            profiles[0].grant_policy_revision,
            qemu_virt_m1_c3::C4_PM_GRANT_POLICY_REVISION
        );
        assert_eq!(
            profiles[0].initial_handles.len(),
            C4_PM_INITIAL_HANDLE_COUNT
        );
        assert_eq!(
            profiles[0].initial_handles[C4_PM_BOOT_CLOCK_SLOT as usize].handle_index,
            C4_PM_BOOT_CLOCK_SLOT
        );
        assert_eq!(
            profiles[1].ready_contract_digest,
            c4_mm_ready_contract_digest()
        );
        assert_eq!(
            profiles[3].ready_contract_digest,
            c4_block_driver_ready_contract_digest()
        );
        assert_eq!(
            profiles[4].ready_contract_digest,
            c4_rng_driver_ready_contract_digest()
        );
        assert_eq!(
            profiles[6].ready_contract_digest,
            c4_entropy_ready_contract_digest()
        );
        assert_eq!(
            profiles[5].ready_contract_digest,
            c4_raw_store_ready_contract_digest()
        );
        assert_eq!(artifacts.package.catalog_binding(), catalog());
        assert_eq!(artifacts.assembler.catalog_binding(), catalog());
        assert!(artifacts.pm.machine_boot_root_profile().is_err());
        assert!(artifacts.mm.machine_boot_root_profile().is_err());
        assert!(artifacts.raw_store.machine_boot_root_profile().is_err());
    }

    #[test]
    fn c4_mm_policy_keeps_anonymous_control_and_source_window_shapes_exact() {
        use shared::invocation_policy::BulkTerminalDisposition;
        use shared::kernel_abi::{InvokeMode, OperationId};
        let c3 = qemu_virt_m1_c3::MM_SYSTEM_MEMORY_ENDPOINT_POLICY.rules;
        let c4 = qemu_virt_m1_c3::C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY.rules;
        assert_eq!(c3.len(), 4);
        assert_eq!(c4.len(), 23);
        for (index, rule) in c4[..13].iter().enumerate() {
            assert_eq!(rule.operation, OperationId(index as u32 + 1));
            assert_eq!(rule.mode, InvokeMode::Start);
            assert_eq!(
                (rule.minimum_inline_words, rule.maximum_inline_words),
                (2, 2)
            );
            let descriptor_words = if matches!(rule.operation.0, 6 | 7 | 10) {
                2
            } else {
                0
            };
            assert_eq!(
                (rule.minimum_descriptor_words, rule.maximum_descriptor_words),
                (descriptor_words, descriptor_words)
            );
            assert_eq!(
                rule.attachment_count,
                u8::from(matches!(rule.operation.0, 9 | 10))
            );
            if rule.attachment_count == 1 {
                assert_eq!(
                    rule.attachments[0].kind,
                    shared::kernel_abi::HandleType::Buffer
                );
                assert_eq!(
                    rule.attachments[0].transfer_modes,
                    shared::invocation_policy::InvocationTransferModeSet::BORROW
                );
                assert_eq!(
                    rule.attachments[0].maximum_rights,
                    shared::kernel_abi::BUFFER_RIGHT_READ
                );
                assert_eq!(
                    rule.attachments[0].maximum_operation_budget,
                    u64::from(rule.operation.0 == 10)
                );
                assert_eq!(rule.attachments[0].maximum_delegation_depth, 0);
            }
            assert_eq!(
                rule.decision.bulk_terminal_disposition,
                if rule.operation.0 == 10 {
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                } else {
                    BulkTerminalDisposition::NoBulk
                }
            );
            assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
        }
        for (phase, rule) in (1u8..=8).zip(&c4[13..21]) {
            assert_eq!(rule.operation, OperationId(14));
            assert_eq!(rule.ordinary_phase, phase);
            assert_eq!(
                (rule.minimum_inline_words, rule.maximum_inline_words),
                (2, 2)
            );
            assert_eq!(
                (rule.minimum_descriptor_words, rule.maximum_descriptor_words),
                (3, 3)
            );
            assert_eq!(
                rule.attachment_count,
                if (2..=6).contains(&phase) || phase == 8 {
                    2
                } else {
                    1
                }
            );
            let header = rule.attachments[0];
            assert_eq!(header.kind, shared::kernel_abi::HandleType::Buffer);
            assert_eq!(
                header.transfer_modes,
                shared::invocation_policy::InvocationTransferModeSet::BORROW
            );
            assert_eq!(header.maximum_rights, shared::kernel_abi::BUFFER_RIGHT_READ);
            assert_eq!(header.maximum_operation_budget, 0);
            if (2..=5).contains(&phase) || phase == 8 {
                let input = rule.attachments[1];
                assert_eq!(input.kind, shared::kernel_abi::HandleType::Buffer);
                assert_eq!(
                    input.transfer_modes,
                    shared::invocation_policy::InvocationTransferModeSet::BORROW
                );
                assert_eq!(input.maximum_rights, shared::kernel_abi::BUFFER_RIGHT_READ);
                assert_eq!(input.maximum_operation_budget, 1);
            } else if phase == 6 {
                let source = rule.attachments[1];
                assert_eq!(source.kind, shared::kernel_abi::HandleType::Source);
                assert_eq!(
                    source.transfer_modes,
                    shared::invocation_policy::InvocationTransferModeSet::MOVE
                );
                assert_eq!(
                    (
                        source.maximum_rights,
                        source.maximum_operation_budget,
                        source.maximum_delegation_depth
                    ),
                    (0, 0, 0)
                );
            }
            assert_eq!(
                rule.decision.bulk_terminal_disposition,
                if (2..=5).contains(&phase) || phase == 8 {
                    BulkTerminalDisposition::ReturnOnAnyTerminal
                } else {
                    BulkTerminalDisposition::NoBulk
                }
            );
        }
        for (operation, rule) in [15, 16].into_iter().zip(&c4[21..]) {
            assert_eq!(rule.operation, OperationId(operation));
            assert_eq!(
                (
                    rule.ordinary_phase,
                    rule.attachment_count,
                    rule.minimum_descriptor_words,
                    rule.maximum_descriptor_words
                ),
                (0, 0, 0, 0)
            );
            assert_eq!(
                rule.decision.bulk_terminal_disposition,
                BulkTerminalDisposition::NoBulk
            );
        }
        for rule in c3 {
            assert_eq!(
                (rule.minimum_descriptor_words, rule.maximum_descriptor_words),
                (0, 0)
            );
        }
    }

    #[test]
    fn live_v5_manifest_has_complete_roster_memory_and_independent_catalog() {
        let artifacts = artifacts();
        let profiles = profiles_of(&artifacts);
        // Fixture ceilings only: the live machine has no measured C4 admission budget yet.
        let child = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 1024,
            preserve_pages: 512,
            resident_pages: 256,
        };
        let root_memory = profiles.map(|root| shared::boot_policy::MachineBootRootMemoryPolicy {
            root_role_id: root.root_role_id,
            limits: child,
        });
        let memory = BootServiceSetMemoryPolicyProfile {
            workspace: child,
            reserves: shared::boot_policy::MachineMemoryReserves {
                machine_pages: 512,
                workspace_pages: 512,
                pager_pages: 512,
                reclaim_pages: 512,
            },
            roots: &root_memory,
        };
        let set = c4_boot_service_set_policy(&profiles, &memory).unwrap();
        let c4_manifest = MachineGenerationManifest::new(
            qemu_virt_m1_c3::MACHINE_POLICY_EPOCH,
            qemu_virt_m1_c3::BOOT_BLOCK_RESOURCE,
            qemu_virt_m1_c3::boot_block_resource_digest(),
            qemu_virt_m1_c3::LOGICAL_BLOCK_BYTES,
            qemu_virt_m1_c3::CONTROL_PAGES,
            qemu_virt_m1_c3::BOOT_SLOTS,
            qemu_virt_m1_c3::KERNEL_BOOTSTRAP_PROFILE,
            qemu_virt_m1_c3::KERNEL_DEVICE_APERTURE,
            qemu_virt_m1_c3::CANDIDATE_ATTEMPT_CEILING,
            &qemu_virt_m1_c3::TRUSTED_KEYS,
            qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            set,
            catalog(),
        )
        .unwrap();
        let live = qemu_virt_m1_c3::manifest();
        assert_ne!(c4_manifest.policy_digest(), live.policy_digest());
        assert_eq!(c4_manifest.bootstrap_catalog_binding(), catalog());
        let profile = live
            .boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile");
        assert_eq!(profile.roots().len(), 11);
        assert!(profile.runtime_memory().is_some());
        assert_eq!(
            live.bootstrap_catalog_binding(),
            qemu_virt_m1_c3::bootstrap_catalog_binding()
        );
        assert_eq!(
            machine_policy_digest(live, &artifacts),
            Err(C4ProfileError::InvalidCatalogBinding),
        );
        let mut wrong_roles = root_memory;
        wrong_roles.swap(7, 8);
        let wrong_memory = BootServiceSetMemoryPolicyProfile {
            roots: &wrong_roles,
            ..memory
        };
        assert!(matches!(
            c4_boot_service_set_policy(&profiles, &wrong_memory),
            Err(C4ProfileError::InvalidProfile)
        ));
    }

    #[test]
    fn live_pm_and_wrong_catalog_cannot_enter_c4_profile() {
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let artifacts = artifacts();
        let live_pm = build_pm_root_artifact(
            &crate::root_elf::tests::fixture_elf(),
            c3_policy(3),
            provenance(&signing_key),
        )
        .unwrap();
        assert!(matches!(
            c4_root_profiles(
                &live_pm,
                &artifacts.mm,
                &artifacts.audit,
                &artifacts.block,
                &artifacts.rng,
                &artifacts.raw_store,
                &artifacts.entropy,
                &artifacts.package,
                &artifacts.identity,
                &artifacts.credential,
                &artifacts.assembler,
                catalog(),
            ),
            Err(C4ProfileError::InvalidArtifact { root_index: 0 })
        ));
        let other = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
        assert!(matches!(
            c4_root_profiles(
                &artifacts.pm,
                &artifacts.mm,
                &artifacts.audit,
                &artifacts.block,
                &artifacts.rng,
                &artifacts.raw_store,
                &artifacts.entropy,
                &artifacts.package,
                &artifacts.identity,
                &artifacts.credential,
                &artifacts.assembler,
                other,
            ),
            Err(C4ProfileError::InvalidCatalogBinding)
        ));
    }

    #[test]
    fn c4_root_artifacts_are_rejected_by_c3_and_old_artifacts_by_c4() {
        let signing_key = SigningKey::from_bytes(&[0x93; 32]);
        let c4 = artifacts();
        assert!(c4.block.c4_block_driver_machine_boot_root_profile().is_ok());
        assert!(c4.rng.c4_rng_driver_machine_boot_root_profile().is_ok());
        assert!(c4.entropy.c4_machine_boot_root_profile().is_ok());
        assert!(c4.block.machine_boot_root_profile().is_err());
        assert!(c4.rng.machine_boot_root_profile().is_err());
        assert!(c4.entropy.machine_boot_root_profile().is_err());

        let old_block = build_block_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            c3_policy(15),
            provenance(&signing_key),
        )
        .unwrap();
        let old_rng = build_rng_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            c3_policy(19),
            provenance(&signing_key),
        )
        .unwrap();
        assert!(old_block
            .c4_block_driver_machine_boot_root_profile()
            .is_err());
        assert!(old_rng.c4_rng_driver_machine_boot_root_profile().is_err());
        let old_entropy = crate::c3_system_boot::build_entropy_root_artifact(
            &crate::root_elf::tests::entropy_fixture_elf(),
            EntropyRootBuildPolicy {
                root_image_bytes_object: 27,
                stack_bytes: 64 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
        )
        .unwrap();
        assert!(old_entropy.machine_boot_root_profile().is_ok());
        assert!(old_entropy.c4_machine_boot_root_profile().is_err());
    }
}
