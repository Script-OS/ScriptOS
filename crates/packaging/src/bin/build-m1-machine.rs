//! Offline QEMU M1 artifact and signed raw-image producer. Runtime admission is separate.
#[allow(dead_code)]
mod build_c3_common;
use ed25519_dalek::{pkcs8::DecodePrivateKey, SigningKey};
use packaging::{
    c3_profile::{
        emit_m1_assembler_root_source, emit_m1_machine_manifest_source,
        emit_m1_raw_store_root_source,
    },
    c3_system_boot::C3SystemRootBuildPolicy,
    kernel_elf::{build_kernel_elf_artifact, KernelElfBuildPolicy},
    m1_machine_source::{assemble_approved_m1_boot_source, emit_m1_machine_local_kernel_sources},
    m1_normal_boot::build_m1_normal_root_artifacts,
    m1_system_boot::build_m1_system_root_artifacts,
    qemu_virt_m1_c3 as machine,
    raw_image::write_m1_raw_image,
    system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
};
use shared::{
    boot_bundle::{boot_object_digest, BootObjectKind},
    boot_kernel::KernelBootstrapPlanView,
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1AssemblerRootBuildProfile, M1BootTopologyPolicyProfile, M1WorkspaceBootPolicyProfile,
    },
    m1_boot_source::m1_boot_source_digest,
    machine_generation::MachineGenerationManifest,
    raw_store::raw_store_object_id,
    startup_abi::InitialBlueprintSelectionObjectId,
};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

const SYSTEM: [&str; 9] = [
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
const NORMAL: [&str; 4] = ["pm", "mm", "audit", "assembler"];
const CONTRACT: [&str; 5] = [
    "compiler.txt",
    "target.json",
    "cargo.json",
    "codegen.txt",
    "linker.ld",
];
const USAGE: &str = "build-m1-machine root-profiles INPUTS OUTPUT\n\
build-m1-machine derive-service-inputs INPUTS OUTPUT\n\
build-m1-machine seed-initial-blueprint INPUTS OUTPUT\n\
build-m1-machine prepare-kernels INPUTS SIGNING_KEY OUTPUT\n\
build-m1-machine assemble-source INPUTS PREPARED PROVENANCE_KEY BOOT_KEY SEQUENCE OUTPUT\n\
Optional INPUTS/initial-blueprint: assembly.bin, configuration.bin, selection.bin (all three)";

fn main() {
    if let Err(error) = run(env::args_os().skip(1).collect()) {
        eprintln!("build-m1-machine: {error}\n{USAGE}");
        std::process::exit(1);
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

fn read_initial_blueprint(input: &Path) -> Result<Option<[Vec<u8>; 3]>, String> {
    let paths = ["assembly.bin", "configuration.bin", "selection.bin"]
        .map(|name| input.join("initial-blueprint").join(name));
    let present = collect_array(paths.each_ref().map(|path| {
        path.try_exists()
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))
    }))?;
    match present {
        [false, false, false] => Ok(None),
        [true, true, true] => Ok(Some(collect_array(
            paths.each_ref().map(|path| read(path)),
        )?)),
        _ => Err(
            "initial-blueprint input requires assembly.bin, configuration.bin, and selection.bin"
                .into(),
        ),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("cannot retain {}: {e}", path.display()))
}

fn new_directory(path: &Path) -> Result<(), String> {
    fs::create_dir(path)
        .map_err(|e| format!("output must be a new directory {}: {e}", path.display()))
}

fn kernel_policies() -> [KernelElfBuildPolicy; 2] {
    [37, 17].map(|kernel_image_bytes_object| KernelElfBuildPolicy {
        kernel_image_bytes_object,
        stack_bytes: machine::M1_KERNEL_STACK_BYTES,
        page_table_bytes: machine::M1_KERNEL_PAGE_TABLE_BYTES,
    })
}

fn root_policies<const N: usize>(stacks: [u64; N], workspace: u64) -> [C3SystemRootBuildPolicy; N] {
    core::array::from_fn(|index| C3SystemRootBuildPolicy {
        root_image_bytes_object: index as u32 * 4 + 3,
        stack_bytes: stacks[index],
        system_workspace_id: workspace,
        workspace_generation: machine::M1_WORKSPACE_GENERATION,
        identity_policy_revision: machine::M1_IDENTITY_POLICY_REVISION,
        charge_policy_revision: machine::M1_CHARGE_POLICY_REVISION,
    })
}

// Retained pre-ELF input record, not a new Manifest codec or an authority supplied by a caller.
fn machine_input() -> String {
    format!(
        "QEMU M1 offline input\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n{:#?}\n",
        (
            machine::MACHINE_POLICY_EPOCH,
            machine::BOOT_BLOCK_RESOURCE,
            machine::boot_block_resource_digest(),
            machine::LOGICAL_BLOCK_BYTES,
            machine::CONTROL_PAGES,
            machine::BOOT_SLOTS,
            machine::CANDIDATE_ATTEMPT_CEILING
        ),
        (
            machine::KERNEL_BOOTSTRAP_PROFILE,
            machine::KERNEL_DEVICE_APERTURE,
            kernel_policies()
        ),
        (
            machine::TRUSTED_KEYS,
            machine::PROVENANCE_TRUST_POLICY_EPOCH,
            machine::TRUSTED_PROVENANCE_KEYS
        ),
        (
            machine::m1_raw_store_root_profile(),
            machine::bootstrap_catalog_binding(),
            machine::m1_system_native_source_selection(),
            machine::m1_normal_native_source_selection(),
            machine::M1_SYSTEM_LAUNCH_ARGUMENTS
        ),
        (
            root_policies(machine::M1_SYSTEM_STACK_BYTES, machine::M1_WORKSPACE_IDS[0]),
            root_policies(machine::M1_NORMAL_STACK_BYTES, machine::M1_WORKSPACE_IDS[1])
        ),
        (
            machine::M1_SYSTEM_WORKSPACE_MEMORY_LIMITS,
            machine::M1_WORKSPACE_MEMORY_LIMITS,
            machine::SYSTEM_MEMORY_POLICY.reserves
        ),
        (
            machine::m1_root_memory(machine::M1_SYSTEM_ROLES),
            machine::m1_root_memory(machine::M1_NORMAL_ROLES)
        )
    )
}

struct ServiceInputs {
    packages: [ServicePackage; 14],
    source: packaging::boot_native_source::CheckedBootNativeSource,
    catalog: Vec<u8>,
    catalog_binding: shared::bootstrap_catalog::CatalogBinding,
    catalog_order: Vec<usize>,
    normal_source: packaging::boot_native_source::CheckedBootNativeSource,
}

struct ServicePackage {
    manifest: Vec<u8>,
    objects: Vec<Vec<u8>>,
    provenance: Vec<u8>,
    revision_digest: [u8; 32],
}

impl ServiceInputs {
    fn load(input: &Path) -> Result<Self, String> {
        let read_package = |name: &str| -> Result<ServicePackage, String> {
            let path = input.join("ordinary").join(name);
            let manifest = read(&path.join("package.manifest"))?;
            let parsed = shared::package_manifest::PackageManifest::parse(&manifest)
                .map_err(|error| format!("ordinary manifest rejected: {error:?}"))?;
            let objects = (0..parsed.counts()[0])
                .map(|index| {
                    let object = parsed
                        .object(index)
                        .ok_or("ordinary object index missing")?;
                    read(&path.join(object.path))
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ServicePackage {
                revision_digest: parsed.revision_digest(),
                manifest,
                objects,
                provenance: read(&path.join("package.provenance"))?,
            })
        };
        let packages = [
            read_package("service-loader")?,
            read_package("ready-reporter")?,
            read_package("consumer")?,
            read_package("provider1")?,
            read_package("uart")?,
            read_package("terminal")?,
            read_package("identity")?,
            read_package("credential")?,
            read_package("environment")?,
            read_package("vfs")?,
            read_package("shell")?,
            read_package("file-actions")?,
            read_package("env-actions")?,
            read_package("provider2")?,
        ];
        let objects = packages.each_ref().map(|package| {
            package
                .objects
                .iter()
                .map(Vec::as_slice)
                .collect::<Vec<_>>()
        });
        let inputs = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13].map(|index| {
            packaging::dependency_bindings::PackageInput {
                manifest: &packages[index].manifest,
                objects: &objects[index],
                provenance: &packages[index].provenance,
            }
        });
        let system_inputs =
            core::array::from_fn(|index| packaging::dependency_bindings::PackageInput {
                manifest: inputs[index].manifest,
                objects: inputs[index].objects,
                provenance: inputs[index].provenance,
            });
        let (source, _) = packaging::boot_native_source::qemu_system_service_source(
            &system_inputs,
            &machine::m1_ordinary_named_grant_sources(),
            machine::PROVENANCE_TRUST_POLICY_EPOCH,
            &machine::TRUSTED_PROVENANCE_KEYS,
        )
        .map_err(|error| format!("ordinary service source rejected: {error:?}"))?;
        let catalog = packaging::boot_native_source::qemu_machine_service_catalog(
            &inputs,
            machine::PROVENANCE_TRUST_POLICY_EPOCH,
            &machine::TRUSTED_PROVENANCE_KEYS,
        )
        .map_err(|error| format!("machine service catalog rejected: {error:?}"))?;
        let normal_source = packaging::boot_native_source::qemu_normal_support_source(
            &[
                packaging::dependency_bindings::PackageInput {
                    manifest: inputs[8].manifest,
                    objects: inputs[8].objects,
                    provenance: inputs[8].provenance,
                },
                packaging::dependency_bindings::PackageInput {
                    manifest: inputs[9].manifest,
                    objects: inputs[9].objects,
                    provenance: inputs[9].provenance,
                },
            ],
            &machine::m1_normal_named_grant_sources(),
            machine::PROVENANCE_TRUST_POLICY_EPOCH,
            &machine::TRUSTED_PROVENANCE_KEYS,
        )
        .map_err(|error| format!("NORMAL support source rejected: {error:?}"))?;
        let environment = normal_source
            .deployment_instance("environment")
            .map_err(|error| format!("Environment source target rejected: {error:?}"))?;
        let vfs = normal_source
            .deployment_instance("vfs")
            .map_err(|error| format!("VFS source target rejected: {error:?}"))?;
        let normal_id = normal_source.selection().action().source_object_id;
        let normal_source = normal_source
            .with_ordinary_bulk_windows(&machine::m1_normal_bulk_window_profiles(
                normal_id,
                environment,
                vfs,
            ))
            .map_err(|error| format!("NORMAL support bulk source rejected: {error:?}"))?
            .with_ordinary_memory_profiles(&machine::m1_normal_memory_profiles(normal_id, vfs))
            .map_err(|error| format!("NORMAL VFS memory policy rejected: {error:?}"))?;
        let identity = source
            .deployment_instance("identity")
            .map_err(|error| format!("Identity source target rejected: {error:?}"))?;
        let credential = source
            .deployment_instance("credential")
            .map_err(|error| format!("Credential source target rejected: {error:?}"))?;
        let source_id = source.selection().action().source_object_id;
        let source = source
            .with_ordinary_bulk_windows(&machine::m1_ordinary_bulk_window_profiles(
                source_id, identity,
            ))
            .map_err(|error| format!("ordinary bulk source rejected: {error:?}"))?;
        let source = source
            .with_ordinary_memory_profiles(&machine::m1_ordinary_memory_profiles(
                source_id, credential,
            ))
            .map_err(|error| format!("ordinary memory source rejected: {error:?}"))?;
        let parsed_catalog = shared::bootstrap_catalog::Catalog::parse(&catalog)
            .map_err(|error| format!("ordinary catalog rejected: {error:?}"))?;
        let catalog_binding =
            shared::bootstrap_catalog::CatalogBinding::for_catalog([0x69; 32], &parsed_catalog)
                .map_err(|error| format!("ordinary catalog binding rejected: {error:?}"))?;
        // The manifests were parsed exactly once at load; reuse the recorded revision facts.
        let revisions = packages.each_ref().map(|package| package.revision_digest);
        let mut catalog_order = Vec::with_capacity(parsed_catalog.forest().node_count());
        for node in 0..parsed_catalog.forest().node_count() {
            let revision = parsed_catalog.forest().node(node).unwrap().revision();
            let index = revisions
                .iter()
                .position(|candidate| *candidate == revision)
                .ok_or("catalog node does not name an input service package")?;
            catalog_order.push(index);
        }
        if (0..packages.len()).any(|index| !catalog_order.contains(&index)) {
            return Err("ordinary catalog omits an input service package".into());
        }
        Ok(Self {
            packages,
            source,
            catalog,
            catalog_binding,
            catalog_order,
            normal_source,
        })
    }

    fn check_approved(&self) -> Result<(), String> {
        if self.source.selection() != machine::m1_system_native_source_selection() {
            return Err("native source differs from independent pre-ELF machine selection".into());
        }
        if self.normal_source.selection() != machine::m1_normal_native_source_selection() {
            return Err("NORMAL source differs from independent pre-ELF machine selection".into());
        }
        if self.catalog_binding != machine::bootstrap_catalog_binding()
            || self.catalog != include_bytes!("../../../../machines/qemu-virt-m1-catalog.bin")
        {
            return Err(
                "ordinary catalog differs from independent pre-ELF machine approval".into(),
            );
        }
        Ok(())
    }
}

fn derive_service_inputs(input: &Path, output: &Path) -> Result<(), String> {
    let service = ServiceInputs::load(input)?;
    new_directory(output)?;
    write(&output.join("ordinary-source.bin"), service.source.bytes())?;
    write(
        &output.join("ordinary-selection.bin"),
        &service.source.selection().to_bytes(),
    )?;
    write(&output.join("bootstrap-catalog.bin"), &service.catalog)?;
    write(
        &output.join("catalog-binding.bin"),
        &service.catalog_binding.to_bytes(),
    )?;
    let hex = |bytes: &[u8]| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    let selection = service.source.selection();
    let source =
        package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(
            service.source.bytes(),
        )
        .map_err(|error| format!("checked source facts rejected: {error:?}"))?;
    let mut facts = format!(
        "source_object_id={}\nsource_bytes={}\ncomplete_selection_id={}\nowner_limits={:?}\n",
        hex(&selection.action().source_object_id),
        service.source.bytes().len(),
        hex(&selection.complete_selection_id()),
        selection.owner_policy().limits
    );
    for (index, instance) in source.local_instances().iter().enumerate() {
        facts.push_str(&format!(
            "instance {index} deployment={}\n",
            instance.deployment.key
        ));
    }
    write(&output.join("ordinary-facts.txt"), facts.as_bytes())?;
    write(
        &output.join("normal-source.bin"),
        service.normal_source.bytes(),
    )?;
    write(
        &output.join("normal-selection.bin"),
        &service.normal_source.selection().to_bytes(),
    )?;
    let selection = service.normal_source.selection();
    write(&output.join("normal-facts.txt"), format!(
        "source_object_id={}\nsource_bytes={}\ncomplete_selection_id={}\nowner_limits={:?}\nenvironment_instance={}\n",
        hex(&selection.action().source_object_id), service.normal_source.bytes().len(),
        hex(&selection.complete_selection_id()), selection.owner_policy().limits,
        service.normal_source.deployment_instance("environment").map_err(|e| format!("Environment instance: {e:?}"))?).as_bytes())?;
    Ok(())
}

fn seed_initial_blueprint(service: &ServiceInputs, output: &Path) -> Result<(), String> {
    use packaging::bootstrap_provision::{probe_publications, Package};
    use packaging::raw_store_image::RawStoreImageBuildSpec;
    use shared::{blueprint_selection, native_assembly, service_blueprint};

    new_directory(output)?;
    let manifest = machine::manifest();
    let block = u64::from(manifest.logical_block_bytes());
    let normal_start = manifest
        .normal_block_namespace_start_lba()
        .checked_mul(block)
        .ok_or("normal namespace offset overflow")?;
    let normal_bytes = machine::M1_RAW_IMAGE_BYTES
        .checked_sub(normal_start)
        .ok_or("normal namespace exceeds raw image")?;
    let package_objects = service.packages.each_ref().map(|package| {
        package
            .objects
            .iter()
            .map(Vec::as_slice)
            .collect::<Vec<_>>()
    });
    let package_attestations = service
        .packages
        .each_ref()
        .map(|package| [&package.provenance[..]]);
    let packages = service
        .catalog_order
        .iter()
        .map(|&index| Package {
            manifest: &service.packages[index].manifest,
            objects: &package_objects[index],
            attestations: &package_attestations[index],
        })
        .collect::<Vec<_>>();
    let publications = probe_publications(
        RawStoreImageBuildSpec {
            output_path: &output.join("publication-probe.raw"),
            capacity_blocks: normal_bytes / block,
            logical_block_bytes: manifest.logical_block_bytes(),
            store_id: service.catalog_binding.store_id(),
        },
        &service.catalog,
        service.catalog_binding,
        &packages,
        manifest.provenance_policy(),
        &[&service.source, &service.normal_source],
    )
    .map_err(|error| format!("initial publication probe rejected: {error:?}"))?;
    let source =
        package_native_core::native_deployment_bindings::WorkspaceSelectionProjection::parse(
            service.source.bytes(),
        )
        .map_err(|error| format!("approved source rejected: {error:?}"))?;
    let mut selected = Vec::new();
    for index in 0..source.forest().node_count() {
        let revision = source.forest().node(index).unwrap().revision();
        let publication = publications
            .iter()
            .find(|row| row.revision == revision)
            .copied()
            .ok_or("source package lacks an actual publication Ref")?;
        if selected
            .iter()
            .any(|row: &shared::package_catalog_service::NodePublication| row.revision == revision)
        {
            return Err("source package revision repeats".into());
        }
        selected.push(publication);
    }
    selected.sort_by_key(|row| row.revision);
    let selected_loader = service.source.selection();
    let mut assembly = vec![0; native_assembly::MAX_BYTES];
    let length = native_assembly::encode(
        native_assembly::RecordInput {
            store_id: service.catalog_binding.store_id(),
            workspace: selected_loader.workspace(),
            source_object_id: selected_loader.action().source_object_id,
            source_bytes: service.source.bytes().len() as u64,
            publications: &selected,
        },
        &mut assembly,
    )
    .map_err(|error| format!("initial Assembly rejected: {error:?}"))?;
    assembly.truncate(length);
    let record = native_assembly::NativeAssemblyRecord::parse(&assembly)
        .map_err(|error| format!("initial Assembly parse rejected: {error:?}"))?;
    record
        .check_source(service.source.bytes())
        .map_err(|error| format!("initial Assembly source rejected: {error:?}"))?;
    let uart_action = shared::native_action::NativeActionReference {
        source_object_id: selected_loader.action().source_object_id,
        realm: shared::native_action::DeploymentRealm::System,
        name: "uart",
    };
    let uart_target = record
        .target_reference(uart_action)
        .map_err(|error| format!("UART target rejected: {error:?}"))?;
    let terminal_action = shared::native_action::NativeActionReference {
        source_object_id: selected_loader.action().source_object_id,
        realm: shared::native_action::DeploymentRealm::System,
        name: "terminal",
    };
    let terminal_target = record
        .target_reference(terminal_action)
        .map_err(|error| format!("Terminal target rejected: {error:?}"))?;
    let service_target = |name| {
        record
            .target_reference(shared::native_action::NativeActionReference {
                source_object_id: selected_loader.action().source_object_id,
                realm: shared::native_action::DeploymentRealm::System,
                name,
            })
            .map_err(|error| format!("ordinary service target rejected: {error:?}"))
    };
    let identity_target = service_target("identity")?;
    let credential_target = service_target("credential")?;
    let mut child_limits = selected_loader.limits();
    child_limits.virtual_pages = 256;
    child_limits.preserve_pages = 256;
    child_limits.resident_pages = 256;
    let mut identity_limits = child_limits;
    identity_limits.inbound_invocations = 1;
    let terminal_limits = identity_limits;
    let mut credential_limits = identity_limits;
    credential_limits.virtual_pages += 16384 + 2;
    credential_limits.preserve_pages += 16384;
    credential_limits.resident_pages += 16384;
    // The default boot graph starts the four interactive services. Corpus/reporter
    // packages remain available without becoming resident startup processes.
    let mut payload = vec![0; service_blueprint::MAX_BYTES];
    let length = service_blueprint::encode_into(
        service_blueprint::WorkspaceKind::System,
        &[
            service_blueprint::Node {
                id: 3,
                target: uart_target,
                required_target: true,
                limits: child_limits,
                arguments: &[],
            },
            service_blueprint::Node {
                id: 4,
                target: terminal_target,
                required_target: true,
                limits: terminal_limits,
                arguments: &[],
            },
            service_blueprint::Node {
                id: 5,
                target: identity_target,
                required_target: true,
                limits: identity_limits,
                arguments: &[],
            },
            service_blueprint::Node {
                id: 6,
                target: credential_target,
                required_target: true,
                limits: credential_limits,
                arguments: &[],
            },
        ],
        &[
            service_blueprint::Dependency {
                dependent: 4,
                prerequisite: 3,
                kind: service_blueprint::DependencyKind::Requires,
            },
            service_blueprint::Dependency {
                dependent: 4,
                prerequisite: 6,
                kind: service_blueprint::DependencyKind::Requires,
            },
            service_blueprint::Dependency {
                dependent: 6,
                prerequisite: 5,
                kind: service_blueprint::DependencyKind::Requires,
            },
        ],
        &mut payload,
    )
    .map_err(|error| format!("initial service graph rejected: {error:?}"))?;
    payload.truncate(length);
    service_blueprint::ServiceBlueprint::parse(&payload)
        .map_err(|error| format!("initial service graph parse rejected: {error:?}"))?
        .check_admission(
            service_blueprint::WorkspaceKind::System,
            selected_loader.owner_policy().limits,
            |_| Ok(()),
        )
        .map_err(|error| format!("initial service graph exceeds machine owner: {error:?}"))?;
    let source_id = selected_loader.action().source_object_id;
    let assembly_id = record.raw_object_id();
    let mut dependencies = [assembly_id, source_id];
    dependencies.sort();
    let mut configuration = vec![0; blueprint_selection::MAX_CONFIGURATION_BYTES];
    let length = blueprint_selection::encode_configuration(
        selected_loader.workspace(),
        1,
        record
            .target_reference(selected_loader.action())
            .map_err(|error| format!("loader target rejected: {error:?}"))?,
        &dependencies,
        &payload,
        &mut configuration,
    )
    .map_err(|error| format!("initial configuration rejected: {error:?}"))?;
    configuration.truncate(length);
    let mut selection = [0; blueprint_selection::SELECTION_BYTES];
    blueprint_selection::SelectionRecord {
        store_id: service.catalog_binding.store_id(),
        workspace_id: selected_loader.workspace(),
        next_configuration_object_id: raw_store_object_id(&configuration),
        last_usable_object_id: None,
    }
    .encode_into(&mut selection)
    .map_err(|error| format!("initial Selection rejected: {error:?}"))?;
    write(&output.join("assembly.bin"), &assembly)?;
    write(&output.join("configuration.bin"), &configuration)?;
    write(&output.join("selection.bin"), &selection)?;
    Ok(())
}

fn run(args: Vec<std::ffi::OsString>) -> Result<(), String> {
    let phase = args
        .first()
        .and_then(|s| s.to_str())
        .ok_or("missing phase")?;
    if phase == "derive-service-inputs" && args.len() == 3 {
        return derive_service_inputs(&PathBuf::from(&args[1]), &PathBuf::from(&args[2]));
    }
    let input = PathBuf::from(args.get(1).ok_or("missing inputs")?);
    let service = ServiceInputs::load(&input)?;
    service.check_approved()?;
    let native_source = &service.source;
    if phase == "seed-initial-blueprint" && args.len() == 3 {
        return seed_initial_blueprint(&service, &PathBuf::from(&args[2]));
    }
    let assembler_profile =
        M1AssemblerRootBuildProfile::new(machine::m1_raw_store_root_profile(), true, 11)
            .unwrap()
            .with_source(native_source.selection())
            .ok_or("invalid machine source domain")?;
    if phase == "root-profiles" && args.len() == 3 {
        let output = PathBuf::from(&args[2]);
        let raw = machine::m1_raw_store_root_profile();
        let sources = [
            ("raw-store.rs", emit_m1_raw_store_root_source(raw)),
            ("system-audit.rs", emit_m1_raw_store_root_source(raw)),
            ("normal-audit.rs", emit_m1_raw_store_root_source(raw)),
            (
                "system-assembler.rs",
                emit_m1_assembler_root_source(assembler_profile),
            ),
            (
                "normal-assembler.rs",
                emit_m1_assembler_root_source(
                    M1AssemblerRootBuildProfile::new(raw, false, 11)
                        .unwrap()
                        .with_source(service.normal_source.selection())
                        .ok_or("invalid NORMAL source domain")?,
                ),
            ),
        ];
        let sources = sources
            .into_iter()
            .map(|(name, result)| result.map(|s| (name, s)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("root profile rejected: {e:?}"))?;
        new_directory(&output)?;
        write(
            &output.join("machine-input.txt"),
            machine_input().as_bytes(),
        )?;
        write(&output.join("ordinary-source.bin"), &native_source.bytes())?;
        write(
            &output.join("ordinary-selection.bin"),
            &native_source.selection().to_bytes(),
        )?;
        write(
            &output.join("normal-source.bin"),
            service.normal_source.bytes(),
        )?;
        write(
            &output.join("normal-selection.bin"),
            &service.normal_source.selection().to_bytes(),
        )?;
        for (name, source) in sources {
            write(&output.join(name), source.as_bytes())?;
        }
        return Ok(());
    }
    let post = match (phase, args.len()) {
        ("prepare-kernels", 4) => false,
        ("assemble-source", 7) => true,
        _ => return Err("invalid phase or argument count".into()),
    };
    let input = PathBuf::from(&args[1]);
    let key_path = PathBuf::from(&args[if post { 3 } else { 2 }]);
    let output = PathBuf::from(args.last().unwrap());
    let sequence = if post {
        args[5]
            .to_str()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n != 0)
            .ok_or("generation sequence must be nonzero u64")?
    } else {
        0
    };
    let prepared = post.then(|| PathBuf::from(&args[2]));
    let signing = SigningKey::from_pkcs8_der(&read(&key_path)?)
        .map_err(|_| "provenance key must be Ed25519 PKCS#8 DER")?;
    if !machine::TRUSTED_PROVENANCE_KEYS
        .iter()
        .any(|key| key.public_key() == signing.verifying_key().to_bytes())
    {
        return Err("provenance key is not in the compiled machine roster".into());
    }
    let system_elfs = SYSTEM.map(|name| read(&input.join(format!("system/{name}.elf"))));
    let normal_elfs = NORMAL.map(|name| read(&input.join(format!("normal/{name}.elf"))));
    let system_elfs = collect_array(system_elfs)?;
    let normal_elfs = collect_array(normal_elfs)?;
    let initial_blueprint_bytes = read_initial_blueprint(&input)?;
    let initial_blueprint = initial_blueprint_bytes.as_ref().map(|bytes| {
        packaging::bootstrap_provision::InitialBlueprintSeed {
            assembly: &bytes[0],
            configuration: &bytes[1],
            selection: &bytes[2],
        }
    });
    let initial_selection = initial_blueprint_bytes
        .as_ref()
        .map(|bytes| {
            InitialBlueprintSelectionObjectId::new(raw_store_object_id(&bytes[2])).ok_or_else(
                || "initial Blueprint selection has an invalid zero ObjectId".to_owned(),
            )
        })
        .transpose()?;
    let names: Vec<_> = SYSTEM
        .iter()
        .map(|n| format!("system/{n}"))
        .chain(NORMAL.iter().map(|n| format!("normal/{n}")))
        .collect();
    let contracts = names
        .iter()
        .map(|name| {
            collect_array(CONTRACT.map(|file| read(&input.join("contracts").join(name).join(file))))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let identities = collect_array(
        [
            "source-revision",
            "source-content",
            "environment",
            "builder",
        ]
        .map(|name| {
            read(&input.join("identities").join(format!("{name}.bin")))?
                .try_into()
                .map_err(|_| format!("{name} identity must be exactly 32 bytes"))
        }),
    )?;
    let provenance = |index: usize| SystemRootBuildProvenance {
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
    };
    let raw = machine::m1_raw_store_root_profile();
    let system_limits = machine::m1_root_memory(machine::M1_SYSTEM_ROLES);
    let normal_limits = machine::m1_root_memory(machine::M1_NORMAL_ROLES);
    let memory = [
        BootServiceSetMemoryPolicyProfile {
            workspace: machine::M1_SYSTEM_WORKSPACE_MEMORY_LIMITS,
            roots: &system_limits,
            ..machine::SYSTEM_MEMORY_POLICY
        },
        BootServiceSetMemoryPolicyProfile {
            workspace: machine::M1_WORKSPACE_MEMORY_LIMITS,
            roots: &normal_limits,
            ..machine::SYSTEM_MEMORY_POLICY
        },
    ];
    let system = build_m1_system_root_artifacts(
        system_elfs.each_ref().map(Vec::as_slice),
        root_policies(machine::M1_SYSTEM_STACK_BYTES, machine::M1_WORKSPACE_IDS[0]),
        core::array::from_fn(provenance),
        machine::bootstrap_catalog_binding(),
        &machine::TRUSTED_PROVENANCE_KEYS,
        assembler_profile,
        Some(native_source),
        &memory[0],
        machine::M1_SYSTEM_LAUNCH_ARGUMENTS,
        initial_selection,
    )
    .map_err(|e| format!("SYSTEM roots rejected: {e:?}"))?;
    let normal = build_m1_normal_root_artifacts(
        normal_elfs.each_ref().map(Vec::as_slice),
        root_policies(machine::M1_NORMAL_STACK_BYTES, machine::M1_WORKSPACE_IDS[1]),
        core::array::from_fn(|i| provenance(i + 9)),
        machine::bootstrap_catalog_binding(),
        &machine::TRUSTED_PROVENANCE_KEYS,
        M1AssemblerRootBuildProfile::new(raw, false, 11)
            .unwrap()
            .with_source(service.normal_source.selection())
            .ok_or("invalid NORMAL source domain")?,
        &memory[1],
    )
    .map_err(|e| format!("NORMAL roots rejected: {e:?}"))?;
    let policies = kernel_policies();
    let sources = emit_m1_machine_local_kernel_sources(
        &system,
        &normal,
        [&memory[0], &memory[1]],
        machine::MACHINE_POLICY_EPOCH,
        [machine::KERNEL_BOOTSTRAP_PROFILE; 2],
        policies,
    )
    .map_err(|e| format!("local sources rejected: {e:?}"))?;
    let attestations: Vec<_> = system
        .provenance_attestations()
        .into_iter()
        .chain(normal.provenance_attestations())
        .collect();
    if !post {
        new_directory(&output)?;
        write(
            &output.join("machine-input.txt"),
            machine_input().as_bytes(),
        )?;
        for (side, source) in ["system", "normal"].into_iter().zip(sources) {
            write(&output.join(format!("{side}-kernel.rs")), source.as_bytes())?;
        }
        for (i, proof) in attestations.iter().enumerate() {
            write(&output.join(format!("root-{i}.provenance")), *proof)?;
        }
        return Ok(());
    }
    let prepared = prepared.unwrap();
    if read(&prepared.join("machine-input.txt"))? != machine_input().as_bytes() {
        return Err("prepared machine policy differs from compiled input".into());
    }
    for (i, proof) in attestations.iter().enumerate() {
        if read(&prepared.join(format!("root-{i}.provenance")))? != *proof {
            return Err(format!(
                "root {i} differs from prepared original provenance"
            ));
        }
    }
    let compiler_sources = collect_array(["system", "normal"].map(|side| {
        String::from_utf8(read(&prepared.join(format!("{side}-kernel.rs")))?)
            .map_err(|_| "local source is not UTF-8".to_owned())
    }))?;
    let kernels = collect_array(
        ["system", "normal"].map(|side| read(&input.join(format!("{side}-kernel.elf")))),
    )?;
    let artifacts = collect_array(core::array::from_fn::<_, 2, _>(|side| {
        build_kernel_elf_artifact(&kernels[side], policies[side])
            .map_err(|e| format!("kernel rejected: {e:?}"))
    }))?;
    let system_roots = system
        .root_profiles()
        .map_err(|e| format!("SYSTEM profile: {e:?}"))?;
    let normal_roots = normal
        .root_profiles()
        .map_err(|e| format!("NORMAL profile: {e:?}"))?;
    let ordinary_bulk_windows = system.ordinary_bulk_windows();
    let ordinary_memory_profiles = system.ordinary_memory_profiles();
    let ordinary_peer_exports = machine::m1_ordinary_peer_exports(
        native_source.selection().action().source_object_id,
        native_source
            .deployment_instance("terminal")
            .map_err(|_| "missing Terminal deployment")?,
    );
    let normal_bulk_windows = machine::m1_normal_bulk_window_profiles(
        service.normal_source.selection().action().source_object_id,
        service
            .normal_source
            .deployment_instance("environment")
            .map_err(|_| "missing Environment deployment")?,
        service
            .normal_source
            .deployment_instance("vfs")
            .map_err(|_| "missing VFS deployment")?,
    );
    let normal_memory_profiles = machine::m1_normal_memory_profiles(
        service.normal_source.selection().action().source_object_id,
        service
            .normal_source
            .deployment_instance("vfs")
            .map_err(|_| "missing VFS deployment")?,
    );
    let sets = [&system_roots[..], &normal_roots[..]]
        .into_iter()
        .zip(&memory)
        .enumerate()
        .map(|(side, (roots, memory))| {
            let profile = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory)
                .ok_or_else(|| "invalid local root memory policy".to_owned())?;
            let profile = profile
                .with_ordinary_environment_target(
                    service.normal_source.selection().action().source_object_id,
                    service
                        .normal_source
                        .deployment_instance("environment")
                        .map_err(|_| "missing Environment deployment".to_owned())?,
                )
                .ok_or("invalid Environment target")?;
            let profile = profile
                .with_ordinary_peer_exports(&ordinary_peer_exports)
                .ok_or("invalid ordinary provider export")?;
            if side == 0 {
                profile
                    .with_ordinary_identity_target(
                        native_source.selection().action().source_object_id,
                        native_source
                            .deployment_instance("identity")
                            .map_err(|_| "missing Identity deployment".to_owned())?,
                    )
                    .and_then(|profile| {
                        profile.with_ordinary_memory_profiles(&ordinary_memory_profiles)
                    })
                    .and_then(|profile| profile.with_ordinary_bulk_windows(&ordinary_bulk_windows))
                    .and_then(|profile| {
                        profile.with_ordinary_device_policy(machine::ordinary_uart_device_policy())
                    })
                    .and_then(|profile| {
                        let source = native_source.selection().action().source_object_id;
                        let instance = native_source.deployment_instance("uart").ok()?;
                        profile.with_ordinary_uart_target(source, instance)
                    })
            } else {
                profile
                    .with_ordinary_bulk_windows(&normal_bulk_windows)
                    .and_then(|profile| {
                        profile.with_ordinary_memory_profiles(&normal_memory_profiles)
                    })
            }
            .ok_or_else(|| "invalid local root memory policy".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let approved = collect_array(core::array::from_fn::<_, 2, _>(|side| {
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
        .ok_or_else(|| "invalid approved local kernel".to_owned())
    }))?;
    let topology = M1BootTopologyPolicyProfile::new(approved[0], approved[1], raw.raw_store())
        .ok_or("invalid M1 topology")?;
    let manifest = MachineGenerationManifest::new_m1(
        machine::MACHINE_POLICY_EPOCH,
        machine::BOOT_BLOCK_RESOURCE,
        machine::boot_block_resource_digest(),
        machine::LOGICAL_BLOCK_BYTES,
        machine::CONTROL_PAGES,
        machine::BOOT_SLOTS,
        [machine::KERNEL_BOOTSTRAP_PROFILE; 2],
        machine::KERNEL_DEVICE_APERTURE,
        machine::CANDIDATE_ATTEMPT_CEILING,
        &machine::TRUSTED_KEYS,
        machine::PROVENANCE_TRUST_POLICY_EPOCH,
        &machine::TRUSTED_PROVENANCE_KEYS,
        topology,
        machine::bootstrap_catalog_binding(),
    )
    .ok_or("invalid complete M1 manifest")?;
    let source = assemble_approved_m1_boot_source(
        &system,
        &normal,
        artifacts.each_ref(),
        policies,
        compiler_sources.each_ref().map(String::as_str),
        manifest,
        sequence,
    )
    .map_err(|e| format!("complete source rejected: {e:?}"))?;
    let manifest_source = emit_m1_machine_manifest_source(manifest)
        .map_err(|e| format!("final Manifest source rejected: {e:?}"))?;
    new_directory(&output)?;
    write(
        &output.join("machine-manifest.rs"),
        manifest_source.as_bytes(),
    )?;
    write(
        &output.join("manifest.txt"),
        format!("{manifest:#?}\n").as_bytes(),
    )?;
    write(
        &output.join("machine-policy-digest.bin"),
        &manifest.policy_digest(),
    )?;
    write(
        &output.join("source-digest.bin"),
        &m1_boot_source_digest(&source),
    )?;
    write(&output.join("source.bin"), &source)?;
    for (side, artifact) in ["system", "normal"].into_iter().zip(&artifacts) {
        write(&output.join(format!("{side}-kernel.plan")), artifact.plan())?;
        write(
            &output.join(format!("{side}-kernel.image")),
            artifact.image(),
        )?;
    }
    let package_objects = service.packages.each_ref().map(|package| {
        package
            .objects
            .iter()
            .map(Vec::as_slice)
            .collect::<Vec<_>>()
    });
    let package_attestations = service
        .packages
        .each_ref()
        .map(|package| [&package.provenance[..]]);
    let packages = service
        .catalog_order
        .iter()
        .map(|&index| packaging::bootstrap_provision::Package {
            manifest: &service.packages[index].manifest,
            objects: &package_objects[index],
            attestations: &package_attestations[index],
        })
        .collect::<Vec<_>>();
    write_m1_raw_image(
        manifest,
        &source,
        sequence,
        &PathBuf::from(&args[4]),
        &output.join("machine.raw"),
        machine::M1_RAW_IMAGE_BYTES,
        &service.catalog,
        &packages,
        &[native_source, &service.normal_source],
        initial_blueprint.as_ref(),
    )
    .map_err(|error| format!("M1 raw image rejected: {error}"))?;
    Ok(())
}

fn collect_array<T, const N: usize>(values: [Result<T, String>; N]) -> Result<[T; N], String> {
    values
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| "internal array length mismatch".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn initial_blueprint_input_is_optional_and_all_or_none() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let input = env::temp_dir().join(format!(
            "build-m1-machine-initial-blueprint-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir(&input).unwrap();

        assert!(read_initial_blueprint(&input).unwrap().is_none());

        let blueprint = input.join("initial-blueprint");
        fs::create_dir(&blueprint).unwrap();
        fs::write(blueprint.join("assembly.bin"), b"assembly").unwrap();
        assert!(read_initial_blueprint(&input)
            .unwrap_err()
            .contains("requires assembly.bin, configuration.bin, and selection.bin"));

        fs::write(blueprint.join("configuration.bin"), b"configuration").unwrap();
        fs::write(blueprint.join("selection.bin"), b"selection").unwrap();
        assert_eq!(
            read_initial_blueprint(&input).unwrap().unwrap(),
            [
                b"assembly".to_vec(),
                b"configuration".to_vec(),
                b"selection".to_vec()
            ]
        );

        fs::remove_dir_all(input).unwrap();
    }
}
