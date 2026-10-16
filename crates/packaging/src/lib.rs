//! Host-side package, assembly and machine-generation artifact construction.
//!
//! This crate never grants runtime authority. Its machine-generation side validates the exact
//! typed input also compiled into a formal boot artifact, then emits protected raw-image bytes.

pub mod assembler_root;
mod atomic_file;
pub mod boot_bundle;
pub mod boot_native_source;
pub mod boot_root;
pub mod bootstrap_catalog;
pub mod bootstrap_provision;
pub mod c3_generation;
pub mod c3_profile;
pub mod c3_system_boot;
pub mod c4_profile;
pub mod credential_root;
mod elf_page_template;
pub mod entropy_root;
pub mod identity_root;
pub mod kernel_bootstrap;
pub mod kernel_elf;
pub mod m1_boot_source;
pub mod m1_machine_source;
pub mod m1_normal_boot;
pub mod m1_system_boot;
pub mod package_publication;
pub mod package_root;
// Artifact builders and Native consumers use the same complete byte-verification implementation.
pub use package_native_core::{
    dependency_bindings, external_views, initial_capability_bindings, namespace_bindings,
    native_capability_bindings, native_deployment_bindings, native_dynamic, native_elf,
    native_load, native_load_plan, native_profile, native_service_bindings, package_record,
    state_bindings,
};
#[path = "../../../machines/qemu-virt-m1-c3.rs"]
pub mod qemu_virt_m1_c3;
pub mod raw_image;
pub mod raw_store_image;
pub mod raw_store_mount;
mod raw_store_seed;
pub mod root_elf;
pub mod system_root_package;

/// Portable synthetic provenance approval selected before test root construction. The
/// production machine's externally generated builder key is never replaced or read here.
#[cfg(test)]
pub(crate) fn test_provenance_keys() -> &'static [shared::build_provenance::TrustedProvenanceKey] {
    use shared::build_provenance::TrustedProvenanceKey;
    let signing = ed25519_dalek::SigningKey::from_bytes(&[0x53; 32]);
    let mut keys = [
        TrustedProvenanceKey::from_public_key(signing.verifying_key().to_bytes()).unwrap(),
        TrustedProvenanceKey::from_public_key(*include_bytes!(
            "../tests/fixtures/native-provenance/builder.pub"
        ))
        .unwrap(),
    ];
    keys.sort_unstable_by_key(|key| key.key_id());
    Box::leak(Box::new(keys))
}

#[cfg(test)]
pub(crate) fn test_machine_manifest(
) -> shared::machine_generation::MachineGenerationManifest<'static, 'static> {
    use shared::machine_generation::MachineGenerationManifest;
    let base = qemu_virt_m1_c3::manifest();
    MachineGenerationManifest::new(
        base.machine_policy_epoch(),
        base.boot_resource(),
        base.block_resource_digest(),
        base.logical_block_bytes(),
        base.control_pages(),
        base.slots(),
        base.kernel_bootstrap_profile().unwrap(),
        base.kernel_device_aperture(),
        base.candidate_attempt_ceiling(),
        base.trusted_keys(),
        base.provenance_policy().epoch(),
        test_provenance_keys(),
        base.boot_service_set_policy().unwrap(),
        base.bootstrap_catalog_binding(),
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use shared::platform_resource::canonical_platform_resource_digest;

    use super::qemu_virt_m1_c3;

    #[test]
    fn machine_generation_manifest_binds_checked_service_profile() {
        let manifest = qemu_virt_m1_c3::manifest();
        assert_eq!(
            canonical_platform_resource_digest(manifest.boot_resource()),
            manifest.block_resource_digest()
        );
        assert_eq!(manifest.trusted_keys().len(), 1);
        assert_eq!(manifest.control_pages(), qemu_virt_m1_c3::CONTROL_PAGES);
        assert_eq!(manifest.slots(), qemu_virt_m1_c3::BOOT_SLOTS);
        assert_eq!(manifest.normal_block_namespace_start_lba(), 133_120);
        assert_eq!(
            qemu_virt_m1_c3::kernel_bootstrap_policy(),
            (
                manifest.policy_digest(),
                manifest
                    .kernel_bootstrap_profile()
                    .expect("the canonical machine manifest has a single-kernel placement")
            )
        );
    }

    #[test]
    fn m1_workspace_capacity_is_independent_of_the_legacy_manifest() {
        let manifest = qemu_virt_m1_c3::manifest();
        let legacy = manifest
            .boot_service_set_policy()
            .unwrap()
            .runtime_memory()
            .unwrap();
        assert_eq!(legacy, &qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY);
        assert_eq!(legacy.workspace.resident_pages, 3584);
        let expected = shared::resource_policy::MemoryPageLimits {
            virtual_pages: 4096,
            preserve_pages: 3584,
            resident_pages: 4096,
        };
        assert_eq!(qemu_virt_m1_c3::M1_WORKSPACE_MEMORY_LIMITS, expected);
        for roots in [
            qemu_virt_m1_c3::m1_root_memory(qemu_virt_m1_c3::M1_SYSTEM_ROLES).to_vec(),
            qemu_virt_m1_c3::m1_root_memory(qemu_virt_m1_c3::M1_NORMAL_ROLES).to_vec(),
        ] {
            let memory = shared::boot_policy::BootServiceSetMemoryPolicyProfile {
                workspace: qemu_virt_m1_c3::M1_WORKSPACE_MEMORY_LIMITS,
                roots: &roots,
                ..qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY
            };
            assert_eq!(memory.workspace, expected);
            assert_eq!(memory.reserves, legacy.reserves);
            assert_eq!(memory.roots, roots.as_slice());
            assert_eq!(
                memory.workspace.virtual_pages,
                legacy.workspace.virtual_pages
            );
            assert_eq!(
                memory.workspace.preserve_pages,
                legacy.workspace.preserve_pages
            );
        }
    }
}
