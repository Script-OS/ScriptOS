//! Host evidence for the authority-free, pre-ELF M1 source projection.
//!
//! These are deliberately synthetic 9-root/4-root policy inputs. They are not evidence that an
//! artifact was provisioned, authenticated, or approved by a machine producer.

use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use packaging::{
    c3_profile::{check_m1_local_kernel_source, emit_m1_local_kernel_source, C3ProfileSourceError},
    kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy},
};
use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_kernel::{
        KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow, KernelBootstrapPlanView,
    },
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1WorkspaceBootPolicyProfile, MachineBootRootMemoryPolicy, MachineBootRootProfile,
        MachineDevicePolicyProfile, MachineHandlePublicationProfile, MachineInitialHandlePolicy,
        MachineMemoryReserves,
    },
    device_gateway::{DeviceClass, DmaIsolation},
    kernel_abi::{ExecutionClass, TrapAbiClass},
    resource_policy::MemoryPageLimits,
    startup_abi::EntryContractId,
};

const PAGE: u64 = 4096;
const LIMITS: MemoryPageLimits = MemoryPageLimits {
    virtual_pages: 4096,
    preserve_pages: 1024,
    resident_pages: 512,
};
const ENTRY: EntryContractId = EntryContractId::new([0xC3; 16]).unwrap();

static PLAIN_HANDLE: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
    initial_handle_plan_digest: [3; 32],
    handle_index: 0,
    deadline_window_ticks: 30,
    publication: MachineHandlePublicationProfile::None,
}];
static BLOCK_HANDLE: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
    publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
        platform_resource_digest: [0xB1; 32],
        device_class: DeviceClass::Block,
        isolation: DmaIsolation::NoIommuBounce,
        grant_rights: shared::device_gateway::DEVICE_RIGHT_MAP_MMIO,
        activation_policy_revision: 1,
        normal_block_start_lba: 1,
        logical_block_bytes: 512,
    }),
    ..PLAIN_HANDLE[0]
}];
static RNG_HANDLE: [MachineInitialHandlePolicy; 1] = [MachineInitialHandlePolicy {
    publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
        platform_resource_digest: [0xB2; 32],
        device_class: DeviceClass::Entropy,
        isolation: DmaIsolation::NoIommuBounce,
        grant_rights: shared::device_gateway::DEVICE_RIGHT_MAP_MMIO,
        activation_policy_revision: 1,
        normal_block_start_lba: 0,
        logical_block_bytes: 0,
    }),
    ..PLAIN_HANDLE[0]
}];

#[derive(Clone, Copy, Debug)]
enum Change {
    None,
    Workspace,
    Ready,
    Grant,
    Dependency,
    MissingAuditDependency,
    Memory,
    Root,
}

fn policy(system: bool, change: Change) -> BootServiceSetPolicyProfile<'static> {
    let count = if system { 9 } else { 4 };
    let workspace = if system { 1 } else { 2 };
    let mut roots = Vec::with_capacity(count);
    let role_ids: &[u64] = if system {
        &[1, 2, 3, 4, 5, 6, 7, 8, 11]
    } else {
        &[1, 2, 3, 11]
    };
    for index in 0..count {
        let dependencies_by_role: &[u16] = if system {
            &[0, 1, 2, 4, 4, 12, 20, 36, 164]
        } else {
            &[0, 1, 2, 4]
        };
        let mut dependencies = dependencies_by_role[index];
        let handles = if system && index == 3 {
            &BLOCK_HANDLE[..]
        } else if system && index == 4 {
            &RNG_HANDLE[..]
        } else if system && index == 8 {
            let mut handles =
                [PLAIN_HANDLE[0]; shared::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT];
            for (slot, handle) in handles.iter_mut().enumerate() {
                handle.handle_index = slot as u32;
            }
            handles[shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT as usize].publication =
                MachineHandlePublicationProfile::SystemLaunchIssuer(
                    shared::boot_policy::MachineSystemLaunchIssuerProfile {
                        checked_source: None,
                        workspace_id: workspace + u64::from(matches!(change, Change::Workspace)),
                        workspace_generation: 7,
                        owner_role_id: 11,
                        kernel_abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
                        execution_class: ExecutionClass::NativeRv64Integer,
                        child_ceiling: 1,
                        draft_ceiling: 3,
                        staged_ceiling: 16,
                    },
                );
            &Box::leak(Box::new(handles))[..]
        } else {
            &PLAIN_HANDLE[..]
        };
        let mut root = MachineBootRootProfile {
            root_role_id: role_ids[index],
            direct_dependency_mask: dependencies,
            pm_genesis: index == 0,
            memory_handoff_recipient: index == 1,
            root_image_plan_digest: [0x10 + index as u8; 32],
            execution_context_digest: [0x20 + index as u8; 32],
            initial_handle_plan_digest: [3; 32],
            root_image_bytes_digest: [0x30 + index as u8; 32],
            package_revision_digest: [0x40 + index as u8; 32],
            ready_contract_digest: [0x50 + index as u8; 32],
            entry_contract: ENTRY,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: 1,
            loader_policy_revision: 1,
            system_workspace_id: workspace,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
            grant_policy_revision: 4,
            initial_handle_count: handles.len() as u32,
            launch_timeout_ticks: 100,
            layout_window_start: 0x4000_0000 + (index as u64 * 0x1000_0000),
            layout_window_end: 0x5000_0000 + (index as u64 * 0x1000_0000),
            max_stack_random_padding: 0x100,
            initial_handles: handles,
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        };
        match change {
            Change::Workspace => root.system_workspace_id += 1,
            Change::Ready if index == 2 => root.ready_contract_digest[0] ^= 1,
            Change::Grant if index == 2 => root.grant_policy_revision += 1,
            Change::Dependency if system && index == 7 => dependencies |= 1 << 4,
            Change::Dependency if !system && index == 3 => dependencies |= 1,
            Change::MissingAuditDependency if index == 3 => dependencies &= !(1 << 2),
            Change::Root if index == 2 => root.root_image_plan_digest[0] ^= 1,
            _ => {}
        }
        root.direct_dependency_mask = dependencies;
        roots.push(root);
    }
    let roots: &'static [MachineBootRootProfile<'static>] = Box::leak(roots.into_boxed_slice());
    let root_memory: Vec<_> = roots
        .iter()
        .map(|root| MachineBootRootMemoryPolicy {
            root_role_id: root.root_role_id,
            limits: LIMITS,
        })
        .collect();
    let mut root_memory = root_memory;
    if matches!(change, Change::Memory) {
        root_memory[2].limits.resident_pages -= 1;
    }
    let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
        workspace: LIMITS,
        reserves: MachineMemoryReserves {
            machine_pages: 512,
            workspace_pages: 512,
            pager_pages: 128,
            reclaim_pages: 64,
        },
        roots: Box::leak(root_memory.into_boxed_slice()),
    }));
    BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap()
}

fn placement() -> KernelBootstrapPlacementProfile {
    KernelBootstrapPlacementProfile::new([
        KernelBootstrapPlacementWindow::new(0x1000_0000, 0x1200_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x1200_0000, 0x1202_0000).unwrap(),
        KernelBootstrapPlacementWindow::new(0x1300_0000, 0x1308_0000).unwrap(),
    ])
    .unwrap()
}

fn build(system: bool) -> KernelElfBuildPolicy {
    KernelElfBuildPolicy {
        kernel_image_bytes_object: if system { 37 } else { 17 },
        stack_bytes: 0x1_0000,
        page_table_bytes: 0x4_0000,
    }
}

fn workspace_profile(
    system: bool,
    change: Change,
    digests: [[u8; 32]; 3],
) -> M1WorkspaceBootPolicyProfile<'static> {
    M1WorkspaceBootPolicyProfile::new(
        system,
        policy(system, change),
        digests[0],
        digests[1],
        digests[2],
    )
    .unwrap()
}

#[test]
fn synthetic_local_rosters_emit_deterministic_source_and_reject_invalid_inputs() {
    for system in [true, false] {
        let roots = policy(system, Change::None);
        let generated =
            emit_m1_local_kernel_source(5, system, roots, placement(), build(system)).unwrap();
        assert_eq!(
            generated,
            emit_m1_local_kernel_source(5, system, roots, placement(), build(system)).unwrap()
        );
        assert!(!generated.contains("fullmachine"));
        assert!(!generated.contains("topology"));
        assert!(generated.contains(&format!("pub const M1_SYSTEM: bool = {system};")));
        assert!(generated.contains("pub const MACHINE_POLICY_EPOCH: u64 = 5;"));

        assert!(emit_m1_local_kernel_source(0, system, roots, placement(), build(system)).is_err());
        assert!(
            emit_m1_local_kernel_source(5, !system, roots, placement(), build(system)).is_err()
        );
        assert!(emit_m1_local_kernel_source(
            5,
            system,
            BootServiceSetPolicyProfile::new(roots.roots()).unwrap(),
            placement(),
            build(system)
        )
        .is_err());
        let mut wrong_image = build(system);
        wrong_image.kernel_image_bytes_object += 4;
        assert!(emit_m1_local_kernel_source(5, system, roots, placement(), wrong_image).is_err());
        let mut oversized_stack = build(system);
        oversized_stack.stack_bytes = 0x3_0000;
        assert!(
            emit_m1_local_kernel_source(5, system, roots, placement(), oversized_stack).is_err()
        );
        let mut oversized_table = build(system);
        oversized_table.page_table_bytes =
            placement().windows()[2].end() - placement().windows()[2].start() + PAGE;
        assert!(
            emit_m1_local_kernel_source(5, system, roots, placement(), oversized_table).is_err()
        );
        for invalid_size in [0, PAGE + 1] {
            let mut invalid = build(system);
            invalid.stack_bytes = invalid_size;
            assert!(emit_m1_local_kernel_source(5, system, roots, placement(), invalid).is_err());
            invalid = build(system);
            invalid.page_table_bytes = invalid_size;
            assert!(emit_m1_local_kernel_source(5, system, roots, placement(), invalid).is_err());
        }
        assert!(emit_m1_local_kernel_source(
            5,
            system,
            policy(system, Change::MissingAuditDependency),
            placement(),
            build(system)
        )
        .is_err());
    }
    // C4's eleven-root input is intentionally rejected as neither synthetic M1 roster.
    let c4_roots = packaging::qemu_virt_m1_c3::manifest()
        .boot_service_set_policy()
        .expect("the canonical machine manifest has a single-kernel C4 profile");
    assert!(emit_m1_local_kernel_source(5, true, c4_roots, placement(), build(true)).is_err());
}

#[test]
fn later_workspace_profile_reconciles_local_facts_but_ignores_elf_digests() {
    let system = true;
    let source = emit_m1_local_kernel_source(
        5,
        system,
        policy(system, Change::None),
        placement(),
        build(system),
    )
    .unwrap();
    // Synthetic nonzero digest sentinels exercise the acyclic source-check boundary only;
    // this fixture contains no ELF and does not attest artifact approval.
    let base = workspace_profile(system, Change::None, [[1; 32], [2; 32], [3; 32]]);
    assert_eq!(
        check_m1_local_kernel_source(&source, 5, base, placement(), build(system)),
        Ok(())
    );
    assert_eq!(
        check_m1_local_kernel_source(
            &(source.clone() + "\n"),
            5,
            base,
            placement(),
            build(system),
        ),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );

    for digests in [
        [[9; 32], [2; 32], [3; 32]],
        [[1; 32], [9; 32], [3; 32]],
        [[1; 32], [2; 32], [9; 32]],
    ] {
        let later = workspace_profile(system, Change::None, digests);
        assert_eq!(
            check_m1_local_kernel_source(&source, 5, later, placement(), build(system)),
            Ok(())
        );
    }

    for change in [
        Change::Workspace,
        Change::Ready,
        Change::Grant,
        Change::Dependency,
        Change::Memory,
        Change::Root,
    ] {
        let changed = workspace_profile(system, change, [[1; 32], [2; 32], [3; 32]]);
        assert_eq!(
            check_m1_local_kernel_source(&source, 5, changed, placement(), build(system)),
            Err(C3ProfileSourceError::LocalKernelSourceMismatch)
        );
        assert_ne!(
            source,
            emit_m1_local_kernel_source(
                5,
                system,
                policy(system, change),
                placement(),
                build(system)
            )
            .unwrap()
        );
    }
    let shifted = KernelBootstrapPlacementProfile::new([
        KernelBootstrapPlacementWindow::new(0x1400_0000, 0x1500_0000).unwrap(),
        placement().windows()[1],
        placement().windows()[2],
    ])
    .unwrap();
    assert_eq!(
        check_m1_local_kernel_source(&source, 5, base, shifted, build(system)),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );
    assert_ne!(
        source,
        emit_m1_local_kernel_source(
            5,
            system,
            policy(system, Change::None),
            shifted,
            build(system)
        )
        .unwrap()
    );
    assert_eq!(
        check_m1_local_kernel_source(&source, 6, base, placement(), build(system)),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );
    let normal_profile = workspace_profile(false, Change::None, [[1; 32], [2; 32], [3; 32]]);
    assert_eq!(
        check_m1_local_kernel_source(&source, 5, normal_profile, placement(), build(false)),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );
    let mut larger_stack = build(system);
    larger_stack.stack_bytes += PAGE;
    assert_eq!(
        check_m1_local_kernel_source(&source, 5, base, placement(), larger_stack),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );
    let mut larger_table = build(system);
    larger_table.page_table_bytes += PAGE;
    assert_eq!(
        check_m1_local_kernel_source(&source, 5, base, placement(), larger_table),
        Err(C3ProfileSourceError::LocalKernelSourceMismatch)
    );
}

#[test]
fn generated_rust_compiles_runs_and_round_trips_both_local_rosters() {
    let package_dir = TempPackage::new();
    let source_dir = package_dir.0.join("src");
    fs::create_dir_all(&source_dir).unwrap();
    let shared_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../shared")
        .canonicalize()
        .unwrap();
    fs::write(package_dir.0.join("Cargo.toml"), format!(
        "[package]\nname = \"m1-local-source-roundtrip\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n\n[dependencies]\nshared = {{ path = {:?}, features = [\"machine-generation\", \"raw-store-format\", \"package-format\"] }}\nblake3 = \"1.8\"\n", shared_path,
    )).unwrap();
    let mut expected = Vec::new();
    for system in [true, false] {
        let roots = policy(system, Change::None);
        let source =
            emit_m1_local_kernel_source(5, system, roots, placement(), build(system)).unwrap();
        expected.push((
            roots.policy_digest(),
            system,
            roots.roots().len(),
            build(system),
            source.len(),
            blake3::hash(source.as_bytes()).to_hex().to_string(),
        ));
        fs::write(
            package_dir.0.join(format!(
                "generated_{}.rs",
                if system { "system" } else { "normal" }
            )),
            &source,
        )
        .unwrap();
    }
    fs::write(source_dir.join("main.rs"), r#"
#[path = "../generated_system.rs"] mod system;
#[path = "../generated_normal.rs"] mod normal;
fn emit(label: &str, p: shared::boot_policy::BootServiceSetPolicyProfile<'static>, windows: [shared::boot_kernel::KernelBootstrapPlacementWindow; 3], epoch: u64, vm: bool, stack: u64, table: u64, source: &[u8]) {
    print!("receipt:{label}:{}:{}\n{label}|{:02x?}|{epoch}|{vm}|{}|{stack}|{table}", source.len(), blake3::hash(source).to_hex(), p.policy_digest(), p.roots().len());
    for window in windows { print!("|{}|{}", window.start(), window.end()); }
    println!();
}
fn main() {
    emit("system", system::m1_local_roots(), system::KERNEL_BOOTSTRAP_PROFILE.windows(), system::MACHINE_POLICY_EPOCH, system::M1_SYSTEM, system::KERNEL_STACK_BYTES, system::KERNEL_PAGE_TABLE_BYTES, include_bytes!("../generated_system.rs"));
    emit("normal", normal::m1_local_roots(), normal::KERNEL_BOOTSTRAP_PROFILE.windows(), normal::MACHINE_POLICY_EPOCH, normal::M1_SYSTEM, normal::KERNEL_STACK_BYTES, normal::KERNEL_PAGE_TABLE_BYTES, include_bytes!("../generated_normal.rs"));
}
"#).unwrap();
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(&package_dir.0)
        .env("CARGO_NET_OFFLINE", "true")
        .env(
            "RUSTC",
            std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
        )
        .arg("run")
        .arg("--quiet");
    if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR") {
        command.env("CARGO_TARGET_DIR", target_dir);
    }
    let output = command.output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "generated source failed to compile/run\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let expected_lines = expected.iter().map(|(digest, system, count, policy, source_len, source_hash)| format!(
        "receipt:{}:{}:{}\n{}|{:02x?}|5|{}|{}|{}|{}|268435456|301989888|301989888|302120960|318767104|319291392",
        if *system { "system" } else { "normal" }, source_len, source_hash,
        if *system { "system" } else { "normal" }, digest, system, count,
        policy.stack_bytes, policy.page_table_bytes,
    )).collect::<Vec<_>>().join("\n") + "\n";
    assert_eq!(
        stdout, expected_lines,
        "generated runtime values must round-trip every local policy and placement field"
    );
    println!("{stdout}");
    // Preserve one compact host-side receipt per compiled source for `--nocapture` logs.
    // This BLAKE3 value fingerprints the temporary source file; it is not a runtime digest domain.
    let output_lines = stdout.lines().collect::<Vec<_>>();
    for ((_, system, _, _, source_len, source_hash), receipt) in
        expected.iter().zip(output_lines.chunks_exact(2))
    {
        println!(
            "host source receipt: M1_SYSTEM={system} source_bytes={source_len} source_blake3={source_hash} stdout={}",
            receipt[1]
        );
    }
}

struct TempPackage(PathBuf);
impl TempPackage {
    fn new() -> Self {
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "scriptos-m1-local-source-{}-{suffix}",
            std::process::id()
        )))
    }
}
impl Drop for TempPackage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn kernel_build_sizes_and_image_index_are_structural_only_inputs() {
    let roots = policy(true, Change::None);
    let expected = emit_m1_local_kernel_source(5, true, roots, placement(), build(true)).unwrap();
    let mut changed_stack = build(true);
    changed_stack.stack_bytes += PAGE;
    assert_ne!(
        expected,
        emit_m1_local_kernel_source(5, true, roots, placement(), changed_stack).unwrap()
    );
    let mut changed_table = build(true);
    changed_table.page_table_bytes += PAGE;
    assert_ne!(
        expected,
        emit_m1_local_kernel_source(5, true, roots, placement(), changed_table).unwrap()
    );
}

#[test]
fn stack_capacity_includes_both_guard_pages_while_page_tables_fit_exactly() {
    for system in [true, false] {
        let roots = policy(system, Change::None);
        let placement = placement();
        let windows = placement.windows();
        let stack_capacity = windows[1].end() - windows[1].start();
        let page_table_capacity = windows[2].end() - windows[2].start();

        let mut kernel_build = build(system);
        kernel_build.stack_bytes = stack_capacity - 2 * PAGE;
        assert_eq!(
            emit_m1_local_kernel_source(5, system, roots, placement, kernel_build).is_ok(),
            true,
            "system={system}: stack plus two guard pages exactly fits"
        );

        for stack_bytes in [stack_capacity - PAGE, stack_capacity] {
            kernel_build.stack_bytes = stack_bytes;
            assert_eq!(
                emit_m1_local_kernel_source(5, system, roots, placement, kernel_build),
                Err(C3ProfileSourceError::InvalidProfile),
                "system={system}: stack plus two guard pages exceeds its window"
            );
        }

        kernel_build = build(system);
        kernel_build.page_table_bytes = page_table_capacity;
        assert!(emit_m1_local_kernel_source(5, system, roots, placement, kernel_build).is_ok());

        kernel_build.page_table_bytes = page_table_capacity + PAGE;
        assert_eq!(
            emit_m1_local_kernel_source(5, system, roots, placement, kernel_build),
            Err(C3ProfileSourceError::InvalidProfile),
            "system={system}: page-table bytes exceed their window"
        );
    }
}

fn compiler_evidence_dir() -> PathBuf {
    PathBuf::from(
        std::env::var_os("SCRIPTOS_M1_COMPILER_EVIDENCE_DIR")
            .expect("SCRIPTOS_M1_COMPILER_EVIDENCE_DIR must name the evidence output directory"),
    )
}

fn read_local_source(directory: &PathBuf, system: bool) -> Vec<u8> {
    fs::read(
        directory
            .join("source")
            .join(if system { "system.rs" } else { "normal.rs" }),
    )
    .expect("run m1_local_kernel_source_emits_compiler_inputs first")
}

#[test]
#[ignore = "writes explicit M1 local kernel source inputs to SCRIPTOS_M1_COMPILER_EVIDENCE_DIR"]
fn m1_local_kernel_source_emits_compiler_inputs() {
    let directory = compiler_evidence_dir();
    let source_directory = directory.join("source");
    fs::create_dir_all(&source_directory).expect("create evidence source directory");

    for system in [true, false] {
        let source = emit_m1_local_kernel_source(
            5,
            system,
            policy(system, Change::None),
            placement(),
            build(system),
        )
        .expect("emit checked local M1 compile input");
        let name = if system { "system.rs" } else { "normal.rs" };
        fs::write(source_directory.join(name), source.as_bytes())
            .expect("write generated M1 compile input");
    }
}

#[test]
#[ignore = "consumes separately supplied M1 kernel ELFs and prior emitted sources from the evidence directory"]
fn actual_kernel_elf_builds_reconcile_local_compile_inputs_and_report_artifact_hashes() {
    let directory = compiler_evidence_dir();
    let kernel_directory = directory.join("kernels");
    let artifact_directory = directory.join("artifacts");
    fs::create_dir_all(&artifact_directory).expect("create evidence artifact directory");

    assert_ne!(
        fs::read(kernel_directory.join("system.elf")).unwrap(),
        fs::read(kernel_directory.join("normal.elf")).unwrap(),
        "each VM must retain its distinct actual ELF before switching compiler inputs"
    );

    let mut receipt = String::from(
        "vm\telf_bytes\telf_blake3\trevision\tplan_bytes\tplan_blake3\timage_bytes\timage_blake3\n",
    );
    for system in [true, false] {
        let vm = if system { "system" } else { "normal" };
        let elf_path = kernel_directory.join(format!("{vm}.elf"));
        let elf = fs::read(&elf_path).unwrap_or_else(|error| {
            panic!(
                "cannot read supplied kernel ELF {}: {error}",
                elf_path.display()
            )
        });
        let build_policy = build(system);
        let artifact = build_kernel_elf_artifact(&elf, build_policy)
            .unwrap_or_else(|error| panic!("{vm} kernel ELF rejected: {error:?}"));
        let plan = KernelBootstrapPlanView::parse(artifact.plan())
            .unwrap_or_else(|error| panic!("{vm} generated plan rejected: {error:?}"));
        for index in 0..plan.header().mapping_count as usize {
            let mapping = plan.mapping(index).unwrap();
            let window = placement()
                .window(mapping.placement_group as usize)
                .unwrap();
            assert!(
                mapping.relative_offset + mapping.memory_bytes + mapping.guard_high_bytes
                    <= window.end() - window.start(),
                "{vm}: actual mapping exceeds compiled window"
            );
        }
        let revision = plan.header().kernel_revision_digest;
        let plan_digest = boot_object_digest(BootObjectKind::KernelBootstrapPlan, artifact.plan());
        let image_digest = boot_object_digest(BootObjectKind::KernelImageBytes, artifact.image());
        let approved =
            workspace_profile(system, Change::None, [revision, plan_digest, image_digest]);
        let source = read_local_source(&directory, system);
        let source = std::str::from_utf8(&source).expect("emitted Rust source is UTF-8");
        assert_eq!(
            check_m1_local_kernel_source(source, 5, approved, placement(), build_policy),
            Ok(()),
            "{vm} source must match its original pre-ELF local inputs"
        );

        fs::write(
            artifact_directory.join(format!("{vm}.plan")),
            artifact.plan(),
        )
        .expect("write generated kernel plan");
        fs::write(
            artifact_directory.join(format!("{vm}.image")),
            artifact.image(),
        )
        .expect("write generated kernel image");
        receipt.push_str(&format!(
            "{vm}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            elf.len(),
            blake3::hash(&elf).to_hex(),
            hex(&revision),
            artifact.plan().len(),
            blake3::hash(artifact.plan()).to_hex(),
            artifact.image().len(),
            blake3::hash(artifact.image()).to_hex(),
        ));

        if system {
            assert_eq!(
                check_m1_local_kernel_source(
                    source,
                    5,
                    workspace_profile(false, Change::None, [revision, plan_digest, image_digest]),
                    placement(),
                    build(false),
                ),
                Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                "SYSTEM source must reject a NORMAL profile"
            );
            assert_eq!(
                check_m1_local_kernel_source(source, 6, approved, placement(), build_policy),
                Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                "epoch drift must be rejected"
            );
            let shifted = KernelBootstrapPlacementProfile::new([
                KernelBootstrapPlacementWindow::new(0x1400_0000, 0x1500_0000).unwrap(),
                placement().windows()[1],
                placement().windows()[2],
            ])
            .unwrap();
            assert_eq!(
                check_m1_local_kernel_source(source, 5, approved, shifted, build_policy),
                Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                "placement drift must be rejected"
            );
            for change in [Change::Grant, Change::Memory, Change::Root] {
                assert_eq!(
                    check_m1_local_kernel_source(
                        source,
                        5,
                        workspace_profile(true, change, [revision, plan_digest, image_digest]),
                        placement(),
                        build_policy,
                    ),
                    Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                    "root policy drift {change:?} must be rejected"
                );
            }
            let mut changed_stack = build_policy;
            changed_stack.stack_bytes += PAGE;
            assert_eq!(
                check_m1_local_kernel_source(source, 5, approved, placement(), changed_stack),
                Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                "stack size drift must be rejected"
            );
            let mut changed_tables = build_policy;
            changed_tables.page_table_bytes += PAGE;
            assert_eq!(
                check_m1_local_kernel_source(source, 5, approved, placement(), changed_tables),
                Err(C3ProfileSourceError::LocalKernelSourceMismatch),
                "page-table size drift must be rejected"
            );
        }
    }
    fs::write(artifact_directory.join("kernel-artifacts.tsv"), receipt)
        .expect("write actual ELF and generated artifact hashes");
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}
