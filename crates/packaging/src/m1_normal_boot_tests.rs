use super::*;
use crate::{c3_profile::emit_m1_assembler_root_source, system_root_package::NativeBuildContract};
use ed25519_dalek::SigningKey;
use shared::boot_policy::{
    M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1RawStoreRootBuildProfile,
    MachineBootRootMemoryPolicy, M1_RAW_STORE_CALLERS,
};
use shared::raw_store::RawStoreDomainId;

const ROLES: [u64; 4] = [1, 2, 3, 11];
const STACKS: [u64; 4] = [64 * 1024, 128 * 1024, 64 * 1024, 256 * 1024];

fn profile() -> M1AssemblerRootBuildProfile {
    let domains = [90, 10, 70, 20, 80, 30, 50, 40, 60];
    let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[index],
        domain: RawStoreDomainId::new(domains[index]).unwrap(),
        operation_mask: match index {
            0 => 7,
            3 | 5 => 511,
            4 | 6 => shared::raw_store_service::raw_store_boot_operation_mask(
                &shared::system_boot::M1_AUDIT_RAW_OPERATIONS,
            )
            .unwrap(),
            _ => 1,
        },
    });
    let raw = M1RawStoreRootBuildProfile::new(
        M1RawStorePolicyProfile::new(&rows).unwrap(),
        6,
        3,
        8,
        11,
        2,
        11,
    )
    .unwrap();
    M1AssemblerRootBuildProfile::new(raw, false, 11).unwrap()
}

fn policies() -> [C3SystemRootBuildPolicy; 4] {
    core::array::from_fn(|index| C3SystemRootBuildPolicy {
        root_image_bytes_object: index as u32 * 4 + 3,
        stack_bytes: STACKS[index],
        system_workspace_id: 2,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    })
}

fn provenance<'a>(key: &'a SigningKey) -> [SystemRootBuildProvenance<'a>; 4] {
    core::array::from_fn(|_| SystemRootBuildProvenance {
        source_revision_digest: [0xA5; 32],
        source_content_digest: [0xA5; 32],
        native_build: NativeBuildContract {
            compiler: b"syntheticNativeBuild",
            target_spec: b"syntheticNativeBuild",
            cargo: b"syntheticNativeBuild",
            codegen: b"syntheticNativeBuild",
            linker_script: b"syntheticNativeBuild",
        },
        build_environment_digest: [0xA5; 32],
        builder_identity: [0xA5; 32],
        trust_policy_epoch: 7,
        signing_key: key,
    })
}

fn catalog(bytes: u64) -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], bytes, [3; 32]).unwrap()
}

fn memory_roots() -> [MachineBootRootMemoryPolicy; 4] {
    // Use the original published QEMU role ceilings, without choosing a larger test budget.
    ROLES.map(|role| {
        *crate::qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY
            .roots
            .iter()
            .find(|root| root.root_role_id == role)
            .unwrap()
    })
}

fn memory(roots: &[MachineBootRootMemoryPolicy]) -> BootServiceSetMemoryPolicyProfile<'_> {
    BootServiceSetMemoryPolicyProfile {
        workspace: crate::qemu_virt_m1_c3::M1_WORKSPACE_MEMORY_LIMITS,
        roots,
        ..crate::qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY
    }
}

#[test]
fn assembler_startup_floor_is_shared_and_rejects_invalid_selectors() {
    use crate::boot_root::{
        encode_assembler_boot_provisioning_startup_data, encode_m1_pm_startup_data,
        encode_no_environment_startup_data,
    };
    use crate::m1_boot_source::{minimum_startup_memory_usage, M1BootSourceEncodeError};
    use shared::{
        boot_policy::M1BootEntryRole, startup_abi::*, system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
    };

    let static_usage = MemoryPageLimits {
        virtual_pages: 3,
        preserve_pages: 2,
        resident_pages: 3,
    };
    let minimum = MemoryPageLimits {
        virtual_pages: 43,
        preserve_pages: 42,
        resident_pages: 43,
    };
    for catalog_bytes in [
        shared::bootstrap_catalog::HEADER_BYTES as u64,
        shared::bootstrap_catalog::MAX_BYTES as u64,
    ] {
        let bytes = encode_assembler_boot_provisioning_startup_data(
            ASSEMBLER_ENTRY_CONTRACT_ID,
            catalog(catalog_bytes),
            &crate::boot_root::encode_provenance_trust_preimage(
                crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            )
            .unwrap(),
        )
        .unwrap();
        for system in [true, false] {
            assert_eq!(
                minimum_startup_memory_usage(
                    system,
                    M1BootEntryRole::Assembler,
                    static_usage,
                    StartupDataView::parse(&bytes).unwrap()
                ),
                Ok(minimum)
            );
        }
    }
    let valid = encode_assembler_boot_provisioning_startup_data(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog(146),
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    )
    .unwrap();
    let wrong_entry = encode_assembler_boot_provisioning_startup_data(
        EntryContractId::new([0x79; 16]).unwrap(),
        catalog(146),
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    )
    .unwrap();
    let no_selector = encode_no_environment_startup_data(ASSEMBLER_ENTRY_CONTRACT_ID).unwrap();
    let mut wrong_binding = valid.clone();
    wrong_binding[STARTUP_DATA_HEADER_BYTES..STARTUP_DATA_HEADER_BYTES + 32].fill(0);
    let mut with_argv = encode_m1_pm_startup_data(false).unwrap();
    with_argv[40..56].copy_from_slice(&ASSEMBLER_ENTRY_CONTRACT_ID.bytes());
    let offset = with_argv.len() as u16;
    with_argv.extend_from_slice(&catalog(146).to_bytes());
    with_argv.resize(with_argv.len() + shared::boot_native_source::BYTES, 0);
    with_argv.resize(
        with_argv.len() + shared::startup_abi::INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES,
        0,
    );
    with_argv.extend_from_slice(
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    );
    let total = with_argv.len() as u32;
    with_argv[16..20].copy_from_slice(&total.to_le_bytes());
    with_argv[120..124].copy_from_slice(&STARTUP_PROVISIONING_KIND_ASSEMBLER.to_le_bytes());
    with_argv[124..126].copy_from_slice(&offset.to_le_bytes());
    let payload_bytes = (with_argv.len() - offset as usize) as u16;
    with_argv[126..128].copy_from_slice(&payload_bytes.to_le_bytes());
    let mut with_environment = valid.clone();
    with_environment[12..16].copy_from_slice(&STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT.to_le_bytes());
    with_environment[56..64].copy_from_slice(&0x4000_0000u64.to_le_bytes());
    with_environment[64..68].copy_from_slice(&4096u32.to_le_bytes());
    with_environment[68..70].copy_from_slice(&1u16.to_le_bytes());
    with_environment[72..80].copy_from_slice(&1u64.to_le_bytes());
    with_environment[80..112].fill(0x44);
    for bytes in [
        wrong_entry,
        no_selector,
        wrong_binding,
        with_argv,
        with_environment,
    ] {
        let startup = StartupDataView::parse(&bytes)
            .expect("canonical structural StartupData counterexample");
        for system in [true, false] {
            assert_eq!(
                minimum_startup_memory_usage(
                    system,
                    M1BootEntryRole::Assembler,
                    static_usage,
                    startup
                ),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}

#[test]
fn normal_four_root_preflight_rejects_mixed_machine_inputs_before_elf_parsing() {
    let profile = profile();
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_NORMAL4_ASSEMBLER_PROFILE_RS_OUTPUT") {
        std::fs::write(path, emit_m1_assembler_root_source(profile).unwrap()).unwrap();
    }
    let key = SigningKey::from_bytes(&[0xA5; 32]);
    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    let limits = memory_roots();
    let build = |policies, provenance, profile| {
        build_m1_normal_root_artifacts(
            [&[]; 4],
            policies,
            provenance,
            catalog(146),
            &trusted,
            profile,
            &memory(&limits),
        )
    };
    for index in 0..4 {
        let mut rows = policies();
        rows[index].root_image_bytes_object += 4;
        assert_eq!(
            build(rows, provenance(&key), profile),
            Err(BootBundleAssemblyError::InvalidArtifact { root_index: index })
        );
        rows = policies();
        rows[index].system_workspace_id += 1;
        assert!(matches!(
            build(rows, provenance(&key), profile),
            Err(BootBundleAssemblyError::InvalidArtifact { .. })
        ));
        rows = policies();
        rows[index].workspace_generation += 1;
        assert!(matches!(
            build(rows, provenance(&key), profile),
            Err(BootBundleAssemblyError::InvalidArtifact { .. })
        ));
        let mut records = provenance(&key);
        records[index].trust_policy_epoch = if index == 0 { 0 } else { 8 };
        assert!(matches!(
            build(policies(), records, profile),
            Err(BootBundleAssemblyError::InvalidArtifact { .. })
        ));
    }
    for rejected in [
        M1AssemblerRootBuildProfile::new(profile.raw_store_profile(), true, 11).unwrap(),
        M1AssemblerRootBuildProfile::new(profile.raw_store_profile(), false, 53).unwrap(),
        M1AssemblerRootBuildProfile::new(
            M1RawStoreRootBuildProfile::new(
                profile.raw_store_profile().raw_store(),
                77,
                83,
                19,
                41,
                2,
                11,
            )
            .unwrap(),
            false,
            11,
        )
        .unwrap(),
    ] {
        assert_eq!(
            build(policies(), provenance(&key), rejected),
            Err(BootBundleAssemblyError::InvalidArtifactProfile)
        );
    }
    assert_eq!(
        build(policies(), provenance(&key), profile),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 0 })
    );
}

#[test]
#[ignore = "requires pinned PM/MM/Audit/NORMAL Assembler RV64 ELFs"]
fn formal_normal_four_root_artifacts_enforce_startup_memory_and_provenance() {
    let directory = std::env::var_os("SCRIPTOS_M1_NORMAL4_ELF_DIR").expect("NORMAL4 ELF directory");
    let elfs: [Vec<u8>; 4] = ["pm", "mm", "audit", "assembler"].map(|name| {
        std::fs::read(std::path::Path::new(&directory).join(format!("{name}.elf"))).unwrap()
    });
    let key = SigningKey::from_bytes(&[0xA5; 32]);
    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    let profile = profile();
    let published_roots = memory_roots();
    let published_memory = memory(&published_roots);
    let build = |binding, memory: &BootServiceSetMemoryPolicyProfile<'_>| {
        build_m1_normal_root_artifacts(
            elfs.each_ref().map(Vec::as_slice),
            policies(),
            provenance(&key),
            binding,
            &trusted,
            profile,
            memory,
        )
    };
    let group = build(catalog(146), &published_memory).unwrap();
    let roots = group.root_profiles().unwrap();
    assert_eq!(roots.map(|root| root.root_role_id), ROLES);
    assert_eq!(roots.map(|root| root.direct_dependency_mask), [0, 1, 2, 4]);
    assert_eq!(roots[3].bulk_buffer_windows.len(), 2);
    assert_eq!(group.assembler_profile(), profile);
    assert!(group.foundation()[0]
        .m1_pm_machine_boot_root_profile(true)
        .is_err());
    assert!(group.foundation()[1]
        .m1_mm_machine_boot_root_profile(true)
        .is_err());

    let objects = group.root_objects();
    let static_usage: [MemoryPageLimits; 4] = core::array::from_fn(|index| {
        RootImagePlanView::parse(objects[index][0])
            .unwrap()
            .memory_page_usage()
            .unwrap()
    });
    // This assertion exposes the original false/Assembler static-only acceptance directly.
    let mut static_only = published_roots;
    static_only[3].limits = static_usage[3];
    assert_eq!(
        build(catalog(146), &memory(&static_only)),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 3 })
    );
    let mut minimum_roots = published_roots;
    for index in 0..4 {
        minimum_roots[index].limits = static_usage[index];
    }
    // Native Entry keeps one complete old Head buffer: three 64KiB allocator pages,
    // independently of Catalog length. Each original 4KiB accounting dimension adds 48.
    minimum_roots[3].limits.virtual_pages += 48;
    minimum_roots[3].limits.preserve_pages += 48;
    minimum_roots[3].limits.resident_pages += 48;
    let minimum = minimum_roots.iter().fold(
        MemoryPageLimits {
            virtual_pages: 0,
            preserve_pages: 0,
            resident_pages: 0,
        },
        |total, root| MemoryPageLimits {
            virtual_pages: total.virtual_pages + root.limits.virtual_pages,
            preserve_pages: total.preserve_pages + root.limits.preserve_pages,
            resident_pages: total.resident_pages + root.limits.resident_pages,
        },
    );
    let exact_memory = BootServiceSetMemoryPolicyProfile {
        workspace: minimum,
        roots: &minimum_roots,
        ..published_memory
    };
    assert!(build(catalog(146), &exact_memory).is_ok());
    assert_eq!(
        group.check_minimum_startup_memory(&published_memory),
        Ok(minimum)
    );
    for catalog_bytes in [
        shared::bootstrap_catalog::HEADER_BYTES as u64,
        shared::bootstrap_catalog::MAX_BYTES as u64,
    ] {
        let varied = build(catalog(catalog_bytes), &exact_memory).unwrap();
        assert_eq!(
            varied.check_minimum_startup_memory(&exact_memory),
            Ok(minimum)
        );
    }
    for index in 0..4 {
        for dimension in 0..3 {
            let mut insufficient = minimum_roots;
            let limits = &mut insufficient[index].limits;
            match dimension {
                0 => limits.virtual_pages -= 1,
                1 => limits.preserve_pages -= 1,
                _ => limits.resident_pages -= 1,
            }
            assert_eq!(
                build(catalog(146), &memory(&insufficient)),
                Err(BootBundleAssemblyError::InvalidArtifact { root_index: index })
            );
        }
    }
    for dimension in 0..3 {
        let mut insufficient = exact_memory;
        match dimension {
            0 => insufficient.workspace.virtual_pages -= 1,
            1 => insufficient.workspace.preserve_pages -= 1,
            _ => insufficient.workspace.resident_pages -= 1,
        }
        assert_eq!(
            build(catalog(146), &insufficient),
            Err(BootBundleAssemblyError::InvalidArtifactProfile)
        );
    }
    group.verify_provenance(7, &trusted).unwrap();
    assert!(group.verify_provenance(8, &trusted).is_err());
    assert!(group.verify_provenance(7, &[]).is_err());
    assert!(group
        .verify_provenance(7, &[trusted[0], trusted[0]])
        .is_err());
    let wrong = SigningKey::from_bytes(&[0x79; 32]);
    let wrong_roster =
        [TrustedProvenanceKey::from_public_key(wrong.verifying_key().to_bytes()).unwrap()];
    assert!(group.verify_provenance(7, &wrong_roster).is_err());
    let mut changed = group.clone();
    changed.assembler_profile =
        M1AssemblerRootBuildProfile::new(profile.raw_store_profile(), true, 11).unwrap();
    assert!(changed.root_profiles().is_err());

    let output =
        std::env::var_os("SCRIPTOS_M1_NORMAL4_ARTIFACT_OUTPUT").map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (index, row) in objects.into_iter().enumerate() {
        let facts = format!(
            "root={index}\nrole={}\nstatic={:?}\nminimum={:?}\nworkspace_minimum={minimum:?}\n",
            roots[index].root_role_id, static_usage[index], minimum_roots[index].limits
        );
        println!("{facts}");
        if let Some(output) = &output {
            for (part, bytes) in [
                ("plan", row[0]),
                ("context", row[1]),
                ("handles", row[2]),
                ("image", row[3]),
                (
                    "provenance",
                    group.provenance_attestations()[index].as_slice(),
                ),
            ] {
                std::fs::write(output.join(format!("{index}-{part}.bin")), bytes).unwrap();
            }
            std::fs::write(output.join(format!("{index}-facts.txt")), facts).unwrap();
        }
    }
}
