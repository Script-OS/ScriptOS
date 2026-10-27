// Actual ELF/profile controls for the original complete-source bulk input gate.
// Kernel digests below are shape inputs for this leaf check, not actual kernel approval.
#[test]
#[ignore = "requires captured Native18 nine-root inputs in SCRIPTOS_M1_NATIVE_INPUT_DIR"]
fn actual_ordinary_assembler_window_requires_exact_system_inputs() {
    use crate::{
        c3_system_boot::C3SystemRootBuildPolicy,
        m1_system_boot::build_m1_system_root_artifacts,
        qemu_virt_m1_c3 as machine,
        system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
    };
    let directory = std::path::PathBuf::from(
        std::env::var_os("SCRIPTOS_M1_NATIVE_INPUT_DIR").expect("actual input directory"),
    );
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
    let elfs =
        names.map(|name| std::fs::read(directory.join(format!("system/{name}.elf"))).unwrap());
    let contracts = names.map(|name| {
        [
            "compiler.txt",
            "target.json",
            "cargo.json",
            "codegen.txt",
            "linker.ld",
        ]
        .map(|file| {
            std::fs::read(directory.join("contracts/system").join(name).join(file)).unwrap()
        })
    });
    let identities: [[u8; 32]; 4] = [
        "source-revision",
        "source-content",
        "environment",
        "builder",
    ]
    .map(|name| {
        std::fs::read(directory.join(format!("identities/{name}.bin")))
            .unwrap()
            .try_into()
            .unwrap()
    });
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    // This explicit test roster precedes artifact construction; ELF observations do not approve keys.
    let keys = crate::test_provenance_keys();
    let limits = machine::m1_root_memory(machine::M1_SYSTEM_ROLES);
    let memory = BootServiceSetMemoryPolicyProfile {
        roots: &limits,
        workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
        ..machine::SYSTEM_MEMORY_POLICY
    };
    let packages = ["service-loader", "ready-reporter", "consumer", "provider1",
        "uart", "terminal", "identity", "credential"].map(|name| {
        let path = directory.join("ordinary").join(name);
        let manifest = std::fs::read(path.join("package.manifest")).unwrap();
        let parsed = shared::package_manifest::PackageManifest::parse(&manifest).unwrap();
        let objects = (0..parsed.counts()[0]).map(|index|
            std::fs::read(path.join(parsed.object(index).unwrap().path)).unwrap()).collect::<Vec<_>>();
        (manifest, objects, std::fs::read(path.join("package.provenance")).unwrap())
    });
    let object_slices = packages.each_ref().map(|(_, objects, _)|
        objects.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let inputs = core::array::from_fn(|index| crate::dependency_bindings::PackageInput {
        manifest: &packages[index].0, objects: &object_slices[index], provenance: &packages[index].2,
    });
    let (checked_source, _) = crate::boot_native_source::qemu_system_service_source(
        &inputs, &machine::m1_ordinary_named_grant_sources(),
        machine::PROVENANCE_TRUST_POLICY_EPOCH, &machine::TRUSTED_PROVENANCE_KEYS).unwrap();
    let identity = checked_source.deployment_instance("identity").unwrap();
    let source_id = checked_source.selection().action().source_object_id;
    let checked_source = checked_source.with_ordinary_bulk_windows(
        &machine::m1_ordinary_bulk_window_profiles(source_id, identity)).unwrap();
    assert_eq!(checked_source.selection(), machine::m1_system_native_source_selection());
    let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
        machine::m1_raw_store_root_profile(),
        true,
        11,
    )
    .unwrap()
    .with_source(machine::m1_system_native_source_selection())
    .unwrap();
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
        core::array::from_fn(|index| SystemRootBuildProvenance {
            source_revision_digest: identities[0],
            source_content_digest: identities[1],
            native_build: NativeBuildContract {
                compiler: &contracts[index][0],
                target_spec: &contracts[index][1],
                cargo: &contracts[index][2],
                codegen: &contracts[index][3],
                linker_script: &contracts[index][4],
            },
            build_environment_digest: identities[2],
            builder_identity: identities[3],
            trust_policy_epoch: machine::PROVENANCE_TRUST_POLICY_EPOCH,
            signing_key: &signing,
        }),
        machine::bootstrap_catalog_binding(),
        &keys,
        profile,
        Some(&checked_source),
        &memory, &[], None,
    )
    .unwrap();
    let roots = artifacts.root_profiles().unwrap();
    fn approve<'a>(
        system: bool,
        roots: &'a [MachineBootRootProfile<'a>],
        memory: &'a BootServiceSetMemoryPolicyProfile<'a>,
    ) -> Option<M1WorkspaceBootPolicyProfile<'a>> {
        M1WorkspaceBootPolicyProfile::new(
            system,
            BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory)?,
            [0x31; 32],
            [0x32; 32],
            [0x33; 32],
        )
    }
    let plan = RootImagePlanView::parse(artifacts.assembler().plan()).unwrap();
    let handles =
        InitialHandlePlanView::parse(artifacts.assembler().initial_handle_plan()).unwrap();
    assert!(approved_bulk_windows_match_inputs(
        8,
        approve(true, &roots, &memory).unwrap(),
        plan,
        handles
    ));
    assert_eq!(roots[8].bulk_buffer_windows.len(), 3);
    for case in 0..6 {
        let mut profiles = roots[8].bulk_buffer_windows.to_vec();
        match case {
            0 => profiles[2].mode = MachineBulkBufferMode::WriteTransferred,
            1 => profiles[2].buffer_operation_budget = 2,
            2 => profiles[2].page_count = 1,
            3 => {
                profiles[2].endpoint_client_slot =
                    shared::system_boot::ASSEMBLER_PACKAGE_CLIENT_SLOT
            }
            4 => profiles[2].owner_mapping_index = profiles[0].owner_mapping_index,
            5 => profiles.swap(0, 2),
            _ => unreachable!(),
        }
        let mut changed = roots;
        changed[8].bulk_buffer_windows = &profiles;
        assert!(
            approve(true, &changed, &memory).is_none_or(|approved| {
                !approved_bulk_windows_match_inputs(8, approved, plan, handles)
            }),
            "reapproved ordinary profile drift {case}"
        );
    }
    // The leaf must also check the actual serialized MM client, not merely its profile key.
    for case in 0..3 {
        let mut intents = (0..handles.header().entry_count as usize)
            .map(|index| handles.intent(index).unwrap())
            .collect::<Vec<_>>();
        let mm = intents
            .iter_mut()
            .find(|intent| intent.target_slot == shared::system_boot::ASSEMBLER_MEMORY_CLIENT_SLOT)
            .unwrap();
        match case {
            0 => mm.source_root_index = 2,
            1 => mm.interface_revision += 1,
            2 => mm.resource_units += 1,
            _ => unreachable!(),
        }
        let bytes =
            encode_initial_handle_plan(handles.header().grant_policy_revision, &intents).unwrap();
        let changed = InitialHandlePlanView::parse(&bytes).unwrap();
        assert!(
            !approved_bulk_windows_match_inputs(
                8,
                approve(true, &roots, &memory).unwrap(),
                plan,
                changed
            ),
            "serialized MM client drift {case}"
        );
    }
    // Use the captured NORMAL ELF owners too; old tracked C4 fixture manifests are a different generation.
    let names = ["pm", "mm", "audit", "assembler"];
    let normal_elfs =
        names.map(|name| std::fs::read(directory.join(format!("normal/{name}.elf"))).unwrap());
    let normal_contracts = names.map(|name| {
        [
            "compiler.txt",
            "target.json",
            "cargo.json",
            "codegen.txt",
            "linker.ld",
        ]
        .map(|file| {
            std::fs::read(directory.join("contracts/normal").join(name).join(file)).unwrap()
        })
    });
    let normal_limits = machine::m1_root_memory(machine::M1_NORMAL_ROLES);
    let normal_memory = BootServiceSetMemoryPolicyProfile {
        roots: &normal_limits,
        workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
        ..machine::SYSTEM_MEMORY_POLICY
    };
    let normal = crate::m1_normal_boot::build_m1_normal_root_artifacts(
        normal_elfs.each_ref().map(Vec::as_slice),
        core::array::from_fn(|index| C3SystemRootBuildPolicy {
            root_image_bytes_object: index as u32 * 4 + 3,
            stack_bytes: machine::M1_NORMAL_STACK_BYTES[index],
            system_workspace_id: machine::M1_WORKSPACE_IDS[1],
            workspace_generation: machine::M1_WORKSPACE_GENERATION,
            identity_policy_revision: machine::M1_IDENTITY_POLICY_REVISION,
            charge_policy_revision: machine::M1_CHARGE_POLICY_REVISION,
        }),
        core::array::from_fn(|index| SystemRootBuildProvenance {
            source_revision_digest: identities[0],
            source_content_digest: identities[1],
            native_build: NativeBuildContract {
                compiler: &normal_contracts[index][0],
                target_spec: &normal_contracts[index][1],
                cargo: &normal_contracts[index][2],
                codegen: &normal_contracts[index][3],
                linker_script: &normal_contracts[index][4],
            },
            build_environment_digest: identities[2],
            builder_identity: identities[3],
            trust_policy_epoch: machine::PROVENANCE_TRUST_POLICY_EPOCH,
            signing_key: &signing,
        }),
        machine::bootstrap_catalog_binding(),
        &keys,
        shared::boot_policy::M1AssemblerRootBuildProfile::new(
            machine::m1_raw_store_root_profile(),
            false,
            11,
        )
        .unwrap(),
        &normal_memory,
    )
    .unwrap();
    let normal_roots = normal.root_profiles().unwrap();
    let normal_plan = RootImagePlanView::parse(normal.assembler().plan()).unwrap();
    let normal_handles =
        InitialHandlePlanView::parse(normal.assembler().initial_handle_plan()).unwrap();
    assert_eq!(normal_roots[3].bulk_buffer_windows.len(), 2);
    assert!(approved_bulk_windows_match_inputs(
        3,
        approve(false, &normal_roots, &normal_memory).unwrap(),
        normal_plan,
        normal_handles
    ));
    let mut changed = normal_roots;
    changed[3].bulk_buffer_windows = roots[8].bulk_buffer_windows;
    assert!(
        approve(false, &changed, &normal_memory).is_none_or(|approved| {
            !approved_bulk_windows_match_inputs(3, approved, plan, handles)
        })
    );
}
