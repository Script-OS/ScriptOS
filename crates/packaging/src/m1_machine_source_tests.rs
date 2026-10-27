use super::*;
use crate::{
    c3_profile::{emit_m1_assembler_root_source, emit_m1_raw_store_root_source},
    c3_system_boot::C3SystemRootBuildPolicy,
    kernel_elf::{build_kernel_elf_artifact, KernelElfArtifact},
    m1_boot_source::prepare_m1_signed_slot,
    m1_normal_boot::build_m1_normal_root_artifacts,
    m1_system_boot::build_m1_system_root_artifacts,
    qemu_virt_m1_c3 as machine,
    system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
};
use ed25519_dalek::SigningKey;
use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SegmentFlags};
use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_kernel::{KernelBootstrapMappingKind, KernelBootstrapPlanView},
    boot_policy::{
        M1AssemblerRootBuildProfile, M1BootTopologyPolicyProfile, M1RawStoreCallerBinding,
        M1RawStorePolicyProfile, M1RawStoreRootBuildProfile, M1WorkspaceBootPolicyProfile,
        MachineBootRootMemoryPolicy, M1_RAW_STORE_CALLERS,
    },
    boot_slot::{TrustedBootKey, TrustedBootRoster},
    build_provenance::TrustedProvenanceKey,
    m1_boot_source::{m1_boot_source_digest, M1BootSourcePolicy, M1BootSourceView},
    raw_store::RawStoreDomainId,
};
use std::path::{Path, PathBuf};

const SYSTEM_NAMES: [&str; 9] = [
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
const NORMAL_NAMES: [&str; 4] = ["pm", "mm", "audit", "assembler"];
const SYSTEM_ROLES: [u64; 9] = [1, 2, 3, 4, 5, 6, 7, 8, 11];
const NORMAL_ROLES: [u64; 4] = [1, 2, 3, 11];
const SYSTEM_STACKS: [u64; 9] = [64, 128, 64, 64, 64, 512, 64, 128, 256];
const NORMAL_STACKS: [u64; 4] = [64, 128, 64, 256];
const EPOCH: u64 = 7;

fn reject<T>(output: &Path, case: &str, result: Result<T, M1MachineSourceError>) {
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("{case} unexpectedly accepted"),
    };
    let expected = match case {
        "small-slot-capacity" => {
            M1MachineSourceError::Source(M1BootSourceEncodeError::SourceCapacityExceeded)
        }
        "zero-sequence" => M1MachineSourceError::Bundle(BootBundleEncodeError::InvalidInput(
            "generation sequence is zero",
        )),
        "swapped-kernels" | "changed-elf-revision" => {
            M1MachineSourceError::Kernel(KernelElfBuildError::ApprovalMismatch)
        }
        "changed-raw-profile" | "mixed-owner-catalog" | "same-workspace" => {
            M1MachineSourceError::InputMismatch
        }
        "changed-catalog" => {
            M1MachineSourceError::Source(M1BootSourceEncodeError::ApprovalMismatch)
        }
        "short-memory" => {
            M1MachineSourceError::Artifact(BootBundleAssemblyError::InvalidArtifact {
                root_index: 3,
            })
        }
        case if case.starts_with("wrong-kernel-object-") => {
            M1MachineSourceError::Profile(C3ProfileSourceError::InvalidProfile)
        }
        _ => M1MachineSourceError::Profile(C3ProfileSourceError::LocalKernelSourceMismatch),
    };
    assert_eq!(error, expected, "{case}");
    std::fs::write(
        output.join(format!("rejected-{case}.txt")),
        format!("{error:?}\n"),
    )
    .unwrap();
}

fn raw_profile() -> M1RawStoreRootBuildProfile {
    let domains = [90, 10, 70, 20, 80, 30, 50, 40, 60];
    let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[index],
        domain: RawStoreDomainId::new(domains[index]).unwrap(),
        operation_mask: match index {
            0 => 7,
            3 | 5 => 511,
            _ => 1,
        },
    });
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
}

fn kernel_policies() -> [KernelElfBuildPolicy; 2] {
    [37, 17].map(|kernel_image_bytes_object| KernelElfBuildPolicy {
        kernel_image_bytes_object,
        stack_bytes: 64 * 1024,
        page_table_bytes: 256 * 1024,
    })
}

fn memory_roots<const N: usize>(roles: [u64; N]) -> [MachineBootRootMemoryPolicy; N] {
    roles.map(|role| {
        *machine::ROOT_MEMORY_LIMITS
            .iter()
            .find(|r| r.root_role_id == role)
            .unwrap()
    })
}

fn memory(roots: &[MachineBootRootMemoryPolicy]) -> BootServiceSetMemoryPolicyProfile<'_> {
    BootServiceSetMemoryPolicyProfile {
        workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
        roots,
        ..machine::SYSTEM_MEMORY_POLICY
    }
}

fn policies<const N: usize>(stacks: [u64; N], workspace: u64) -> [C3SystemRootBuildPolicy; N] {
    core::array::from_fn(|index| C3SystemRootBuildPolicy {
        root_image_bytes_object: index as u32 * 4 + 3,
        stack_bytes: stacks[index] * 1024,
        system_workspace_id: workspace,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    })
}

/// The same nine-row fixture is fixed before RawStore/Assembler ELF compilation on both sides.
#[test]
fn joint_raw_provisioning_sources() {
    let raw = raw_profile();
    assert_eq!(raw.raw_store().bindings()[0].operation_mask, 7);
    assert_eq!(raw.raw_store().bindings()[3].operation_mask, 511);
    assert_eq!(raw.raw_store().bindings()[5].operation_mask, 511);
    for system in [true, false] {
        assert_eq!(
            M1AssemblerRootBuildProfile::new(raw, system, 11)
                .unwrap()
                .raw_store_profile(),
            raw
        );
    }
    if let Some(dir) = std::env::var_os("SCRIPTOS_M1_MACHINE_PROFILE_OUTPUT") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let raw = raw_profile();
        std::fs::write(
            dir.join("raw-store.rs"),
            emit_m1_raw_store_root_source(raw).unwrap(),
        )
        .unwrap();
        for (name, system) in [
            ("system-assembler.rs", true),
            ("normal-assembler.rs", false),
        ] {
            std::fs::write(
                dir.join(name),
                emit_m1_assembler_root_source(
                    M1AssemblerRootBuildProfile::new(raw, system, 11).unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
        }
    }
}

/// Two-stage actual Native acceptance: first export pre-kernel sources, then consume exactly
/// those files after compiling both formal-m1 ELFs. No synthetic kernel is accepted here.
#[test]
#[ignore = "requires thirteen real Native roots and retained build contracts; then two real kernels"]
fn actual_joint_machine_source() {
    let dir = PathBuf::from(std::env::var_os("SCRIPTOS_M1_MACHINE_INPUT_DIR").unwrap());
    let output = PathBuf::from(std::env::var_os("SCRIPTOS_M1_MACHINE_OUTPUT_DIR").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let read = |path: &Path| std::fs::read(path).unwrap();
    let system_elfs = SYSTEM_NAMES.map(|name| read(&dir.join(format!("system/{name}.elf"))));
    let normal_elfs = NORMAL_NAMES.map(|name| read(&dir.join(format!("normal/{name}.elf"))));
    let names: Vec<_> = SYSTEM_NAMES
        .iter()
        .map(|name| format!("system/{name}"))
        .chain(NORMAL_NAMES.iter().map(|name| format!("normal/{name}")))
        .collect();
    // Each original ELF has its own actual compiler/Cargo/codegen/linker contract, retained by
    // the native runner. These are build-history inputs, not executable or policy authority.
    let contracts: Vec<[Vec<u8>; 5]> = names
        .iter()
        .map(|name| {
            [
                "compiler.txt",
                "target.json",
                "cargo.json",
                "codegen.txt",
                "linker.ld",
            ]
            .map(|file| read(&dir.join("contracts").join(name).join(file)))
        })
        .collect();
    let digest = |name: &str| -> [u8; 32] { read(&dir.join(name)).try_into().unwrap() };
    let signing = SigningKey::from_bytes(&[0xA5; 32]);
    let trusted =
        [TrustedProvenanceKey::from_public_key(signing.verifying_key().to_bytes()).unwrap()];
    let provenance = |index: usize| SystemRootBuildProvenance {
        source_revision_digest: digest("source-revision.bin"),
        source_content_digest: digest("source-content.bin"),
        native_build: NativeBuildContract {
            compiler: &contracts[index][0],
            target_spec: &contracts[index][1],
            cargo: &contracts[index][2],
            codegen: &contracts[index][3],
            linker_script: &contracts[index][4],
        },
        build_environment_digest: digest("environment.bin"),
        builder_identity: digest("builder.bin"),
        trust_policy_epoch: EPOCH,
        signing_key: &signing,
    };
    let raw = raw_profile();
    let system_memory_roots = memory_roots(SYSTEM_ROLES);
    let normal_memory_roots = memory_roots(NORMAL_ROLES);
    let system_memory = memory(&system_memory_roots);
    let normal_memory = memory(&normal_memory_roots);
    let catalog = machine::bootstrap_catalog_binding();
    let system = build_m1_system_root_artifacts(
        system_elfs.each_ref().map(Vec::as_slice),
        policies(SYSTEM_STACKS, 1),
        core::array::from_fn(provenance),
        catalog,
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
        &system_memory,
        &[],
        None,
    )
    .unwrap();
    let build_normal = |workspace, binding| {
        build_m1_normal_root_artifacts(
            normal_elfs.each_ref().map(Vec::as_slice),
            policies(NORMAL_STACKS, workspace),
            core::array::from_fn(|index| provenance(index + 9)),
            binding,
            &trusted,
            M1AssemblerRootBuildProfile::new(raw, false, 11).unwrap(),
            &normal_memory,
        )
        .unwrap()
    };
    let normal = build_normal(2, catalog);
    let placements = [machine::KERNEL_BOOTSTRAP_PROFILE; 2];
    let kernel_policy = kernel_policies();
    let sources = emit_m1_machine_local_kernel_sources(
        &system,
        &normal,
        [&system_memory, &normal_memory],
        EPOCH,
        placements,
        kernel_policy,
    )
    .unwrap();
    let source_paths = [dir.join("system-kernel.rs"), dir.join("normal-kernel.rs")];
    if std::env::var_os("SCRIPTOS_M1_MACHINE_PREPARE_KERNELS").is_some() {
        for (path, source) in source_paths.iter().zip(&sources) {
            assert!(!path.exists(), "do not overwrite actual compiler inputs");
            std::fs::write(path, source).unwrap();
        }
        return;
    }
    let compiler_sources = source_paths.map(|path| std::fs::read_to_string(path).unwrap());
    assert_eq!(sources, compiler_sources);
    for (index, source) in compiler_sources.iter().enumerate() {
        std::fs::write(
            output.join(format!("actual-compiler-input-{index}.rs")),
            source,
        )
        .unwrap();
    }
    let kernels = ["system-kernel.elf", "normal-kernel.elf"].map(|name| read(&dir.join(name)));
    assert_ne!(kernels[0], kernels[1]);
    let artifacts = core::array::from_fn::<_, 2, _>(|side| {
        build_kernel_elf_artifact(&kernels[side], kernel_policy[side]).unwrap()
    });
    // The actual linker must retain every BSS page while the existing converter omits its
    // source bytes. This gate uses both compiled kernels, not a synthetic ELF fixture.
    for side in 0..2 {
        let elf = object::File::parse(kernels[side].as_slice()).unwrap();
        let bss = elf.section_by_name(".bss").unwrap();
        let segments: Vec<_> = elf.segments().collect();
        assert_eq!(segments.len(), 4);
        let zero = &segments[3];
        assert_eq!(zero.flags(), SegmentFlags::Elf { p_flags: 6 });
        assert_eq!(zero.address(), bss.address());
        assert_eq!(zero.size(), bss.size());
        assert_eq!(zero.file_range().1, 0);
        assert_eq!(zero.align(), 4096);
        assert_eq!(zero.file_range().0 % 4096, bss.address() % 4096);
        let storage = elf.symbol_by_name("FORMAL_RUNTIME_STORAGE").unwrap();
        assert!(storage.address() >= bss.address());
        assert!(storage.address() + storage.size() <= bss.address() + bss.size());
        let end = elf.symbol_by_name("__formal_image_end").unwrap();
        assert_eq!(end.address(), bss.address() + bss.size());
        let plan = KernelBootstrapPlanView::parse(artifacts[side].plan()).unwrap();
        assert_eq!(plan.header().mapping_count, 6);
        let mapping = plan.mapping(3).unwrap();
        assert_eq!(mapping.kind, KernelBootstrapMappingKind::ZeroedPrivate);
        assert_eq!(mapping.relative_offset, bss.address());
        assert_eq!(mapping.memory_bytes, bss.size());
        assert_eq!(mapping.source_offset, 0);
        assert_eq!(mapping.source_bytes, 0);
        assert!(mapping.permissions.read() && mapping.permissions.write());
        assert!(!mapping.permissions.execute());
        let file_backed_pages: u64 = segments[..3]
            .iter()
            .map(|segment| {
                assert_ne!(segment.file_range().1, 0);
                (segment.address() + segment.size()).next_multiple_of(4096)
                    - segment.address() / 4096 * 4096
            })
            .sum();
        assert_eq!(artifacts[side].image().len() as u64, file_backed_pages);
    }
    let system_roots = system.root_profiles().unwrap();
    let normal_roots = normal.root_profiles().unwrap();
    let sets = [
        BootServiceSetPolicyProfile::new_with_runtime_memory(&system_roots, &system_memory)
            .unwrap(),
        BootServiceSetPolicyProfile::new_with_runtime_memory(&normal_roots, &normal_memory)
            .unwrap(),
    ];
    let approved = core::array::from_fn::<_, 2, _>(|side| {
        M1WorkspaceBootPolicyProfile::new(
            side == 0,
            sets[side],
            KernelBootstrapPlanView::parse(artifacts[side].plan())
                .unwrap()
                .header()
                .kernel_revision_digest,
            boot_object_digest(BootObjectKind::KernelBootstrapPlan, artifacts[side].plan()),
            boot_object_digest(BootObjectKind::KernelImageBytes, artifacts[side].image()),
        )
        .unwrap()
    });
    let topology =
        M1BootTopologyPolicyProfile::new(approved[0], approved[1], raw.raw_store()).unwrap();
    let boot_signing = SigningKey::from_bytes(&[0x55; 32]);
    let boot_keys =
        [TrustedBootKey::new([0x44; 32], boot_signing.verifying_key().to_bytes()).unwrap()];
    let manifest_with_slots = |epoch, topology, placements, catalog, slots| {
        MachineGenerationManifest::new_m1(
            epoch,
            machine::BOOT_BLOCK_RESOURCE,
            machine::boot_block_resource_digest(),
            512,
            machine::CONTROL_PAGES,
            slots,
            placements,
            machine::KERNEL_DEVICE_APERTURE,
            3,
            &boot_keys,
            EPOCH,
            &trusted,
            topology,
            catalog,
        )
        .unwrap()
    };
    // Positive generations use the original machine's 32MiB protected slots. A separate
    // 8KiB test slot retains a fail-closed capacity control without changing machine policy.
    let manifest = |epoch, topology, placements, catalog| {
        manifest_with_slots(epoch, topology, placements, catalog, machine::BOOT_SLOTS)
    };
    let original = manifest(EPOCH, topology, placements, catalog);
    let small_slots = [
        shared::machine_generation::MachineBootRange::new(2048, 16).unwrap(),
        shared::machine_generation::MachineBootRange::new(2064, 16).unwrap(),
    ];
    let small = manifest_with_slots(EPOCH, topology, placements, catalog, small_slots);
    let assemble = |kernels: [&KernelElfArtifact; 2], policy, source, manifest, sequence| {
        assemble_approved_m1_boot_source(
            &system, &normal, kernels, policy, source, manifest, sequence,
        )
    };
    let kernel_artifacts = artifacts.each_ref();
    let source_refs = compiler_sources.each_ref().map(String::as_str);
    reject(
        &output,
        "small-slot-capacity",
        assemble(kernel_artifacts, kernel_policy, source_refs, small, 21),
    );
    std::fs::write(output.join("small-slot-policy.txt"), format!("{small:?}\n")).unwrap();
    std::fs::write(
        output.join("stock-slot-policy.txt"),
        format!("{original:?}\n"),
    )
    .unwrap();
    std::fs::write(
        output.join("minimum-startup-memory.txt"),
        format!(
            "SYSTEM {:?}\nNORMAL {:?}\n",
            system.check_minimum_startup_memory(&system_memory).unwrap(),
            normal.check_minimum_startup_memory(&normal_memory).unwrap()
        ),
    )
    .unwrap();
    let mut accepted = Vec::new();
    for sequence in [21, 22] {
        let bytes = assemble(
            kernel_artifacts,
            kernel_policy,
            source_refs,
            original,
            sequence,
        )
        .unwrap();
        let policy = M1BootSourcePolicy::from_manifest(original, sequence).unwrap();
        let view = M1BootSourceView::parse(&bytes, policy, &m1_boot_source_digest(&bytes)).unwrap();
        assert_eq!(view.system_bundle().header().root_count, 9);
        assert_eq!(view.normal_bundle().header().root_count, 4);
        let slot = prepare_m1_signed_slot(
            &bytes,
            policy,
            11,
            0,
            &boot_signing,
            [0x44; 32],
            TrustedBootRoster::new(EPOCH, &boot_keys).unwrap(),
        )
        .unwrap();
        std::fs::write(output.join(format!("source-{sequence}.bin")), &bytes).unwrap();
        std::fs::write(
            output.join(format!("slot-header-{sequence}.bin")),
            slot.header,
        )
        .unwrap();
        accepted.push(bytes);
    }
    assert_ne!(accepted[0], accepted[1]);
    std::fs::write(
        output.join("changed-system-kernel.elf"),
        [kernels[0].as_slice(), &[0]].concat(),
    )
    .unwrap();
    reject(
        &output,
        "zero-sequence",
        assemble(kernel_artifacts, kernel_policy, source_refs, original, 0),
    );
    reject(
        &output,
        "swapped-kernels",
        assemble(
            [kernel_artifacts[1], kernel_artifacts[0]],
            kernel_policy,
            source_refs,
            original,
            21,
        ),
    );
    let mut changed_elf = kernels[0].clone();
    changed_elf.push(0);
    // The exact ELF conversion happens once per input; the changed ELF produces a different
    // artifact whose digest the unchanged manifest approval must reject.
    let changed_artifact = build_kernel_elf_artifact(&changed_elf, kernel_policy[0]).unwrap();
    reject(
        &output,
        "changed-elf-revision",
        assemble(
            [&changed_artifact, kernel_artifacts[1]],
            kernel_policy,
            source_refs,
            original,
            21,
        ),
    );
    reject(
        &output,
        "swapped-sources",
        assemble(
            kernel_artifacts,
            kernel_policy,
            [source_refs[1], source_refs[0]],
            original,
            21,
        ),
    );
    let changed_sources = compiler_sources
        .each_ref()
        .map(|source| format!("{source}\n"));
    for side in 0..2 {
        let mut refs = source_refs;
        refs[side] = &changed_sources[side];
        reject(
            &output,
            &format!("changed-source-{side}"),
            assemble(kernel_artifacts, kernel_policy, refs, original, 21),
        );
        let mut policies = kernel_policy;
        policies[side].kernel_image_bytes_object += 1;
        reject(
            &output,
            &format!("wrong-kernel-object-{side}"),
            assemble(kernel_artifacts, policies, source_refs, original, 21),
        );
    }
    let changed_memory = [system_memory, normal_memory].map(|mut memory| {
        memory.workspace.virtual_pages -= 1;
        memory
    });
    let changed_sets = [
        BootServiceSetPolicyProfile::new_with_runtime_memory(&system_roots, &changed_memory[0])
            .unwrap(),
        BootServiceSetPolicyProfile::new_with_runtime_memory(&normal_roots, &changed_memory[1])
            .unwrap(),
    ];
    for side in 0..2 {
        let mut new_approved = approved;
        new_approved[side] = M1WorkspaceBootPolicyProfile::new(
            side == 0,
            changed_sets[side],
            KernelBootstrapPlanView::parse(artifacts[side].plan())
                .unwrap()
                .header()
                .kernel_revision_digest,
            boot_object_digest(BootObjectKind::KernelBootstrapPlan, artifacts[side].plan()),
            boot_object_digest(BootObjectKind::KernelImageBytes, artifacts[side].image()),
        )
        .unwrap();
        let changed_topology =
            M1BootTopologyPolicyProfile::new(new_approved[0], new_approved[1], raw.raw_store())
                .unwrap();
        let changed_manifest = manifest(EPOCH, changed_topology, placements, catalog);
        std::fs::write(
            output.join(format!("changed-memory-{side}-policy.txt")),
            format!("{changed_manifest:?}\n"),
        )
        .unwrap();
        reject(
            &output,
            &format!("changed-memory-{side}"),
            assemble(
                kernel_artifacts,
                kernel_policy,
                source_refs,
                changed_manifest,
                21,
            ),
        );
        let mut windows = placements[side].windows();
        windows[0] = shared::boot_kernel::KernelBootstrapPlacementWindow::new(
            windows[0].start() + 4096,
            windows[0].end(),
        )
        .unwrap();
        let mut changed_placement = placements;
        changed_placement[side] = KernelBootstrapPlacementProfile::new(windows).unwrap();
        let changed_manifest = manifest(EPOCH, topology, changed_placement, catalog);
        std::fs::write(
            output.join(format!("changed-placement-{side}-policy.txt")),
            format!("{changed_manifest:?}\n"),
        )
        .unwrap();
        reject(
            &output,
            &format!("changed-placement-{side}"),
            assemble(
                kernel_artifacts,
                kernel_policy,
                source_refs,
                changed_manifest,
                21,
            ),
        );
        for stack in [true, false] {
            let mut changed = kernel_policy;
            let field = if stack {
                &mut changed[side].stack_bytes
            } else {
                &mut changed[side].page_table_bytes
            };
            *field += 4096;
            let name = if stack { "stack" } else { "tables" };
            std::fs::write(
                output.join(format!("changed-{name}-{side}-policy.txt")),
                format!("{changed:?}\n"),
            )
            .unwrap();
            reject(
                &output,
                &format!("changed-{name}-{side}"),
                assemble(kernel_artifacts, changed, source_refs, original, 21),
            );
        }
    }
    reject(
        &output,
        "changed-epoch",
        assemble(
            kernel_artifacts,
            kernel_policy,
            source_refs,
            manifest(EPOCH + 1, topology, placements, catalog),
            21,
        ),
    );
    let changed_raw = M1RawStoreRootBuildProfile::new(
        M1RawStorePolicyProfile::new(&core::array::from_fn::<_, 9, _>(|index| {
            M1RawStoreCallerBinding {
                caller: M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(100 + index as u64).unwrap(),
                operation_mask: raw.raw_store().bindings()[index].operation_mask,
            }
        }))
        .unwrap(),
        6,
        3,
        8,
        11,
        2,
        11,
    )
    .unwrap();
    let changed_topology =
        M1BootTopologyPolicyProfile::new(approved[0], approved[1], changed_raw.raw_store())
            .unwrap();
    reject(
        &output,
        "changed-raw-profile",
        assemble(
            kernel_artifacts,
            kernel_policy,
            source_refs,
            manifest(EPOCH, changed_topology, placements, catalog),
            21,
        ),
    );
    let changed_catalog = shared::bootstrap_catalog::CatalogBinding::new(
        [0x68; 32],
        catalog.object_id(),
        catalog.byte_length(),
        catalog.commitment(),
    )
    .unwrap();
    reject(
        &output,
        "changed-catalog",
        assemble(
            kernel_artifacts,
            kernel_policy,
            source_refs,
            manifest(EPOCH, topology, placements, changed_catalog),
            21,
        ),
    );
    for (side, source) in changed_sources.iter().enumerate() {
        std::fs::write(output.join(format!("changed-source-{side}.rs")), source).unwrap();
    }
    let wrong_catalog_normal = build_normal(2, changed_catalog);
    reject(
        &output,
        "mixed-owner-catalog",
        emit_m1_machine_local_kernel_sources(
            &system,
            &wrong_catalog_normal,
            [&system_memory, &normal_memory],
            EPOCH,
            placements,
            kernel_policy,
        ),
    );
    let same_workspace = build_normal(1, catalog);
    reject(
        &output,
        "same-workspace",
        emit_m1_machine_local_kernel_sources(
            &system,
            &same_workspace,
            [&system_memory, &normal_memory],
            EPOCH,
            placements,
            kernel_policy,
        ),
    );
    let mut short_roots = normal_memory_roots;
    short_roots[3].limits.virtual_pages = 1;
    let short = memory(&short_roots);
    reject(
        &output,
        "short-memory",
        emit_m1_machine_local_kernel_sources(
            &system,
            &normal,
            [&system_memory, &short],
            EPOCH,
            placements,
            kernel_policy,
        ),
    );
    for (side, group_objects) in [
        ("system", system.root_objects().as_slice()),
        ("normal", normal.root_objects().as_slice()),
    ] {
        for (index, objects) in group_objects.iter().enumerate() {
            for (kind, bytes) in objects.iter().enumerate() {
                std::fs::write(
                    output.join(format!("{side}-root-{index}-object-{kind}.bin")),
                    bytes,
                )
                .unwrap();
            }
        }
    }
    for (side, artifact) in artifacts.iter().enumerate() {
        std::fs::write(
            output.join(format!("kernel-{side}-plan.bin")),
            artifact.plan(),
        )
        .unwrap();
        std::fs::write(
            output.join(format!("kernel-{side}-image.bin")),
            artifact.image(),
        )
        .unwrap();
    }
    std::fs::write(
        output.join("machine-policy-digest.bin"),
        original.policy_digest(),
    )
    .unwrap();
    for (side, records) in [
        ("system", system.provenance_attestations().as_slice()),
        ("normal", normal.provenance_attestations().as_slice()),
    ] {
        for (index, record) in records.iter().enumerate() {
            std::fs::write(
                output.join(format!("{side}-provenance-{index}.bin")),
                record.as_slice(),
            )
            .unwrap();
        }
    }
    std::fs::write(
        output.join("provenance-public-key.bin"),
        signing.verifying_key().to_bytes(),
    )
    .unwrap();
    std::fs::write(
        output.join("boot-public-key.bin"),
        boot_signing.verifying_key().to_bytes(),
    )
    .unwrap();
    println!("joint actual9/4 two Native kernels: pure BSS ZeroedPrivate and original stock32MiB two signed generations accepted, small slot rejected; compile source, kernel, RawStore, Catalog, memory and workspace drift rejected");
}
