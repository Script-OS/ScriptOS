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
pub mod dependency_bindings;
mod elf_page_template;
pub mod entropy_root;
pub mod external_views;
pub mod identity_root;
pub mod initial_capability_bindings;
pub mod kernel_bootstrap;
pub mod kernel_elf;
pub mod m1_boot_source;
pub mod m1_machine_source;
pub mod m1_normal_boot;
pub mod m1_system_boot;
pub mod namespace_bindings;
mod namespace_projection;
pub mod native_capability_bindings;
mod native_correspondence;
pub mod native_deployment_bindings;
pub mod native_load_plan;
mod native_selection;
mod native_selection_import;
pub mod native_service_bindings;
pub mod package_publication;
pub mod package_root;
// Artifact builders and Native consumers use the same complete byte-verification implementation.
pub use package_native_core::{
    native_dynamic, native_elf, native_load, native_profile, package_record,
};
#[path = "../../../machines/qemu-virt-m1-c3.rs"]
pub mod qemu_virt_m1_c3;
pub mod raw_image;
pub mod raw_store_image;
pub mod raw_store_mount;
mod raw_store_seed;
pub mod root_elf;
pub mod state_bindings;
pub mod system_root_package;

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
}
