//! Actual Native SYSTEM artifacts through the production semantic verifier. The signer and
//! handoff receipt below are host fixtures; this test grants no runtime/guest authority.

extern crate std;

use super::*;
use ed25519_dalek::SigningKey;
use packaging::{
    boot_bundle::{encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec},
    boot_root::{encode_execution_context, encode_initial_handle_plan},
    c3_system_boot::C3SystemRootBuildPolicy,
    kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy},
    m1_system_boot::build_m1_system_root_artifacts,
    qemu_virt_m1_c3 as machine,
    system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
};
use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, M1AssemblerRootBuildProfile, MachineBootRootProfile,
    },
    build_provenance::TrustedProvenanceKey,
    system_boot as boot,
};
use std::{path::PathBuf, vec::Vec};

fn verify(
    spec: &BootBundleSpec,
    profiles: &[MachineBootRootProfile<'_>],
    memory: &BootServiceSetMemoryPolicyProfile<'_>,
) -> Result<(), BootGenerationVerificationError> {
    let bytes = encode_boot_bundle(spec).unwrap();
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(profiles, memory)
        .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
    let policy = ManifestBootRootPolicy::new_m1(machine::MACHINE_POLICY_EPOCH, true, set)
        .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
    let identity = shared::boot_bundle::M1LocalSourceIdentity::new(
        1,
        1,
        1,
        [0xA5; 32],
        true,
        machine::M1_WORKSPACE_IDS[0],
        4096,
        bytes.len() as u64,
        bundle_digest(&bytes),
    )
    .unwrap();
    let receipt =
        BootBundleAuthenticityReceipt::from_m1_local(identity, machine::MACHINE_POLICY_EPOCH, 1)
            .unwrap();
    let authenticated = verify_authenticated_boot_bundle(&bytes, receipt)?;
    verify_boot_root_plans(authenticated, &policy).map(|_| ())
}

#[test]
#[ignore = "requires actual Native M1 inputs in SCRIPTOS_M1_NATIVE_INPUT_DIR"]
fn actual_m1_package_artifacts_pass_semantics_and_reject_changed_source_window() {
    let input = std::env::var_os("SCRIPTOS_M1_NATIVE_INPUT_DIR")
        .map(PathBuf::from)
        .expect("set SCRIPTOS_M1_NATIVE_INPUT_DIR");
    let names = [
        "pm",
        "mm",
        "audit",
        "block",
        "rng",
        "raw-store",
        "entropy",
        "package",
        "assembler",
    ];
    let elfs: [Vec<u8>; 9] = names
        .map(|name| std::fs::read(input.join("system").join(std::format!("{name}.elf"))).unwrap());
    let key = SigningKey::from_bytes(&[0xA5; 32]);
    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    let provenance = || SystemRootBuildProvenance {
        source_revision_digest: [0xA5; 32],
        source_content_digest: [0xA5; 32],
        native_build: NativeBuildContract {
            compiler: b"semantic-test",
            target_spec: b"semantic-test",
            cargo: b"semantic-test",
            codegen: b"semantic-test",
            linker_script: b"semantic-test",
        },
        build_environment_digest: [0xA5; 32],
        builder_identity: [0xA5; 32],
        trust_policy_epoch: machine::PROVENANCE_TRUST_POLICY_EPOCH,
        signing_key: &key,
    };
    let limits = machine::m1_root_memory(machine::M1_SYSTEM_ROLES);
    let memory = BootServiceSetMemoryPolicyProfile {
        roots: &limits,
        ..machine::SYSTEM_MEMORY_POLICY
    };
    let artifacts = build_m1_system_root_artifacts(
        elfs.each_ref().map(Vec::as_slice),
        core::array::from_fn(|index| C3SystemRootBuildPolicy {
            root_image_bytes_object: index as u32 * 4 + 3,
            stack_bytes: machine::M1_SYSTEM_STACK_BYTES[index],
            system_workspace_id: machine::M1_WORKSPACE_IDS[0],
            workspace_generation: machine::M1_WORKSPACE_GENERATION,
            identity_policy_revision: machine::M1_IDENTITY_POLICY_REVISION,
            charge_policy_revision: machine::M1_CHARGE_POLICY_REVISION,
        }),
        core::array::from_fn(|_| provenance()),
        machine::bootstrap_catalog_binding(),
        &trusted,
        M1AssemblerRootBuildProfile::new(machine::m1_raw_store_root_profile(), true, 11)
            .unwrap()
            .with_source(machine::m1_system_native_source_selection())
            .unwrap(),
        &memory,
    )
    .unwrap();
    let kernel = build_kernel_elf_artifact(
        &std::fs::read(input.join("system-kernel.elf")).unwrap(),
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 37,
            stack_bytes: machine::M1_KERNEL_STACK_BYTES,
            page_table_bytes: machine::M1_KERNEL_PAGE_TABLE_BYTES,
        },
    )
    .unwrap();
    let profiles = artifacts.root_profiles().unwrap();
    let mut spec = BootBundleSpec {
        generation_sequence: 1,
        roots: Vec::new(),
        objects: Vec::new(),
    };
    for (index, parts) in artifacts.root_objects().into_iter().enumerate() {
        for (kind, bytes) in [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
        ]
        .into_iter()
        .zip(parts)
        {
            spec.objects.push(BootBundleObject {
                kind,
                bytes: bytes.to_vec(),
            });
        }
        let profile = profiles[index];
        spec.roots.push(BootBundleRoot {
            root_role_id: profile.root_role_id,
            pm_genesis: profile.pm_genesis,
            kernel_abi_revision: profile.kernel_abi_revision,
            root_image_plan_object: index as u32 * 4,
            execution_context_object: index as u32 * 4 + 1,
            initial_handle_plan_object: index as u32 * 4 + 2,
            dependencies: (0..9)
                .filter(|bit| profile.direct_dependency_mask & (1 << bit) != 0)
                .collect(),
        });
    }
    for (kind, bytes) in [
        (BootObjectKind::KernelBootstrapPlan, kernel.plan()),
        (BootObjectKind::KernelImageBytes, kernel.image()),
    ] {
        spec.objects.push(BootBundleObject {
            kind,
            bytes: bytes.to_vec(),
        });
    }
    verify(&spec, &profiles, &memory).unwrap();

    let package = boot::PACKAGE_ROOT_INDEX;
    let denied = BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
        root_index: package as u32,
    };
    let windows = profiles[package].bulk_buffer_windows;
    assert_eq!(windows.len(), 2);
    // Valid policy shapes with the wrong approved Source contract must reach and fail the
    // actual verifier, even when every object digest and initial grant remains consistent.
    for case in 0..8 {
        let mut changed = windows.to_vec();
        match case {
            0 => changed.clear(),
            1 => {
                changed.pop();
            }
            2 => changed[1].page_count -= 1,
            3 => changed[1].mode = shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            4 => changed[1].endpoint_client_slot = boot::PACKAGE_RAW_CLIENT_SLOT,
            5 => changed[1].profile_key = shared::kernel_abi::BulkBufferProfileKey::new(3).unwrap(),
            6 => changed[1].buffer_operation_budget += 1,
            7 => changed[1].buffer_deadline_window_ticks -= 1,
            _ => unreachable!(),
        }
        let mut policy_profiles = profiles;
        policy_profiles[package].bulk_buffer_windows = &changed;
        assert_eq!(
            verify(&spec, &policy_profiles, &memory),
            Err(denied),
            "profile case {case}"
        );
    }

    // Re-encode and independently approve changed handles so rejection cannot be explained
    // by a stale digest. Only the exact MM route, rights and single-operation grant succeed.
    let handle_object = package * 4 + 2;
    let handle_plan = InitialHandlePlanView::parse(&spec.objects[handle_object].bytes).unwrap();
    let intents: Vec<_> = (0..handle_plan.header().entry_count as usize)
        .map(|index| handle_plan.intent(index).unwrap())
        .collect();
    for case in 0..8 {
        let mut changed_intents = intents.clone();
        let mm = changed_intents
            .iter_mut()
            .find(|intent| intent.target_slot == boot::PACKAGE_MEMORY_CLIENT_SLOT)
            .unwrap();
        match case {
            0 => mm.source_root_index = boot::C3_RAW_STORE_ROOT_INDEX,
            1 => {
                mm.interface_revision =
                    shared::memory_service::C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION
            }
            2 => mm.interface_id = RAW_STORE_SERVICE_INTERFACE_ID,
            3 => mm.rights |= shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE,
            4 => mm.delegation_depth = 1,
            5 => mm.operation_budget += 1,
            6 => mm.resource_key ^= 0x100,
            7 => mm.resource_units -= 1,
            _ => unreachable!(),
        }
        let mut changed_spec = spec.clone();
        changed_spec.objects[handle_object].bytes = encode_initial_handle_plan(
            handle_plan.header().grant_policy_revision,
            &changed_intents,
        )
        .unwrap();
        let digest = object_digest(
            BootObjectKind::InitialHandlePlan,
            &changed_spec.objects[handle_object].bytes,
        );
        let mut grants = profiles[package].initial_handles.to_vec();
        for grant in &mut grants {
            grant.initial_handle_plan_digest = digest;
        }
        let mut policy_profiles = profiles;
        policy_profiles[package].initial_handle_plan_digest = digest;
        policy_profiles[package].initial_handles = &grants;
        assert!(
            verify(&changed_spec, &policy_profiles, &memory).is_err(),
            "MM route case {case}"
        );
    }

    let context_object = package * 4 + 1;
    let mut context = BootExecutionContextPlan::parse(&spec.objects[context_object].bytes).unwrap();
    context.root_role_id = 99;
    let mut wrong_role_spec = spec.clone();
    wrong_role_spec.roots[package].root_role_id = context.root_role_id;
    wrong_role_spec.objects[context_object].bytes = encode_execution_context(context).unwrap();
    let mut wrong_role_profiles = profiles;
    wrong_role_profiles[package].root_role_id = context.root_role_id;
    wrong_role_profiles[package].execution_context_digest = object_digest(
        BootObjectKind::ExecutionContext,
        &wrong_role_spec.objects[context_object].bytes,
    );
    let mut wrong_limits = limits;
    wrong_limits[package].root_role_id = context.root_role_id;
    let wrong_memory = BootServiceSetMemoryPolicyProfile {
        roots: &wrong_limits,
        ..memory
    };
    assert_eq!(
        verify(&wrong_role_spec, &wrong_role_profiles, &wrong_memory),
        Err(denied)
    );

    // The same actual image cannot alias Raw and Source storage or impersonate another owner.
    let image = RootImagePlanView::parse(&spec.objects[package * 4].bytes).unwrap();
    let handles = InitialHandlePlanView::parse(&spec.objects[handle_object].bytes).unwrap();
    let mut aliased = [windows[0], windows[1]];
    aliased[1].owner_mapping_index = aliased[0].owner_mapping_index;
    assert!(!bulk_buffer_windows_match_root(
        package as u32,
        profiles[package].root_role_id,
        boot::PACKAGE_ENTRY_CONTRACT_ID,
        profiles[package].direct_dependency_mask,
        image,
        handles,
        &[],
        &aliased
    ));
    assert!(!bulk_buffer_windows_match_root(
        boot::ASSEMBLER_ROOT_INDEX as u32,
        profiles[package].root_role_id,
        boot::PACKAGE_ENTRY_CONTRACT_ID,
        profiles[package].direct_dependency_mask,
        image,
        handles,
        &[],
        windows
    ));
    assert!(!ordinary_bulk_buffer_window_matches_handle(
        package as u32,
        handles,
        windows[1]
    ));
}
