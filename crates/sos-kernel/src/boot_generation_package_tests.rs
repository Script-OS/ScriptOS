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
    let system = profiles.len() == shared::boot_policy::M1_SYSTEM_ROOT_COUNT as usize;
    let policy = ManifestBootRootPolicy::new_m1(machine::MACHINE_POLICY_EPOCH, system, set)
        .ok_or(BootGenerationVerificationError::RootSetPolicyDenied)?;
    let identity = shared::boot_bundle::M1LocalSourceIdentity::new(
        1,
        1,
        1,
        [0xA5; 32],
        system,
        machine::M1_WORKSPACE_IDS[usize::from(!system)],
        if system { 4096 } else { 8192 },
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
        workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
        roots: &limits,
        ..machine::SYSTEM_MEMORY_POLICY
    };
    let ordinary = ["service-loader", "ready-reporter", "consumer", "provider1",
        "uart", "terminal", "identity", "credential"].map(|name| {
        let path = input.join("ordinary").join(name);
        let manifest = std::fs::read(path.join("package.manifest")).unwrap();
        let parsed = shared::package_manifest::PackageManifest::parse(&manifest).unwrap();
        let objects = (0..parsed.counts()[0]).map(|index|
            std::fs::read(path.join(parsed.object(index).unwrap().path)).unwrap()).collect::<Vec<_>>();
        (manifest, objects, std::fs::read(path.join("package.provenance")).unwrap())
    });
    let object_slices = ordinary.each_ref().map(|(_, objects, _)|
        objects.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let package_inputs = core::array::from_fn(|index| packaging::dependency_bindings::PackageInput {
        manifest: &ordinary[index].0, objects: &object_slices[index], provenance: &ordinary[index].2,
    });
    let (checked_source, _) = packaging::boot_native_source::qemu_system_service_source(
        &package_inputs, &machine::m1_ordinary_named_grant_sources(),
        machine::PROVENANCE_TRUST_POLICY_EPOCH, &machine::TRUSTED_PROVENANCE_KEYS).unwrap();
    let identity = checked_source.deployment_instance("identity").unwrap();
    let source_id = checked_source.selection().action().source_object_id;
    let checked_source = checked_source.with_ordinary_bulk_windows(
        &machine::m1_ordinary_bulk_window_profiles(source_id, identity)).unwrap();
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
        Some(&checked_source),
        &memory,
        &[],
        None,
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

    // Consume the actual SYSTEM Assembler's three independently approved windows. Reapproval
    // of a changed profile or handle digest must not weaken the production consumer contract.
    let assembler = shared::boot_policy::M1_SYSTEM_ROOT_COUNT as usize - 1;
    let assembler_windows = profiles[assembler].bulk_buffer_windows;
    assert_eq!(assembler, 8);
    assert_eq!(assembler_windows.len(), 3);
    let denied_assembler = BootGenerationVerificationError::BulkBufferWindowPolicyDenied {
        root_index: assembler as u32,
    };
    for case in 0..15 {
        let mut changed = assembler_windows.to_vec();
        match case {
            0 => {
                changed.pop();
            }
            1 => changed.swap(0, 1),
            2 => changed[2].owner_mapping_index = changed[0].owner_mapping_index,
            3 => changed[2].profile_key = shared::kernel_abi::BulkBufferProfileKey::new(4).unwrap(),
            4 => changed[2].endpoint_client_slot = boot::ASSEMBLER_RAW_CLIENT_SLOT,
            5 => changed[2].page_count -= 1,
            6 => changed[2].mode = shared::boot_policy::MachineBulkBufferMode::WriteTransferred,
            7 => changed[2].buffer_operation_budget = 0,
            8 => changed[2].buffer_operation_budget += 1,
            9 => changed[2].buffer_deadline_window_ticks -= 1,
            10 => changed[0].page_count -= 1,
            11 => changed[1].endpoint_client_slot = boot::ASSEMBLER_PACKAGE_CLIENT_SLOT,
            12 => changed[2].owner_mapping_index = 0,
            13 => changed[2].owner_mapping_index = MAX_ROOT_IMAGE_MAPPINGS as u32 - 1,
            14 => changed.clear(),
            _ => unreachable!(),
        }
        let mut changed_profiles = profiles;
        changed_profiles[assembler].bulk_buffer_windows = &changed;
        let result = verify(&spec, &changed_profiles, &memory);
        assert!(
            result == Err(denied_assembler)
                || result == Err(BootGenerationVerificationError::RootSetPolicyDenied),
            "assembler profile case {case}: {result:?}"
        );
    }
    let assembler_handle_object = assembler * 4 + 2;
    let assembler_handles =
        InitialHandlePlanView::parse(&spec.objects[assembler_handle_object].bytes).unwrap();
    let assembler_intents: Vec<_> = (0..assembler_handles.header().entry_count as usize)
        .map(|index| assembler_handles.intent(index).unwrap())
        .collect();
    for case in 0..9 {
        let mut changed = assembler_intents.clone();
        let mm = changed
            .iter_mut()
            .find(|intent| intent.target_slot == boot::ASSEMBLER_MEMORY_CLIENT_SLOT)
            .unwrap();
        match case {
            0 => {
                mm.source_kind = BootHandleSourceKind::M1SystemEndpointClient;
                mm.source_root_index = shared::boot_root::NO_ROOT_INDEX;
                mm.interface_id = shared::package_catalog_service::INTERFACE_ID;
                mm.interface_revision = shared::package_catalog_service::INTERFACE_REVISION;
                mm.resource_units = boot::PACKAGE_QUEUE_UNITS;
            }
            1 => mm.source_root_index = C3_RAW_STORE_ROOT_INDEX,
            2 => mm.interface_id = RAW_STORE_SERVICE_INTERFACE_ID,
            3 => {
                mm.interface_revision =
                    shared::memory_service::C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION
            }
            4 => mm.rights |= shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE,
            5 => mm.operation_budget += 1,
            6 => mm.delegation_depth = 1,
            7 => mm.resource_key ^= 0x100,
            8 => mm.resource_units -= 1,
            _ => unreachable!(),
        }
        let mut changed_spec = spec.clone();
        changed_spec.objects[assembler_handle_object].bytes =
            encode_initial_handle_plan(assembler_handles.header().grant_policy_revision, &changed)
                .unwrap();
        let digest = object_digest(
            BootObjectKind::InitialHandlePlan,
            &changed_spec.objects[assembler_handle_object].bytes,
        );
        let mut grants = profiles[assembler].initial_handles.to_vec();
        for grant in &mut grants {
            grant.initial_handle_plan_digest = digest;
        }
        let mut changed_profiles = profiles;
        changed_profiles[assembler].initial_handle_plan_digest = digest;
        changed_profiles[assembler].initial_handles = &grants;
        assert!(
            verify(&changed_spec, &changed_profiles, &memory).is_err(),
            "assembler MM route case {case}"
        );
    }
    let assembler_image = RootImagePlanView::parse(&spec.objects[assembler * 4].bytes).unwrap();
    assert!(!bulk_buffer_windows_match_root(assembler as u32, profiles[assembler].root_role_id,
        boot::ASSEMBLER_ENTRY_CONTRACT_ID, profiles[assembler].direct_dependency_mask,
        assembler_image, assembler_handles, profiles[3].driver_dma_windows, assembler_windows));
    for (index, role, entry, mask) in [
        (
            3,
            profiles[assembler].root_role_id,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            profiles[assembler].direct_dependency_mask,
        ),
        (
            10,
            profiles[assembler].root_role_id,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            profiles[assembler].direct_dependency_mask,
        ),
        (
            8,
            99,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            profiles[assembler].direct_dependency_mask,
        ),
        (
            8,
            profiles[assembler].root_role_id,
            boot::PACKAGE_ENTRY_CONTRACT_ID,
            profiles[assembler].direct_dependency_mask,
        ),
        (
            8,
            profiles[assembler].root_role_id,
            boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            1 << boot::C3_MM_ROOT_INDEX,
        ),
    ] {
        assert!(!bulk_buffer_windows_match_root(
            index,
            role,
            entry,
            mask,
            assembler_image,
            assembler_handles,
            &[],
            assembler_windows
        ));
    }
    // The generic non-MM route remains closed even for an otherwise exact ordinary window.
    assert!(!ordinary_bulk_buffer_window_matches_handle(
        assembler as u32,
        assembler_handles,
        assembler_windows[2]
    ));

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

    // The same captured C input contains NORMAL's actual four roots. Its two original
    // windows route to authenticated peer imports, while its MM client remains local.
    let normal_elfs: [Vec<u8>; 4] = ["pm", "mm", "audit", "assembler"]
        .map(|name| std::fs::read(input.join("normal").join(std::format!("{name}.elf"))).unwrap());
    let normal_limits = machine::m1_root_memory(machine::M1_NORMAL_ROLES);
    let normal_memory = BootServiceSetMemoryPolicyProfile {
        workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
        roots: &normal_limits,
        ..machine::SYSTEM_MEMORY_POLICY
    };
    let normal = packaging::m1_normal_boot::build_m1_normal_root_artifacts(
        normal_elfs.each_ref().map(Vec::as_slice),
        core::array::from_fn(|index| C3SystemRootBuildPolicy {
            root_image_bytes_object: index as u32 * 4 + 3,
            stack_bytes: machine::M1_NORMAL_STACK_BYTES[index],
            system_workspace_id: machine::M1_WORKSPACE_IDS[1],
            workspace_generation: machine::M1_WORKSPACE_GENERATION,
            identity_policy_revision: machine::M1_IDENTITY_POLICY_REVISION,
            charge_policy_revision: machine::M1_CHARGE_POLICY_REVISION,
        }),
        core::array::from_fn(|_| provenance()),
        machine::bootstrap_catalog_binding(),
        &trusted,
        M1AssemblerRootBuildProfile::new(machine::m1_raw_store_root_profile(), false, 11).unwrap(),
        &normal_memory,
    )
    .unwrap();
    let normal_kernel = build_kernel_elf_artifact(
        &std::fs::read(input.join("normal-kernel.elf")).unwrap(),
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 17,
            stack_bytes: machine::M1_KERNEL_STACK_BYTES,
            page_table_bytes: machine::M1_KERNEL_PAGE_TABLE_BYTES,
        },
    )
    .unwrap();
    let normal_profiles = normal.root_profiles().unwrap();
    let mut normal_spec = BootBundleSpec {
        generation_sequence: 1,
        roots: Vec::new(),
        objects: Vec::new(),
    };
    for (index, parts) in normal.root_objects().into_iter().enumerate() {
        for (kind, bytes) in [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
        ]
        .into_iter()
        .zip(parts)
        {
            normal_spec.objects.push(BootBundleObject {
                kind,
                bytes: bytes.to_vec(),
            });
        }
        let profile = normal_profiles[index];
        normal_spec.roots.push(BootBundleRoot {
            root_role_id: profile.root_role_id,
            pm_genesis: profile.pm_genesis,
            kernel_abi_revision: profile.kernel_abi_revision,
            root_image_plan_object: index as u32 * 4,
            execution_context_object: index as u32 * 4 + 1,
            initial_handle_plan_object: index as u32 * 4 + 2,
            dependencies: (0..4)
                .filter(|bit| profile.direct_dependency_mask & (1 << bit) != 0)
                .collect(),
        });
    }
    for (kind, bytes) in [
        (BootObjectKind::KernelBootstrapPlan, normal_kernel.plan()),
        (BootObjectKind::KernelImageBytes, normal_kernel.image()),
    ] {
        normal_spec.objects.push(BootBundleObject {
            kind,
            bytes: bytes.to_vec(),
        });
    }
    verify(&normal_spec, &normal_profiles, &normal_memory).unwrap();
    let normal_index = 3;
    let normal_windows = normal_profiles[normal_index].bulk_buffer_windows;
    assert_eq!(normal_windows.len(), 2);
    let normal_denied =
        BootGenerationVerificationError::BulkBufferWindowPolicyDenied { root_index: 3 };
    for case in 0..8 {
        let mut changed = normal_windows.to_vec();
        match case {
            0 => changed.push(assembler_windows[2]),
            1 => changed[1].owner_mapping_index = changed[0].owner_mapping_index,
            2 => changed[0].endpoint_client_slot = boot::ASSEMBLER_MEMORY_CLIENT_SLOT,
            3 => changed[0].page_count -= 1,
            4 => changed[1].mode = shared::boot_policy::MachineBulkBufferMode::ReadBorrowed,
            5 => changed[0].buffer_operation_budget += 1,
            6 => changed[1].buffer_deadline_window_ticks -= 1,
            7 => changed.clear(),
            _ => unreachable!(),
        }
        let mut changed_profiles = normal_profiles;
        changed_profiles[normal_index].bulk_buffer_windows = &changed;
        let result = verify(&normal_spec, &changed_profiles, &normal_memory);
        assert!(
            result == Err(normal_denied)
                || result == Err(BootGenerationVerificationError::RootSetPolicyDenied),
            "NORMAL profile case {case}: {result:?}"
        );
    }
    let normal_handle_object = normal_index * 4 + 2;
    let normal_handles =
        InitialHandlePlanView::parse(&normal_spec.objects[normal_handle_object].bytes).unwrap();
    let normal_intents: Vec<_> = (0..normal_handles.header().entry_count as usize)
        .map(|index| normal_handles.intent(index).unwrap())
        .collect();
    for case in 0..5 {
        let mut changed = normal_intents.clone();
        let peer = changed
            .iter_mut()
            .find(|intent| intent.target_slot == boot::ASSEMBLER_PACKAGE_CLIENT_SLOT)
            .unwrap();
        match case {
            0 => {
                peer.source_kind = BootHandleSourceKind::EndpointClient;
                peer.source_root_index = 1;
            }
            1 => peer.resource_key ^= 0x100,
            2 => peer.interface_revision += 1,
            3 => peer.operation_budget += 1,
            4 => peer.resource_units += 1,
            _ => unreachable!(),
        }
        let bytes =
            encode_initial_handle_plan(normal_handles.header().grant_policy_revision, &changed);
        // Unknown imported interface revisions are rejected by the original plan codec.
        let Ok(bytes) = bytes else {
            assert_eq!(case, 2);
            continue;
        };
        let mut changed_spec = normal_spec.clone();
        changed_spec.objects[normal_handle_object].bytes = bytes;
        let digest = object_digest(
            BootObjectKind::InitialHandlePlan,
            &changed_spec.objects[normal_handle_object].bytes,
        );
        let mut grants = normal_profiles[normal_index].initial_handles.to_vec();
        for grant in &mut grants {
            grant.initial_handle_plan_digest = digest;
        }
        let mut changed_profiles = normal_profiles;
        changed_profiles[normal_index].initial_handle_plan_digest = digest;
        changed_profiles[normal_index].initial_handles = &grants;
        assert!(
            verify(&changed_spec, &changed_profiles, &normal_memory).is_err(),
            "NORMAL peer route case {case}"
        );
    }
}
