//! Join the original nine/four artifact owners and actual kernel ELFs into one M1 source.
//!
//! Local compilation inputs precede both kernels. The complete Manifest is supplied only after
//! those builds, and remains the independent approval for placement, trust, Catalog and roots.
//! These functions emit bytes; they retain no approval and grant no runtime authority.

use shared::{
    boot_kernel::KernelBootstrapPlacementProfile,
    boot_policy::{BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile},
    machine_generation::MachineGenerationManifest,
};

use crate::{
    boot_bundle::{encode_boot_bundle, BootBundleEncodeError},
    c3_generation::{build_bundle_spec, BootBundleAssemblyError},
    c3_profile::{check_m1_local_kernel_source, emit_m1_local_kernel_source, C3ProfileSourceError},
    kernel_elf::{KernelElfArtifact, KernelElfBuildError, KernelElfBuildPolicy},
    m1_boot_source::{encode_approved_m1_boot_source, M1BootSourceEncodeError},
    m1_normal_boot::M1NormalRootArtifacts,
    m1_system_boot::M1SystemRootArtifacts,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum M1MachineSourceError {
    Artifact(BootBundleAssemblyError),
    Profile(C3ProfileSourceError),
    Kernel(KernelElfBuildError),
    Bundle(BootBundleEncodeError),
    Source(M1BootSourceEncodeError),
    InputMismatch,
}

/// Produce SYSTEM then NORMAL kernel compilation source from the same pre-ELF input.
/// The memory checks cover necessary startup demand, not complete physical admission.
pub fn emit_m1_machine_local_kernel_sources(
    system: &M1SystemRootArtifacts,
    normal: &M1NormalRootArtifacts,
    memory: [&BootServiceSetMemoryPolicyProfile<'_>; 2],
    machine_policy_epoch: u64,
    placement: [KernelBootstrapPlacementProfile; 2],
    kernel_policy: [KernelElfBuildPolicy; 2],
) -> Result<[String; 2], M1MachineSourceError> {
    check_shared_input(system, normal)?;
    system
        .check_minimum_startup_memory(memory[0])
        .map_err(M1MachineSourceError::Artifact)?;
    normal
        .check_minimum_startup_memory(memory[1])
        .map_err(M1MachineSourceError::Artifact)?;
    let system_roots = system
        .root_profiles()
        .map_err(M1MachineSourceError::Artifact)?;
    let normal_roots = normal
        .root_profiles()
        .map_err(M1MachineSourceError::Artifact)?;
    if system_roots[0].system_workspace_id == normal_roots[0].system_workspace_id {
        return Err(M1MachineSourceError::InputMismatch);
    }
    let ordinary_bulk_windows = system.ordinary_bulk_windows();
    let ordinary_memory_profiles = system.ordinary_memory_profiles();
    let ordinary_peer_exports = crate::qemu_virt_m1_c3::m1_ordinary_peer_exports(
        crate::qemu_virt_m1_c3::M1_SYSTEM_ORDINARY_SOURCE_ID,
        crate::qemu_virt_m1_c3::M1_SYSTEM_TERMINAL_INSTANCE,
    );
    let normal_bulk_windows = normal
        .assembler_profile()
        .source_selection()
        .map(|selection| selection.ordinary_bulk_windows().collect::<Vec<_>>())
        .unwrap_or_default();
    let normal_memory_profiles = normal
        .assembler_profile()
        .source_selection()
        .map(|selection| selection.ordinary_memory_profiles().collect::<Vec<_>>())
        .unwrap_or_default();
    let roots = [system_roots.as_slice(), normal_roots.as_slice()];
    let mut sources = [String::new(), String::new()];
    for side in 0..2 {
        let mut profile =
            BootServiceSetPolicyProfile::new_with_runtime_memory(roots[side], memory[side])
                .ok_or(M1MachineSourceError::InputMismatch)?;
        profile = profile
            .with_ordinary_peer_exports(&ordinary_peer_exports)
            .ok_or(M1MachineSourceError::InputMismatch)?;
        if let Some(selection) = normal.assembler_profile().source_selection() {
            if selection != crate::qemu_virt_m1_c3::m1_normal_native_source_selection() {
                return Err(M1MachineSourceError::InputMismatch);
            }
            profile = profile
                .with_ordinary_environment_target(
                    selection.action().source_object_id,
                    crate::qemu_virt_m1_c3::M1_NORMAL_ENVIRONMENT_INSTANCE,
                )
                .ok_or(M1MachineSourceError::InputMismatch)?;
            if side == 1 {
                profile = profile
                    .with_ordinary_bulk_windows(&normal_bulk_windows)
                    .and_then(|profile| {
                        profile.with_ordinary_memory_profiles(&normal_memory_profiles)
                    })
                    .ok_or(M1MachineSourceError::InputMismatch)?;
            }
        }
        if side == 0 {
            profile = profile
                .with_ordinary_memory_profiles(&ordinary_memory_profiles)
                .ok_or(M1MachineSourceError::InputMismatch)?;
            profile = profile
                .with_ordinary_bulk_windows(&ordinary_bulk_windows)
                .ok_or(M1MachineSourceError::InputMismatch)?;
            if let Some((source, instance)) = system.ordinary_identity_target() {
                profile = profile
                    .with_ordinary_identity_target(source, instance)
                    .ok_or(M1MachineSourceError::InputMismatch)?;
            }
            profile = profile
                .with_ordinary_device_policy(crate::qemu_virt_m1_c3::ordinary_uart_device_policy())
                .and_then(|profile| {
                    if let Some((source, instance)) = system.ordinary_uart_target() {
                        profile.with_ordinary_uart_target(source, instance)
                    } else {
                        Some(profile)
                    }
                })
                .ok_or(M1MachineSourceError::InputMismatch)?;
        }
        sources[side] = emit_m1_local_kernel_source(
            machine_policy_epoch,
            side == 0,
            profile,
            placement[side],
            kernel_policy[side],
        )
        .map_err(M1MachineSourceError::Profile)?;
    }
    Ok(sources)
}

/// Assemble canonical local bundles from original owners, then run the complete approval gate.
///
/// `kernels` are the exact converted kernel artifacts, ordered SYSTEM then NORMAL; each must
/// carry the approved local kernel digest checked by the approval gate. `kernel_sources` are the
/// exact pre-ELF compilation inputs. They must regenerate byte for byte from the final Manifest.
/// This equality is a data check; the caller must retain the real native build relationship
/// between those inputs and the ELFs.
pub fn assemble_approved_m1_boot_source(
    system: &M1SystemRootArtifacts,
    normal: &M1NormalRootArtifacts,
    kernels: [&KernelElfArtifact; 2],
    kernel_policy: [KernelElfBuildPolicy; 2],
    kernel_sources: [&str; 2],
    manifest: MachineGenerationManifest<'_, '_>,
    generation_sequence: u64,
) -> Result<Vec<u8>, M1MachineSourceError> {
    check_shared_input(system, normal)?;
    let topology = manifest
        .m1_boot_topology()
        .ok_or(M1MachineSourceError::InputMismatch)?;
    let placement = manifest
        .m1_kernel_bootstrap_profiles()
        .ok_or(M1MachineSourceError::InputMismatch)?;
    if system.raw_profile() != topology.raw_store_root_build_profile() {
        return Err(M1MachineSourceError::InputMismatch);
    }
    let approved = [topology.system(), topology.normal()];
    for side in 0..2 {
        check_m1_local_kernel_source(
            kernel_sources[side],
            manifest.machine_policy_epoch(),
            approved[side],
            placement[side],
            kernel_policy[side],
        )
        .map_err(M1MachineSourceError::Profile)?;
        if kernel_policy[side].kernel_image_bytes_object
            != approved[side].kernel_image_object_index()
        {
            return Err(M1MachineSourceError::InputMismatch);
        }
    }
    let system_roots = system
        .root_profiles()
        .map_err(M1MachineSourceError::Artifact)?;
    let normal_roots = normal
        .root_profiles()
        .map_err(M1MachineSourceError::Artifact)?;
    let system_bundle = encode_boot_bundle(&build_bundle_spec(
        &system_roots,
        &system.root_objects(),
        kernels[0],
        generation_sequence,
    ))
    .map_err(M1MachineSourceError::Bundle)?;
    let normal_bundle = encode_boot_bundle(&build_bundle_spec(
        &normal_roots,
        &normal.root_objects(),
        kernels[1],
        generation_sequence,
    ))
    .map_err(M1MachineSourceError::Bundle)?;
    let system_provenance = system
        .provenance_attestations()
        .map(|record| record.as_slice());
    let normal_provenance = normal
        .provenance_attestations()
        .map(|record| record.as_slice());
    encode_approved_m1_boot_source(
        &system_bundle,
        &normal_bundle,
        &system_provenance,
        &normal_provenance,
        kernels[0],
        kernels[1],
        manifest,
        generation_sequence,
    )
    .map_err(M1MachineSourceError::Source)
}

fn check_shared_input(
    system: &M1SystemRootArtifacts,
    normal: &M1NormalRootArtifacts,
) -> Result<(), M1MachineSourceError> {
    if system.raw_profile() != normal.assembler_profile().raw_store_profile()
        || system.package().catalog_binding() != normal.assembler().catalog_binding()
    {
        return Err(M1MachineSourceError::InputMismatch);
    }
    Ok(())
}

#[cfg(test)]
#[path = "m1_machine_source_tests.rs"]
mod tests;
