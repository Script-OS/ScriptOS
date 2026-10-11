use super::*;
use crate::root_elf::tests::package_fixture_elf;
use crate::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};
use ed25519_dalek::SigningKey;
use shared::boot_bundle::{boot_object_digest, BootObjectKind};
use shared::boot_policy::{
    M1RawStoreCaller, M1RawStoreCallerBinding, M1RawStorePolicyProfile, M1RawStoreRootBuildProfile,
};
use shared::boot_root::{BootExecutionContextPlan, InitialHandlePlanView, RootImagePlanView};
use shared::bootstrap_catalog::CatalogBinding;
use shared::build_provenance::{BuildProvenanceView, TrustedProvenanceKey};
use shared::system_boot::{
    PACKAGE_GRANT_POLICY_REVISION, PACKAGE_INITIAL_HANDLE_COUNT, PACKAGE_ROOT_INDEX,
};

const M1_FIXTURE_METADATA_OFFSET: usize = 0x2e00;

fn assert_source_window(
    artifact: &PackageRootArtifact,
    profiles: &[MachineBulkBufferWindowProfile],
) {
    let profile = profiles[1];
    assert_eq!(
        profile,
        machine::package_source_bulk_profile(artifact.source_mapping_index()).unwrap()
    );
    assert_ne!(profile.owner_mapping_index, profiles[0].owner_mapping_index);
    assert_eq!(
        profile.profile_key,
        shared::system_boot::PACKAGE_SOURCE_PROFILE_KEY
    );
    assert_eq!(
        profile.endpoint_client_slot,
        shared::system_boot::PACKAGE_MEMORY_CLIENT_SLOT
    );
    assert_eq!(
        profile.mode,
        shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
    );
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let mapping = plan.mapping(profile.owner_mapping_index as usize).unwrap();
    assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(mapping.memory_bytes, 65536);
    assert_eq!(mapping.source_bytes, 0);
    assert_eq!(mapping.permissions.bits(), 0b11);
    assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
}

fn provenance<'a>(key: &'a SigningKey) -> SystemRootBuildProvenance<'a> {
    SystemRootBuildProvenance {
        source_revision_digest: [0x81; 32],
        source_content_digest: [0x82; 32],
        native_build: NativeBuildContract {
            compiler: b"rustc exact",
            target_spec: b"target exact",
            cargo: b"cargo exact",
            codegen: b"codegen exact",
            linker_script: b"link exact",
        },
        build_environment_digest: [0x83; 32],
        builder_identity: [0x84; 32],
        trust_policy_epoch: 7,
        signing_key: key,
    }
}

fn catalog() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn keys(key: &SigningKey) -> [TrustedProvenanceKey; 1] {
    [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()]
}

fn build(policy: PackageRootBuildPolicy, key: &SigningKey) -> PackageRootArtifact {
    build_package_root_artifact(
        &package_fixture_elf(),
        policy,
        provenance(key),
        catalog(),
        &keys(key),
    )
    .unwrap()
}

fn policy() -> PackageRootBuildPolicy {
    PackageRootBuildPolicy {
        root_image_bytes_object: 35,
        stack_bytes: 256 * 1024,
        system_workspace_id: 1,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    }
}

fn m1_policy() -> PackageRootBuildPolicy {
    PackageRootBuildPolicy {
        root_image_bytes_object: PACKAGE_ROOT_INDEX as u32 * 4 + 3,
        ..policy()
    }
}

fn m1_profile_with_rows(
    rows: [M1RawStoreCallerBinding; 9],
    audit_role: u64,
) -> M1RawStoreRootBuildProfile {
    let raw_store = M1RawStorePolicyProfile::new(&rows).unwrap();
    M1RawStoreRootBuildProfile::new(raw_store, 77, audit_role, 19, 41).unwrap()
}

fn m1_profile() -> M1RawStoreRootBuildProfile {
    let domains = [90, 10, 70, 20, 80, 30, 50, 40, 60];
    let package_mask = shared::raw_store_service::raw_store_boot_operation_mask(
        &shared::system_boot::PACKAGE_RAW_READ_OPERATIONS,
    )
    .unwrap();
    let rows = core::array::from_fn(|index| M1RawStoreCallerBinding {
        caller: shared::boot_policy::M1_RAW_STORE_CALLERS[index],
        domain: shared::raw_store::RawStoreDomainId::new(domains[index]).unwrap(),
        operation_mask: if index == 0 { package_mask } else { 1 },
    });
    m1_profile_with_rows(rows, 83)
}

/// Add the exact read-only 200-byte M1 compile input to the existing Package ELF fixture.
/// The metadata lives in the fixture's read-only PT_LOAD; symbol/section tables are rebuilt at
/// the end so the test exercises the same inspectable ELF contract as the target producer.
fn m1_package_fixture_elf(profile: M1RawStoreRootBuildProfile) -> Vec<u8> {
    const OLD_SYMTAB_OFFSET: usize = 0x3100;
    const SHDR_BYTES: usize = 64;
    const SHOFF: usize = 0x5000;
    const SYMTAB: usize = 0x4000;
    const STRTAB: usize = 0x4100;
    const SHSTRTAB: usize = 0x4200;
    const METADATA_VADDR: u64 = 0x1e00;

    let mut elf = package_fixture_elf();
    let original_symbols: [u8; 48] = elf[OLD_SYMTAB_OFFSET + 24..OLD_SYMTAB_OFFSET + 72]
        .try_into()
        .unwrap();
    elf.resize(SHOFF + 5 * SHDR_BYTES, 0);
    let string_table =
        b"\0__scriptos_package_read_buffer_start\0__scriptos_package_source_buffer_start\0__scriptos_m1_raw_store_build_profile\0";
    let metadata_name_offset = 1
        + b"__scriptos_package_read_buffer_start".len()
        + 1
        + b"__scriptos_package_source_buffer_start".len()
        + 1;
    let section_names = b"\0.symtab\0.strtab\0.shstrtab\0.rodata\0";
    elf[SYMTAB..SYMTAB + 24].fill(0);
    elf[SYMTAB + 24..SYMTAB + 72].copy_from_slice(&original_symbols);
    elf[SYMTAB + 24..SYMTAB + 28].copy_from_slice(&1u32.to_le_bytes());
    let metadata_symbol = SYMTAB + 72;
    elf[metadata_symbol..metadata_symbol + 4]
        .copy_from_slice(&(metadata_name_offset as u32).to_le_bytes());
    elf[metadata_symbol + 4] = 0x11; // global object symbol
    elf[metadata_symbol + 6..metadata_symbol + 8].copy_from_slice(&4u16.to_le_bytes());
    elf[metadata_symbol + 8..metadata_symbol + 16].copy_from_slice(&METADATA_VADDR.to_le_bytes());
    elf[metadata_symbol + 16..metadata_symbol + 24]
        .copy_from_slice(&(M1RawStoreRootBuildProfile::ELF_METADATA_BYTES as u64).to_le_bytes());
    elf[STRTAB..STRTAB + string_table.len()].copy_from_slice(string_table);
    elf[SHSTRTAB..SHSTRTAB + section_names.len()].copy_from_slice(section_names);
    let metadata = profile.elf_metadata();
    elf[M1_FIXTURE_METADATA_OFFSET..M1_FIXTURE_METADATA_OFFSET + metadata.len()]
        .copy_from_slice(&metadata);

    // ELF64 little-endian header: five section headers, with section-name table at index 3.
    elf[40..48].copy_from_slice(&(SHOFF as u64).to_le_bytes());
    elf[58..60].copy_from_slice(&(SHDR_BYTES as u16).to_le_bytes());
    elf[60..62].copy_from_slice(&5u16.to_le_bytes());
    elf[62..64].copy_from_slice(&3u16.to_le_bytes());
    write_fixture_section(&mut elf, SHOFF, 1, 2, SYMTAB as u64, 96, 2, 1, 8, 24);
    write_fixture_section(
        &mut elf,
        SHOFF,
        2,
        3,
        STRTAB as u64,
        string_table.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_fixture_section(
        &mut elf,
        SHOFF,
        3,
        3,
        SHSTRTAB as u64,
        section_names.len() as u64,
        0,
        0,
        1,
        0,
    );
    // .rodata name offset is 27, flags=ALLOC only, and the bytes lie in the fixture's PF_R load.
    write_fixture_section(
        &mut elf,
        SHOFF,
        4,
        1,
        M1_FIXTURE_METADATA_OFFSET as u64,
        M1RawStoreRootBuildProfile::ELF_METADATA_BYTES as u64,
        0,
        0,
        8,
        0,
    );
    elf[SHOFF + 4 * SHDR_BYTES..SHOFF + 4 * SHDR_BYTES + 4].copy_from_slice(&27u32.to_le_bytes());
    elf[SHOFF + 4 * SHDR_BYTES + 8..SHOFF + 4 * SHDR_BYTES + 16]
        .copy_from_slice(&2u64.to_le_bytes());
    elf[SHOFF + 4 * SHDR_BYTES + 16..SHOFF + 4 * SHDR_BYTES + 24]
        .copy_from_slice(&METADATA_VADDR.to_le_bytes());
    elf
}

fn write_fixture_section(
    elf: &mut [u8],
    shoff: usize,
    index: usize,
    section_type: u32,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    alignment: u64,
    entry_bytes: u64,
) {
    let start = shoff + index * 64;
    let names = [1u32, 9, 17, 27];
    elf[start..start + 4].copy_from_slice(&names[index - 1].to_le_bytes());
    elf[start + 4..start + 8].copy_from_slice(&section_type.to_le_bytes());
    elf[start + 24..start + 32].copy_from_slice(&offset.to_le_bytes());
    elf[start + 32..start + 40].copy_from_slice(&size.to_le_bytes());
    elf[start + 40..start + 44].copy_from_slice(&link.to_le_bytes());
    elf[start + 44..start + 48].copy_from_slice(&info.to_le_bytes());
    elf[start + 48..start + 56].copy_from_slice(&alignment.to_le_bytes());
    elf[start + 56..start + 64].copy_from_slice(&entry_bytes.to_le_bytes());
}

#[test]
fn package_artifact_rechecks_four_object_digests_and_exact_machine_shape() {
    let key = SigningKey::from_bytes(&[0x80; 32]);
    let artifact = build(policy(), &key);
    let profile = artifact.machine_boot_root_profile().unwrap();
    assert_eq!(profile.initial_handles.len(), PACKAGE_INITIAL_HANDLE_COUNT);
    assert_eq!(profile.bulk_buffer_windows.len(), 2);
    assert_source_window(&artifact, profile.bulk_buffer_windows);
    assert_eq!(profile.root_role_id, 8);
    assert_eq!(
        profile.direct_dependency_mask,
        shared::system_boot::PACKAGE_START_AFTER_MASK
    );
    assert_eq!(profile.entry_contract, PACKAGE_ENTRY_CONTRACT_ID);
    assert_eq!(
        profile.ready_contract_digest,
        package_ready_contract_digest()
    );
    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    for (index, expected) in machine::PACKAGE_INITIAL_HANDLE_INTENTS.iter().enumerate() {
        assert_eq!(handles.intent(index).unwrap(), *expected);
    }
    let memory = handles
        .intent(shared::system_boot::PACKAGE_MEMORY_CLIENT_SLOT as usize)
        .unwrap();
    assert_eq!(
        memory.interface_revision,
        shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
    );
    assert_eq!(
        memory.interface_revision,
        machine::C4_MM_INITIAL_HANDLE_INTENTS
            [shared::system_boot::MM_SYSTEM_MEMORY_ENDPOINT_SLOT as usize]
            .interface_revision
    );
    assert_eq!(
        profile.initial_handles,
        &machine::package_initial_handle_policies(profile.initial_handle_plan_digest).unwrap()
    );
    let bulk = profile.bulk_buffer_windows[0];
    assert_eq!(bulk, machine::package_raw_bulk_profile(2).unwrap());
    assert_eq!(
        bulk.endpoint_client_slot,
        shared::system_boot::PACKAGE_RAW_CLIENT_SLOT
    );
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let raw = plan.mapping(artifact.raw_mapping_index() as usize).unwrap();
    assert_eq!(raw.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(
        raw.memory_bytes,
        shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64
    );
    assert_eq!(raw.source_bytes, 0);
    assert_eq!(raw.permissions.bits(), 0b11);
    for index in 0..plan.header().mapping_count {
        assert_eq!(
            plan.mapping(index as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
    }
    assert_eq!(
        BootExecutionContextPlan::parse(artifact.execution_context())
            .unwrap()
            .package_revision_digest,
        artifact.package_revision_digest()
    );
    assert_eq!(
        BuildProvenanceView::parse(artifact.build_provenance_attestation())
            .unwrap()
            .payload()
            .package_revision_digest,
        artifact.package_revision_digest()
    );
    assert_eq!(artifact.raw_mapping_index(), 2);
    assert_eq!(
        profile.root_image_plan_digest,
        boot_object_digest(BootObjectKind::RootImagePlan, artifact.plan())
    );
    assert_eq!(
        profile.execution_context_digest,
        boot_object_digest(
            BootObjectKind::ExecutionContext,
            artifact.execution_context()
        )
    );
    assert_eq!(
        profile.initial_handle_plan_digest,
        boot_object_digest(
            BootObjectKind::InitialHandlePlan,
            artifact.initial_handle_plan()
        )
    );
    assert_eq!(
        profile.root_image_bytes_digest,
        boot_object_digest(BootObjectKind::RootImageBytes, artifact.image())
    );
    assert_eq!(
        InitialHandlePlanView::parse(artifact.initial_handle_plan())
            .unwrap()
            .header()
            .grant_policy_revision,
        PACKAGE_GRANT_POLICY_REVISION
    );
}

#[test]
fn deployment_metadata_changes_do_not_change_package_identity() {
    let key = SigningKey::from_bytes(&[0x81; 32]);
    let a = build(policy(), &key);
    let mut other = policy();
    other.root_image_bytes_object = 39;
    other.stack_bytes = 512 * 1024;
    other.identity_policy_revision = 3;
    other.system_workspace_id = 99;
    other.workspace_generation = 4;
    other.charge_policy_revision = 9;
    let b = build(other, &key);
    assert_eq!(a.package_revision_digest(), b.package_revision_digest());
    assert_ne!(a.execution_context(), b.execution_context());
    assert_ne!(a.plan(), b.plan());
    assert_eq!(a.image(), b.image());
}

#[test]
fn catalog_selector_changes_image_not_package_revision_and_wrong_binding_is_rejected() {
    let key = SigningKey::from_bytes(&[0x84; 32]);
    let a = build(policy(), &key);
    let other = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
    let b = build_package_root_artifact(
        &package_fixture_elf(),
        policy(),
        provenance(&key),
        other,
        &keys(&key),
    )
    .unwrap();
    assert_eq!(a.package_revision_digest(), b.package_revision_digest());
    assert_ne!(a.image(), b.image());
    assert_eq!(a.catalog_binding(), catalog());
    assert_eq!(b.catalog_binding(), other);
    let mut wrong = a.clone();
    wrong.catalog_binding = other;
    assert_eq!(
        wrong.machine_boot_root_profile().unwrap_err(),
        PackageRootBuildError::InvalidPlan
    );
}

#[test]
fn malformed_policy_and_inconsistent_artifact_facts_are_rejected() {
    let key = SigningKey::from_bytes(&[0x82; 32]);
    let mut bad = policy();
    bad.stack_bytes = 255 * 1024;
    assert_eq!(
        build_package_root_artifact(
            &package_fixture_elf(),
            bad,
            provenance(&key),
            catalog(),
            &keys(&key),
        )
        .unwrap_err(),
        PackageRootBuildError::InvalidPolicy
    );
    let artifact = build(policy(), &key);
    for (name, mutate) in [
        ("plan", 0usize),
        ("image", 1usize),
        ("context", 2usize),
        ("handles", 3usize),
        ("provenance", 4usize),
    ] {
        let mut x = artifact.clone();
        match mutate {
            0 => x.plan[12] ^= 1,
            1 => {
                let plan = RootImagePlanView::parse(&x.plan).unwrap();
                let startup = plan
                    .mapping(plan.header().startup_mapping_index as usize)
                    .unwrap();
                let offset =
                    startup.source_offset as usize + plan.header().startup_data_offset as usize;
                x.image[offset] ^= 1;
            }
            2 => x.execution_context[16] ^= 1,
            3 => x.initial_handle_plan[20] ^= 1,
            _ => x.build_provenance_attestation[40] ^= 1,
        }
        assert!(
            x.machine_boot_root_profile().is_err(),
            "mutated {name} accepted"
        );
    }
    let mut security = artifact.clone();
    let offset = shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
        + security.mapping_indices[0] as usize * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES
        + 3;
    security.plan[offset] = MemorySecurityClass::SystemSecret.raw();
    assert!(security.machine_boot_root_profile().is_err());
    let mut grants = artifact.clone();
    grants.initial_handle_plan[24] ^= 2;
    assert!(grants.machine_boot_root_profile().is_err());
    let mut bulk = artifact.clone();
    bulk.bulk_profiles[0].page_count ^= 1;
    assert!(bulk.machine_boot_root_profile().is_err());
    let mut machine = artifact.clone();
    machine.machine_handles[0].handle_index ^= 1;
    assert!(machine.machine_boot_root_profile().is_err());
}

#[test]
#[ignore = "requires the formal producer ELF supplied through SCRIPTOS_FORMAL_PACKAGE_ELF"]
fn formal_package_elf_is_checked_when_explicitly_supplied() {
    let path = std::env::var_os("SCRIPTOS_FORMAL_PACKAGE_ELF").expect("formal package ELF path");
    let elf = std::fs::read(path).expect("formal package ELF must remain readable");
    let key = SigningKey::from_bytes(&[0x83; 32]);
    let artifact = build_package_root_artifact(
        &elf,
        PackageRootBuildPolicy {
            stack_bytes: 128 * 1024,
            ..policy()
        },
        provenance(&key),
        catalog(),
        &keys(&key),
    )
    .unwrap();
    // Real ELF input with a test-only provenance signer/build fixture. This does not attest the
    // real compiler environment or claim acceptance by the generation's trusted key roster.
    let profile = artifact.machine_boot_root_profile().unwrap();
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    assert_source_window(&artifact, profile.bulk_buffer_windows);
    let raw = plan.mapping(artifact.raw_mapping_index() as usize).unwrap();
    assert_eq!(raw.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(
        raw.memory_bytes,
        shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64
    );
    assert_eq!(raw.source_bytes, 0);
    assert_eq!(raw.security_class, MemorySecurityClass::Ordinary);
    assert_eq!(
        profile.bulk_buffer_windows[0].owner_mapping_index,
        artifact.raw_mapping_index()
    );
    assert_eq!(
        profile.bulk_buffer_windows[0].endpoint_client_slot,
        shared::system_boot::PACKAGE_RAW_CLIENT_SLOT
    );
    println!("real Package ELF: {} bytes; plan: {} bytes; image: {} bytes; raw mapping: {}; package: {:02x?}",
        elf.len(), artifact.plan().len(), artifact.image().len(), artifact.raw_mapping_index(), artifact.package_revision_digest());
}

fn build_m1(
    elf: &[u8],
    policy: PackageRootBuildPolicy,
    key: &SigningKey,
    profile: M1RawStoreRootBuildProfile,
) -> Result<PackageRootArtifact, PackageRootBuildError> {
    build_m1_package_root_artifact(elf, policy, provenance(key), catalog(), &keys(key), profile)
}

#[test]
fn m1_package_artifact_binds_checked_profile_and_complete_local_shape() {
    let profile = m1_profile();
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_PACKAGE_PROFILE_RS_OUTPUT") {
        let source = crate::c3_profile::emit_m1_raw_store_root_source(profile).unwrap();
        std::fs::write(path, source).unwrap();
    }
    let elf = m1_package_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x91; 32]);
    let artifact = build_m1(&elf, m1_policy(), &key, profile).unwrap();
    let machine_profile = artifact.m1_machine_boot_root_profile(profile).unwrap();
    let package_binding = profile
        .boot_binding(M1RawStoreCaller::SystemPackage)
        .unwrap();
    assert_eq!(package_binding.root_role_id, 19);
    assert_eq!(package_binding.domain.raw(), 90);
    assert_eq!(package_binding.operation_mask, 0b111);
    assert_eq!(machine_profile.root_role_id, 19);
    assert_eq!(machine_profile.direct_dependency_mask, (1 << 2) | (1 << 5));
    assert_eq!(
        machine_profile.ready_contract_digest,
        shared::system_boot::m1_package_ready_contract_digest(profile)
    );
    assert_eq!(
        machine_profile.initial_handles.len(),
        PACKAGE_INITIAL_HANDLE_COUNT
    );
    assert_eq!(machine_profile.bulk_buffer_windows.len(), 2);
    assert_source_window(&artifact, machine_profile.bulk_buffer_windows);
    assert_eq!(machine_profile.entry_contract, PACKAGE_ENTRY_CONTRACT_ID);
    assert_eq!(
        artifact.ready_contract_digest(),
        machine_profile.ready_contract_digest
    );
    assert_eq!(
        artifact.start_after_mask(),
        machine_profile.direct_dependency_mask
    );
    assert!(artifact.machine_boot_root_profile().is_err());

    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    for (index, expected) in machine::PACKAGE_INITIAL_HANDLE_INTENTS.iter().enumerate() {
        assert_eq!(handles.intent(index).unwrap(), *expected);
    }
    assert_eq!(
        handles
            .intent(shared::system_boot::PACKAGE_MEMORY_CLIENT_SLOT as usize)
            .unwrap()
            .interface_revision,
        shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
    );
    assert_eq!(
        machine_profile.initial_handles,
        &machine::package_initial_handle_policies(machine_profile.initial_handle_plan_digest)
            .unwrap()
    );

    let bulk = machine_profile.bulk_buffer_windows[0];
    assert_eq!(bulk, machine::package_raw_bulk_profile(2).unwrap());
    assert_eq!(
        bulk.endpoint_client_slot,
        shared::system_boot::PACKAGE_RAW_CLIENT_SLOT
    );
    assert_eq!(bulk.page_count, 16);
    assert_eq!(
        bulk.mode,
        shared::boot_policy::MachineBulkBufferMode::WriteTransferred
    );
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    assert_eq!(plan.header().root_image_bytes_object, 31);
    let raw = plan.mapping(artifact.raw_mapping_index() as usize).unwrap();
    assert_eq!(artifact.raw_mapping_index(), 2);
    assert_eq!(raw.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(
        raw.memory_bytes,
        shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES as u64
    );
    assert_eq!(raw.source_bytes, 0);
    assert_eq!(raw.permissions.bits(), 0b11);
    for index in 0..plan.header().mapping_count {
        assert_eq!(
            plan.mapping(index as usize).unwrap().security_class,
            MemorySecurityClass::Ordinary
        );
    }
    assert_eq!(
        BootExecutionContextPlan::parse(artifact.execution_context())
            .unwrap()
            .root_role_id,
        package_binding.root_role_id
    );
    assert_eq!(
        BuildProvenanceView::parse(artifact.build_provenance_attestation())
            .unwrap()
            .payload()
            .package_revision_digest,
        artifact.package_revision_digest()
    );

    let mut wrong_object = m1_policy();
    wrong_object.root_image_bytes_object = 35;
    assert_eq!(
        build_m1(&[0], wrong_object, &key, profile).unwrap_err(),
        PackageRootBuildError::InvalidPolicy
    );
    assert!(matches!(
        build_m1(&[0], m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::MalformedElf
        ))
    ));
    assert!(matches!(
        build_package_root_artifact(&elf, policy(), provenance(&key), catalog(), &keys(&key)),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));
}

#[test]
fn m1_package_rejects_profile_drift_and_artifact_tampering() {
    let profile = m1_profile();
    let elf = m1_package_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x92; 32]);
    let artifact = build_m1(&elf, m1_policy(), &key, profile).unwrap();
    let rejected = PackageRootBuildError::InvalidPolicy;

    for changed_mask in [0b011, 0b101, 0b110, 0b111 | (1 << 3), 0b111 | (1 << 4)] {
        let mut rows = profile.raw_store().bindings();
        rows[0].operation_mask = changed_mask;
        let changed = m1_profile_with_rows(rows, 83);
        assert_eq!(
            build_m1(&elf, m1_policy(), &key, changed).unwrap_err(),
            rejected
        );
        assert!(artifact.m1_machine_boot_root_profile(changed).is_err());
    }

    let changed_audit = m1_profile_with_rows(profile.raw_store().bindings(), 84);
    assert_eq!(
        shared::system_boot::m1_package_ready_contract_digest(changed_audit),
        shared::system_boot::m1_package_ready_contract_digest(profile)
    );
    assert_eq!(
        build_m1(&elf, m1_policy(), &key, changed_audit).unwrap_err(),
        PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        )
    );
    assert!(artifact
        .m1_machine_boot_root_profile(changed_audit)
        .is_err());

    let mut rows = profile.raw_store().bindings();
    rows[0].domain = shared::raw_store::RawStoreDomainId::new(91).unwrap();
    let changed_package_domain = m1_profile_with_rows(rows, 83);
    assert_eq!(
        build_m1(&elf, m1_policy(), &key, changed_package_domain).unwrap_err(),
        PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        )
    );
    assert!(artifact
        .m1_machine_boot_root_profile(changed_package_domain)
        .is_err());

    let mut rows = profile.raw_store().bindings();
    rows[8].domain = shared::raw_store::RawStoreDomainId::new(61).unwrap();
    rows[8].operation_mask = 3;
    let changed_normal = m1_profile_with_rows(rows, 83);
    assert_eq!(
        shared::system_boot::m1_package_ready_contract_digest(changed_normal),
        shared::system_boot::m1_package_ready_contract_digest(profile)
    );
    assert_eq!(
        build_m1(&elf, m1_policy(), &key, changed_normal).unwrap_err(),
        PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        )
    );
    assert!(artifact
        .m1_machine_boot_root_profile(changed_normal)
        .is_err());

    let missing_metadata = package_fixture_elf();
    assert!(matches!(
        build_m1(&missing_metadata, m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));
    let mut changed_metadata = elf.clone();
    changed_metadata[M1_FIXTURE_METADATA_OFFSET] ^= 1;
    assert!(matches!(
        build_m1(&changed_metadata, m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));
    let mut writable_metadata = elf.clone();
    let section_table = u64::from_le_bytes(writable_metadata[40..48].try_into().unwrap()) as usize;
    let rodata_flags = section_table + 4 * 64 + 8;
    writable_metadata[rodata_flags..rodata_flags + 8].copy_from_slice(&3u64.to_le_bytes());
    assert!(matches!(
        build_m1(&writable_metadata, m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));

    let mut dependencies = artifact.clone();
    dependencies.start_after_mask ^= 1 << 2;
    assert!(dependencies.m1_machine_boot_root_profile(profile).is_err());
    let mut mapping = artifact.clone();
    mapping.mapping_indices[0] = 1;
    mapping.bulk_profiles[0] = machine::package_raw_bulk_profile(1).unwrap();
    assert!(mapping.m1_machine_boot_root_profile(profile).is_err());
    let mut alias = artifact.clone();
    alias.mapping_indices[1] = alias.mapping_indices[0];
    alias.bulk_profiles[1] =
        machine::package_source_bulk_profile(alias.mapping_indices[1]).unwrap();
    assert!(alias.m1_machine_boot_root_profile(profile).is_err());
    let mut wrong_provider = artifact.clone();
    wrong_provider.bulk_profiles[1].endpoint_client_slot =
        shared::system_boot::PACKAGE_RAW_CLIENT_SLOT;
    assert!(wrong_provider
        .m1_machine_boot_root_profile(profile)
        .is_err());
    let mut mm_revision = artifact.clone();
    let mut intents = machine::PACKAGE_INITIAL_HANDLE_INTENTS;
    intents[shared::system_boot::PACKAGE_MEMORY_CLIENT_SLOT as usize].interface_revision ^= 1;
    mm_revision.initial_handle_plan =
        crate::boot_root::encode_initial_handle_plan(PACKAGE_GRANT_POLICY_REVISION, &intents)
            .unwrap();
    let handle_plan_digest = boot_object_digest(
        BootObjectKind::InitialHandlePlan,
        &mm_revision.initial_handle_plan,
    );
    mm_revision.machine_handles =
        machine::package_initial_handle_policies(handle_plan_digest).unwrap();
    assert!(mm_revision.m1_machine_boot_root_profile(profile).is_err());
    let mut catalog_binding = artifact.clone();
    catalog_binding.catalog_binding = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
    assert!(catalog_binding
        .m1_machine_boot_root_profile(profile)
        .is_err());
    let mut trust_epoch = artifact.clone();
    trust_epoch.provenance_trust_epoch += 1;
    assert!(trust_epoch.m1_machine_boot_root_profile(profile).is_err());
    let mut trust_roster = artifact.clone();
    trust_roster.provenance_trust_roster[0] ^= 1;
    assert!(trust_roster.m1_machine_boot_root_profile(profile).is_err());
    let mut provenance_tamper = artifact;
    provenance_tamper.build_provenance_attestation[40] ^= 1;
    assert!(provenance_tamper
        .m1_machine_boot_root_profile(profile)
        .is_err());
}

#[test]
#[ignore = "requires formal C4 and M1 Package ELFs supplied through environment variables"]
fn formal_c4_and_m1_package_elfs_reach_the_complete_producer() {
    use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SectionFlags, SegmentFlags};

    let c4_elf =
        std::fs::read(std::env::var_os("SCRIPTOS_FORMAL_PACKAGE_ELF").expect("C4 Package ELF"))
            .expect("read C4 Package ELF");
    let m1_elf =
        std::fs::read(std::env::var_os("SCRIPTOS_M1_PACKAGE_ROOT_ELF").expect("M1 Package ELF"))
            .expect("read M1 Package ELF");
    let profile = m1_profile();
    let key = SigningKey::from_bytes(&[0x93; 32]);
    let c4_artifact = build_package_root_artifact(
        &c4_elf,
        PackageRootBuildPolicy {
            stack_bytes: 128 * 1024,
            ..policy()
        },
        provenance(&key),
        catalog(),
        &keys(&key),
    )
    .unwrap();
    let m1_artifact = build_m1(
        &m1_elf,
        PackageRootBuildPolicy {
            stack_bytes: 128 * 1024,
            ..m1_policy()
        },
        &key,
        profile,
    )
    .unwrap();
    let c4_profile = c4_artifact.machine_boot_root_profile().unwrap();
    let m1_profile = m1_artifact.m1_machine_boot_root_profile(profile).unwrap();
    assert!(c4_artifact.m1_machine_boot_root_profile(profile).is_err());
    assert!(m1_artifact.machine_boot_root_profile().is_err());
    assert!(matches!(
        build_m1(&c4_elf, m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));
    assert!(matches!(
        build_package_root_artifact(&m1_elf, policy(), provenance(&key), catalog(), &keys(&key)),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));

    let changed_audit = m1_profile_with_rows(profile.raw_store().bindings(), 84);
    assert_eq!(
        shared::system_boot::m1_package_ready_contract_digest(changed_audit),
        shared::system_boot::m1_package_ready_contract_digest(profile)
    );
    assert!(matches!(
        build_m1(&m1_elf, m1_policy(), &key, changed_audit),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));
    let mut changed_rows = profile.raw_store().bindings();
    changed_rows[8].domain = shared::raw_store::RawStoreDomainId::new(61).unwrap();
    changed_rows[8].operation_mask = 3;
    let changed_normal = m1_profile_with_rows(changed_rows, 83);
    assert_eq!(
        shared::system_boot::m1_package_ready_contract_digest(changed_normal),
        shared::system_boot::m1_package_ready_contract_digest(profile)
    );
    assert!(matches!(
        build_m1(&m1_elf, m1_policy(), &key, changed_normal),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));

    let file = object::File::parse(m1_elf.as_slice()).unwrap();
    let symbol = file
        .symbols()
        .find(|s| s.name().ok() == Some("__scriptos_m1_raw_store_build_profile"))
        .unwrap();
    assert_eq!(
        symbol.size(),
        M1RawStoreRootBuildProfile::ELF_METADATA_BYTES as u64
    );
    let section = file
        .section_by_index(symbol.section_index().unwrap())
        .unwrap();
    assert_eq!(section.name().unwrap(), ".rodata");
    assert!(matches!(section.flags(), SectionFlags::Elf { sh_flags } if sh_flags & 0b111 == 0b010));
    let metadata = profile.elf_metadata();
    assert_eq!(
        section.data_range(symbol.address(), symbol.size()).unwrap(),
        Some(metadata.as_slice())
    );
    let mut readonly_loads = 0;
    for segment in file.segments() {
        if let Some(bytes) = segment.data_range(symbol.address(), symbol.size()).unwrap() {
            assert_eq!(segment.flags(), SegmentFlags::Elf { p_flags: 4 });
            assert_eq!(bytes, metadata.as_slice());
            readonly_loads += 1;
        }
    }
    assert_eq!(readonly_loads, 1);

    let metadata_file_offset = file
        .segments()
        .find_map(|segment| {
            segment
                .data_range(symbol.address(), symbol.size())
                .unwrap()
                .map(|_| (segment.file_range().0 + symbol.address() - segment.address()) as usize)
        })
        .unwrap();
    let mut changed_m1_elf = m1_elf.clone();
    changed_m1_elf[metadata_file_offset] ^= 1;
    assert!(matches!(
        build_m1(&changed_m1_elf, m1_policy(), &key, profile),
        Err(PackageRootBuildError::Root(
            crate::root_elf::RootElfBuildError::InvalidRawStoreBuildProfile
        ))
    ));

    for (name, artifact, machine_profile) in [
        ("c4", &c4_artifact, &c4_profile),
        ("m1", &m1_artifact, &m1_profile),
    ] {
        let directory = std::env::var_os("SCRIPTOS_PACKAGE_ARTIFACT_DIR");
        if let Some(directory) = directory {
            let directory = std::path::Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            for (suffix, bytes) in [
                ("plan", artifact.plan()),
                ("image", artifact.image()),
                ("context", artifact.execution_context()),
                ("handles", artifact.initial_handle_plan()),
                (
                    "provenance",
                    artifact.build_provenance_attestation().as_slice(),
                ),
            ] {
                std::fs::write(directory.join(format!("{name}.{suffix}")), bytes).unwrap();
            }
            let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
            let mapped_bytes = (0..plan.header().mapping_count)
                .map(|index| plan.mapping(index as usize).unwrap().memory_bytes)
                .sum::<u64>();
            let mut facts = String::new();
            use std::fmt::Write as _;
            writeln!(
                facts,
                "elf_bytes={}",
                if name == "c4" {
                    c4_elf.len()
                } else {
                    m1_elf.len()
                }
            )
            .unwrap();
            writeln!(facts, "root_role_id={}", machine_profile.root_role_id).unwrap();
            writeln!(
                facts,
                "dependency_mask={}",
                machine_profile.direct_dependency_mask
            )
            .unwrap();
            writeln!(
                facts,
                "ready={:02x?}",
                machine_profile.ready_contract_digest
            )
            .unwrap();
            writeln!(
                facts,
                "package_revision={:02x?}",
                artifact.package_revision_digest()
            )
            .unwrap();
            writeln!(facts, "plan_bytes={}", artifact.plan().len()).unwrap();
            writeln!(facts, "image_bytes={}", artifact.image().len()).unwrap();
            writeln!(facts, "mapped_bytes={mapped_bytes}").unwrap();
            writeln!(facts, "mapping_count={}", plan.header().mapping_count).unwrap();
            writeln!(
                facts,
                "initial_handle_count={}",
                machine_profile.initial_handles.len()
            )
            .unwrap();
            writeln!(
                facts,
                "bulk_window_count={}",
                machine_profile.bulk_buffer_windows.len()
            )
            .unwrap();
            writeln!(facts, "raw_mapping_index={}", artifact.raw_mapping_index()).unwrap();
            std::fs::write(directory.join(format!("{name}.facts")), facts).unwrap();
        }
    }
    println!(
        "C4/M1 Package ELF and artifact: c4={} bytes, m1={} bytes; M1 Package role={}, domain={}, mask={:#x}, object=31",
        c4_elf.len(), m1_elf.len(), profile.boot_binding(M1RawStoreCaller::SystemPackage).unwrap().root_role_id,
        profile.boot_binding(M1RawStoreCaller::SystemPackage).unwrap().domain.raw(),
        profile.boot_binding(M1RawStoreCaller::SystemPackage).unwrap().operation_mask,
    );
}
