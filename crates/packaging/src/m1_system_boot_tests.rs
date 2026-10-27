use super::*;
use crate::{
    assembler_root::{build_m1_system_assembler_root_artifact, AssemblerRootBuildPolicy},
    c3_profile::{emit_m1_local_kernel_source, emit_m1_raw_store_root_source},
    kernel_elf::KernelElfBuildPolicy,
    package_root::{build_m1_package_root_artifact, PackageRootBuildPolicy},
    root_elf::{self, tests as elf_tests},
    system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
};
use ed25519_dalek::SigningKey;
use shared::{
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile, M1RawStoreCallerBinding,
        M1RawStorePolicyProfile, M1RawStoreRootBuildProfile, M1WorkspaceBootPolicyProfile,
        MachineBootRootMemoryPolicy,
    },
    boot_root::RootImagePlanView,
    bootstrap_catalog::CatalogBinding,
    build_provenance::TrustedProvenanceKey,
    raw_store::RawStoreDomainId,
    resource_policy::MemoryPageLimits,
    system_boot::{ASSEMBLER_RAW_OPERATIONS, PACKAGE_RAW_READ_OPERATIONS},
};

const DOMAINS: [u64; 9] = [90, 10, 70, 20, 80, 30, 50, 40, 60];
const STACKS: [u64; 9] = [
    64 * 1024,
    128 * 1024,
    64 * 1024,
    64 * 1024,
    64 * 1024,
    512 * 1024,
    64 * 1024,
    128 * 1024,
    256 * 1024,
];
const OBJECTS: [u32; 9] = [3, 7, 11, 15, 19, 23, 27, 31, 35];
const ROLES: [u64; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 11];
const DEPS: [u16; 9] = [0, 1, 2, 4, 4, 12, 20, 36, 164];

fn profile() -> M1RawStoreRootBuildProfile {
    let package_mask =
        shared::raw_store_service::raw_store_boot_operation_mask(&PACKAGE_RAW_READ_OPERATIONS)
            .unwrap();
    let assembler_mask =
        shared::raw_store_service::raw_store_boot_operation_mask(&ASSEMBLER_RAW_OPERATIONS)
            .unwrap();
    let rows: [M1RawStoreCallerBinding; 9] =
        core::array::from_fn(|index| M1RawStoreCallerBinding {
            caller: shared::boot_policy::M1_RAW_STORE_CALLERS[index],
            domain: RawStoreDomainId::new(DOMAINS[index]).unwrap(),
            operation_mask: match index {
                0 => package_mask,
                3 => assembler_mask,
                4 => shared::raw_store_service::raw_store_boot_operation_mask(
                    &shared::system_boot::M1_AUDIT_RAW_OPERATIONS,
                )
                .unwrap(),
                _ => 1,
            },
        });
    let raw = M1RawStorePolicyProfile::new(&rows).unwrap();
    let profile = M1RawStoreRootBuildProfile::new(raw, 6, 3, 8, 11, 2, 11).unwrap();
    assert_eq!(
        profile
            .boot_binding(M1RawStoreCaller::SystemPackage)
            .unwrap()
            .operation_mask,
        7
    );
    assert_eq!(
        profile
            .boot_binding(M1RawStoreCaller::SystemAssembler)
            .unwrap()
            .operation_mask,
        511
    );
    profile
}

fn policies() -> [C3SystemRootBuildPolicy; 9] {
    core::array::from_fn(|index| C3SystemRootBuildPolicy {
        root_image_bytes_object: OBJECTS[index],
        stack_bytes: STACKS[index],
        system_workspace_id: 1,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    })
}

fn provenance<'a>(key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
    SystemRootBuildProvenance {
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
    }
}

fn provenance_rows<'a>(key: &'a SigningKey) -> [SystemRootBuildProvenance<'a>; 9] {
    core::array::from_fn(|_| provenance(key))
}

fn catalog() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn memory_roots() -> [MachineBootRootMemoryPolicy; 9] {
    // Project the existing QEMU policy by actual role, without choosing a second budget.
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

fn build(
    elfs: &[Vec<u8>; 9],
    policies: [C3SystemRootBuildPolicy; 9],
    profile: M1RawStoreRootBuildProfile,
    key: &SigningKey,
) -> Result<M1SystemRootArtifacts, BootBundleAssemblyError> {
    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    build_m1_system_root_artifacts(
        core::array::from_fn(|index| elfs[index].as_slice()),
        policies,
        provenance_rows(key),
        catalog(),
        &trusted,
        shared::boot_policy::M1AssemblerRootBuildProfile::new(
            profile,
            true,
            profile
                .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAssembler)
                .unwrap()
                .root_role_id,
        )
        .ok_or(BootBundleAssemblyError::InvalidArtifactProfile)?,
        None,
        &memory(&memory_roots()),
        &[],
        None,
    )
}

#[test]
fn m1_system_preflight_rejects_mixed_deployment_and_raw_profile_before_elf_parsing() {
    let raw = profile();
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_SYSTEM_RAW_PROFILE_RS_OUTPUT") {
        std::fs::write(path, emit_m1_raw_store_root_source(raw).unwrap()).unwrap();
    }
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_SYSTEM_ASSEMBLER_PROFILE_RS_OUTPUT") {
        let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(raw, true, 11).unwrap();
        std::fs::write(
            path,
            crate::c3_profile::emit_m1_assembler_root_source(profile).unwrap(),
        )
        .unwrap();
    }
    let key = SigningKey::from_bytes(&[0xA5; 32]);
    let empty = std::array::from_fn(|_| Vec::new());
    let good = policies();
    for index in 0..9 {
        let mut changed = good;
        changed[index].root_image_bytes_object += 4;
        assert!(matches!(
            build(&empty, changed, raw, &key),
            Err(BootBundleAssemblyError::InvalidArtifact { root_index }) if root_index == index
        ));
        changed = good;
        changed[index].system_workspace_id += 1;
        assert!(matches!(
            build(&empty, changed, raw, &key),
            Err(BootBundleAssemblyError::InvalidArtifact { .. })
        ));
        changed = good;
        changed[index].workspace_generation += 1;
        assert!(matches!(
            build(&empty, changed, raw, &key),
            Err(BootBundleAssemblyError::InvalidArtifact { .. })
        ));
        let mut attestations = provenance_rows(&key);
        attestations[index].trust_policy_epoch = if index == 0 { 0 } else { 8 };
        assert!(matches!(
            build_m1_system_root_artifacts(
                core::array::from_fn(|_| &[][..]),
                good,
                attestations,
                catalog(),
                &[TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()],
                shared::boot_policy::M1AssemblerRootBuildProfile::new(raw, true, raw.boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAssembler).unwrap().root_role_id).unwrap(),
                None, &memory(&memory_roots()), &[], None,
            ),
            Err(BootBundleAssemblyError::InvalidArtifact { root_index }) if root_index == index
        ));
    }
    for roles in [[7, 3, 8, 11], [6, 4, 8, 11], [6, 3, 9, 11], [6, 3, 8, 12]] {
        let changed = M1RawStoreRootBuildProfile::new(
            raw.raw_store(),
            roles[0],
            roles[1],
            roles[2],
            roles[3],
            2,
            11,
        )
        .unwrap();
        assert!(matches!(
            build(&empty, good, changed, &key),
            Err(BootBundleAssemblyError::InvalidArtifactProfile)
        ));
    }
    for (row, mask) in [(0, 6), (3, 510)] {
        let mut rows = raw.raw_store().bindings();
        rows[row].operation_mask = mask;
        let changed_raw = M1RawStorePolicyProfile::new(&rows).unwrap();
        let changed = M1RawStoreRootBuildProfile::new(changed_raw, 6, 3, 8, 11, 2, 11).unwrap();
        assert!(matches!(
            build(&empty, good, changed, &key),
            Err(BootBundleAssemblyError::InvalidArtifactProfile)
        ));
    }
}

#[test]
#[ignore = "requires separately built M1 SYSTEM root ELFs"]
fn m1_system_real_elfs_build_and_export_all_nine_local_artifacts() {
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
    let directory =
        std::env::var("SCRIPTOS_M1_SYSTEM_ELF_DIR").expect("M1 SYSTEM ELF directory required");
    let elfs: [Vec<u8>; 9] = names.map(|name| {
        std::fs::read(std::path::Path::new(&directory).join(format!("{name}.elf"))).unwrap()
    });
    let raw = profile();
    let key = SigningKey::from_bytes(&[0xA5; 32]);
    let built =
        build(&elfs, policies(), raw, &key).expect("build complete local M1 SYSTEM artifacts");
    let roots = built.root_profiles().unwrap();
    let root_memory = memory_roots();
    let original_memory = memory(&root_memory);
    let objects = built.root_objects();
    let static_usage: [MemoryPageLimits; 9] = core::array::from_fn(|index| {
        RootImagePlanView::parse(objects[index][0])
            .unwrap()
            .memory_page_usage()
            .unwrap()
    });
    let mut minimum_roots = root_memory;
    for index in 0..9 {
        minimum_roots[index].limits = static_usage[index];
    }
    // Independently approve the full original Package arena and the Assembler recovery
    // scratch: 2MiB and five 32KiB allocator pages, in 4KiB policy units.
    minimum_roots[7].limits.virtual_pages += 512;
    minimum_roots[7].limits.preserve_pages += 512;
    minimum_roots[7].limits.resident_pages += 512;
    minimum_roots[8].limits.virtual_pages += 40;
    minimum_roots[8].limits.preserve_pages += 40;
    minimum_roots[8].limits.resident_pages += 40;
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
    assert_eq!(
        built.check_minimum_startup_memory(&original_memory),
        Ok(minimum)
    );
    let exact_memory = BootServiceSetMemoryPolicyProfile {
        workspace: minimum,
        roots: &minimum_roots,
        ..original_memory
    };
    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    let rebuild = |binding, memory: &BootServiceSetMemoryPolicyProfile<'_>| {
        build_m1_system_root_artifacts(
            core::array::from_fn(|index| elfs[index].as_slice()),
            policies(),
            provenance_rows(&key),
            binding,
            &trusted,
            shared::boot_policy::M1AssemblerRootBuildProfile::new(
                raw,
                true,
                raw.boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAssembler)
                    .unwrap()
                    .root_role_id,
            )
            .unwrap(),
            None,
            memory,
            &[],
            None,
        )
    };
    assert!(rebuild(catalog(), &exact_memory).is_ok());
    for root_index in [7, 8] {
        let mut static_only = root_memory;
        static_only[root_index].limits = static_usage[root_index];
        assert!(matches!(
            rebuild(catalog(), &memory(&static_only)),
            Err(BootBundleAssemblyError::InvalidArtifact { root_index }) if root_index == 7 || root_index == 8
        ));
        for dimension in 0..3 {
            let mut insufficient = minimum_roots;
            let limits = &mut insufficient[root_index].limits;
            match dimension {
                0 => limits.virtual_pages -= 1,
                1 => limits.preserve_pages -= 1,
                _ => limits.resident_pages -= 1,
            }
            assert!(matches!(
                rebuild(catalog(), &memory(&insufficient)),
                Err(BootBundleAssemblyError::InvalidArtifact { root_index }) if root_index == 7 || root_index == 8
            ));
        }
    }
    for dimension in 0..3 {
        let mut insufficient = exact_memory;
        match dimension {
            0 => insufficient.workspace.virtual_pages -= 1,
            1 => insufficient.workspace.preserve_pages -= 1,
            _ => insufficient.workspace.resident_pages -= 1,
        }
        assert!(matches!(
            rebuild(catalog(), &insufficient),
            Err(BootBundleAssemblyError::InvalidArtifactProfile)
        ));
    }
    // Catalog length does not change the independently approved complete Package arena.
    // Acceptance here is only producer allowance, not runtime physical admission.
    let maximum_catalog = CatalogBinding::new(
        [1; 32],
        [2; 32],
        shared::bootstrap_catalog::MAX_BYTES as u64,
        [3; 32],
    )
    .unwrap();
    let maximum_built = rebuild(maximum_catalog, &exact_memory).unwrap();
    assert_eq!(
        maximum_built.check_minimum_startup_memory(&exact_memory),
        Ok(minimum)
    );
    assert_eq!(roots.map(|root| root.root_role_id), ROLES);
    assert_eq!(roots.map(|root| root.direct_dependency_mask), DEPS);
    assert_eq!(roots[3].initial_handles.len(), 5);
    assert_eq!(roots[4].initial_handles.len(), 5);
    assert_eq!(
        roots[3].ready_contract_digest,
        shared::system_boot::c4_block_driver_ready_contract_digest()
    );
    assert_eq!(
        roots[4].ready_contract_digest,
        shared::system_boot::c4_rng_driver_ready_contract_digest()
    );
    assert_eq!(roots[3].driver_dma_windows.len(), 1);
    assert_eq!(roots[4].driver_dma_windows.len(), 1);
    assert!(roots[3..]
        .iter()
        .filter(|root| !root.driver_dma_windows.is_empty())
        .all(|root| root.bulk_buffer_windows.is_empty()));
    assert_eq!(
        roots[3].driver_dma_windows[0].allowed_direction,
        shared::device_gateway::DmaDirection::Bidirectional
    );
    assert_eq!(
        roots[4].driver_dma_windows[0].allowed_direction,
        shared::device_gateway::DmaDirection::DeviceWrites
    );
    assert_eq!(
        built.core_roots()[5]
            .m1_raw_store_machine_boot_root_profile(raw)
            .unwrap()
            .ready_contract_digest,
        shared::system_boot::m1_raw_store_ready_contract_digest(raw)
    );
    assert!(root_elf::check_m1_raw_store_elf_build_profile(&elfs[5], Some(raw)).is_ok());
    let objects = built.root_objects();
    let raw_startup = RootImagePlanView::parse(objects[5][0])
        .unwrap()
        .validate_image_bytes(OBJECTS[5], objects[5][3])
        .unwrap();
    let raw_callers = shared::raw_store_caller_bindings::CallerBindings::parse(
        raw_startup.service_provisioning().unwrap(),
    )
    .unwrap()
    .rows()
    .collect::<Vec<_>>();
    let source_id = [0xc5; 32];
    assert_eq!(raw_callers.len(), 2);
    assert_eq!(raw_callers[0].caller, M1RawStoreCaller::SystemIdentity);
    assert_eq!(raw_callers[0].source.source_object_id, source_id);
    assert_eq!(raw_callers[0].source.instance, 5);
    assert_eq!(raw_callers[1].caller, M1RawStoreCaller::SystemCredential);
    assert_eq!(raw_callers[1].source.source_object_id, source_id);
    assert_eq!(raw_callers[1].source.instance, 6);
    let entropy_startup = RootImagePlanView::parse(objects[6][0])
        .unwrap()
        .validate_image_bytes(OBJECTS[6], objects[6][3])
        .unwrap();
    let entropy_source = shared::caller_source::CallerSource::decode(
        entropy_startup.service_provisioning().unwrap(),
    )
    .unwrap();
    assert_eq!(entropy_source.source_object_id, source_id);
    assert_eq!(entropy_source.instance, 6);
    let raw_without_startup = crate::c3_system_boot::build_m1_raw_store_root_artifact(
        &elfs[5],
        policies()[5],
        provenance(&key),
        raw,
        None,
    )
    .unwrap();
    assert_eq!(
        raw_without_startup.package_revision_digest(),
        built.core_roots()[5].package_revision_digest()
    );
    assert_eq!(
        raw_without_startup.ready_contract_digest(),
        built.core_roots()[5].ready_contract_digest()
    );
    let entropy_without_startup = crate::c3_system_boot::build_m1_entropy_root_artifact(
        &elfs[6],
        crate::entropy_root::EntropyRootBuildPolicy {
            root_image_bytes_object: OBJECTS[6],
            stack_bytes: STACKS[6],
            system_workspace_id: 1,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
        },
        provenance(&key),
        None,
    )
    .unwrap();
    assert_eq!(
        entropy_without_startup.package_revision_digest(),
        built.entropy().package_revision_digest()
    );
    assert_eq!(
        entropy_without_startup.ready_contract_digest(),
        built.entropy().ready_contract_digest()
    );
    let block_plan = RootImagePlanView::parse(built.core_roots()[3].plan()).unwrap();
    assert_eq!(
        block_plan
            .mapping(roots[3].driver_dma_windows[0].mapping_index as usize)
            .unwrap()
            .security_class,
        shared::memory_security::MemorySecurityClass::SystemSecret
    );
    let rng_plan = RootImagePlanView::parse(built.core_roots()[4].plan()).unwrap();
    assert_eq!(
        rng_plan
            .mapping(roots[4].driver_dma_windows[0].mapping_index as usize)
            .unwrap()
            .security_class,
        shared::memory_security::MemorySecurityClass::Ordinary
    );
    built
        .verify_provenance(
            7,
            &[TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()],
        )
        .unwrap();
    assert!(built
        .verify_provenance(
            8,
            &[TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()]
        )
        .is_err());

    for old_raw in [
        elf_tests::raw_store_fixture_elf(),
        elf_tests::c4_raw_store_fixture_elf(),
    ] {
        let mut rejected_old_input = elfs.clone();
        rejected_old_input[5] = old_raw;
        assert!(matches!(
            build(&rejected_old_input, policies(), raw, &key),
            Err(BootBundleAssemblyError::InvalidArtifact { root_index: 5 })
        ));
    }

    let changed_rows = {
        let mut rows = raw.raw_store().bindings();
        rows[8].domain = RawStoreDomainId::new(601).unwrap();
        M1RawStoreRootBuildProfile::new(
            M1RawStorePolicyProfile::new(&rows).unwrap(),
            6,
            3,
            8,
            11,
            2,
            11,
        )
        .unwrap()
    };
    assert!(matches!(
        build(&elfs, policies(), changed_rows, &key),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 5 })
    ));
    assert!(built
        .package()
        .m1_machine_boot_root_profile(changed_rows)
        .is_err());
    assert!(built
        .assembler()
        .m1_system_machine_boot_root_profile(changed_rows)
        .is_err());

    let trusted = [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()];
    let extra = SigningKey::from_bytes(&[0xA6; 32]);
    let mut expanded_trust = [
        trusted[0],
        TrustedProvenanceKey::from_public_key(extra.verifying_key().to_bytes()).unwrap(),
    ];
    expanded_trust.sort_by_key(|key| key.key_id());
    assert_eq!(
        built.verify_provenance(7, &expanded_trust),
        Err(BootBundleAssemblyError::InvalidArtifactProfile)
    );
    let mut wrong_signer = provenance_rows(&key);
    wrong_signer[8] = provenance(&extra);
    assert!(matches!(
        build_m1_system_root_artifacts(
            core::array::from_fn(|index| elfs[index].as_slice()),
            policies(),
            wrong_signer,
            catalog(),
            &trusted,
            shared::boot_policy::M1AssemblerRootBuildProfile::new(
                raw,
                true,
                raw.boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAssembler)
                    .unwrap()
                    .root_role_id
            )
            .unwrap(),
            None,
            &memory(&memory_roots()),
            &[],
            None,
        ),
        Err(BootBundleAssemblyError::InvalidProvenance { root_index: 8, .. })
    ));

    let mut old_mm = built.clone();
    old_mm.core[1] = crate::c3_system_boot::build_c4_mm_root_artifact(
        &elfs[1],
        policies()[1],
        provenance(&key),
        crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
        &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        None,
    )
    .unwrap();
    assert!(matches!(
        old_mm.root_profiles(),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 1 })
    ));
    let mut wrong_driver = built.clone();
    wrong_driver.core[4] = built.core[3].clone();
    assert!(matches!(
        wrong_driver.root_profiles(),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 4 })
    ));
    let mut wrong_stored_profile = built.clone();
    wrong_stored_profile.assembler_profile =
        shared::boot_policy::M1AssemblerRootBuildProfile::new(changed_rows, true, 11).unwrap();
    assert!(matches!(
        wrong_stored_profile.root_profiles(),
        Err(BootBundleAssemblyError::InvalidArtifact { root_index: 5 })
    ));
    let mut mismatched_catalog = built.clone();
    let p = policies()[7];
    mismatched_catalog.package = build_m1_package_root_artifact(
        &elfs[7],
        PackageRootBuildPolicy {
            root_image_bytes_object: p.root_image_bytes_object,
            stack_bytes: p.stack_bytes,
            system_workspace_id: p.system_workspace_id,
            workspace_generation: p.workspace_generation,
            identity_policy_revision: p.identity_policy_revision,
            charge_policy_revision: p.charge_policy_revision,
        },
        provenance(&key),
        CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap(),
        &trusted,
        raw,
    )
    .unwrap();
    assert_eq!(
        mismatched_catalog.root_profiles().unwrap_err(),
        BootBundleAssemblyError::InvalidArtifactProfile
    );
    let p = policies()[8];
    let mut mismatched_assembler_catalog = built.clone();
    mismatched_assembler_catalog.assembler = build_m1_system_assembler_root_artifact(
        &elfs[8],
        AssemblerRootBuildPolicy {
            root_image_bytes_object: p.root_image_bytes_object,
            stack_bytes: p.stack_bytes,
            system_workspace_id: p.system_workspace_id,
            workspace_generation: p.workspace_generation,
            identity_policy_revision: p.identity_policy_revision,
            charge_policy_revision: p.charge_policy_revision,
        },
        provenance(&key),
        CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap(),
        &trusted,
        raw,
    )
    .unwrap();
    assert_eq!(
        mismatched_assembler_catalog.root_profiles().unwrap_err(),
        BootBundleAssemblyError::InvalidArtifactProfile
    );

    if let Some(path) = std::env::var_os("SCRIPTOS_M1_SYSTEM_ARTIFACT_DIR") {
        let dir = std::path::Path::new(&path);
        std::fs::create_dir_all(dir).unwrap();
        let objects = built.root_objects();
        let attestations = built.provenance_attestations();
        for (index, name) in names.iter().enumerate() {
            for (kind, bytes) in [
                ("plan", objects[index][0]),
                ("context", objects[index][1]),
                ("handles", objects[index][2]),
                ("image", objects[index][3]),
                ("provenance", attestations[index].as_slice()),
            ] {
                std::fs::write(dir.join(format!("{name}.{kind}")), bytes).unwrap();
            }
            let plan = RootImagePlanView::parse(objects[index][0]).unwrap();
            let mapped_bytes: u64 = (0..plan.header().mapping_count)
                .map(|mapping| plan.mapping(mapping as usize).unwrap().memory_bytes)
                .sum();
            let profile = roots[index];
            let secret_bytes: u64 = (0..plan.header().mapping_count)
                .map(|mapping| plan.mapping(mapping as usize).unwrap())
                .filter(|mapping| {
                    mapping.security_class
                        == shared::memory_security::MemorySecurityClass::SystemSecret
                })
                .map(|mapping| mapping.memory_bytes)
                .sum();
            let facts = format!(
                "root_index={index}\nrole={}\ndeps={}\nobject={}\nstack_bytes={}\nmapped_bytes={mapped_bytes}\nsecret_bytes={secret_bytes}\nstatic_pages={:?}\nminimum_startup_pages={:?}\nworkspace_minimum_startup_pages={minimum:?}\nkernel_abi={}\npackage_revision={:02x?}\nready={:02x?}\ndma={:?}\nbulk={:?}\n",
                profile.root_role_id,
                profile.direct_dependency_mask,
                OBJECTS[index],
                STACKS[index],
                static_usage[index],
                minimum_roots[index].limits,
                plan.header().kernel_abi_revision,
                profile.package_revision_digest,
                profile.ready_contract_digest,
                profile.driver_dma_windows,
                profile.bulk_buffer_windows,
            );
            std::fs::write(dir.join(format!("{name}.facts")), facts).unwrap();
        }
    }

    if let Some(path) = std::env::var_os("SCRIPTOS_M1_SYSTEM_LOCAL_KERNEL_PROFILE_RS_OUTPUT") {
        built
            .check_minimum_startup_memory(&original_memory)
            .unwrap();
        let set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &original_memory).unwrap();
        M1WorkspaceBootPolicyProfile::check_local_roots(true, set).unwrap();
        let source = emit_m1_local_kernel_source(
            7,
            true,
            set,
            crate::qemu_virt_m1_c3::KERNEL_BOOTSTRAP_PROFILE,
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 37,
                stack_bytes: 64 * 1024,
                page_table_bytes: 256 * 1024,
            },
        )
        .unwrap();
        std::fs::write(path, source).unwrap();
    }
}

#[test]
#[ignore = "requires fresh signed ordinary packages in SCRIPTOS_M1_NATIVE_INPUT_DIR"]
fn actual_source8_startups_bind_entropy_to_credential_and_raw_to_both_callers() {
    let directory =
        std::path::PathBuf::from(std::env::var_os("SCRIPTOS_M1_NATIVE_INPUT_DIR").unwrap());
    let packages = [
        "service-loader",
        "ready-reporter",
        "consumer",
        "provider1",
        "uart",
        "terminal",
        "identity",
        "credential",
    ]
    .map(|name| {
        let path = directory.join("ordinary").join(name);
        let manifest = std::fs::read(path.join("package.manifest")).unwrap();
        let parsed = shared::package_manifest::PackageManifest::parse(&manifest).unwrap();
        let objects = (0..parsed.counts()[0])
            .map(|index| std::fs::read(path.join(parsed.object(index).unwrap().path)).unwrap())
            .collect::<Vec<_>>();
        (
            manifest,
            objects,
            std::fs::read(path.join("package.provenance")).unwrap(),
        )
    });
    let objects = packages
        .each_ref()
        .map(|(_, objects, _)| objects.iter().map(Vec::as_slice).collect::<Vec<_>>());
    let inputs = core::array::from_fn(|index| crate::dependency_bindings::PackageInput {
        manifest: &packages[index].0,
        objects: &objects[index],
        provenance: &packages[index].2,
    });
    let machine = crate::qemu_virt_m1_c3::m1_raw_store_root_profile();
    let (source, _) = crate::boot_native_source::qemu_system_service_source(
        &inputs,
        &crate::qemu_virt_m1_c3::m1_ordinary_named_grant_sources(),
        crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
        &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
    )
    .unwrap();
    let profile = M1AssemblerRootBuildProfile::new(machine, true, 11)
        .unwrap()
        .with_source(source.selection())
        .unwrap();
    let (raw, entropy, instances, _) = ordinary_source_startups(profile, Some(&source)).unwrap();
    let source_id = source.selection().action().source_object_id;
    let identity = shared::caller_source::CallerSource::new(
        source_id,
        source.deployment_instance("identity").unwrap(),
    )
    .unwrap();
    let credential = shared::caller_source::CallerSource::new(
        source_id,
        source.deployment_instance("credential").unwrap(),
    )
    .unwrap();
    assert_ne!(identity, credential);
    assert_eq!(instances, Some((identity.instance, credential.instance)));
    let raw = raw.unwrap();
    let raw = shared::startup_abi::StartupDataView::parse(&raw).unwrap();
    let rows = shared::raw_store_caller_bindings::CallerBindings::parse(
        raw.service_provisioning().unwrap(),
    )
    .unwrap()
    .rows()
    .collect::<Vec<_>>();
    assert_eq!(
        rows.iter().map(|row| row.source).collect::<Vec<_>>(),
        [identity, credential]
    );
    let entropy = entropy.unwrap();
    let entropy = shared::startup_abi::StartupDataView::parse(&entropy).unwrap();
    assert_eq!(
        shared::caller_source::CallerSource::decode(entropy.service_provisioning().unwrap()),
        Some(credential)
    );
}
