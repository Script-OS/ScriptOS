//! Host-only producer for immutable, authority-free typed boot policy source.
//!
//! Root and local-kernel projections preserve validated artifact profiles. Complete M1 source
//! also carries the final kernel approvals and public machine trust roster.

use std::fmt::Write;

use shared::{
    boot_kernel::{KernelBootstrapPlacementProfile, KERNEL_PAGE_BYTES},
    boot_policy::{
        BootServiceSetMemoryPolicyProfile, BootServiceSetPolicyProfile,
        M1BootTopologyPolicyProfile, M1RawStoreCaller, M1RawStoreCallerBinding,
        M1RawStorePolicyProfile, M1RawStoreRootBuildProfile, M1WorkspaceBootPolicyProfile,
        MachineBootRootProfile, MachineHandlePublicationProfile,
    },
    boot_root::RootImagePlanView,
    device_gateway::{DeviceClass, DmaDirection, DmaIsolation, PinnedDmaKind},
    invocation_policy::{
        BulkTerminalDisposition, InvocationCallKind, InvocationPolicyRuleProfile,
        InvocationTransferModeSet,
    },
    kernel_abi::{ExecutionClass, HandleType, InvokeMode, TrapAbiClass},
    raw_store::RawStoreDomainId,
};

use crate::{
    c3_system_boot::C3SystemRootArtifact, entropy_root::EntropyRootArtifact,
    kernel_elf::KernelElfBuildPolicy,
};

/// Failure while projecting seven complete artifacts into the generated typed source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum C3ProfileSourceError {
    InvalidArtifact { root_index: usize },
    InvalidRootIdentity { root_index: usize },
    InvalidDependencyGraph { root_index: usize },
    InvalidProfile,
    LocalKernelSourceMismatch,
    NonRepresentable(&'static str),
}

/// Build the only accepted C3 profile input and emit deterministic Rust source for it.
///
/// The argument order is the canonical root-table order. No caller-provided role, dependency,
/// digest or profile list is accepted; every field is obtained by revalidating the seven complete
/// producer artifacts.
pub fn emit_exact_seven_profile_source<'a>(
    pm: &'a C3SystemRootArtifact,
    mm: &'a C3SystemRootArtifact,
    audit: &'a C3SystemRootArtifact,
    block: &'a C3SystemRootArtifact,
    rng: &'a C3SystemRootArtifact,
    raw_store: &'a C3SystemRootArtifact,
    entropy: &'a EntropyRootArtifact,
) -> Result<String, C3ProfileSourceError> {
    let profiles = [
        pm.machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 0 })?,
        mm.machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 1 })?,
        audit
            .machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 2 })?,
        block
            .machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 3 })?,
        rng.machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 4 })?,
        raw_store
            .machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 5 })?,
        entropy
            .machine_boot_root_profile()
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index: 6 })?,
    ];

    let plans = [
        pm.plan(),
        mm.plan(),
        audit.plan(),
        block.plan(),
        rng.plan(),
        raw_store.plan(),
        entropy.plan(),
    ];
    for (root_index, bytes) in plans.into_iter().enumerate() {
        let plan = RootImagePlanView::parse(bytes)
            .map_err(|_| C3ProfileSourceError::InvalidArtifact { root_index })?;
        if plan.header().root_image_bytes_object != (4 * root_index + 3) as u32 {
            return Err(C3ProfileSourceError::InvalidArtifact { root_index });
        }
    }

    validate_exact_seven(&profiles)?;
    let profile =
        BootServiceSetPolicyProfile::new(&profiles).ok_or(C3ProfileSourceError::InvalidProfile)?;
    emit_boot_service_set_profile_source(profile)
}

fn validate_exact_seven(
    profiles: &[MachineBootRootProfile<'_>; 7],
) -> Result<(), C3ProfileSourceError> {
    let expected_dependencies = [
        0,
        1u16 << 0,
        1u16 << 1,
        1u16 << 2,
        1u16 << 2,
        1u16 << 3,
        1u16 << 4,
    ];
    for (index, profile) in profiles.iter().copied().enumerate() {
        if profile.root_role_id != shared::system_boot::C3_ROOT_ROLE_IDS[index]
            || (index == 0) != profile.pm_genesis
            || (index == 1) != profile.memory_handoff_recipient
        {
            return Err(C3ProfileSourceError::InvalidRootIdentity { root_index: index });
        }
        if profile.direct_dependency_mask != expected_dependencies[index] {
            return Err(C3ProfileSourceError::InvalidDependencyGraph { root_index: index });
        }
    }
    Ok(())
}

/// Emit deterministic Rust source from one already validated BootServiceSet profile.
///
/// The input already owns the canonical root and optional runtime-memory checks. This only
/// serializes those facts; it does not verify provenance or grant publication authority.
pub fn emit_boot_service_set_profile_source(
    profile: BootServiceSetPolicyProfile<'_>,
) -> Result<String, C3ProfileSourceError> {
    let roots = profile.roots();

    let mut source = String::new();
    source.push_str("// Generated from validated root artifacts; do not edit.\n");
    source.push('\n');

    for (root_index, profile) in roots.iter().copied().enumerate() {
        for (handle_index, handle) in profile.initial_handles.iter().copied().enumerate() {
            if let MachineHandlePublicationProfile::Endpoint(endpoint) = handle.publication {
                writeln!(
                    source,
                    "static ROOT_{root_index}_HANDLE_{handle_index}_RULES: [shared::invocation_policy::InvocationPolicyRuleProfile; {}] = [",
                    endpoint.rules.len()
                )
                .unwrap();
                for rule in endpoint.rules.iter().copied() {
                    emit_rule(&mut source, rule)?;
                }
                source.push_str("];\n");
                writeln!(
                    source,
                    "static ROOT_{root_index}_HANDLE_{handle_index}_ENDPOINT: shared::boot_policy::MachineEndpointPolicyProfile = shared::boot_policy::MachineEndpointPolicyProfile {{"
                )
                .unwrap();
                writeln!(
                    source,
                    "    operation_set_id: {}, invocation_policy_id: {}, trampoline_id: {}, rules: &ROOT_{root_index}_HANDLE_{handle_index}_RULES,"
                    , endpoint.operation_set_id, endpoint.invocation_policy_id, endpoint.trampoline_id
                )
                .unwrap();
                source.push_str("};\n\n");
            }
        }
    }

    for (root_index, profile) in roots.iter().copied().enumerate() {
        emit_handles(&mut source, root_index, profile)?;
        emit_dma_windows(&mut source, root_index, profile)?;
        emit_bulk_windows(&mut source, root_index, profile)?;
    }

    writeln!(
        source,
        "static ROOTS: [shared::boot_policy::MachineBootRootProfile<'static>; {}] = [",
        roots.len()
    )
    .unwrap();
    for (root_index, profile) in roots.iter().copied().enumerate() {
        emit_root(&mut source, root_index, profile)?;
    }
    source.push_str("];\n\n");
    let mut construction = if let Some(memory) = profile.runtime_memory() {
        emit_memory_policy(&mut source, memory);
        "shared::boot_policy::BootServiceSetPolicyProfile::new_with_runtime_memory(&ROOTS, &MEMORY_POLICY)".to_owned()
    } else {
        "shared::boot_policy::BootServiceSetPolicyProfile::new(&ROOTS)".to_owned()
    };
    if let Some(device) = profile.ordinary_device_policy() {
        write!(
            construction,
            ".and_then(|profile| profile.with_ordinary_device_policy({}))",
            device_policy_literal(device)?
        )
        .unwrap();
    }
    if let Some((object, instance)) = profile.ordinary_identity_target() {
        write!(
            construction,
            ".and_then(|profile| profile.with_ordinary_identity_target({}, {instance}))",
            bytes_literal(&object)
        )
        .unwrap();
    }
    if let Some((object, instance)) = profile.ordinary_environment_target() {
        write!(
            construction,
            ".and_then(|profile| profile.with_ordinary_environment_target({}, {instance}))",
            bytes_literal(&object)
        )
        .unwrap();
    }
    if let Some((object, instance)) = profile.ordinary_uart_target() {
        write!(
            construction,
            ".and_then(|profile| profile.with_ordinary_uart_target({}, {instance}))",
            bytes_literal(&object)
        )
        .unwrap();
    }
    if !profile.ordinary_bulk_windows().is_empty() {
        source.push_str("static ORDINARY_BULK_WINDOWS: &[shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile] = &[\n");
        for window in profile.ordinary_bulk_windows() {
            let mode = match window.mode {
                shared::boot_policy::MachineBulkBufferMode::ReadBorrowed => "ReadBorrowed",
                shared::boot_policy::MachineBulkBufferMode::WriteTransferred => "WriteTransferred",
            };
            let backing = match window.backing {
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } =>
                    format!("shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage {{ member: {member}, offset: {offset} }}"),
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous =>
                    "shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous".to_owned(),
            };
            writeln!(source, "shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile {{ source_object_id: {}, instance: {}, profile_key: match shared::kernel_abi::BulkBufferProfileKey::new({}) {{ Some(key) => key, None => panic!(\"invalid profile key\") }}, backing: {backing}, page_count: {}, endpoint_client_slot: {}, mode: shared::boot_policy::MachineBulkBufferMode::{mode}, security_class: shared::memory_security::MemorySecurityClass::{:?}, operation_budget: {}, deadline_window_ticks: {} }},",
                bytes_literal(&window.source_object_id), window.instance, window.profile_key.raw(),
                window.page_count, window.endpoint_client_slot,
                window.security_class, window.operation_budget, window.deadline_window_ticks).unwrap();
        }
        source.push_str("];\n");
        construction.push_str(
            ".and_then(|profile| profile.with_ordinary_bulk_windows(ORDINARY_BULK_WINDOWS))",
        );
    }
    if !profile.ordinary_memory_profiles().is_empty() {
        source.push_str("static ORDINARY_MEMORY_PROFILES: &[shared::boot_policy::MachineOrdinaryMemoryPolicyProfile] = &[\n");
        for memory in profile.ordinary_memory_profiles() {
            writeln!(source, "shared::boot_policy::MachineOrdinaryMemoryPolicyProfile {{ source_object_id: {}, instance: {}, image_member: {}, image_offset: {}, image_page_count: {}, image_security_class: shared::memory_security::MemorySecurityClass::{:?}, stack_security_class: shared::memory_security::MemorySecurityClass::{:?}, anonymous_security_class: shared::memory_security::MemorySecurityClass::{:?} }},",
                bytes_literal(&memory.source_object_id), memory.instance, memory.image_member,
                memory.image_offset, memory.image_page_count, memory.image_security_class,
                memory.stack_security_class, memory.anonymous_security_class).unwrap();
        }
        source.push_str("];\n");
        construction.push_str(
            ".and_then(|profile| profile.with_ordinary_memory_profiles(ORDINARY_MEMORY_PROFILES))",
        );
    }
    if !profile.ordinary_peer_exports().is_empty() {
        source.push_str("static ORDINARY_PEER_EXPORTS: &[shared::boot_policy::MachineOrdinaryPeerExportProfile] = &[\n");
        for export in profile.ordinary_peer_exports() {
            writeln!(source, "shared::boot_policy::MachineOrdinaryPeerExportProfile {{ export_id: {}, source_object_id: {}, instance: {}, provider_slot: {}, interface_id: [{}, {}], interface_revision: {}, operation_set_id: {}, operation_mask: {} }},",
                export.export_id, bytes_literal(&export.source_object_id), export.instance,
                export.provider_slot, export.interface_id[0], export.interface_id[1],
                export.interface_revision, export.operation_set_id, export.operation_mask).unwrap();
        }
        source.push_str("];\n");
        construction.push_str(
            ".and_then(|profile| profile.with_ordinary_peer_exports(ORDINARY_PEER_EXPORTS))",
        );
    }
    writeln!(source, "pub fn profile() -> shared::boot_policy::BootServiceSetPolicyProfile<'static> {{\n    match {construction} {{\n        Some(profile) => profile,\n        None => panic!(\"generated root profile is structurally valid\"),\n    }}\n}}").unwrap();
    Ok(source)
}

fn device_policy_literal(
    device: shared::boot_policy::MachineDevicePolicyProfile,
) -> Result<String, C3ProfileSourceError> {
    let class = device_class(device.device_class)?;
    let isolation = dma_isolation(device.isolation)?;
    Ok(format!("shared::boot_policy::MachineDevicePolicyProfile {{ platform_resource_digest: {}, device_class: {class}, isolation: {isolation}, grant_rights: {}, activation_policy_revision: {}, normal_block_start_lba: {}, logical_block_bytes: {} }}",
        bytes_literal(&device.platform_resource_digest), device.grant_rights,
        device.activation_policy_revision, device.normal_block_start_lba, device.logical_block_bytes))
}

/// Emit a self-contained projection of one validated, post-ELF M1 Manifest.
/// Approval remains with the original artifact/source producer.
pub fn emit_m1_machine_manifest_source(
    manifest: shared::machine_generation::MachineGenerationManifest<'_, '_>,
) -> Result<String, C3ProfileSourceError> {
    manifest
        .validate()
        .map_err(|_| C3ProfileSourceError::InvalidProfile)?;
    let topology = manifest
        .m1_boot_topology()
        .ok_or(C3ProfileSourceError::InvalidProfile)?;
    let placements = manifest
        .m1_kernel_bootstrap_profiles()
        .ok_or(C3ProfileSourceError::InvalidProfile)?;
    let mut source =
        String::from("// Generated from the validated post-ELF M1 Manifest; do not edit.\n");
    for (name, roots) in [
        ("system", topology.system().roots()),
        ("normal", topology.normal().roots()),
    ] {
        writeln!(
            source,
            "mod {name} {{\n{}\n}}",
            emit_boot_service_set_profile_source(roots)?
        )
        .unwrap();
    }
    writeln!(
        source,
        "mod raw_store {{\n{}\n}}",
        emit_m1_raw_store_root_source(topology.raw_store_root_build_profile())?
    )
    .unwrap();
    let resource = manifest.boot_resource();
    let kind = match resource.kind() {
        shared::platform_resource::PlatformResourceDigestKind::Uart => "Uart",
        shared::platform_resource::PlatformResourceDigestKind::VirtioMmioTransport => {
            "VirtioMmioTransport"
        }
    };
    let interrupt = match resource.interrupt() {
        Some(input) => format!(
            "Some(match shared::platform_resource::PlatformInterruptDigestInput::new({}, {}, {}, {}, {}, {:?}) {{ Some(input) => input, None => panic!(\"generated interrupt is bounded\"), }})",
            input.parent_compatible_hash(), input.parent_resource_base(), input.parent_resource_bytes(),
            input.extended(), input.cell_count(), input.cells(),
        ),
        None => "None".to_owned(),
    };
    writeln!(source,
        "const BOOT_RESOURCE: shared::platform_resource::PlatformResourceDigestInput = shared::platform_resource::PlatformResourceDigestInput::new(shared::platform_resource::PlatformResourceDigestKind::{kind}, {}, {}, {}, {interrupt});",
        resource.compatible_hash(), resource.resource_base(), resource.resource_bytes(),
    ).unwrap();
    for (index, placement) in placements.into_iter().enumerate() {
        writeln!(source, "const PLACEMENT_{index}: shared::boot_kernel::KernelBootstrapPlacementProfile = match shared::boot_kernel::KernelBootstrapPlacementProfile::new([").unwrap();
        for window in placement.windows() {
            writeln!(source, "match shared::boot_kernel::KernelBootstrapPlacementWindow::new({}, {}) {{ Some(window) => window, None => panic!(\"generated placement window is valid\"), }},", window.start(), window.end()).unwrap();
        }
        source.push_str(
            "]) { Some(profile) => profile, None => panic!(\"generated placement is valid\"), };\n",
        );
    }
    writeln!(
        source,
        "static TRUSTED_KEYS: [shared::boot_slot::TrustedBootKey; {}] = [",
        manifest.trusted_keys().len()
    )
    .unwrap();
    for key in manifest.trusted_keys() {
        writeln!(source, "match shared::boot_slot::TrustedBootKey::new({}, {}) {{ Some(key) => key, None => panic!(\"generated boot key is nonzero\"), }},", bytes_literal(&key.key_id()), bytes_literal(&key.public_key())).unwrap();
    }
    source.push_str("];\n");
    let provenance = manifest.provenance_policy();
    writeln!(
        source,
        "static PROVENANCE_KEYS: [shared::build_provenance::TrustedProvenanceKey; {}] = [",
        provenance.keys().len()
    )
    .unwrap();
    for key in provenance.keys() {
        writeln!(source, "match shared::build_provenance::TrustedProvenanceKey::from_public_key({}) {{ Some(key) => key, None => panic!(\"generated provenance key is nonzero\"), }},", bytes_literal(&key.public_key())).unwrap();
    }
    source.push_str("];\npub fn manifest() -> shared::machine_generation::MachineGenerationManifest<'static, 'static> {\n");
    for (name, workspace) in [("system", topology.system()), ("normal", topology.normal())] {
        writeln!(source, "let {name} = match shared::boot_policy::M1WorkspaceBootPolicyProfile::new({}, {name}::profile(), {}, {}, {}) {{ Some(profile) => profile, None => panic!(\"generated workspace approval is valid\"), }};",
            workspace.is_system(), bytes_literal(&workspace.kernel_revision_digest()), bytes_literal(&workspace.kernel_plan_digest()), bytes_literal(&workspace.kernel_image_digest()),
        ).unwrap();
    }
    source.push_str("let topology = match shared::boot_policy::M1BootTopologyPolicyProfile::new(system, normal, raw_store::PROFILE.raw_store()) { Some(topology) => topology, None => panic!(\"generated M1 topology is valid\"), };\n");
    writeln!(source, "match shared::machine_generation::MachineGenerationManifest::new_m1({}, BOOT_RESOURCE, {}, {},",
        manifest.machine_policy_epoch(), bytes_literal(&manifest.block_resource_digest()), manifest.logical_block_bytes(),
    ).unwrap();
    for ranges in [manifest.control_pages(), manifest.slots()] {
        source.push('[');
        for range in ranges {
            writeln!(source, "match shared::machine_generation::MachineBootRange::new({}, {}) {{ Some(range) => range, None => panic!(\"generated protected range is valid\"), }},", range.start_lba(), range.block_count()).unwrap();
        }
        source.push_str("],\n");
    }
    let aperture = manifest.kernel_device_aperture();
    writeln!(source, "[PLACEMENT_0, PLACEMENT_1], match shared::boot_kernel::KernelDeviceApertureProfile::new({}, {}) {{ Some(aperture) => aperture, None => panic!(\"generated aperture is valid\"), }}, {}, &TRUSTED_KEYS, {}, &PROVENANCE_KEYS, topology,",
        aperture.start(), aperture.end(), manifest.candidate_attempt_ceiling(), provenance.epoch(),
    ).unwrap();
    let catalog = manifest.bootstrap_catalog_binding();
    writeln!(source, "match shared::bootstrap_catalog::CatalogBinding::new({}, {}, {}, {}) {{ Ok(binding) => binding, Err(_) => panic!(\"generated Catalog binding is valid\"), }}) {{ Some(manifest) => manifest, None => panic!(\"generated M1 Manifest is structurally valid\"), }}\n}}",
        bytes_literal(&catalog.store_id()), bytes_literal(&catalog.object_id()), catalog.byte_length(), bytes_literal(&catalog.commitment()),
    ).unwrap();
    Ok(source)
}

/// Emit the exact pre-ELF M1 RawStore profile as one typed constant.
///
/// The boot-root roles are paired to their semantic caller rows by domain and operation mask;
/// role IDs are never inferred from caller discriminants or roster indices.
pub fn emit_m1_raw_store_root_source(
    profile: M1RawStoreRootBuildProfile,
) -> Result<String, C3ProfileSourceError> {
    let bindings = profile.raw_store().bindings();
    let boot = profile.boot_bindings();
    let role_for = |caller: M1RawStoreCaller| -> Result<u64, C3ProfileSourceError> {
        let row = bindings
            .iter()
            .find(|binding| binding.caller == caller)
            .ok_or(C3ProfileSourceError::InvalidProfile)?;
        boot.iter()
            .find(|binding| {
                binding.domain == row.domain && binding.operation_mask == row.operation_mask
            })
            .map(|binding| binding.root_role_id)
            .ok_or(C3ProfileSourceError::InvalidProfile)
    };
    let audit_role = role_for(M1RawStoreCaller::SystemAudit)?;
    let package_role = role_for(M1RawStoreCaller::SystemPackage)?;
    let assembler_role = role_for(M1RawStoreCaller::SystemAssembler)?;

    let mut source =
        String::from("// Generated from the checked pre-ELF M1 RawStore profile; do not edit.\n\n");
    writeln!(
        source,
        "pub const PROFILE: shared::boot_policy::M1RawStoreRootBuildProfile = match shared::boot_policy::M1RawStorePolicyProfile::new(&["
    )
    .unwrap();
    for binding in bindings {
        writeln!(
            source,
            "    shared::boot_policy::M1RawStoreCallerBinding {{ caller: shared::boot_policy::M1RawStoreCaller::{}, domain: match shared::raw_store::RawStoreDomainId::new({}) {{ Some(domain) => domain, None => panic!(\"generated RawStore domain is nonzero\"), }}, operation_mask: {} }},",
            m1_raw_store_caller_name(binding.caller),
            binding.domain.raw(),
            binding.operation_mask
        )
        .unwrap();
    }
    writeln!(
        source,
        "]) {{\n    Some(raw_store) => match shared::boot_policy::M1RawStoreRootBuildProfile::new(raw_store, {}, {}, {}, {}, {}, {}) {{\n        Some(profile) => profile,\n        None => panic!(\"generated M1 RawStore roles and peer workspace are valid\"),\n    }},\n    None => panic!(\"generated M1 RawStore policy is canonical\"),\n}};",
        profile.root_role_id(), audit_role, package_role, assembler_role,
        profile.normal_workspace_id(), profile.normal_assembler_role_id()
    )
    .unwrap();
    Ok(source)
}

/// Compare generated pre-ELF M1 RawStore source with roles and all caller rows in the checked
/// final topology. This is a data reconciliation check, not source authentication or approval.
pub fn check_m1_raw_store_root_source(
    source: &str,
    topology: M1BootTopologyPolicyProfile<'_>,
) -> Result<(), C3ProfileSourceError> {
    let expected = emit_m1_raw_store_root_source(topology.raw_store_root_build_profile())?;
    if source != expected {
        return Err(C3ProfileSourceError::InvalidProfile);
    }
    Ok(())
}

/// Emit one Assembler compiler input before either final kernel ELF exists.
pub fn emit_m1_assembler_root_source(
    profile: shared::boot_policy::M1AssemblerRootBuildProfile,
) -> Result<String, C3ProfileSourceError> {
    let raw = emit_m1_raw_store_root_source(profile.raw_store_profile())?;
    let source = match profile.source_selection() {
        Some(selection) => format!(
            "profile.with_source(shared::boot_native_source::BootNativeSourceSelection::parse(&{:?}).expect(\"checked source input\")).expect(\"checked source domain\")",
            selection.to_bytes()
        ),
        None => "profile".to_owned(),
    };
    Ok(format!(
        "// Generated M1 workspace Assembler preparation input; do not edit.\nmod raw_store {{\n{raw}\n}}\npub const ROOT_ROLE: u64 = {};\npub const PROFILE_METADATA: [u8; {}] = {:?};\npub fn profile() -> shared::boot_policy::M1AssemblerRootBuildProfile {{ let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(raw_store::PROFILE, {}, {}).expect(\"checked local role and Raw operations\"); {source} }}\n",
        profile.root_role_id(), shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES,
        profile.elf_metadata(), profile.system(), profile.root_role_id()
    ))
}

/// Post-ELF reconciliation with the same final topology; no authority is created.
pub fn check_m1_assembler_root_source(
    source: &str,
    topology: M1BootTopologyPolicyProfile<'_>,
    system: bool,
) -> Result<(), C3ProfileSourceError> {
    let local = if system {
        topology.system()
    } else {
        topology.normal()
    };
    let root = local
        .roots()
        .root(if system { 8 } else { 3 })
        .ok_or(C3ProfileSourceError::InvalidProfile)?;
    let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(
        topology.raw_store_root_build_profile(),
        system,
        root.root_role_id,
    )
    .ok_or(C3ProfileSourceError::InvalidProfile)?;
    if source != emit_m1_assembler_root_source(profile)? {
        return Err(C3ProfileSourceError::InvalidProfile);
    }
    Ok(())
}

fn m1_raw_store_caller_name(caller: M1RawStoreCaller) -> &'static str {
    match caller {
        M1RawStoreCaller::SystemPackage => "SystemPackage",
        M1RawStoreCaller::SystemIdentity => "SystemIdentity",
        M1RawStoreCaller::SystemCredential => "SystemCredential",
        M1RawStoreCaller::SystemAssembler => "SystemAssembler",
        M1RawStoreCaller::SystemAudit => "SystemAudit",
        M1RawStoreCaller::NormalAssembler => "NormalAssembler",
        M1RawStoreCaller::NormalAudit => "NormalAudit",
        M1RawStoreCaller::NormalVfs => "NormalVfs",
        M1RawStoreCaller::NormalEnvironment => "NormalEnvironment",
    }
}

#[cfg(test)]
pub(crate) fn m1_raw_store_test_profile() -> M1RawStoreRootBuildProfile {
    let operation_mask = shared::raw_store_service::raw_store_boot_operation_mask(&[
        shared::raw_store_service::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        shared::raw_store_service::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
    ])
    .unwrap();
    let domains = [90, 10, 70, 30, 50, 20, 80, 40, 60];
    let bindings: [M1RawStoreCallerBinding; 9] =
        core::array::from_fn(|index| M1RawStoreCallerBinding {
            caller: shared::boot_policy::M1_RAW_STORE_CALLERS[index],
            domain: RawStoreDomainId::new(domains[index]).unwrap(),
            operation_mask,
        });
    let raw_store = M1RawStorePolicyProfile::new(&bindings).unwrap();
    M1RawStoreRootBuildProfile::new(raw_store, 77, 83, 19, 41, 2, 104).unwrap()
}

/// Serialize one local M1 kernel's pre-ELF construction input.
///
/// The provisioning owner must first validate its actual root artifacts and supply the same
/// local facts to the later complete machine producer. This helper checks structure and emits
/// typed source only: it neither authenticates those artifacts nor grants boot authority.
/// Its inputs deliberately exclude all kernel revisions, kernel pair digests, and complete
/// machine/topology digests. The existing root serializer preserves every grant/memory field.
pub fn emit_m1_local_kernel_source(
    machine_policy_epoch: u64,
    system: bool,
    profile: BootServiceSetPolicyProfile<'_>,
    placement: KernelBootstrapPlacementProfile,
    kernel_build: KernelElfBuildPolicy,
) -> Result<String, C3ProfileSourceError> {
    let profile = M1WorkspaceBootPolicyProfile::check_local_roots(system, profile)
        .ok_or(C3ProfileSourceError::InvalidProfile)?;
    if machine_policy_epoch == 0
        || !kernel_build.is_well_formed()
        || kernel_build.kernel_image_bytes_object != (profile.roots().len() * 4 + 1) as u32
        // The ELF producer places the stack after its low guard and retains one high guard.
        || kernel_build.stack_bytes + 2 * KERNEL_PAGE_BYTES
            > placement.windows()[1].end() - placement.windows()[1].start()
        || kernel_build.page_table_bytes
            > placement.windows()[2].end() - placement.windows()[2].start()
    {
        return Err(C3ProfileSourceError::InvalidProfile);
    }
    let mut source = emit_boot_service_set_profile_source(profile)?;
    writeln!(source, "\npub const M1_SYSTEM: bool = {system};").unwrap();
    writeln!(
        source,
        "pub const MACHINE_POLICY_EPOCH: u64 = {machine_policy_epoch};"
    )
    .unwrap();
    writeln!(
        source,
        "pub const KERNEL_STACK_BYTES: u64 = {};",
        kernel_build.stack_bytes
    )
    .unwrap();
    writeln!(
        source,
        "pub const KERNEL_PAGE_TABLE_BYTES: u64 = {};",
        kernel_build.page_table_bytes
    )
    .unwrap();
    source.push_str("pub const KERNEL_BOOTSTRAP_PROFILE: shared::boot_kernel::KernelBootstrapPlacementProfile =\n    match shared::boot_kernel::KernelBootstrapPlacementProfile::new([\n");
    for window in placement.windows() {
        writeln!(source, "        match shared::boot_kernel::KernelBootstrapPlacementWindow::new({}, {}) {{ Some(window) => window, None => panic!(\"generated placement window is valid\"), }},", window.start(), window.end()).unwrap();
    }
    source.push_str("    ]) { Some(profile) => profile, None => panic!(\"generated placement is valid\"), };\n\n");
    source.push_str("pub fn m1_local_roots() -> shared::boot_policy::BootServiceSetPolicyProfile<'static> {\n    match shared::boot_policy::M1WorkspaceBootPolicyProfile::check_local_roots(M1_SYSTEM, profile()) {\n        Some(roots) => roots,\n        None => panic!(\"generated local M1 roots are valid\"),\n    }\n}\n");
    Ok(source)
}

/// Reconcile a reviewed pre-ELF source with the later, complete local workspace approval.
///
/// Regeneration compares every encoded local field, not a caller-declared digest. Kernel
/// revision and pair digests are deliberately used only by the existing artifact approval
/// gates; they are never serialized back into the kernel's compile input. The machine producer
/// must also establish the real build/provenance relationship and approve these placement and
/// sizing inputs. Equality here is a host data check, not that production approval.
pub fn check_m1_local_kernel_source(
    source: &str,
    machine_policy_epoch: u64,
    approved: M1WorkspaceBootPolicyProfile<'_>,
    placement: KernelBootstrapPlacementProfile,
    kernel_build: KernelElfBuildPolicy,
) -> Result<(), C3ProfileSourceError> {
    let expected = emit_m1_local_kernel_source(
        machine_policy_epoch,
        approved.is_system(),
        approved.roots(),
        placement,
        kernel_build,
    )?;
    if source != expected {
        return Err(C3ProfileSourceError::LocalKernelSourceMismatch);
    }
    Ok(())
}

fn emit_handles(
    source: &mut String,
    root_index: usize,
    profile: MachineBootRootProfile<'_>,
) -> Result<(), C3ProfileSourceError> {
    writeln!(
        source,
        "static ROOT_{root_index}_HANDLES: [shared::boot_policy::MachineInitialHandlePolicy; {}] = [",
        profile.initial_handles.len()
    )
    .unwrap();
    for (handle_index, handle) in profile.initial_handles.iter().copied().enumerate() {
        source.push_str("    shared::boot_policy::MachineInitialHandlePolicy {\n");
        source.push_str("        initial_handle_plan_digest: ");
        emit_bytes(source, &handle.initial_handle_plan_digest);
        source.push_str(",\n");
        let publication = endpoint_publication(root_index, handle_index, handle.publication)?;
        writeln!(
            source,
            "        handle_index: {}, deadline_window_ticks: {}, publication: {publication},",
            handle.handle_index, handle.deadline_window_ticks
        )
        .unwrap();
        source.push_str("    },\n");
    }
    source.push_str("];\n\n");
    Ok(())
}

fn endpoint_publication(
    root_index: usize,
    handle_index: usize,
    publication: MachineHandlePublicationProfile,
) -> Result<String, C3ProfileSourceError> {
    Ok(match publication {
        MachineHandlePublicationProfile::None => {
            "shared::boot_policy::MachineHandlePublicationProfile::None".to_owned()
        }
        MachineHandlePublicationProfile::Endpoint(_) => format!(
            "shared::boot_policy::MachineHandlePublicationProfile::Endpoint(&ROOT_{root_index}_HANDLE_{handle_index}_ENDPOINT)"
        ),
        MachineHandlePublicationProfile::MachineFacet(facet) => format!(
            "shared::boot_policy::MachineHandlePublicationProfile::MachineFacet(shared::boot_policy::MachineFacetPolicyProfile {{ operation_set_id: {}, facet_policy_id: {} }})",
            facet.operation_set_id, facet.facet_policy_id
        ),
        MachineHandlePublicationProfile::PeerEndpoint { operation_mask } => format!(
            "shared::boot_policy::MachineHandlePublicationProfile::PeerEndpoint {{ operation_mask: {operation_mask} }}"
        ),
        MachineHandlePublicationProfile::SystemLaunchIssuer(issuer) => format!(
            "shared::boot_policy::MachineHandlePublicationProfile::SystemLaunchIssuer(shared::boot_policy::MachineSystemLaunchIssuerProfile {{ workspace_id: {}, workspace_generation: {}, owner_role_id: {}, kernel_abi_revision: {}, execution_class: {}, child_ceiling: {}, draft_ceiling: {}, staged_ceiling: {}, checked_source: {} }})",
            issuer.workspace_id, issuer.workspace_generation, issuer.owner_role_id,
            issuer.kernel_abi_revision, execution_class(issuer.execution_class)?,
            issuer.child_ceiling, issuer.draft_ceiling, issuer.staged_ceiling,
            issuer.checked_source.map_or("None".to_owned(),|source|format!("Some({})",bytes_literal(&source)))
        ),
        MachineHandlePublicationProfile::Device(device) => format!(
            "shared::boot_policy::MachineHandlePublicationProfile::Device({})", device_policy_literal(device)?)
    })
}

fn emit_dma_windows(
    source: &mut String,
    root_index: usize,
    profile: MachineBootRootProfile<'_>,
) -> Result<(), C3ProfileSourceError> {
    writeln!(
        source,
        "static ROOT_{root_index}_DMA: [shared::boot_policy::MachineDriverDmaWindowProfile; {}] = [",
        profile.driver_dma_windows.len()
    )
    .unwrap();
    for window in profile.driver_dma_windows.iter().copied() {
        let kind = pinned_dma_kind(window.kind)?;
        let direction = dma_direction(window.allowed_direction)?;
        writeln!(
            source,
            "    shared::boot_policy::MachineDriverDmaWindowProfile {{ profile_key: match shared::kernel_abi::DmaWindowProfileKey::new({}) {{ Some(value) => value, None => panic!(\"generated nonzero DMA profile key\"), }}, mapping_index: {}, page_count: {}, kind: {kind}, allowed_direction: {direction}, buffer_operation_budget: {}, buffer_deadline_window_ticks: {} }},",
            window.profile_key.raw(),
            window.mapping_index,
            window.page_count,
            window.buffer_operation_budget,
            window.buffer_deadline_window_ticks
        )
        .unwrap();
    }
    source.push_str("];\n\n");
    Ok(())
}

fn emit_bulk_windows(
    source: &mut String,
    root_index: usize,
    profile: MachineBootRootProfile<'_>,
) -> Result<(), C3ProfileSourceError> {
    writeln!(
        source,
        "static ROOT_{root_index}_BULK: [shared::boot_policy::MachineBulkBufferWindowProfile; {}] = [",
        profile.bulk_buffer_windows.len()
    )
    .unwrap();
    for window in profile.bulk_buffer_windows.iter().copied() {
        let mode = bulk_mode(window.mode)?;
        writeln!(
            source,
            "    shared::boot_policy::MachineBulkBufferWindowProfile {{ profile_key: match shared::kernel_abi::BulkBufferProfileKey::new({}) {{ Some(value) => value, None => panic!(\"generated nonzero bulk profile key\"), }}, owner_mapping_index: {}, endpoint_client_slot: {}, page_count: {}, mode: {mode}, buffer_operation_budget: {}, buffer_deadline_window_ticks: {} }},",
            window.profile_key.raw(),
            window.owner_mapping_index,
            window.endpoint_client_slot,
            window.page_count,
            window.buffer_operation_budget,
            window.buffer_deadline_window_ticks
        )
        .unwrap();
    }
    source.push_str("];\n\n");
    Ok(())
}

fn emit_root(
    source: &mut String,
    root_index: usize,
    profile: MachineBootRootProfile<'_>,
) -> Result<(), C3ProfileSourceError> {
    source.push_str("    shared::boot_policy::MachineBootRootProfile {\n");
    writeln!(source, "        root_role_id: {},", profile.root_role_id).unwrap();
    writeln!(
        source,
        "        direct_dependency_mask: {}, pm_genesis: {}, memory_handoff_recipient: {},",
        profile.direct_dependency_mask, profile.pm_genesis, profile.memory_handoff_recipient
    )
    .unwrap();
    for (name, value) in [
        ("root_image_plan_digest", profile.root_image_plan_digest),
        ("execution_context_digest", profile.execution_context_digest),
        (
            "initial_handle_plan_digest",
            profile.initial_handle_plan_digest,
        ),
        ("root_image_bytes_digest", profile.root_image_bytes_digest),
        ("package_revision_digest", profile.package_revision_digest),
        ("ready_contract_digest", profile.ready_contract_digest),
    ] {
        write!(source, "        {name}: ").unwrap();
        emit_bytes(source, &value);
        source.push_str(",\n");
    }
    writeln!(
        source,
        "        entry_contract: match shared::startup_abi::EntryContractId::new({}) {{ Some(value) => value, None => panic!(\"generated nonzero entry contract\"), }},",
        bytes_literal(&profile.entry_contract.bytes())
    )
    .unwrap();
    let execution_class = execution_class(profile.execution_class)?;
    let trap_abi_class = trap_abi_class(profile.trap_abi_class)?;
    writeln!(
        source,
        "        execution_class: {execution_class}, kernel_abi_revision: {}, trap_abi_class: {trap_abi_class}, startup_abi_revision: {}, loader_policy_revision: {},",
        profile.kernel_abi_revision, profile.startup_abi_revision, profile.loader_policy_revision
    )
    .unwrap();
    writeln!(
        source,
        "        system_workspace_id: {}, workspace_generation: {}, identity_policy_revision: {}, charge_policy_revision: {}, grant_policy_revision: {}, initial_handle_count: {}, launch_timeout_ticks: {}, layout_window_start: {}, layout_window_end: {}, max_stack_random_padding: {},",
        profile.system_workspace_id,
        profile.workspace_generation,
        profile.identity_policy_revision,
        profile.charge_policy_revision,
        profile.grant_policy_revision,
        profile.initial_handle_count,
        profile.launch_timeout_ticks,
        profile.layout_window_start,
        profile.layout_window_end,
        profile.max_stack_random_padding
    )
    .unwrap();
    writeln!(
        source,
        "        initial_handles: &ROOT_{root_index}_HANDLES, driver_dma_windows: &ROOT_{root_index}_DMA, bulk_buffer_windows: &ROOT_{root_index}_BULK,"
    )
    .unwrap();
    source.push_str("    },\n");
    Ok(())
}

fn emit_memory_policy(source: &mut String, memory: &BootServiceSetMemoryPolicyProfile<'_>) {
    writeln!(
        source,
        "static MEMORY_ROOTS: [shared::boot_policy::MachineBootRootMemoryPolicy; {}] = [",
        memory.roots.len()
    )
    .unwrap();
    for root in memory.roots.iter().copied() {
        writeln!(
            source,
            "    shared::boot_policy::MachineBootRootMemoryPolicy {{ root_role_id: {}, limits: shared::resource_policy::MemoryPageLimits {{ virtual_pages: {}, preserve_pages: {}, resident_pages: {} }} }},",
            root.root_role_id,
            root.limits.virtual_pages,
            root.limits.preserve_pages,
            root.limits.resident_pages
        )
        .unwrap();
    }
    source.push_str("];\n\n");
    writeln!(
        source,
        "static MEMORY_POLICY: shared::boot_policy::BootServiceSetMemoryPolicyProfile<'static> = shared::boot_policy::BootServiceSetMemoryPolicyProfile {{ workspace: shared::resource_policy::MemoryPageLimits {{ virtual_pages: {}, preserve_pages: {}, resident_pages: {} }}, reserves: shared::boot_policy::MachineMemoryReserves {{ machine_pages: {}, workspace_pages: {}, pager_pages: {}, reclaim_pages: {} }}, roots: &MEMORY_ROOTS }};\n\n",
        memory.workspace.virtual_pages,
        memory.workspace.preserve_pages,
        memory.workspace.resident_pages,
        memory.reserves.machine_pages,
        memory.reserves.workspace_pages,
        memory.reserves.pager_pages,
        memory.reserves.reclaim_pages
    )
    .unwrap();
}

fn emit_rule(
    source: &mut String,
    rule: InvocationPolicyRuleProfile,
) -> Result<(), C3ProfileSourceError> {
    writeln!(
        source,
        "    shared::invocation_policy::InvocationPolicyRuleProfile {{"
    )
    .unwrap();
    let mode = invoke_mode(rule.mode)?;
    let call_kind = invocation_call_kind(rule.call_kind)?;
    writeln!(
        source,
        "        ordinary_phase: {}, operation: shared::kernel_abi::OperationId({}), mode: {mode}, call_kind: {call_kind}, minimum_inline_words: {}, maximum_inline_words: {}, minimum_descriptor_words: {}, maximum_descriptor_words: {}, attachment_count: {},",
        rule.ordinary_phase,
        rule.operation.0,
        rule.minimum_inline_words,
        rule.maximum_inline_words,
        rule.minimum_descriptor_words,
        rule.maximum_descriptor_words,
        rule.attachment_count
    )
    .unwrap();
    source.push_str("        attachments: [\n");
    for attachment in rule.attachments {
        let kind = handle_type(attachment.kind)?;
        let transfer_modes = transfer_modes(attachment.transfer_modes)?;
        writeln!(
            source,
            "            shared::invocation_policy::InvocationAttachmentPolicyProfile::new({kind}, {transfer_modes}, {}, {}, {}),",
            attachment.maximum_rights,
            attachment.maximum_operation_budget,
            attachment.maximum_delegation_depth
        )
        .unwrap();
    }
    source.push_str("        ],\n        decision: shared::invocation_policy::InvocationPolicyDecisionProfile {\n");
    let decision = rule.decision;
    let bulk_disposition = bulk_terminal_disposition(decision.bulk_terminal_disposition)?;
    writeln!(
        source,
        "            operation_units: {}, maximum_call_ticks: {}, reservation: shared::invocation_policy::InvocationBudgetProfile::new({}, {}, {}, {}), per_origin_outstanding_limit: {}, per_origin_budget_limit: shared::invocation_policy::InvocationBudgetProfile::new({}, {}, {}, {}), maximum_delegation_depth: {}, bulk_terminal_disposition: {bulk_disposition},",
        decision.operation_units,
        decision.maximum_call_ticks,
        decision.reservation.cpu_ticks,
        decision.reservation.resident_pages,
        decision.reservation.io_bytes,
        decision.reservation.io_queue_entries,
        decision.per_origin_outstanding_limit,
        decision.per_origin_budget_limit.cpu_ticks,
        decision.per_origin_budget_limit.resident_pages,
        decision.per_origin_budget_limit.io_bytes,
        decision.per_origin_budget_limit.io_queue_entries,
        decision.maximum_delegation_depth
    )
    .unwrap();
    source.push_str("        },\n    },\n");
    Ok(())
}

fn emit_bytes(source: &mut String, bytes: &[u8]) {
    source.push_str(&bytes_literal(bytes));
}

fn bytes_literal(bytes: &[u8]) -> String {
    let mut literal = String::from("[");
    for (index, byte) in bytes.iter().copied().enumerate() {
        if index != 0 {
            literal.push_str(", ");
        }
        write!(literal, "0x{byte:02x}").unwrap();
    }
    literal.push(']');
    literal
}

fn transfer_modes(value: InvocationTransferModeSet) -> Result<String, C3ProfileSourceError> {
    if value.bits() == 0 {
        Ok("shared::invocation_policy::InvocationTransferModeSet::NONE".to_owned())
    } else {
        Ok(format!(
            "match shared::invocation_policy::InvocationTransferModeSet::from_bits({}) {{ Some(value) => value, None => panic!(\"generated transfer-mode set is canonical\"), }}",
            value.bits()
        ))
    }
}

fn handle_type(value: HandleType) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        HandleType::Endpoint => "shared::kernel_abi::HandleType::Endpoint",
        HandleType::Reply => "shared::kernel_abi::HandleType::Reply",
        HandleType::Invocation => "shared::kernel_abi::HandleType::Invocation",
        HandleType::Process => "shared::kernel_abi::HandleType::Process",
        HandleType::Thread => "shared::kernel_abi::HandleType::Thread",
        HandleType::Buffer => "shared::kernel_abi::HandleType::Buffer",
        HandleType::SharedRegion => "shared::kernel_abi::HandleType::SharedRegion",
        HandleType::Clock => "shared::kernel_abi::HandleType::Clock",
        HandleType::StartPermit => "shared::kernel_abi::HandleType::StartPermit",
        HandleType::HiveBaseGateway => "shared::kernel_abi::HandleType::HiveBaseGateway",
        HandleType::ByteSource => "shared::kernel_abi::HandleType::ByteSource",
        HandleType::ByteSink => "shared::kernel_abi::HandleType::ByteSink",
        HandleType::Namespace => "shared::kernel_abi::HandleType::Namespace",
        HandleType::Directory => "shared::kernel_abi::HandleType::Directory",
        HandleType::File => "shared::kernel_abi::HandleType::File",
        HandleType::AddressSpace => "shared::kernel_abi::HandleType::AddressSpace",
        HandleType::LaunchAuthority => "shared::kernel_abi::HandleType::LaunchAuthority",
        HandleType::EnvView => "shared::kernel_abi::HandleType::EnvView",
        HandleType::Device => "shared::kernel_abi::HandleType::Device",
        HandleType::MemoryControl => "shared::kernel_abi::HandleType::MemoryControl",
        HandleType::BootMemoryHandoff => "shared::kernel_abi::HandleType::BootMemoryHandoff",
        HandleType::AuditStream => "shared::kernel_abi::HandleType::AuditStream",
        HandleType::Source => "shared::kernel_abi::HandleType::Source",
        HandleType::ServiceReference => "shared::kernel_abi::HandleType::ServiceReference",
    })
}

fn invoke_mode(value: InvokeMode) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        InvokeMode::Blocking => "shared::kernel_abi::InvokeMode::Blocking",
        InvokeMode::Start => "shared::kernel_abi::InvokeMode::Start",
        InvokeMode::Send => "shared::kernel_abi::InvokeMode::Send",
        InvokeMode::Receive => "shared::kernel_abi::InvokeMode::Receive",
    })
}

fn invocation_call_kind(value: InvocationCallKind) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        InvocationCallKind::Own => "shared::invocation_policy::InvocationCallKind::Own",
        InvocationCallKind::Delegated => "shared::invocation_policy::InvocationCallKind::Delegated",
    })
}

fn bulk_terminal_disposition(
    value: BulkTerminalDisposition,
) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        BulkTerminalDisposition::NoBulk => {
            "shared::invocation_policy::BulkTerminalDisposition::NoBulk"
        }
        BulkTerminalDisposition::ReturnOnAnyTerminal => {
            "shared::invocation_policy::BulkTerminalDisposition::ReturnOnAnyTerminal"
        }
        BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke => {
            "shared::invocation_policy::BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke"
        }
        BulkTerminalDisposition::ConsumeOnAnyTerminal => {
            "shared::invocation_policy::BulkTerminalDisposition::ConsumeOnAnyTerminal"
        }
    })
}

fn device_class(value: DeviceClass) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        DeviceClass::Block => "shared::device_gateway::DeviceClass::Block",
        DeviceClass::Network => "shared::device_gateway::DeviceClass::Network",
        DeviceClass::Entropy => "shared::device_gateway::DeviceClass::Entropy",
        DeviceClass::Uart => "shared::device_gateway::DeviceClass::Uart",
    })
}

fn dma_isolation(value: DmaIsolation) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        DmaIsolation::IommuDomain => "shared::device_gateway::DmaIsolation::IommuDomain",
        DmaIsolation::NoIommuBounce => "shared::device_gateway::DmaIsolation::NoIommuBounce",
    })
}

fn dma_direction(value: DmaDirection) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        DmaDirection::DeviceReads => "shared::device_gateway::DmaDirection::DeviceReads",
        DmaDirection::DeviceWrites => "shared::device_gateway::DmaDirection::DeviceWrites",
        DmaDirection::Bidirectional => "shared::device_gateway::DmaDirection::Bidirectional",
    })
}

fn pinned_dma_kind(value: PinnedDmaKind) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        PinnedDmaKind::DriverPrivateBounce => {
            "shared::device_gateway::PinnedDmaKind::DriverPrivateBounce"
        }
        PinnedDmaKind::TransferredBuffer => {
            "shared::device_gateway::PinnedDmaKind::TransferredBuffer"
        }
    })
}

fn bulk_mode(
    value: shared::boot_policy::MachineBulkBufferMode,
) -> Result<&'static str, C3ProfileSourceError> {
    Ok(match value {
        shared::boot_policy::MachineBulkBufferMode::ReadBorrowed => {
            "shared::boot_policy::MachineBulkBufferMode::ReadBorrowed"
        }
        shared::boot_policy::MachineBulkBufferMode::WriteTransferred => {
            "shared::boot_policy::MachineBulkBufferMode::WriteTransferred"
        }
    })
}

fn execution_class(value: ExecutionClass) -> Result<&'static str, C3ProfileSourceError> {
    match value {
        ExecutionClass::NativeRv64Integer => {
            Ok("shared::kernel_abi::ExecutionClass::NativeRv64Integer")
        }
        ExecutionClass::None => Err(C3ProfileSourceError::NonRepresentable(
            "ExecutionClass::None",
        )),
    }
}

fn trap_abi_class(value: TrapAbiClass) -> Result<&'static str, C3ProfileSourceError> {
    match value {
        TrapAbiClass::ScriptOsNative => Ok("shared::kernel_abi::TrapAbiClass::ScriptOsNative"),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        process::Command,
        time::{SystemTime, UNIX_EPOCH},
    };

    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::{
        c3_system_boot::{
            build_audit_root_artifact, build_block_driver_root_artifact,
            build_entropy_root_artifact, build_mm_root_artifact, build_pm_root_artifact,
            build_raw_store_root_artifact, build_rng_driver_root_artifact, C3SystemRootBuildPolicy,
        },
        entropy_root::EntropyRootBuildPolicy,
        system_root_package::{NativeBuildContract, SystemRootBuildProvenance},
    };
    use shared::{
        boot_policy::{
            MachineBootRootMemoryPolicy, MachineDevicePolicyProfile, MachineInitialHandlePolicy,
            MachineMemoryReserves,
        },
        device_gateway::{DeviceClass, DmaIsolation, DEVICE_RIGHT_MAP_MMIO},
        resource_policy::MemoryPageLimits,
        startup_abi::EntryContractId,
    };

    const M1_TEST_ENTRY: EntryContractId = EntryContractId::new([0xC3; 16]).unwrap();
    const M1_TEST_LIMITS: MemoryPageLimits = MemoryPageLimits {
        virtual_pages: 1024,
        preserve_pages: 512,
        resident_pages: 256,
    };
    const M1_TEST_HANDLE: MachineInitialHandlePolicy = MachineInitialHandlePolicy {
        initial_handle_plan_digest: [3; 32],
        handle_index: 0,
        deadline_window_ticks: 10,
        publication: MachineHandlePublicationProfile::None,
    };
    const M1_TEST_BLOCK_HANDLE: MachineInitialHandlePolicy = MachineInitialHandlePolicy {
        publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: [0xB1; 32],
            device_class: DeviceClass::Block,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: DEVICE_RIGHT_MAP_MMIO,
            activation_policy_revision: 1,
            normal_block_start_lba: 1,
            logical_block_bytes: 512,
        }),
        ..M1_TEST_HANDLE
    };
    const M1_TEST_ENTROPY_HANDLE: MachineInitialHandlePolicy = MachineInitialHandlePolicy {
        publication: MachineHandlePublicationProfile::Device(MachineDevicePolicyProfile {
            platform_resource_digest: [0xB2; 32],
            device_class: DeviceClass::Entropy,
            isolation: DmaIsolation::NoIommuBounce,
            grant_rights: DEVICE_RIGHT_MAP_MMIO,
            activation_policy_revision: 1,
            normal_block_start_lba: 0,
            logical_block_bytes: 0,
        }),
        ..M1_TEST_HANDLE
    };

    fn m1_test_root(
        role_id: u64,
        dependency_mask: u16,
        pm_genesis: bool,
        memory_handoff: bool,
        system_workspace_id: u64,
        handles: &'static [MachineInitialHandlePolicy],
    ) -> MachineBootRootProfile<'static> {
        MachineBootRootProfile {
            root_role_id: role_id,
            direct_dependency_mask: dependency_mask,
            pm_genesis,
            memory_handoff_recipient: memory_handoff,
            root_image_plan_digest: [1; 32],
            execution_context_digest: [2; 32],
            initial_handle_plan_digest: [3; 32],
            root_image_bytes_digest: [4; 32],
            package_revision_digest: [5; 32],
            ready_contract_digest: [6; 32],
            entry_contract: M1_TEST_ENTRY,
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: 1,
            loader_policy_revision: 1,
            system_workspace_id,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            grant_policy_revision: 1,
            initial_handle_count: handles.len() as u32,
            launch_timeout_ticks: 100,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x8000_0000,
            max_stack_random_padding: 0x100,
            initial_handles: handles,
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        }
    }

    fn checked_m1_topology(
        raw_store: M1RawStorePolicyProfile,
        provider_role: u64,
        audit_role: u64,
    ) -> M1BootTopologyPolicyProfile<'static> {
        let assembler_handles = Box::leak(Box::new(
            crate::qemu_virt_m1_c3::assembler_initial_handle_policies(
                [3; 32],
                true,
                Some(crate::qemu_virt_m1_c3::assembler_system_issuer_profile(
                    1, 1, 41,
                )),
            )
            .unwrap(),
        ));
        let system_roots = [
            m1_test_root(1, 0, true, false, 1, &[]),
            m1_test_root(2, 1, false, true, 1, &[]),
            m1_test_root(audit_role, 1 << 1, false, false, 1, &[]),
            m1_test_root(4, 1 << 2, false, false, 1, &[M1_TEST_BLOCK_HANDLE]),
            m1_test_root(5, 1 << 2, false, false, 1, &[M1_TEST_ENTROPY_HANDLE]),
            m1_test_root(provider_role, 1 << 2 | 1 << 3, false, false, 1, &[]),
            m1_test_root(7, 1 << 2 | 1 << 4, false, false, 1, &[]),
            m1_test_root(19, 1 << 2 | 1 << 5, false, false, 1, &[]),
            m1_test_root(
                41,
                1 << 2 | 1 << 5 | 1 << 7,
                false,
                false,
                1,
                assembler_handles,
            ),
        ];
        let normal_roots = [
            m1_test_root(101, 0, true, false, 2, &[]),
            m1_test_root(102, 1, false, true, 2, &[]),
            m1_test_root(103, 1 << 1, false, false, 2, &[]),
            m1_test_root(104, 1 << 2, false, false, 2, &[]),
        ];
        let system_memory_roots: &'static mut [MachineBootRootMemoryPolicy; 9] =
            Box::leak(Box::new(core::array::from_fn(|index| {
                MachineBootRootMemoryPolicy {
                    root_role_id: system_roots[index].root_role_id,
                    limits: M1_TEST_LIMITS,
                }
            })));
        let normal_memory_roots: &'static mut [MachineBootRootMemoryPolicy; 4] =
            Box::leak(Box::new(core::array::from_fn(|index| {
                MachineBootRootMemoryPolicy {
                    root_role_id: normal_roots[index].root_role_id,
                    limits: M1_TEST_LIMITS,
                }
            })));
        let system_reserves = MachineMemoryReserves {
            machine_pages: 512,
            workspace_pages: 512,
            pager_pages: 128,
            reclaim_pages: 64,
        };
        let system_memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace: M1_TEST_LIMITS,
            reserves: system_reserves,
            roots: system_memory_roots,
        }));
        let normal_memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
            workspace: M1_TEST_LIMITS,
            reserves: system_reserves,
            roots: normal_memory_roots,
        }));
        let system_roots: &'static mut [MachineBootRootProfile<'static>; 9] =
            Box::leak(Box::new(system_roots));
        let normal_roots: &'static mut [MachineBootRootProfile<'static>; 4] =
            Box::leak(Box::new(normal_roots));
        let system_set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(system_roots, system_memory)
                .unwrap()
                .with_ordinary_device_policy(crate::qemu_virt_m1_c3::ordinary_uart_device_policy())
                .unwrap()
                .with_ordinary_uart_target(
                    crate::qemu_virt_m1_c3::m1_system_native_source_selection()
                        .action()
                        .source_object_id,
                    3,
                )
                .unwrap();
        let normal_set =
            BootServiceSetPolicyProfile::new_with_runtime_memory(normal_roots, normal_memory)
                .unwrap();
        let system =
            M1WorkspaceBootPolicyProfile::new(true, system_set, [1; 32], [2; 32], [3; 32]).unwrap();
        let normal =
            M1WorkspaceBootPolicyProfile::new(false, normal_set, [4; 32], [5; 32], [6; 32])
                .unwrap();
        M1BootTopologyPolicyProfile::new(system, normal, raw_store).unwrap()
    }

    fn root_policy(root_image_bytes_object: u32) -> C3SystemRootBuildPolicy {
        C3SystemRootBuildPolicy {
            root_image_bytes_object,
            stack_bytes: 64 * 1024,
            system_workspace_id: 9,
            workspace_generation: 7,
            identity_policy_revision: 2,
            charge_policy_revision: 3,
        }
    }

    fn provenance<'a>(signing_key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
        SystemRootBuildProvenance {
            source_revision_digest: [0x71; 32],
            source_content_digest: [0x72; 32],
            native_build: NativeBuildContract {
                compiler: b"rustc exact",
                target_spec: b"target exact",
                cargo: b"cargo exact",
                codegen: b"codegen exact",
                linker_script: b"link exact",
            },
            build_environment_digest: [0x73; 32],
            builder_identity: [0x74; 32],
            trust_policy_epoch: 7,
            signing_key,
        }
    }

    struct Artifacts {
        pm: C3SystemRootArtifact,
        mm: C3SystemRootArtifact,
        audit: C3SystemRootArtifact,
        block: C3SystemRootArtifact,
        rng: C3SystemRootArtifact,
        raw_store: C3SystemRootArtifact,
        entropy: EntropyRootArtifact,
    }

    fn artifacts() -> Artifacts {
        let signing_key = SigningKey::from_bytes(&[0x91; 32]);
        let pm = build_pm_root_artifact(
            &crate::root_elf::tests::fixture_elf(),
            root_policy(3),
            provenance(&signing_key),
        )
        .unwrap();
        let mm = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            root_policy(7),
            provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let audit = build_audit_root_artifact(
            &crate::root_elf::tests::audit_fixture_elf(),
            root_policy(11),
            provenance(&signing_key),
        )
        .unwrap();
        let block = build_block_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(15),
            provenance(&signing_key),
        )
        .unwrap();
        let rng = build_rng_driver_root_artifact(
            &crate::root_elf::tests::driver_fixture_elf(),
            root_policy(19),
            provenance(&signing_key),
        )
        .unwrap();
        let raw_store = build_raw_store_root_artifact(
            &crate::root_elf::tests::raw_store_fixture_elf(),
            root_policy(23),
            provenance(&signing_key),
        )
        .unwrap();
        let entropy = build_entropy_root_artifact(
            &crate::root_elf::tests::entropy_fixture_elf(),
            EntropyRootBuildPolicy {
                root_image_bytes_object: 27,
                stack_bytes: 64 * 1024,
                system_workspace_id: 9,
                workspace_generation: 7,
                identity_policy_revision: 2,
                charge_policy_revision: 3,
            },
            provenance(&signing_key),
        )
        .unwrap();
        Artifacts {
            pm,
            mm,
            audit,
            block,
            rng,
            raw_store,
            entropy,
        }
    }

    fn emit(artifacts: &Artifacts) -> Result<String, C3ProfileSourceError> {
        emit_exact_seven_profile_source(
            &artifacts.pm,
            &artifacts.mm,
            &artifacts.audit,
            &artifacts.block,
            &artifacts.rng,
            &artifacts.raw_store,
            &artifacts.entropy,
        )
    }

    #[test]
    fn exact_seven_source_is_deterministic_and_contains_nested_policy() {
        let artifacts = artifacts();
        let first = emit(&artifacts).unwrap();
        assert_eq!(first, emit(&artifacts).unwrap());
        assert!(first.contains("MachineBootRootProfile<'static>; 7"));
        assert!(first.contains("ROOT_0_HANDLES"));
        assert!(first.contains("ROOT_2_HANDLES"));
        assert!(first.contains("ROOT_3_DMA"));
        assert!(first.contains("ROOT_5_BULK"));
        assert!(first.contains("ROOT_6_HANDLES"));
        assert!(!first.contains("BootBundle"));
        assert!(!first.contains("provenance"));
        assert!(!first.contains("PrivateKey"));
        assert!(!first.contains("parse("));
    }

    #[test]
    fn canonical_argument_order_and_unique_roots_are_required() {
        let artifacts = artifacts();
        let wrong_order = emit_exact_seven_profile_source(
            &artifacts.mm,
            &artifacts.pm,
            &artifacts.audit,
            &artifacts.block,
            &artifacts.rng,
            &artifacts.raw_store,
            &artifacts.entropy,
        );
        assert_eq!(
            wrong_order,
            Err(C3ProfileSourceError::InvalidArtifact { root_index: 0 })
        );

        let duplicate = emit_exact_seven_profile_source(
            &artifacts.pm,
            &artifacts.pm,
            &artifacts.audit,
            &artifacts.block,
            &artifacts.rng,
            &artifacts.raw_store,
            &artifacts.entropy,
        );
        assert_eq!(
            duplicate,
            Err(C3ProfileSourceError::InvalidArtifact { root_index: 1 })
        );
    }

    #[test]
    fn root_image_object_index_is_fixed_before_emission() {
        let signing_key = SigningKey::from_bytes(&[0x92; 32]);
        let wrong_pm = build_pm_root_artifact(
            &crate::root_elf::tests::fixture_elf(),
            root_policy(4),
            provenance(&signing_key),
        )
        .unwrap();
        let artifacts = artifacts();
        assert_eq!(
            emit_exact_seven_profile_source(
                &wrong_pm,
                &artifacts.mm,
                &artifacts.audit,
                &artifacts.block,
                &artifacts.rng,
                &artifacts.raw_store,
                &artifacts.entropy,
            ),
            Err(C3ProfileSourceError::InvalidArtifact { root_index: 0 })
        );
    }

    #[test]
    fn shared_workspace_generation_mismatch_is_rejected_by_profile_constructor() {
        let signing_key = SigningKey::from_bytes(&[0x93; 32]);
        let mut drifted = root_policy(7);
        drifted.workspace_generation += 1;
        let wrong_mm = build_mm_root_artifact(
            &crate::root_elf::tests::mm_fixture_elf(),
            drifted,
            provenance(&signing_key),
            crate::qemu_virt_m1_c3::bootstrap_catalog_binding(),
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            None,
        )
        .unwrap();
        let artifacts = artifacts();
        assert_eq!(
            emit_exact_seven_profile_source(
                &artifacts.pm,
                &wrong_mm,
                &artifacts.audit,
                &artifacts.block,
                &artifacts.rng,
                &artifacts.raw_store,
                &artifacts.entropy,
            ),
            Err(C3ProfileSourceError::InvalidProfile)
        );
    }

    #[test]
    fn checked_machine_source_is_exact_emitter_output() {
        let profile = crate::qemu_virt_m1_c3::manifest()
            .boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile");
        assert_eq!(
            emit_boot_service_set_profile_source(profile).unwrap(),
            include_str!("../../../machines/qemu-virt-m1-profile.rs")
        );
    }

    #[test]
    fn emitted_source_compiles_against_shared_crate() {
        let artifacts = artifacts();
        let source = emit(&artifacts).unwrap();
        let package_dir = temp_compile_dir();
        let source_dir = package_dir.join("src");
        fs::create_dir_all(&source_dir).unwrap();
        let shared_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../shared")
            .canonicalize()
            .unwrap();
        fs::write(
            package_dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"c3-profile-generated-smoke\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nshared = {{ path = {:?} }}\n",
                shared_path
            ),
        )
        .unwrap();
        fs::write(source_dir.join("lib.rs"), source).unwrap();

        let cargo_program = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo_program)
            .current_dir(&package_dir)
            .env("CARGO_NET_OFFLINE", "true")
            .arg("check")
            .arg("--quiet")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let _ = fs::remove_dir_all(&package_dir);
        assert!(
            output.status.success(),
            "generated source failed to compile\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
    }

    #[test]
    fn emitted_m1_raw_store_source_round_trips_checked_profile() {
        let profile = m1_raw_store_test_profile();
        let source = emit_m1_raw_store_root_source(profile).unwrap();
        assert!(source.contains("pub const PROFILE:"));
        assert!(source.contains("M1RawStoreCaller::SystemPackage"));
        assert!(source.contains("M1RawStoreCaller::NormalEnvironment"));
        assert!(source.contains("new(90)"));
        assert!(source.contains("new(10)"));
        assert!(source.contains("new(60)"));
        assert!(source.contains("operation_mask: 18"));

        if let Some(path) = std::env::var_os("SCRIPTOS_M1_RAW_STORE_BUILD_SOURCE_OUT") {
            fs::write(path, &source).unwrap();
        }

        let mut executable_source = source;
        executable_source.push_str(
            "\nfn main() { for byte in PROFILE.elf_metadata() { print!(\"{:02x}\", byte); } }\n",
        );
        let package_dir = temp_compile_dir();
        let source_dir = package_dir.join("src");
        fs::create_dir_all(&source_dir).unwrap();
        let shared_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../shared")
            .canonicalize()
            .unwrap();
        fs::write(
            package_dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"m1-raw-store-profile-smoke\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\nshared = {{ path = {:?} }}\n",
                shared_path
            ),
        )
        .unwrap();
        fs::write(source_dir.join("main.rs"), executable_source).unwrap();

        let cargo_program = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo_program)
            .current_dir(&package_dir)
            .env("CARGO_NET_OFFLINE", "true")
            .arg("run")
            .arg("--quiet")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let _ = fs::remove_dir_all(&package_dir);
        assert!(
            output.status.success(),
            "generated M1 RawStore source failed to compile/run\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        let expected_hex: String = profile
            .elf_metadata()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(stdout.trim(), expected_hex);
    }

    #[test]
    fn m1_raw_store_source_reconciliation_rejects_row_and_actual_role_drift() {
        let profile = m1_raw_store_test_profile();
        let source = emit_m1_raw_store_root_source(profile).unwrap();
        let base = checked_m1_topology(profile.raw_store(), 77, 83);
        assert_eq!(check_m1_raw_store_root_source(&source, base), Ok(()));

        for (workspace, role) in [(3, 104), (2, 105)] {
            let drift = M1RawStoreRootBuildProfile::new(
                profile.raw_store(),
                77,
                83,
                19,
                41,
                workspace,
                role,
            )
            .unwrap();
            let drift_source = emit_m1_raw_store_root_source(drift).unwrap();
            assert_eq!(
                check_m1_raw_store_root_source(&drift_source, base),
                Err(C3ProfileSourceError::InvalidProfile)
            );
        }

        let mut domain_rows = profile.raw_store().bindings();
        domain_rows[8].domain = RawStoreDomainId::new(61).unwrap();
        let domain_policy = M1RawStorePolicyProfile::new(&domain_rows).unwrap();
        assert_eq!(
            check_m1_raw_store_root_source(&source, checked_m1_topology(domain_policy, 77, 83)),
            Err(C3ProfileSourceError::InvalidProfile)
        );

        let mut mask_rows = profile.raw_store().bindings();
        mask_rows[8].operation_mask = 16;
        let mask_policy = M1RawStorePolicyProfile::new(&mask_rows).unwrap();
        assert_eq!(
            check_m1_raw_store_root_source(&source, checked_m1_topology(mask_policy, 77, 83)),
            Err(C3ProfileSourceError::InvalidProfile)
        );

        assert_eq!(
            check_m1_raw_store_root_source(
                &source,
                checked_m1_topology(profile.raw_store(), 78, 83)
            ),
            Err(C3ProfileSourceError::InvalidProfile)
        );
        assert_eq!(
            check_m1_raw_store_root_source(
                &source,
                checked_m1_topology(profile.raw_store(), 77, 84)
            ),
            Err(C3ProfileSourceError::InvalidProfile)
        );

        let drifted_source = source.replace("new(60)", "new(61)");
        assert_ne!(source, drifted_source);
        assert_eq!(
            check_m1_raw_store_root_source(&drifted_source, base),
            Err(C3ProfileSourceError::InvalidProfile)
        );
    }

    #[test]
    fn m1_assembler_source_reconciles_both_local_roles_and_full_raw_input() {
        use shared::boot_policy::M1AssemblerRootBuildProfile;
        let mut rows = m1_raw_store_test_profile().raw_store().bindings();
        rows[3].operation_mask = 511;
        rows[5].operation_mask = 511;
        let raw = M1RawStorePolicyProfile::new(&rows).unwrap();
        let profile = M1RawStoreRootBuildProfile::new(raw, 77, 83, 19, 41, 2, 104).unwrap();
        let topology = checked_m1_topology(raw, 77, 83);
        for (system, role) in [(true, 41), (false, 104)] {
            let input = M1AssemblerRootBuildProfile::new(profile, system, role).unwrap();
            let source = emit_m1_assembler_root_source(input).unwrap();
            assert_eq!(
                check_m1_assembler_root_source(&source, topology, system),
                Ok(())
            );
            assert!(check_m1_assembler_root_source(&source, topology, !system).is_err());
            let changed = source.replace("new(60)", "new(61)");
            assert_ne!(source, changed);
            assert!(check_m1_assembler_root_source(&changed, topology, system).is_err());
            assert!(check_m1_assembler_root_source(
                &source,
                checked_m1_topology(raw, 78, 83),
                system
            )
            .is_err());
            let changed = source.replace(
                &format!("raw_store::PROFILE, {system}, {role}"),
                &format!("raw_store::PROFILE, {system}, {}", role + 1),
            );
            assert_ne!(source, changed);
            assert!(check_m1_assembler_root_source(&changed, topology, system).is_err());
        }
        let mut rows = rows;
        rows[5].operation_mask = 1;
        let restricted = M1RawStorePolicyProfile::new(&rows).unwrap();
        let source = emit_m1_assembler_root_source(
            M1AssemblerRootBuildProfile::new(profile, false, 104).unwrap(),
        )
        .unwrap();
        assert!(check_m1_assembler_root_source(
            &source,
            checked_m1_topology(restricted, 77, 83),
            false
        )
        .is_err());
    }

    fn final_m1_manifest_fixture(
        case: u64,
        corrupt_digest: bool,
    ) -> shared::machine_generation::MachineGenerationManifest<'static, 'static> {
        use shared::{
            boot_kernel::{KernelBootstrapPlacementProfile, KernelBootstrapPlacementWindow},
            bootstrap_catalog::CatalogBinding,
            machine_generation::{MachineBootRange, MachineGenerationManifest},
            platform_resource::{
                canonical_platform_resource_digest, PlatformInterruptDigestInput,
                PlatformResourceDigestInput, PlatformResourceDigestKind,
            },
        };
        let base = crate::qemu_virt_m1_c3::manifest();
        let mut cells = [0; shared::platform_resource::PLATFORM_INTERRUPT_CELL_LIMIT];
        let count = if case == 2 { cells.len() } else { 2 };
        for (i, cell) in cells[..count].iter_mut().enumerate() {
            *cell = 31 + i as u32;
        }
        let interrupt = if case == 1 {
            None
        } else {
            Some(
                PlatformInterruptDigestInput::new(
                    7 + case,
                    0x0c00_0000 + case * 0x1000,
                    0x1000 + case * 0x1000,
                    case == 2,
                    count as u8,
                    cells,
                )
                .unwrap(),
            )
        };
        let resource = PlatformResourceDigestInput::new(
            PlatformResourceDigestKind::VirtioMmioTransport,
            101 + case,
            0x1000_8000 + case * 0x1000,
            0x1000 + case * 0x1000,
            interrupt,
        );
        let mut digest = canonical_platform_resource_digest(resource);
        if corrupt_digest {
            digest[0] ^= 1;
        }
        let raw = m1_raw_store_test_profile();
        let topology = checked_m1_topology(
            raw.raw_store(),
            raw.root_role_id(),
            raw.boot_binding(M1RawStoreCaller::SystemAudit)
                .unwrap()
                .root_role_id,
        );
        let logical = if case == 1 {
            4096
        } else {
            u64::from(base.logical_block_bytes())
        };
        let ranges = |ranges: [MachineBootRange; 2]| {
            ranges.map(|range| {
                MachineBootRange::new(
                    range.start_lba() * u64::from(base.logical_block_bytes()) / logical + case * 16,
                    range.block_count() * u64::from(base.logical_block_bytes()) / logical,
                )
                .unwrap()
            })
        };
        let system_placement = base.kernel_bootstrap_profile().unwrap();
        let normal_placement =
            KernelBootstrapPlacementProfile::new(system_placement.windows().map(|window| {
                KernelBootstrapPlacementWindow::new(
                    window.start() + case * (1 << 32),
                    window.end() + case * (1 << 32),
                )
                .unwrap()
            }))
            .unwrap();
        let trusted = if case == 0 {
            base.trusted_keys()
        } else {
            Box::leak(Box::new([
                base.trusted_keys()[0],
                shared::boot_slot::TrustedBootKey::new(
                    [0xa4; 32],
                    SigningKey::from_bytes(&[0xa3; 32])
                        .verifying_key()
                        .to_bytes(),
                )
                .unwrap(),
            ]))
        };
        let provenance = if case == 0 {
            base.provenance_policy().keys()
        } else {
            Box::leak(Box::new([
                base.provenance_policy().keys()[0],
                shared::build_provenance::TrustedProvenanceKey::from_public_key(
                    SigningKey::from_bytes(&[0xa5; 32])
                        .verifying_key()
                        .to_bytes(),
                )
                .unwrap(),
            ]))
        };
        let catalog = CatalogBinding::new(
            [0x21 + case as u8; 32],
            [0x31 + case as u8; 32],
            1000 + case,
            [0x41 + case as u8; 32],
        )
        .unwrap();
        MachineGenerationManifest::new_m1(
            base.machine_policy_epoch() + case,
            resource,
            digest,
            logical as u32,
            ranges(base.control_pages()),
            ranges(base.slots()),
            [system_placement, normal_placement],
            base.kernel_device_aperture(),
            base.candidate_attempt_ceiling() + case as u32,
            trusted,
            base.provenance_policy().epoch() + case,
            provenance,
            topology,
            catalog,
        )
        .unwrap()
    }

    #[test]
    fn final_m1_manifest_source_rejects_wrong_kind_and_invalid_digest() {
        assert_eq!(
            emit_m1_machine_manifest_source(crate::qemu_virt_m1_c3::manifest()),
            Err(C3ProfileSourceError::InvalidProfile)
        );
        let malformed = final_m1_manifest_fixture(0, true);
        assert_eq!(
            malformed.validate(),
            Err(shared::machine_generation::MachineGenerationManifestError::ResourceDigestMismatch)
        );
        assert_eq!(
            emit_m1_machine_manifest_source(malformed),
            Err(C3ProfileSourceError::InvalidProfile)
        );
    }

    #[test]
    fn final_m1_manifest_source_round_trips_full_approved_values() {
        let package_dir = temp_compile_dir();
        let source_dir = package_dir.join("src");
        fs::create_dir_all(&source_dir).unwrap();
        let shared_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../shared")
            .canonicalize()
            .unwrap();
        fs::write(package_dir.join("Cargo.toml"), format!("[package]\nname = \"m1-final-manifest-roundtrip\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n\n[dependencies]\nshared = {{ path = {:?}, features = [\"machine-generation\", \"raw-store-format\", \"package-format\"] }}\n", shared_path)).unwrap();
        let mut main = String::new();
        let mut expected = String::new();
        for case in 0..3 {
            let manifest = final_m1_manifest_fixture(case, false);
            manifest.validate().unwrap();
            let source = emit_m1_machine_manifest_source(manifest).unwrap();
            fs::write(package_dir.join(format!("manifest-{case}.rs")), &source).unwrap();
            writeln!(main, "#[path = \"../manifest-{case}.rs\"] mod case{case};").unwrap();
            writeln!(
                expected,
                "CASE:{case}\n{manifest:#?}\n{:02x?}",
                manifest.policy_digest()
            )
            .unwrap();
        }
        main.push_str("fn main() {\n");
        for case in 0..3 {
            writeln!(main, "let manifest = case{case}::manifest(); manifest.validate().unwrap(); println!(\"CASE:{case}\\n{{manifest:#?}}\\n{{:02x?}}\", manifest.policy_digest());").unwrap();
        }
        main.push_str("}\n");
        fs::write(source_dir.join("main.rs"), &main).unwrap();
        // Start from the original dependency identities; Cargo only normalizes this private
        // workspace's package closure. The repository lock is an immutable input.
        let original_lock = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
        fs::copy(&original_lock, package_dir.join("Cargo.lock")).unwrap();
        let retain =
            std::env::var_os("SCRIPTOS_M1_MACHINE_MANIFEST_TEST_OUTPUT").map(PathBuf::from);
        if let Some(path) = &retain {
            fs::create_dir(path).unwrap();
            fs::write(path.join("main.rs"), &main).unwrap();
            fs::write(path.join("expected.txt"), &expected).unwrap();
            fs::copy(package_dir.join("Cargo.toml"), path.join("Cargo.toml")).unwrap();
            fs::copy(&original_lock, path.join("Cargo.lock.before")).unwrap();
            for case in 0..3 {
                fs::copy(
                    package_dir.join(format!("manifest-{case}.rs")),
                    path.join(format!("manifest-{case}.rs")),
                )
                .unwrap();
            }
        }
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let output = Command::new(cargo)
            .current_dir(&package_dir)
            .env("CARGO_NET_OFFLINE", "true")
            .arg("run")
            .arg("--quiet")
            .arg("--offline")
            .output()
            .unwrap();
        if let Some(path) = retain {
            fs::write(path.join("stdout.txt"), &output.stdout).unwrap();
            fs::write(path.join("stderr.txt"), &output.stderr).unwrap();
            fs::write(
                path.join("returncode.txt"),
                format!("{:?}\n", output.status.code()),
            )
            .unwrap();
            fs::copy(package_dir.join("Cargo.lock"), path.join("Cargo.lock")).unwrap();
            if output.status.success() {
                if let Some(target) = std::env::var_os("CARGO_TARGET_DIR") {
                    let binary = PathBuf::from(target).join("debug/m1-final-manifest-roundtrip");
                    fs::copy(&binary, path.join("m1-final-manifest-roundtrip")).unwrap();
                    fs::copy(
                        binary.with_extension("d"),
                        path.join("m1-final-manifest-roundtrip.d"),
                    )
                    .unwrap();
                }
            }
        }
        let _ = fs::remove_dir_all(&package_dir);
        assert!(
            output.status.success(),
            "generated Manifest failed to compile/run: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            expected,
            "every compiled Manifest field must equal the original approved value"
        );
    }

    fn temp_compile_dir() -> PathBuf {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "scriptos-c3-profile-smoke-{}-{unique_suffix}",
            std::process::id()
        ))
    }
}
