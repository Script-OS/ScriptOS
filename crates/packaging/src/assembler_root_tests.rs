use super::*;
use crate::root_elf::tests::assembler_fixture_elf;
use crate::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};
use ed25519_dalek::SigningKey;
use shared::boot_bundle::{boot_object_digest, BootObjectKind};
use shared::boot_root::{
    BootExecutionContextPlan, InitialHandlePlanView, RootImageMappingKind, RootImagePlanView,
};
use shared::bootstrap_catalog::CatalogBinding;
use shared::build_provenance::BuildProvenanceView;
use shared::memory_security::MemorySecurityClass;
use shared::system_boot::{ASSEMBLER_GRANT_POLICY_REVISION, ASSEMBLER_INITIAL_HANDLE_COUNT};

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

fn keys(key: &SigningKey) -> [TrustedProvenanceKey; 1] {
    [TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap()]
}

fn catalog() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn build(policy: AssemblerRootBuildPolicy, key: &SigningKey) -> AssemblerRootArtifact {
    build_assembler_root_artifact(
        &assembler_fixture_elf(),
        policy,
        provenance(key),
        catalog(),
        &keys(key),
    )
    .unwrap()
}

fn policy() -> AssemblerRootBuildPolicy {
    AssemblerRootBuildPolicy {
        root_image_bytes_object: 41,
        stack_bytes: 256 * 1024,
        system_workspace_id: 1,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    }
}

#[test]
fn assembler_objects_bind_the_five_slot_consumer_and_two_ordinary_windows() {
    use shared::boot_policy::MachineHandlePublicationProfile;
    use shared::boot_root::BootHandleSourceKind;
    let artifact = build(policy(), &SigningKey::from_bytes(&[0x85; 32]));
    let profile = artifact.machine_boot_root_profile().unwrap();
    assert_eq!(profile.root_role_id, 11);
    assert_eq!(
        profile.direct_dependency_mask,
        shared::system_boot::ASSEMBLER_START_AFTER_MASK
    );
    assert!(!profile.pm_genesis && !profile.memory_handoff_recipient);
    assert!(profile.driver_dma_windows.is_empty());
    assert_eq!(profile.entry_contract, ASSEMBLER_ENTRY_CONTRACT_ID);
    assert_eq!(
        profile.ready_contract_digest,
        assembler_ready_contract_digest()
    );
    assert_eq!(profile.initial_handle_count, 5);
    assert_eq!(
        profile.grant_policy_revision,
        ASSEMBLER_GRANT_POLICY_REVISION
    );
    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    assert_eq!(handles.header().entry_count, 5);
    for (index, (kind, source)) in [
        (
            BootHandleSourceKind::ProcessSelf,
            shared::boot_root::NO_ROOT_INDEX,
        ),
        (
            BootHandleSourceKind::BootMonotonicClock,
            shared::boot_root::NO_ROOT_INDEX,
        ),
        (BootHandleSourceKind::EndpointClient, 7),
        (BootHandleSourceKind::EndpointClient, 5),
        (BootHandleSourceKind::EndpointClient, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let intent = handles.intent(index).unwrap();
        assert_eq!(
            (
                intent.target_slot,
                intent.source_kind,
                intent.source_root_index
            ),
            (index as u32, kind, source)
        );
        assert_eq!(intent.delegation_depth, 0);
        assert_eq!(intent, machine::ASSEMBLER_INITIAL_HANDLE_INTENTS[index]);
        let publication = profile.initial_handles[index].publication;
        if index == 1 {
            assert!(matches!(
                publication,
                MachineHandlePublicationProfile::MachineFacet(_)
            ));
        } else {
            assert_eq!(publication, MachineHandlePublicationProfile::None);
        }
    }
    assert_eq!(
        profile.initial_handles.len(),
        ASSEMBLER_INITIAL_HANDLE_COUNT
    );
    assert_eq!(
        profile.initial_handles,
        &machine::assembler_initial_handle_policies(profile.initial_handle_plan_digest, true, None)
            .unwrap()[..ASSEMBLER_INITIAL_HANDLE_COUNT]
    );
    assert_eq!(artifact.mapping_indices(), [2, 3]);
    assert_eq!(
        artifact.bulk_profiles(),
        &machine::assembler_bulk_profiles(2, 3).unwrap()
    );
    assert_eq!(profile.bulk_buffer_windows.len(), 2);
    for (i, slot) in [2u32, 3].into_iter().enumerate() {
        let bulk = profile.bulk_buffer_windows[i];
        assert_eq!(bulk.profile_key.raw(), i as u64 + 1);
        assert_eq!(bulk.endpoint_client_slot, slot);
        assert_eq!(bulk.owner_mapping_index, i as u32 + 2);
        assert_eq!(
            bulk.page_count,
            if i == 0 {
                shared::system_boot::ASSEMBLER_CATALOG_BULK_PAGE_COUNT
            } else {
                1
            }
        );
        assert_eq!(
            bulk.mode,
            shared::boot_policy::MachineBulkBufferMode::WriteTransferred
        );
        assert_eq!(bulk.buffer_operation_budget, 1);
        assert_eq!(bulk.buffer_deadline_window_ticks, u64::MAX / 2);
    }
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    for (index, bytes) in [
        (2, shared::package_catalog_service::WINDOW_BYTES as u64),
        (3, 4096),
        (plan.header().stack_mapping_index, policy().stack_bytes),
    ] {
        let mapping = plan.mapping(index as usize).unwrap();
        assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
        assert_eq!(mapping.memory_bytes, bytes);
        if index == 2 || index == 3 {
            assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
            assert_eq!(mapping.source_bytes, 0);
            assert_eq!(mapping.permissions.bits(), 0b11);
        }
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
    for (actual, kind, bytes) in [
        (
            profile.root_image_plan_digest,
            BootObjectKind::RootImagePlan,
            artifact.plan(),
        ),
        (
            profile.execution_context_digest,
            BootObjectKind::ExecutionContext,
            artifact.execution_context(),
        ),
        (
            profile.initial_handle_plan_digest,
            BootObjectKind::InitialHandlePlan,
            artifact.initial_handle_plan(),
        ),
        (
            profile.root_image_bytes_digest,
            BootObjectKind::RootImageBytes,
            artifact.image(),
        ),
    ] {
        assert_eq!(actual, boot_object_digest(kind, bytes));
    }
}

#[test]
fn deployment_and_build_history_preserve_package_identity_but_bind_their_own_facts() {
    let key = SigningKey::from_bytes(&[0x86; 32]);
    let a = build(policy(), &key);
    let mut other = policy();
    other.root_image_bytes_object = 43;
    other.stack_bytes = 512 * 1024;
    other.system_workspace_id = 99;
    other.workspace_generation = 3;
    other.identity_policy_revision = 4;
    other.charge_policy_revision = 5;
    let b = build(other, &key);
    assert_eq!(a.package_revision_digest(), b.package_revision_digest());
    assert_eq!(a.image(), b.image());
    assert_ne!(a.plan(), b.plan());
    assert_ne!(a.execution_context(), b.execution_context());
    let mut history = provenance(&key);
    history.source_revision_digest = [0x91; 32];
    let c = build_assembler_root_artifact(
        &assembler_fixture_elf(),
        policy(),
        history,
        catalog(),
        &keys(&key),
    )
    .unwrap();
    assert_eq!(a.package_revision_digest(), c.package_revision_digest());
    assert_eq!(a.plan(), c.plan());
    assert_ne!(
        a.build_provenance_attestation(),
        c.build_provenance_attestation()
    );
    use shared::build_provenance::{verify_build_provenance_attestation, TrustedProvenanceKey};
    let trusted = TrustedProvenanceKey::from_public_key(key.verifying_key().to_bytes()).unwrap();
    verify_build_provenance_attestation(
        c.build_provenance_attestation(),
        c.package_revision_digest(),
        7,
        &[trusted],
    )
    .unwrap();
    assert!(verify_build_provenance_attestation(
        c.build_provenance_attestation(),
        a.package_revision_digest(),
        8,
        &[trusted]
    )
    .is_err());
    let mut forged = *c.build_provenance_attestation();
    let last = forged.len() - 1;
    forged[last] ^= 1;
    assert!(verify_build_provenance_attestation(
        &forged,
        c.package_revision_digest(),
        7,
        &[trusted]
    )
    .is_err());
}

#[test]
fn catalog_selector_changes_image_not_package_revision_and_wrong_binding_is_rejected() {
    let key = SigningKey::from_bytes(&[0x87; 32]);
    let a = build(policy(), &key);
    let other = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
    let b = build_assembler_root_artifact(
        &assembler_fixture_elf(),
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
        AssemblerRootBuildError::InvalidPlan
    );
}

fn mapping_offset(index: u32) -> usize {
    shared::boot_root::ROOT_IMAGE_PLAN_HEADER_BYTES
        + index as usize * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES
}

#[test]
fn canonical_but_wrong_classes_and_profile_routes_fail_revalidation() {
    let artifact = build(policy(), &SigningKey::from_bytes(&[0x87; 32]));
    let stack = RootImagePlanView::parse(artifact.plan())
        .unwrap()
        .header()
        .stack_mapping_index;
    for index in [2u32, 3, stack] {
        let mut bad = artifact.clone();
        bad.plan[mapping_offset(index) + 3] = MemorySecurityClass::SystemSecret.raw();
        RootImagePlanView::parse(&bad.plan).unwrap();
        assert_eq!(
            bad.machine_boot_root_profile().unwrap_err(),
            AssemblerRootBuildError::InvalidMapping
        );
    }
    let mut extra_writable = artifact.clone();
    let rodata = mapping_offset(1);
    extra_writable.plan[rodata..rodata + 2]
        .copy_from_slice(&(RootImageMappingKind::PrivateImage as u16).to_le_bytes());
    extra_writable.plan[rodata + 2] = 0b11;
    RootImagePlanView::parse(&extra_writable.plan).unwrap();
    extra_writable.machine_boot_root_profile().unwrap();
    for i in 0..2 {
        for field in 0..6 {
            let mut bad = artifact.clone();
            match field {
                0 => bad.bulk_profiles[i].endpoint_client_slot = 5,
                1 => bad.bulk_profiles[i].owner_mapping_index = 1,
                2 => bad.bulk_profiles[i].page_count = 3,
                3 => bad.bulk_profiles[i].buffer_operation_budget = 2,
                4 => bad.bulk_profiles[i].buffer_deadline_window_ticks -= 1,
                _ => {
                    bad.bulk_profiles[i].mode =
                        shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
                }
            }
            assert!(
                bad.machine_boot_root_profile().is_err(),
                "profile {i} field {field}"
            );
        }
    }
    let mut swapped = artifact.clone();
    swapped.mapping_indices.swap(0, 1);
    assert!(swapped.machine_boot_root_profile().is_err());
    let mut alias = artifact.clone();
    alias.mapping_indices[1] = alias.mapping_indices[0];
    assert!(alias.machine_boot_root_profile().is_err());
    assert!(machine::assembler_bulk_profiles(2, 2).is_none());
    assert!(
        machine::assembler_bulk_profiles(shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32, 3)
            .is_none()
    );
    assert!(
        machine::assembler_bulk_profiles(2, shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32)
            .is_none()
    );
}

#[test]
fn malformed_policy_and_inconsistent_artifact_facts_are_rejected() {
    let key = SigningKey::from_bytes(&[0x82; 32]);
    let mut bad = policy();
    bad.stack_bytes = 255 * 1024;
    assert_eq!(
        build_assembler_root_artifact(
            &assembler_fixture_elf(),
            bad,
            provenance(&key),
            catalog(),
            &keys(&key),
        )
        .unwrap_err(),
        AssemblerRootBuildError::InvalidPolicy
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
    let mut grants = artifact.clone();
    grants.initial_handle_plan[24] ^= 2;
    assert!(grants.machine_boot_root_profile().is_err());
    let mut machine_handles = artifact.clone();
    machine_handles.machine_handles[0].handle_index ^= 1;
    assert!(machine_handles.machine_boot_root_profile().is_err());
}

#[test]
fn obsolete_identity_grants_are_rejected_after_rebinding_handle_digest() {
    use shared::system_boot::{ASSEMBLER_RAW_CLIENT_SLOT, CREDENTIAL_IDENTITY_CLIENT_SLOT};
    let artifact = build(policy(), &SigningKey::from_bytes(&[0x88; 32]));
    let mut identity =
        machine::CREDENTIAL_INITIAL_HANDLE_INTENTS[CREDENTIAL_IDENTITY_CLIENT_SLOT as usize];
    identity.target_slot = ASSEMBLER_RAW_CLIENT_SLOT;
    let current = machine::ASSEMBLER_INITIAL_HANDLE_INTENTS.to_vec();
    let mut wrong_provider = current.clone();
    wrong_provider[ASSEMBLER_RAW_CLIENT_SLOT as usize] = identity;
    let mut obsolete = current.clone();
    for intent in &mut obsolete[ASSEMBLER_RAW_CLIENT_SLOT as usize..] {
        intent.target_slot += 1;
    }
    obsolete.insert(ASSEMBLER_RAW_CLIENT_SLOT as usize, identity);
    for (revision, intents) in [(6, current), (7, wrong_provider), (6, obsolete)] {
        let mut bad = artifact.clone();
        bad.initial_handle_plan =
            crate::boot_root::encode_initial_handle_plan(revision, &intents).unwrap();
        InitialHandlePlanView::parse(&bad.initial_handle_plan).unwrap();
        let digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &bad.initial_handle_plan);
        bad.machine_handles =
            machine::assembler_initial_handle_policies(digest, true, None).unwrap();
        assert_eq!(
            bad.machine_boot_root_profile().unwrap_err(),
            AssemblerRootBuildError::InvalidHandlePlan,
        );
    }
}

#[test]
#[ignore = "requires the formal producer ELF supplied through SCRIPTOS_FORMAL_ASSEMBLER_ELF"]
fn formal_assembler_elf_is_checked_when_explicitly_supplied() {
    let path =
        std::env::var_os("SCRIPTOS_FORMAL_ASSEMBLER_ELF").expect("formal assembler ELF path");
    let elf = std::fs::read(path).expect("formal assembler ELF must remain readable");
    let key = SigningKey::from_bytes(&[0x83; 32]);
    let artifact =
        build_assembler_root_artifact(&elf, policy(), provenance(&key), catalog(), &keys(&key))
            .unwrap();
    let profile = artifact.machine_boot_root_profile().unwrap();
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let [catalog, raw] = artifact.mapping_indices();
    for (index, bytes) in [(catalog, 2 * ROOT_PAGE_BYTES), (raw, ROOT_PAGE_BYTES)] {
        let mapping = plan.mapping(index as usize).unwrap();
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.memory_bytes, bytes);
        assert_eq!(mapping.source_bytes, 0);
        assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
    }
    assert_eq!(profile.bulk_buffer_windows[0].owner_mapping_index, catalog);
    assert_eq!(
        profile.bulk_buffer_windows[0].endpoint_client_slot,
        shared::system_boot::ASSEMBLER_PACKAGE_CLIENT_SLOT
    );
    assert_eq!(profile.bulk_buffer_windows[1].owner_mapping_index, raw);
    assert_eq!(
        profile.bulk_buffer_windows[1].endpoint_client_slot,
        shared::system_boot::ASSEMBLER_RAW_CLIENT_SLOT
    );
    println!(
        "real assembler ELF: {} bytes; plan: {} bytes; image: {} bytes; catalog mapping: {}; raw mapping: {}; package: {:02x?}",
        elf.len(),
        artifact.plan().len(),
        artifact.image().len(),
        catalog,
        raw,
        artifact.package_revision_digest()
    );
}

const M1_ASSEMBLER_METADATA_OFFSET: usize =
    0x3000 - shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES;

fn m1_assembler_profile_with_rows(
    rows: [shared::boot_policy::M1RawStoreCallerBinding; 9],
    audit_role: u64,
) -> shared::boot_policy::M1RawStoreRootBuildProfile {
    m1_assembler_profile_with_roles(rows, [77, audit_role, 19, 41])
}

fn m1_assembler_profile_with_roles(
    rows: [shared::boot_policy::M1RawStoreCallerBinding; 9],
    roles: [u64; 4],
) -> shared::boot_policy::M1RawStoreRootBuildProfile {
    use shared::boot_policy::M1RawStorePolicyProfile;
    let raw = M1RawStorePolicyProfile::new(&rows).unwrap();
    shared::boot_policy::M1RawStoreRootBuildProfile::new(
        raw, roles[0], roles[1], roles[2], roles[3], 2, 11,
    )
    .unwrap()
}

fn m1_assembler_profile() -> shared::boot_policy::M1RawStoreRootBuildProfile {
    use shared::boot_policy::{M1RawStoreCallerBinding, M1_RAW_STORE_CALLERS};
    use shared::raw_store::RawStoreDomainId;
    use shared::raw_store_service::raw_store_boot_operation_mask;
    let domains = [90, 10, 70, 20, 80, 30, 50, 40, 60];
    let package_mask =
        raw_store_boot_operation_mask(&shared::system_boot::PACKAGE_RAW_READ_OPERATIONS).unwrap();
    let assembler_mask =
        raw_store_boot_operation_mask(&shared::system_boot::ASSEMBLER_RAW_OPERATIONS).unwrap();
    let rows = core::array::from_fn(|i| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[i],
        domain: RawStoreDomainId::new(domains[i]).unwrap(),
        operation_mask: match i {
            0 => package_mask,
            3 => assembler_mask,
            _ => 1,
        },
    });
    m1_assembler_profile_with_rows(rows, 83)
}

fn m1_assembler_policy() -> AssemblerRootBuildPolicy {
    AssemblerRootBuildPolicy {
        root_image_bytes_object: 35,
        ..policy()
    }
}

/// Add the exact Assembler compiler metadata to the read-only fixture LOAD.
fn m1_assembler_fixture_elf(profile: shared::boot_policy::M1RawStoreRootBuildProfile) -> Vec<u8> {
    let role = profile
        .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAssembler)
        .unwrap()
        .root_role_id;
    m1_workspace_assembler_fixture_elf(
        shared::boot_policy::M1AssemblerRootBuildProfile::new(profile, true, role).unwrap(),
    )
}

pub(crate) fn m1_workspace_assembler_fixture_elf(
    profile: shared::boot_policy::M1AssemblerRootBuildProfile,
) -> Vec<u8> {
    const SHOFF: usize = 0x5000;
    const SHDR_BYTES: usize = 64;
    const SYMTAB: usize = 0x4000;
    const STRTAB: usize = 0x4100;
    const SHSTRTAB: usize = 0x4200;
    const SYMTAB_OLD: usize = 0x3100;
    const STRTAB_OLD: usize = 0x3160;
    const STRTAB_OLD_LEN_OFFSET: usize = 0x30a0;
    const METADATA_VADDR: u64 = M1_ASSEMBLER_METADATA_OFFSET as u64 - 0x1000;
    let mut elf = if profile.system() {
        crate::root_elf::tests::assembler_ordinary_fixture_elf()
    } else {
        crate::root_elf::tests::assembler_terminal_fixture_elf()
    };
    let old_strtab = if profile.system() { STRTAB_OLD } else { 0x3200 };
    let mut strings = elf[old_strtab
        ..old_strtab
            + u64::from_le_bytes(
                elf[STRTAB_OLD_LEN_OFFSET..STRTAB_OLD_LEN_OFFSET + 8]
                    .try_into()
                    .unwrap(),
            ) as usize]
        .to_vec();
    let metadata_name_offset = strings.len() as u32;
    strings.extend_from_slice(b"__scriptos_m1_assembler_build_profile\0");
    let original_symtab_len = u64::from_le_bytes(elf[0x3060..0x3068].try_into().unwrap()) as usize;
    let mut symbols = elf[SYMTAB_OLD..SYMTAB_OLD + original_symtab_len].to_vec();
    let mut symbol = [0u8; 24];
    symbol[0..4].copy_from_slice(&metadata_name_offset.to_le_bytes());
    symbol[4] = 0x11; // STB_GLOBAL | STT_OBJECT
    symbol[6..8].copy_from_slice(&4u16.to_le_bytes());
    symbol[8..16].copy_from_slice(&METADATA_VADDR.to_le_bytes());
    symbol[16..24].copy_from_slice(
        &(shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES as u64)
            .to_le_bytes(),
    );
    symbols.extend_from_slice(&symbol);
    elf[M1_ASSEMBLER_METADATA_OFFSET
        ..M1_ASSEMBLER_METADATA_OFFSET
            + shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES]
        .copy_from_slice(&profile.elf_metadata());
    elf.resize(SHOFF + 5 * SHDR_BYTES, 0);
    elf[SYMTAB..SYMTAB + symbols.len()].copy_from_slice(&symbols);
    elf[STRTAB..STRTAB + strings.len()].copy_from_slice(&strings);
    let section_names = b"\0.symtab\0.strtab\0.shstrtab\0.rodata\0";
    elf[SHSTRTAB..SHSTRTAB + section_names.len()].copy_from_slice(section_names);
    elf[40..48].copy_from_slice(&(SHOFF as u64).to_le_bytes());
    elf[60..62].copy_from_slice(&5u16.to_le_bytes());
    elf[62..64].copy_from_slice(&3u16.to_le_bytes());
    write_assembler_fixture_section(
        &mut elf,
        SHOFF,
        1,
        2,
        SYMTAB as u64,
        symbols.len() as u64,
        2,
        1,
        8,
        24,
    );
    write_assembler_fixture_section(
        &mut elf,
        SHOFF,
        2,
        3,
        STRTAB as u64,
        strings.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_assembler_fixture_section(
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
    write_assembler_fixture_section(
        &mut elf,
        SHOFF,
        4,
        1,
        M1_ASSEMBLER_METADATA_OFFSET as u64,
        shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES as u64,
        0,
        0,
        8,
        0,
    );
    let rodata = SHOFF + 4 * SHDR_BYTES;
    elf[rodata + 8..rodata + 16].copy_from_slice(&2u64.to_le_bytes());
    elf[rodata + 16..rodata + 24].copy_from_slice(&METADATA_VADDR.to_le_bytes());
    elf
}

fn write_assembler_fixture_section(
    elf: &mut [u8],
    shoff: usize,
    index: usize,
    kind: u32,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    alignment: u64,
    entry_size: u64,
) {
    let header = shoff + index * 64;
    let names = [1u32, 9, 17, 27];
    elf[header..header + 4].copy_from_slice(&names[index - 1].to_le_bytes());
    elf[header + 4..header + 8].copy_from_slice(&kind.to_le_bytes());
    elf[header + 24..header + 32].copy_from_slice(&offset.to_le_bytes());
    elf[header + 32..header + 40].copy_from_slice(&size.to_le_bytes());
    elf[header + 40..header + 44].copy_from_slice(&link.to_le_bytes());
    elf[header + 44..header + 48].copy_from_slice(&info.to_le_bytes());
    elf[header + 48..header + 56].copy_from_slice(&alignment.to_le_bytes());
    elf[header + 56..header + 64].copy_from_slice(&entry_size.to_le_bytes());
}

#[test]
fn m1_system_assembler_artifact_binds_checked_profile_and_local_shape() {
    use shared::boot_policy::{M1RawStoreCaller, M1RawStoreRootBuildProfile};
    use shared::boot_root::{BootHandleSourceKind, NO_ROOT_INDEX};
    let profile = m1_assembler_profile();
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_SYSTEM_ASSEMBLER_PROFILE_RS_OUTPUT") {
        let source = crate::c3_profile::emit_m1_assembler_root_source(
            shared::boot_policy::M1AssemblerRootBuildProfile::new(profile, true, 41).unwrap(),
        )
        .unwrap();
        std::fs::write(path, source).unwrap();
    }
    let elf = m1_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x94; 32]);
    let artifact = build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .unwrap();
    let machine = artifact
        .m1_system_machine_boot_root_profile(profile)
        .unwrap();
    let binding = profile
        .boot_binding(M1RawStoreCaller::SystemAssembler)
        .unwrap();
    assert_eq!(binding.root_role_id, 41);
    assert_eq!(binding.domain.raw(), 20);
    assert_eq!(binding.operation_mask, 511);
    assert_eq!(machine.root_role_id, 41);
    assert_eq!(machine.direct_dependency_mask, 228);
    assert_eq!(
        machine.ready_contract_digest,
        shared::system_boot::m1_system_assembler_ready_contract_digest(profile)
    );
    assert_eq!(
        machine.initial_handles.len(),
        shared::system_boot::M1_SYSTEM_ASSEMBLER_INITIAL_HANDLE_COUNT
    );
    assert_eq!(machine.bulk_buffer_windows.len(), 3);
    let ordinary = machine.bulk_buffer_windows[2];
    assert_eq!(
        ordinary,
        machine::assembler_ordinary_bulk_profile(4).unwrap()
    );
    assert_eq!(
        ordinary.profile_key,
        shared::system_boot::ASSEMBLER_ORDINARY_PROFILE_KEY
    );
    assert_eq!(
        ordinary.endpoint_client_slot,
        shared::system_boot::ASSEMBLER_MEMORY_CLIENT_SLOT
    );
    assert_eq!(
        ordinary.mode,
        shared::boot_policy::MachineBulkBufferMode::ReadBorrowed
    );
    assert!(RootImagePlanView::parse(artifact.plan())
        .unwrap()
        .boot_resident_window_mapping_matches(ordinary.owner_mapping_index, ordinary.page_count));
    let mut wrong = artifact.clone();
    wrong.bulk_profiles.pop();
    assert!(wrong.m1_system_machine_boot_root_profile(profile).is_err());
    let mut wrong = artifact.clone();
    wrong.bulk_profiles[2].owner_mapping_index = 2;
    assert!(wrong.m1_system_machine_boot_root_profile(profile).is_err());
    let mut wrong = artifact.clone();
    wrong.bulk_profiles[2].mode = shared::boot_policy::MachineBulkBufferMode::WriteTransferred;
    assert!(wrong.m1_system_machine_boot_root_profile(profile).is_err());
    assert_eq!(artifact.mapping_indices(), [2, 3]);
    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    for (index, (kind, source)) in [
        (BootHandleSourceKind::ProcessSelf, NO_ROOT_INDEX),
        (BootHandleSourceKind::BootMonotonicClock, NO_ROOT_INDEX),
        (BootHandleSourceKind::EndpointClient, 7),
        (BootHandleSourceKind::EndpointClient, 5),
        (BootHandleSourceKind::EndpointClient, 1),
        (BootHandleSourceKind::SystemLaunchIssuer, NO_ROOT_INDEX),
        (BootHandleSourceKind::EndpointClient, 0),
        (
            BootHandleSourceKind::EndpointProvider,
            (shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1) as u32,
        ),
        (
            BootHandleSourceKind::EndpointClient,
            shared::system_boot::C3_ENTROPY_ROOT_INDEX,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let intent = handles.intent(index).unwrap();
        assert_eq!(
            (
                intent.target_slot,
                intent.source_kind,
                intent.source_root_index
            ),
            (index as u32, kind, source)
        );
    }
    let entropy = handles
        .intent(shared::system_boot::ASSEMBLER_ENTROPY_CLIENT_SLOT as usize)
        .unwrap();
    assert_eq!(entropy.target_slot, 8);
    assert_eq!(entropy.resource_key, machine::ENTROPY_SERVICE_RESOURCE_KEY);
    assert_eq!(
        entropy.interface_id,
        shared::random_service::RANDOM_SERVICE_INTERFACE_ID
    );
    assert_eq!(
        entropy.interface_revision,
        shared::random_service::RANDOM_SERVICE_INTERFACE_REVISION
    );
    assert_eq!(entropy.rights, shared::system_boot::ASSEMBLER_CLIENT_RIGHTS);
    assert_eq!(entropy.operation_budget, 16);
    assert_eq!(
        entropy.source_root_index,
        shared::system_boot::C3_ENTROPY_ROOT_INDEX
    );
    assert_eq!(machine.bulk_buffer_windows[0].page_count, 16);
    assert_eq!(machine.bulk_buffer_windows[1].page_count, 1);
    let startup = RootImagePlanView::parse(artifact.plan())
        .unwrap()
        .validate_image_bytes(35, artifact.image())
        .unwrap();
    assert_eq!(startup.header().argv_count, 0);
    assert_eq!(
        startup.header().environment,
        shared::startup_abi::StartupEnvironment::NoEnvironment
    );
    assert_eq!(M1RawStoreRootBuildProfile::ELF_METADATA_BYTES, 216);
    assert!(artifact.machine_boot_root_profile().is_err());
    assert!(build_assembler_root_artifact(
        &elf,
        policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
    )
    .is_err());
    assert!(matches!(
        build_m1_system_assembler_root_artifact(
            &[0],
            AssemblerRootBuildPolicy {
                root_image_bytes_object: 34,
                ..m1_assembler_policy()
            },
            provenance(&key),
            catalog(),
            &keys(&key),
            profile,
        ),
        Err(AssemblerRootBuildError::InvalidPolicy)
    ));
}

#[test]
fn m1_system_assembler_rejects_input_and_artifact_drift() {
    let profile = m1_assembler_profile();
    let elf = m1_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x95; 32]);
    let artifact = build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .unwrap();
    let ready = shared::system_boot::m1_system_assembler_ready_contract_digest(profile);
    for omitted in 0..shared::system_boot::ASSEMBLER_RAW_OPERATIONS.len() {
        let mut operations = shared::system_boot::ASSEMBLER_RAW_OPERATIONS.to_vec();
        operations.remove(omitted);
        let mask = shared::raw_store_service::raw_store_boot_operation_mask(&operations).unwrap();
        let mut rows = profile.raw_store().bindings();
        rows[3].operation_mask = mask;
        let changed = m1_assembler_profile_with_rows(rows, 83);
        assert!(build_m1_system_assembler_root_artifact(
            &elf,
            m1_assembler_policy(),
            provenance(&key),
            catalog(),
            &keys(&key),
            changed,
        )
        .is_err());
    }
    let mut rows = profile.raw_store().bindings();
    rows[3].operation_mask |= 1 << 9; // ReleaseObject is outside the SYSTEM Assembler mask.
    let extra = m1_assembler_profile_with_rows(rows, 83);
    assert!(build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        extra,
    )
    .is_err());
    let changed_audit = m1_assembler_profile_with_rows(profile.raw_store().bindings(), 84);
    assert_eq!(
        shared::system_boot::m1_system_assembler_ready_contract_digest(changed_audit),
        ready
    );
    assert!(build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_audit,
    )
    .is_err());
    for roles in [[78, 83, 19, 41], [77, 83, 20, 41], [77, 83, 19, 42]] {
        let changed_roles = m1_assembler_profile_with_roles(profile.raw_store().bindings(), roles);
        assert_ne!(
            shared::system_boot::m1_system_assembler_ready_contract_digest(changed_roles),
            ready
        );
        assert!(build_m1_system_assembler_root_artifact(
            &elf,
            m1_assembler_policy(),
            provenance(&key),
            catalog(),
            &keys(&key),
            changed_roles,
        )
        .is_err());
        assert!(artifact
            .m1_system_machine_boot_root_profile(changed_roles)
            .is_err());
    }
    let mut own_domain_rows = profile.raw_store().bindings();
    own_domain_rows[3].domain = shared::raw_store::RawStoreDomainId::new(21).unwrap();
    let changed_own_domain = m1_assembler_profile_with_rows(own_domain_rows, 83);
    assert_ne!(
        shared::system_boot::m1_system_assembler_ready_contract_digest(changed_own_domain),
        ready
    );
    assert!(build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_own_domain,
    )
    .is_err());
    assert!(artifact
        .m1_system_machine_boot_root_profile(changed_own_domain)
        .is_err());
    let mut rows = profile.raw_store().bindings();
    rows[8].domain = shared::raw_store::RawStoreDomainId::new(61).unwrap();
    rows[8].operation_mask = 3;
    let changed_normal = m1_assembler_profile_with_rows(rows, 83);
    assert_eq!(
        shared::system_boot::m1_system_assembler_ready_contract_digest(changed_normal),
        ready
    );
    assert!(build_m1_system_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_normal,
    )
    .is_err());
    for changed in [changed_audit, changed_normal] {
        assert!(artifact
            .m1_system_machine_boot_root_profile(changed)
            .is_err());
    }
    let mut bad_input = artifact.clone();
    bad_input.m1_build_profile = Some(
        shared::boot_policy::M1AssemblerRootBuildProfile::new(changed_audit, true, 41).unwrap(),
    );
    assert!(bad_input
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut changed_metadata = elf.clone();
    changed_metadata[M1_ASSEMBLER_METADATA_OFFSET] ^= 1;
    assert!(build_m1_system_assembler_root_artifact(
        &changed_metadata,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .is_err());
    let mut deps = artifact.clone();
    deps.start_after_mask ^= 1 << 2;
    assert!(deps.m1_system_machine_boot_root_profile(profile).is_err());
    let mut bad_mm_revision = artifact.clone();
    let mut intents = machine::ASSEMBLER_INITIAL_HANDLE_INTENTS;
    intents[shared::system_boot::ASSEMBLER_MEMORY_CLIENT_SLOT as usize].interface_revision ^= 1;
    bad_mm_revision.initial_handle_plan = crate::boot_root::encode_initial_handle_plan(
        shared::system_boot::ASSEMBLER_GRANT_POLICY_REVISION,
        &intents,
    )
    .unwrap();
    let handle_plan_digest = boot_object_digest(
        BootObjectKind::InitialHandlePlan,
        &bad_mm_revision.initial_handle_plan,
    );
    bad_mm_revision.machine_handles = machine::assembler_initial_handle_policies(
        handle_plan_digest,
        true,
        Some(machine::assembler_system_issuer_profile(
            m1_assembler_policy().system_workspace_id,
            m1_assembler_policy().workspace_generation,
            artifact.m1_build_profile.unwrap().root_role_id(),
        )),
    )
    .unwrap();
    assert!(bad_mm_revision
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut bad_ready = artifact.clone();
    bad_ready.ready_contract_digest[0] ^= 1;
    assert!(bad_ready
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut missing_build_profile = artifact.clone();
    missing_build_profile.m1_build_profile = None;
    assert!(missing_build_profile
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut bad_catalog = artifact.clone();
    bad_catalog.catalog_binding = CatalogBinding::new([4; 32], [5; 32], 146, [6; 32]).unwrap();
    assert!(bad_catalog
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut bad_source = artifact.clone();
    bad_source.mapping_indices[0] = 1;
    assert!(bad_source
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    let mut bad_provenance = artifact;
    bad_provenance.build_provenance_attestation[40] ^= 1;
    assert!(bad_provenance
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
}

#[test]
#[ignore = "requires formal C4 and M1 SYSTEM Assembler ELFs through environment variables"]
fn formal_c4_and_m1_system_assembler_elfs_reach_the_complete_producer() {
    use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SectionFlags, SegmentFlags};
    let c4_elf =
        std::fs::read(std::env::var_os("SCRIPTOS_FORMAL_ASSEMBLER_ELF").expect("C4 Assembler ELF"))
            .unwrap();
    let m1_elf = std::fs::read(
        std::env::var_os("SCRIPTOS_M1_SYSTEM_ASSEMBLER_ROOT_ELF").expect("M1 SYSTEM Assembler ELF"),
    )
    .unwrap();
    let profile = m1_assembler_profile();
    let key = SigningKey::from_bytes(&[0x96; 32]);
    let c4_artifact =
        build_assembler_root_artifact(&c4_elf, policy(), provenance(&key), catalog(), &keys(&key))
            .unwrap();
    let m1_artifact = build_m1_system_assembler_root_artifact(
        &m1_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .unwrap();
    let c4_profile = c4_artifact.machine_boot_root_profile().unwrap();
    let m1_profile = m1_artifact
        .m1_system_machine_boot_root_profile(profile)
        .unwrap();
    assert!(c4_artifact
        .m1_system_machine_boot_root_profile(profile)
        .is_err());
    assert!(m1_artifact.machine_boot_root_profile().is_err());
    assert!(build_assembler_root_artifact(
        &m1_elf,
        policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
    )
    .is_err());
    assert!(build_m1_system_assembler_root_artifact(
        &c4_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .is_err());
    let mut changed = m1_elf.clone();
    let file = object::File::parse(m1_elf.as_slice()).unwrap();
    let symbol = file
        .symbols()
        .find(|s| s.name().ok() == Some("__scriptos_m1_assembler_build_profile"))
        .unwrap();
    let offset = file
        .segments()
        .find_map(|segment| {
            segment
                .data_range(symbol.address(), symbol.size())
                .unwrap()
                .map(|_| (segment.file_range().0 + symbol.address() - segment.address()) as usize)
        })
        .unwrap();
    changed[offset] ^= 1;
    assert!(build_m1_system_assembler_root_artifact(
        &changed,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
    )
    .is_err());
    let changed_audit = m1_assembler_profile_with_rows(profile.raw_store().bindings(), 84);
    assert_eq!(
        shared::system_boot::m1_system_assembler_ready_contract_digest(changed_audit),
        shared::system_boot::m1_system_assembler_ready_contract_digest(profile)
    );
    assert!(build_m1_system_assembler_root_artifact(
        &m1_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_audit,
    )
    .is_err());
    assert!(m1_artifact
        .m1_system_machine_boot_root_profile(changed_audit)
        .is_err());
    let mut changed_rows = profile.raw_store().bindings();
    changed_rows[8].domain = shared::raw_store::RawStoreDomainId::new(61).unwrap();
    changed_rows[8].operation_mask = 3;
    let changed_normal = m1_assembler_profile_with_rows(changed_rows, 83);
    assert_eq!(
        shared::system_boot::m1_system_assembler_ready_contract_digest(changed_normal),
        shared::system_boot::m1_system_assembler_ready_contract_digest(profile)
    );
    assert!(build_m1_system_assembler_root_artifact(
        &m1_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_normal,
    )
    .is_err());
    assert!(m1_artifact
        .m1_system_machine_boot_root_profile(changed_normal)
        .is_err());
    let file = object::File::parse(m1_elf.as_slice()).unwrap();
    let symbol = file
        .symbols()
        .find(|s| s.name().ok() == Some("__scriptos_m1_assembler_build_profile"))
        .unwrap();
    assert_eq!(
        symbol.size(),
        shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES as u64
    );
    let section = file
        .section_by_index(symbol.section_index().unwrap())
        .unwrap();
    assert_eq!(section.name().unwrap(), ".rodata");
    assert!(matches!(section.flags(), SectionFlags::Elf { sh_flags } if sh_flags & 0b111 == 0b010));
    assert_eq!(
        section.data_range(symbol.address(), symbol.size()).unwrap(),
        Some(
            shared::boot_policy::M1AssemblerRootBuildProfile::new(profile, true, 41)
                .unwrap()
                .elf_metadata()
                .as_slice()
        )
    );
    let mut readonly_loads = 0;
    for segment in file.segments() {
        if let Some(bytes) = segment.data_range(symbol.address(), symbol.size()).unwrap() {
            assert_eq!(segment.flags(), SegmentFlags::Elf { p_flags: 4 });
            assert_eq!(
                bytes,
                shared::boot_policy::M1AssemblerRootBuildProfile::new(profile, true, 41)
                    .unwrap()
                    .elf_metadata()
                    .as_slice()
            );
            readonly_loads += 1;
        }
    }
    assert_eq!(readonly_loads, 1);
    for (name, artifact, machine) in [
        ("c4", &c4_artifact, &c4_profile),
        ("m1", &m1_artifact, &m1_profile),
    ] {
        if let Some(directory) = std::env::var_os("SCRIPTOS_SYSTEM_ASSEMBLER_ARTIFACT_DIR") {
            let directory = std::path::Path::new(&directory);
            std::fs::create_dir_all(directory).unwrap();
            for (part, bytes) in [
                ("plan", artifact.plan()),
                ("image", artifact.image()),
                ("context", artifact.execution_context()),
                ("handles", artifact.initial_handle_plan()),
                (
                    "provenance",
                    artifact.build_provenance_attestation().as_slice(),
                ),
            ] {
                std::fs::write(directory.join(format!("{name}.{part}")), bytes).unwrap();
            }
            let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
            let mapped_bytes: u64 = (0..plan.header().mapping_count)
                .map(|i| plan.mapping(i as usize).unwrap().memory_bytes)
                .sum();
            let stack_bytes = plan
                .mapping(plan.header().stack_mapping_index as usize)
                .unwrap()
                .memory_bytes;
            let facts = format!(
                "elf_bytes={}\nrole={}\ndeps={}\nready={:02x?}\npackage_revision={:02x?}\nplan_bytes={}\nimage_bytes={}\nimage_object={}\nmapping_count={}\nmapped_bytes={}\nstack_bytes={}\nhandles={}\nbulk_windows={}\ncatalog_mapping={}\nraw_mapping={}\n",
                if name == "c4" { c4_elf.len() } else { m1_elf.len() },
                machine.root_role_id, machine.direct_dependency_mask, machine.ready_contract_digest,
                artifact.package_revision_digest(), artifact.plan().len(), artifact.image().len(),
                plan.header().root_image_bytes_object, plan.header().mapping_count, mapped_bytes, stack_bytes,
                machine.initial_handles.len(), machine.bulk_buffer_windows.len(),
                artifact.mapping_indices()[0], artifact.mapping_indices()[1],
            );
            std::fs::write(directory.join(format!("{name}.facts")), facts).unwrap();
        }
    }
}

fn normal_assembler_profile() -> shared::boot_policy::M1AssemblerRootBuildProfile {
    let raw = m1_assembler_profile();
    let mut rows = raw.raw_store().bindings();
    rows[5].operation_mask = shared::raw_store_service::raw_store_boot_operation_mask(
        &shared::system_boot::ASSEMBLER_RAW_OPERATIONS,
    )
    .unwrap();
    let raw = m1_assembler_profile_with_rows(rows, 83);
    shared::boot_policy::M1AssemblerRootBuildProfile::new(raw, false, 53).unwrap()
}

fn normal_assembler_policy() -> AssemblerRootBuildPolicy {
    AssemblerRootBuildPolicy {
        root_image_bytes_object: 15,
        system_workspace_id: 23,
        workspace_generation: 17,
        identity_policy_revision: 19,
        charge_policy_revision: 29,
        ..policy()
    }
}

fn checked_source_for_raw_domain(
    domain: u64,
) -> (
    Vec<u8>,
    shared::boot_native_source::BootNativeSourceSelection,
) {
    use shared::{boot_native_source::BootNativeSourceSelection, raw_store::RawStoreDomainId};
    let fixture = crate::boot_native_source::qemu_system_source_fixture().unwrap();
    let checked = fixture;
    let original = checked.selection();
    let selection = BootNativeSourceSelection::new(
        original.owner_policy(),
        original.workspace_generation(),
        RawStoreDomainId::new(domain).unwrap(),
        original.source_bytes(),
        original.action(),
        original.entry_contract(),
        original.limits(),
        original.complete_selection_id(),
    )
    .unwrap();
    selection.check_source(checked.bytes()).unwrap();
    (checked.bytes().to_vec(), selection)
}

fn source_variant(
    base: shared::boot_native_source::BootNativeSourceSelection,
    domain: u64,
    workspace: u64,
    generation: u32,
    source_bytes: u64,
    action: shared::native_action::NativeActionReference<'_>,
    entry: shared::startup_abi::EntryContractId,
    limits: shared::resource_policy::ResourceLimits,
) -> shared::boot_native_source::BootNativeSourceSelection {
    shared::boot_native_source::BootNativeSourceSelection::new(
        shared::workspace_policy::WorkspacePolicy {
            workspace,
            ..base.owner_policy()
        },
        generation,
        shared::raw_store::RawStoreDomainId::new(domain).unwrap(),
        source_bytes,
        action,
        entry,
        limits,
        base.complete_selection_id(),
    )
    .unwrap_or_else(|_| panic!("valid test source variant from {base:?}"))
}

fn profile_with_source(
    profile: shared::boot_policy::M1AssemblerRootBuildProfile,
    source: shared::boot_native_source::BootNativeSourceSelection,
) -> shared::boot_policy::M1AssemblerRootBuildProfile {
    profile.with_source(source).unwrap()
}

#[test]
fn explicit_bootstrap_arguments_require_the_exact_system_source_profile_and_one_root_page() {
    use shared::boot_policy::M1AssemblerRootBuildProfile;
    let raw = m1_assembler_profile();
    let base = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    let (_, source) = checked_source_for_raw_domain(base.raw_binding().domain.raw());
    let profile = profile_with_source(base, source);
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0xa1; 32]);
    let build = |arguments: &[&str]| {
        build_m1_assembler_root_artifact(
            &elf,
            m1_assembler_policy(),
            provenance(&key),
            catalog(),
            &keys(&key),
            profile,
            arguments,
            None,
        )
    };
    let artifact = build(&["explicit argv0", "", "程序"]).unwrap();
    artifact.m1_machine_boot_root_profile(profile).unwrap();
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let data = plan.validate_image_bytes(35, artifact.image()).unwrap();
    assert_eq!(data.header().argv_count, 3);
    assert_eq!(data.argument(0), Ok("explicit argv0"));
    assert_eq!(data.argument(1), Ok(""));
    assert_eq!(data.argument(2), Ok("程序"));
    assert_eq!(
        data.assembler_boot_provisioning()
            .unwrap()
            .source_selection(),
        Some(source)
    );
    let trust = crate::boot_root::encode_provenance_trust_preimage(1, &keys(&key)).unwrap();
    let startup = |source, arguments: &[&str]| {
        crate::boot_root::encode_assembler_boot_provisioning_with_source(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            catalog(),
            source,
            None,
            arguments,
            &trust,
        )
        .unwrap()
    };
    let usage = plan.memory_page_usage().unwrap();
    let capacity = |system, bytes: &[u8]| {
        crate::m1_boot_source::minimum_startup_memory_usage(
            system,
            shared::boot_policy::M1BootEntryRole::Assembler,
            usage,
            shared::startup_abi::StartupDataView::parse(bytes).unwrap(),
        )
    };
    let no_arguments = startup(Some(source), &[]);
    let arguments = startup(Some(source), &["native-content"]);
    assert_eq!(capacity(true, &arguments), capacity(true, &no_arguments));
    assert!(capacity(true, &arguments).is_ok());
    assert_eq!(
        capacity(false, &arguments),
        Err(crate::m1_boot_source::M1BootSourceEncodeError::ApprovalMismatch)
    );
    assert_eq!(
        capacity(true, &startup(None, &["x"])),
        Err(crate::m1_boot_source::M1BootSourceEncodeError::ApprovalMismatch)
    );
    assert!(capacity(false, &startup(None, &[])).is_ok());
    let policy = crate::root_elf::AssemblerRootElfBuildPolicy {
        root_image_bytes_object: 35,
        stack_bytes: 65536,
        package_revision_digest: [0xa9; 32],
        entry_contract: shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
    };
    let lower = |elf: &[u8], profile, data: &[u8]| {
        crate::root_elf::build_assembler_root_elf_artifact(elf, policy, data, profile)
    };
    assert!(lower(&elf, Some(profile), &startup(None, &["x"])).is_err());
    assert!(lower(
        &m1_workspace_assembler_fixture_elf(base),
        Some(base),
        &startup(None, &["x"])
    )
    .is_err());
    assert!(lower(&assembler_fixture_elf(), None, &startup(None, &["x"])).is_err());
    let normal = normal_assembler_profile();
    assert!(lower(
        &m1_workspace_assembler_fixture_elf(normal),
        Some(normal),
        &startup(None, &["x"])
    )
    .is_err());
    assert!(lower(
        &m1_workspace_assembler_fixture_elf(base),
        Some(profile),
        &startup(Some(source), &["x"])
    )
    .is_err());
    assert!(build_m1_assembler_root_artifact(
        &m1_workspace_assembler_fixture_elf(base),
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        base,
        &["x"],
        None
    )
    .is_err());
    let available = 4096
        - shared::startup_abi::STARTUP_DATA_HEADER_BYTES
        - shared::startup_abi::STARTUP_ARG_RECORD_BYTES
        - shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES
        - trust.len();
    let limit = "x".repeat(available);
    let full = build(&[&limit]).unwrap();
    full.m1_machine_boot_root_profile(profile).unwrap();
    let data = RootImagePlanView::parse(full.plan())
        .unwrap()
        .validate_image_bytes(35, full.image())
        .unwrap();
    assert_eq!(data.header().total_bytes, 4096);
    assert_eq!(data.argument(0), Ok(limit.as_str()));
    assert!(build(&[&(limit + "x")]).is_err());
}

#[test]
fn m1_system_source_assembler_binds_optional_initial_selection_object_id() {
    use shared::boot_policy::M1AssemblerRootBuildProfile;
    use shared::startup_abi::InitialBlueprintSelectionObjectId;

    let raw = m1_assembler_profile();
    let base = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    let (_, source) = checked_source_for_raw_domain(base.raw_binding().domain.raw());
    let profile = profile_with_source(base, source);
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0xa1; 32]);
    let selection = InitialBlueprintSelectionObjectId::new([0x6d; 32]).unwrap();
    let artifact = build_m1_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        Some(selection),
    )
    .unwrap();
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let startup = plan.validate_image_bytes(35, artifact.image()).unwrap();
    let provisioning = startup.assembler_boot_provisioning().unwrap();
    assert_eq!(provisioning.source_selection(), Some(source));
    assert_eq!(provisioning.initial_selection_object_id(), Some(selection));
    artifact.m1_machine_boot_root_profile(profile).unwrap();

    let artifact_plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let startup_offset = artifact_plan
        .mapping(artifact_plan.header().startup_mapping_index as usize)
        .unwrap()
        .source_offset as usize;
    let selection_offset = startup_offset
        + startup.header().provisioning_offset as usize
        + shared::bootstrap_catalog::CATALOG_BINDING_BYTES
        + shared::boot_native_source::BYTES;
    let mut tampered_locator = artifact.clone();
    tampered_locator.image[selection_offset] ^= 1;
    assert!(tampered_locator
        .m1_machine_boot_root_profile(profile)
        .is_err());

    let no_source = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    assert!(build_m1_assembler_root_artifact(
        &m1_workspace_assembler_fixture_elf(no_source),
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        no_source,
        &[],
        Some(selection),
    )
    .is_err());
    let normal = normal_assembler_profile();
    assert!(build_m1_assembler_root_artifact(
        &m1_workspace_assembler_fixture_elf(normal),
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        normal,
        &[],
        Some(selection),
    )
    .is_err());

    let mut tampered = artifact.clone();
    tampered.initial_selection = None;
    assert!(tampered.m1_machine_boot_root_profile(profile).is_err());
}

#[test]
fn m1_system_assembler_source_is_checked_into_startup_elf_and_ready() {
    use object::{Object, ObjectSegment, ObjectSymbol, SegmentFlags};
    use shared::boot_policy::M1AssemblerRootBuildProfile;
    use shared::startup_abi::StartupEnvironment;

    let raw = m1_assembler_profile();
    let base = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    let (source_bytes, source) = checked_source_for_raw_domain(base.raw_binding().domain.raw());
    let profile = profile_with_source(base, source);
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0xa1; 32]);
    let artifact = build_m1_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        None,
    )
    .unwrap();
    let context = BootExecutionContextPlan::parse(artifact.execution_context()).unwrap();
    assert_eq!(
        (context.system_workspace_id, context.workspace_generation),
        (source.workspace(), source.workspace_generation())
    );
    let machine = artifact.m1_machine_boot_root_profile(profile).unwrap();
    assert_eq!(
        machine.ready_contract_digest,
        shared::system_boot::m1_assembler_ready_contract_digest(profile)
    );
    assert_eq!(
        M1AssemblerRootBuildProfile::ELF_METADATA_BYTES,
        24 + shared::boot_policy::M1RawStoreRootBuildProfile::ELF_METADATA_BYTES
            + shared::boot_native_source::BYTES
    );
    assert_eq!(M1AssemblerRootBuildProfile::ELF_METADATA_BYTES, 736);

    let file = object::File::parse(elf.as_slice()).unwrap();
    let symbol = file
        .symbols()
        .find(|symbol| symbol.name().ok() == Some("__scriptos_m1_assembler_build_profile"))
        .unwrap();
    assert_eq!(
        symbol.size(),
        M1AssemblerRootBuildProfile::ELF_METADATA_BYTES as u64
    );
    let expected_metadata = profile.elf_metadata();
    let mut matches = 0;
    for segment in file.segments() {
        if let Some(bytes) = segment.data_range(symbol.address(), symbol.size()).unwrap() {
            assert_eq!(bytes, expected_metadata.as_slice());
            assert_eq!(segment.flags(), SegmentFlags::Elf { p_flags: 4 });
            matches += 1;
        }
    }
    assert_eq!(matches, 1);

    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let startup = plan.validate_image_bytes(35, artifact.image()).unwrap();
    assert_eq!(startup.header().argv_count, 0);
    assert_eq!(
        startup.header().environment,
        StartupEnvironment::NoEnvironment
    );
    let provision = startup.assembler_boot_provisioning().unwrap();
    assert_eq!(provision.binding(), catalog());
    assert_eq!(provision.source_selection(), Some(source));
    assert_eq!(source.source_bytes(), source_bytes.len() as u64);
    source.check_source(&source_bytes).unwrap();

    // No source retains the existing source-less M1 Ready scope and StartupData shape.
    assert_eq!(base.source_selection(), None);
    assert_eq!(
        shared::system_boot::m1_assembler_ready_contract_digest(base),
        shared::system_boot::m1_system_assembler_ready_contract_digest(raw)
    );
    let no_source_startup = crate::boot_root::encode_assembler_boot_provisioning_with_source(
        shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog(),
        None,
        None,
        &[],
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        shared::startup_abi::StartupDataView::parse(&no_source_startup)
            .unwrap()
            .assembler_boot_provisioning()
            .unwrap()
            .source_selection(),
        None
    );
}

#[test]
fn m1_system_assembler_source_profile_elf_and_machine_context_must_match() {
    use shared::boot_policy::M1AssemblerRootBuildProfile;
    use shared::raw_store::RawStoreDomainId;

    let raw = m1_assembler_profile();
    let base = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    let (source_bytes, source) = checked_source_for_raw_domain(base.raw_binding().domain.raw());
    let profile = profile_with_source(base, source);
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0xa2; 32]);

    let mut changed_target = source.action();
    changed_target.source_object_id[0] ^= 1;
    let mut variants = vec![
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            changed_target,
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes() + 1,
            source.action(),
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            shared::native_action::NativeActionReference {
                name: "other-action",
                ..source.action()
            },
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            source.action(),
            shared::startup_abi::EntryContractId::new([0x71; 16]).unwrap(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            shared::resource_policy::ResourceLimits {
                handle_entries: source.limits().handle_entries - 1,
                ..source.limits()
            },
        ),
    ];
    let owner = source.owner_policy();
    let mut owner_variants = vec![
        shared::workspace_policy::WorkspacePolicy {
            isolation: shared::workspace_policy::WorkspaceIsolation::TrustedSandbox,
            ..owner
        },
        shared::workspace_policy::WorkspacePolicy {
            assembler_deployment: "another-assembler",
            ..owner
        },
    ];
    for index in 0..11 {
        let mut limits = owner.limits;
        match index {
            0 => limits.period_ns += 1,
            1 => limits.cpu_time_ns += 1,
            2 => limits.io_bytes += 1,
            3 => limits.virtual_pages += 1,
            4 => limits.preserve_pages += 1,
            5 => limits.resident_pages += 1,
            6 => limits.io_queue_entries += 1,
            7 => limits.processes += 1,
            8 => limits.threads += 1,
            9 => limits.handle_entries += 1,
            10 => limits.inbound_invocations += 1,
            _ => unreachable!(),
        }
        owner_variants.push(shared::workspace_policy::WorkspacePolicy { limits, ..owner });
    }
    for owner in owner_variants {
        let variant = shared::boot_native_source::BootNativeSourceSelection::new(
            owner,
            source.workspace_generation(),
            source.domain(),
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            shared::resource_policy::ResourceLimits {
                period_ns: owner.limits.period_ns,
                ..source.limits()
            },
            source.complete_selection_id(),
        )
        .unwrap();
        let changed_profile = profile_with_source(base, variant);
        assert_ne!(
            shared::system_boot::m1_assembler_ready_contract_digest(changed_profile),
            shared::system_boot::m1_assembler_ready_contract_digest(profile)
        );
        let startup = crate::boot_root::encode_assembler_boot_provisioning_with_source(
            shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
            catalog(),
            Some(variant),
            None,
            &[],
            &crate::boot_root::encode_provenance_trust_preimage(
                crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
                &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            shared::startup_abi::StartupDataView::parse(&startup)
                .unwrap()
                .assembler_boot_provisioning()
                .unwrap()
                .source_selection(),
            Some(variant)
        );
        variants.push(variant);
    }
    for variant in variants {
        let changed_profile = profile_with_source(base, variant);
        assert!(build_m1_assembler_root_artifact(
            &elf,
            m1_assembler_policy(),
            provenance(&key),
            catalog(),
            &keys(&key),
            changed_profile,
            &[],
            None
        )
        .is_err());
    }

    let changed_raw = m1_assembler_profile_with_rows(raw.raw_store().bindings(), 84);
    let changed_profile = profile_with_source(
        M1AssemblerRootBuildProfile::new(changed_raw, true, 41).unwrap(),
        source,
    );
    assert!(build_m1_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        changed_profile,
        &[],
        None
    )
    .is_err());

    for (workspace, generation) in [(2, 1), (1, 2)] {
        let mismatch = source_variant(
            source,
            source.domain().raw(),
            workspace,
            generation,
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            source.limits(),
        );
        let mismatch_profile = profile_with_source(base, mismatch);
        assert!(matches!(
            build_m1_assembler_root_artifact(
                &elf,
                m1_assembler_policy(),
                provenance(&key),
                catalog(),
                &keys(&key),
                mismatch_profile,
                &[],
                None
            ),
            Err(AssemblerRootBuildError::InvalidPolicy)
        ));
    }

    let wrong_domain = source_variant(
        source,
        4,
        source.workspace(),
        source.workspace_generation(),
        source.source_bytes(),
        source.action(),
        source.entry_contract(),
        source.limits(),
    );
    assert!(base.with_source(wrong_domain).is_none());
    assert!(normal_assembler_profile()
        .with_source(source_variant(
            source,
            normal_assembler_profile().raw_binding().domain.raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            source.limits(),
        ))
        .is_none());
    assert!(matches!(
        shared::boot_native_source::BootNativeSourceSelection::new(
            source.owner_policy(),
            source.workspace_generation(),
            RawStoreDomainId::new(source.domain().raw()).unwrap(),
            source.source_bytes(),
            shared::native_action::NativeActionReference {
                realm: shared::native_action::DeploymentRealm::User(11),
                ..source.action()
            },
            source.entry_contract(),
            source.limits(),
            source.complete_selection_id(),
        ),
        Err(shared::boot_native_source::Error::Action)
    ));
    assert!(source.check_source(&source_bytes).is_ok());
}

#[test]
fn m1_system_source_fields_bind_ready_digest_and_preflight_full_source_ceiling() {
    use shared::boot_policy::M1AssemblerRootBuildProfile;
    use shared::raw_store::RawStoreDomainId;
    use shared::resource_policy::MemoryPageLimits;
    use shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID;

    let raw = m1_assembler_profile();
    let base = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    let (_, source) = checked_source_for_raw_domain(base.raw_binding().domain.raw());
    let profile = profile_with_source(base, source);
    let ready = shared::system_boot::m1_assembler_ready_contract_digest(profile);
    let mut action_target = source.action();
    action_target.source_object_id[0] ^= 1;
    let mut alternate_limits = [source.limits(); 11];
    alternate_limits[0].period_ns += 1;
    alternate_limits[1].cpu_time_ns += 1;
    alternate_limits[2].io_bytes += 1;
    alternate_limits[3].virtual_pages += 1;
    alternate_limits[4].preserve_pages += 1;
    alternate_limits[5].resident_pages += 1;
    alternate_limits[6].io_queue_entries += 1;
    alternate_limits[7].processes += 1;
    alternate_limits[8].threads += 1;
    alternate_limits[9].handle_entries += 1;
    alternate_limits[10].inbound_invocations += 1;
    let mut alternate_entry = source.entry_contract().bytes();
    alternate_entry[0] ^= 1;
    let mut alternate_action = source.action();
    alternate_action.name = "different";
    let mut workspace_rows = raw.raw_store().bindings();
    workspace_rows[3].domain = RawStoreDomainId::new(21).unwrap();
    let changed_domain_raw = m1_assembler_profile_with_rows(workspace_rows, 83);
    let changed_domain_base =
        M1AssemblerRootBuildProfile::new(changed_domain_raw, true, 41).unwrap();
    let changed_domain_source = source_variant(
        source,
        21,
        source.workspace(),
        source.workspace_generation(),
        source.source_bytes(),
        source.action(),
        source.entry_contract(),
        source.limits(),
    );
    let changed_domain_profile = profile_with_source(changed_domain_base, changed_domain_source);

    let mut variants = vec![
        source_variant(
            source,
            source.domain().raw(),
            2,
            source.workspace_generation(),
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            2,
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes() + 1,
            source.action(),
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            action_target,
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            alternate_action,
            source.entry_contract(),
            source.limits(),
        ),
        source_variant(
            source,
            source.domain().raw(),
            source.workspace(),
            source.workspace_generation(),
            source.source_bytes(),
            source.action(),
            shared::startup_abi::EntryContractId::new(alternate_entry).unwrap(),
            source.limits(),
        ),
    ];
    for limits in alternate_limits {
        let variant = shared::boot_native_source::BootNativeSourceSelection::new(
            source.owner_policy(),
            source.workspace_generation(),
            source.domain(),
            source.source_bytes(),
            source.action(),
            source.entry_contract(),
            limits,
            source.complete_selection_id(),
        );
        if limits.fits_within(source.owner_policy().limits) {
            variants.push(variant.unwrap());
        } else {
            assert_eq!(variant, Err(shared::boot_native_source::Error::Resources));
        }
    }
    for variant in variants {
        assert_ne!(
            shared::system_boot::m1_assembler_ready_contract_digest(profile_with_source(
                base, variant
            )),
            ready
        );
    }
    assert_ne!(
        shared::system_boot::m1_assembler_ready_contract_digest(changed_domain_profile),
        ready
    );

    // This synthetic maximum-size selector exercises the declared read ceiling for accounting;
    // exact content identity is covered using the actual checked fixture above.
    let full_source = source_variant(
        source,
        source.domain().raw(),
        source.workspace(),
        source.workspace_generation(),
        shared::boot_native_source::MAX_SOURCE_BYTES as u64,
        source.action(),
        source.entry_contract(),
        source.limits(),
    );
    let no_source_data = crate::boot_root::encode_assembler_boot_provisioning_with_source(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog(),
        None,
        None,
        &[],
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    )
    .unwrap();
    let full_source_data = crate::boot_root::encode_assembler_boot_provisioning_with_source(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog(),
        Some(full_source),
        None,
        &[],
        &crate::boot_root::encode_provenance_trust_preimage(
            crate::qemu_virt_m1_c3::PROVENANCE_TRUST_POLICY_EPOCH,
            &crate::qemu_virt_m1_c3::TRUSTED_PROVENANCE_KEYS,
        )
        .unwrap(),
    )
    .unwrap();
    let zero = MemoryPageLimits {
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
    };
    let no_source = crate::m1_boot_source::minimum_startup_memory_usage(
        true,
        shared::boot_policy::M1BootEntryRole::Assembler,
        zero,
        shared::startup_abi::StartupDataView::parse(&no_source_data).unwrap(),
    )
    .unwrap();
    let full = crate::m1_boot_source::minimum_startup_memory_usage(
        true,
        shared::boot_policy::M1BootEntryRole::Assembler,
        zero,
        shared::startup_abi::StartupDataView::parse(&full_source_data).unwrap(),
    )
    .unwrap();
    assert_eq!(
        (
            no_source.virtual_pages,
            no_source.preserve_pages,
            no_source.resident_pages,
        ),
        (40, 40, 40)
    );
    assert_eq!(
        (full.virtual_pages, full.preserve_pages, full.resident_pages),
        (512, 512, 512)
    );
}

#[test]
fn m1_normal_assembler_terminal_window_is_a_distinct_one_page_mapping() {
    let mut rows = m1_assembler_profile().raw_store().bindings();
    rows[5].operation_mask = shared::raw_store_service::raw_store_boot_operation_mask(
        &shared::system_boot::ASSEMBLER_RAW_OPERATIONS,
    )
    .unwrap();
    let raw = m1_assembler_profile_with_rows(rows, 83);
    let profile = shared::boot_policy::M1AssemblerRootBuildProfile::new(raw, false, 53).unwrap();
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let startup = crate::boot_root::encode_assembler_boot_provisioning_with_source(
        shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        catalog(),
        None,
        None,
        &[],
        &crate::boot_root::encode_provenance_trust_preimage(
            1,
            &keys(&SigningKey::from_bytes(&[0x97; 32])),
        )
        .unwrap(),
    )
    .unwrap();
    let artifact = crate::root_elf::build_assembler_root_elf_artifact(
        &elf,
        crate::root_elf::AssemblerRootElfBuildPolicy {
            root_image_bytes_object: 15,
            stack_bytes: 64 * 1024,
            package_revision_digest: [0xA7; 32],
            entry_contract: shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID,
        },
        &startup,
        Some(profile),
    )
    .unwrap();
    assert_eq!(artifact.assembler_mapping_indices, Some([2, 3]));
    assert_eq!(artifact.assembler_ordinary_mapping_index, Some(4));
    assert_eq!(artifact.assembler_terminal_mapping_index, Some(5));
    let plan = RootImagePlanView::parse(&artifact.plan).unwrap();
    assert!(plan.boot_resident_window_mapping_matches(
        4,
        shared::system_boot::ASSEMBLER_ORDINARY_PAGE_COUNT
    ));
    assert!(plan.boot_resident_window_mapping_matches(5, 1));
    assert_eq!(plan.mapping(4).unwrap().memory_bytes, 2 * ROOT_PAGE_BYTES);
    assert_eq!(plan.mapping(5).unwrap().memory_bytes, ROOT_PAGE_BYTES);
}

#[test]
fn m1_normal_assembler_binds_local_role_raw_domain_and_peer_windows() {
    use shared::boot_policy::{
        M1AssemblerRootBuildProfile, M1RawStoreCaller, MachineHandlePublicationProfile,
    };
    use shared::boot_root::{BootExecutionContextPlan, BootHandleSourceKind, NO_ROOT_INDEX};
    let profile = normal_assembler_profile();
    let raw = profile.raw_store_profile();
    assert!(raw
        .boot_binding(M1RawStoreCaller::NormalAssembler)
        .is_none());
    assert_eq!(profile.root_role_id(), 53);
    assert_eq!(
        profile.raw_binding().caller,
        M1RawStoreCaller::NormalAssembler
    );
    assert_eq!(profile.raw_binding().domain.raw(), 30);
    assert_eq!(profile.raw_binding().operation_mask, 511);
    // A canonical but insufficient row cannot become this preparation input.
    assert!(M1AssemblerRootBuildProfile::new(m1_assembler_profile(), false, 53).is_none());
    assert!(M1AssemblerRootBuildProfile::new(raw, false, 0).is_none());
    assert!(M1AssemblerRootBuildProfile::new(raw, true, 53).is_none());
    // Roles are local to a VM: an equal numeric SYSTEM/NORMAL role is legal.
    assert!(M1AssemblerRootBuildProfile::new(raw, false, 41).is_some());
    let source = crate::c3_profile::emit_m1_assembler_root_source(profile).unwrap();
    assert!(source.contains("raw_store::PROFILE, false, 53"));
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_NORMAL_ASSEMBLER_PROFILE_RS_OUTPUT") {
        std::fs::write(path, &source).unwrap();
    }
    let system = M1AssemblerRootBuildProfile::new(raw, true, 41).unwrap();
    if let Some(path) = std::env::var_os("SCRIPTOS_M1_PAIRED_SYSTEM_ASSEMBLER_PROFILE_RS_OUTPUT") {
        std::fs::write(
            path,
            crate::c3_profile::emit_m1_assembler_root_source(system).unwrap(),
        )
        .unwrap();
    }
    assert_ne!(
        source,
        crate::c3_profile::emit_m1_assembler_root_source(system).unwrap()
    );
    assert_ne!(profile.elf_metadata(), system.elf_metadata());
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x97; 32]);
    let artifact = build_m1_assembler_root_artifact(
        &elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        None,
    )
    .unwrap();
    let machine = artifact.m1_machine_boot_root_profile(profile).unwrap();
    assert_eq!(machine.root_role_id, 53);
    assert_eq!(machine.direct_dependency_mask, 4);
    assert_eq!(
        machine.ready_contract_digest,
        shared::system_boot::m1_assembler_ready_contract_digest(profile)
    );
    assert_ne!(
        machine.ready_contract_digest,
        shared::system_boot::m1_assembler_ready_contract_digest(system)
    );
    let context = BootExecutionContextPlan::parse(artifact.execution_context()).unwrap();
    assert_eq!(
        (context.system_workspace_id, context.workspace_generation),
        (23, 17)
    );
    assert_eq!(
        (
            context.identity_policy_revision,
            context.charge_policy_revision
        ),
        (19, 29)
    );
    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    for slot in [2, 3] {
        let intent = handles.intent(slot).unwrap();
        assert_eq!(
            intent.source_kind,
            BootHandleSourceKind::M1SystemEndpointClient
        );
        assert_eq!(intent.source_root_index, NO_ROOT_INDEX);
        let mask = if slot == 2 { 31 } else { 511 };
        assert_eq!(
            machine.initial_handles[slot].publication,
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: mask
            }
        );
        assert_eq!(
            shared::boot_policy::m1_system_endpoint_import_operations(false, 3, intent, mask),
            Some(mask)
        );
        assert!(
            shared::boot_policy::m1_system_endpoint_import_operations(true, 8, intent, mask)
                .is_none()
        );
    }
    let mm = handles.intent(4).unwrap();
    assert_eq!(mm.source_kind, BootHandleSourceKind::EndpointClient);
    assert_eq!(mm.source_root_index, 1);
    assert_eq!(
        mm.interface_revision,
        shared::memory_service::C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION
    );
    assert_eq!(
        handles.header().entry_count as usize,
        shared::system_boot::M1_NORMAL_ASSEMBLER_INITIAL_HANDLE_COUNT
    );
    assert!(handles
        .intent_at_slot(shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT)
        .is_err());
    let pm = handles
        .intent_at_slot(shared::system_boot::ASSEMBLER_PM_START_CLIENT_SLOT)
        .unwrap();
    assert_eq!(pm.source_kind, BootHandleSourceKind::EndpointClient);
    assert_eq!(pm.source_root_index, 0);
    assert_eq!(pm.interface_id, shared::process_service::INTERFACE_ID);
    assert_eq!(
        machine.initial_handles[5].publication,
        MachineHandlePublicationProfile::None
    );
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    assert_eq!(plan.header().root_image_bytes_object, 15);
    for (bulk, slot, pages) in [
        (machine.bulk_buffer_windows[0], 2, 2),
        (machine.bulk_buffer_windows[1], 3, 1),
    ] {
        assert_eq!(bulk.endpoint_client_slot, slot);
        assert_eq!(bulk.page_count, pages);
        let mapping = plan.mapping(bulk.owner_mapping_index as usize).unwrap();
        assert_eq!(mapping.memory_bytes, pages as u64 * ROOT_PAGE_BYTES);
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.security_class, MemorySecurityClass::Ordinary);
    }
    assert!(artifact.machine_boot_root_profile().is_err());
    assert!(artifact.m1_system_machine_boot_root_profile(raw).is_err());
    assert!(artifact.m1_machine_boot_root_profile(system).is_err());
}

#[test]
fn m1_normal_assembler_rejects_cross_side_import_and_metadata_drift() {
    use shared::boot_policy::{M1AssemblerRootBuildProfile, MachineHandlePublicationProfile};
    use shared::boot_root::{BootHandleSourceKind, NO_ROOT_INDEX};
    let profile = normal_assembler_profile();
    let elf = m1_workspace_assembler_fixture_elf(profile);
    let key = SigningKey::from_bytes(&[0x98; 32]);
    let artifact = build_m1_assembler_root_artifact(
        &elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        None,
    )
    .unwrap();
    let system = M1AssemblerRootBuildProfile::new(profile.raw_store_profile(), true, 41).unwrap();
    assert!(build_m1_assembler_root_artifact(
        &elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        None
    )
    .is_err());
    assert!(build_m1_assembler_root_artifact(
        &elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        system,
        &[],
        None
    )
    .is_err());
    let other_role =
        M1AssemblerRootBuildProfile::new(profile.raw_store_profile(), false, 54).unwrap();
    assert!(build_m1_assembler_root_artifact(
        &elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        other_role,
        &[],
        None
    )
    .is_err());
    let mut rows = profile.raw_store_profile().raw_store().bindings();
    rows[5].domain = shared::raw_store::RawStoreDomainId::new(31).unwrap();
    let other_domain =
        M1AssemblerRootBuildProfile::new(m1_assembler_profile_with_rows(rows, 83), false, 53)
            .unwrap();
    assert_ne!(
        shared::system_boot::m1_assembler_ready_contract_digest(profile),
        shared::system_boot::m1_assembler_ready_contract_digest(other_domain)
    );
    assert!(build_m1_assembler_root_artifact(
        &elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        other_domain,
        &[],
        None
    )
    .is_err());
    for offset in [0, 8, 16, 24, 223] {
        let mut changed = elf.clone();
        changed[M1_ASSEMBLER_METADATA_OFFSET + offset] ^= 1;
        assert!(build_m1_assembler_root_artifact(
            &changed,
            normal_assembler_policy(),
            provenance(&key),
            catalog(),
            &keys(&key),
            profile,
            &[],
            None
        )
        .is_err());
    }
    let mut old_symbol = elf.clone();
    let name = b"__scriptos_m1_assembler_build_profile";
    let position = old_symbol
        .windows(name.len())
        .position(|bytes| bytes == name)
        .unwrap();
    old_symbol[position..position + name.len()]
        .copy_from_slice(b"__scriptos_m1_raw_store_build_profile");
    assert!(build_m1_assembler_root_artifact(
        &old_symbol,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        profile,
        &[],
        None
    )
    .is_err());
    assert!(build_assembler_root_artifact(
        &old_symbol,
        policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
    )
    .is_err());
    for slot in [2, 3] {
        let mut intents = machine::m1_assembler_initial_handle_intents(false).to_vec();
        intents[slot].source_kind = BootHandleSourceKind::EndpointClient;
        intents[slot].source_root_index = if slot == 2 { 3 } else { 2 };
        let mut bad = artifact.clone();
        bad.initial_handle_plan =
            crate::boot_root::encode_initial_handle_plan(ASSEMBLER_GRANT_POLICY_REVISION, &intents)
                .unwrap();
        let digest =
            boot_object_digest(BootObjectKind::InitialHandlePlan, &bad.initial_handle_plan);
        bad.machine_handles =
            machine::assembler_initial_handle_policies(digest, false, None).unwrap();
        assert!(bad.m1_machine_boot_root_profile(profile).is_err());
        assert_ne!(intents[slot].source_root_index, NO_ROOT_INDEX);
    }
    let mut bad = artifact.clone();
    bad.machine_handles[2].publication = MachineHandlePublicationProfile::PeerEndpoint {
        operation_mask: 511,
    };
    assert!(bad.m1_machine_boot_root_profile(profile).is_err());
    let mut bad = artifact.clone();
    bad.bulk_profiles[0].endpoint_client_slot = 3;
    assert!(bad.m1_machine_boot_root_profile(profile).is_err());
    let mut bad = artifact;
    bad.start_after_mask |= 1 << 3;
    assert!(bad.m1_machine_boot_root_profile(profile).is_err());
}

#[test]
#[ignore = "requires actual paired SYSTEM/NORMAL Assembler ELFs"]
fn formal_m1_normal_assembler_elf_reaches_complete_local_artifact() {
    use object::{Object, ObjectSection, ObjectSegment, ObjectSymbol, SegmentFlags};
    let normal = normal_assembler_profile();
    let system =
        shared::boot_policy::M1AssemblerRootBuildProfile::new(normal.raw_store_profile(), true, 41)
            .unwrap();
    let normal_elf = std::fs::read(
        std::env::var_os("SCRIPTOS_M1_NORMAL_ASSEMBLER_ROOT_ELF").expect("NORMAL ELF"),
    )
    .unwrap();
    let system_elf = std::fs::read(
        std::env::var_os("SCRIPTOS_M1_PAIRED_SYSTEM_ASSEMBLER_ROOT_ELF").expect("SYSTEM ELF"),
    )
    .unwrap();
    let key = SigningKey::from_bytes(&[0x99; 32]);
    let normal_artifact = build_m1_assembler_root_artifact(
        &normal_elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        normal,
        &[],
        None,
    )
    .unwrap();
    let system_artifact = build_m1_assembler_root_artifact(
        &system_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        system,
        &[],
        None,
    )
    .unwrap();
    assert!(build_m1_assembler_root_artifact(
        &system_elf,
        normal_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        normal,
        &[],
        None
    )
    .is_err());
    assert!(build_m1_assembler_root_artifact(
        &normal_elf,
        m1_assembler_policy(),
        provenance(&key),
        catalog(),
        &keys(&key),
        system,
        &[],
        None
    )
    .is_err());
    assert_ne!(
        normal_artifact.package_revision_digest(),
        system_artifact.package_revision_digest()
    );
    assert_ne!(
        normal_artifact.ready_contract_digest(),
        system_artifact.ready_contract_digest()
    );
    let output = std::env::var_os("SCRIPTOS_M1_NORMAL_ASSEMBLER_ARTIFACT_OUTPUT")
        .map(std::path::PathBuf::from);
    if let Some(output) = &output {
        std::fs::create_dir_all(output).unwrap();
    }
    for (name, elf, artifact, profile) in [
        ("normal", normal_elf.as_slice(), &normal_artifact, normal),
        ("system", system_elf.as_slice(), &system_artifact, system),
    ] {
        let machine = artifact.m1_machine_boot_root_profile(profile).unwrap();
        let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
        let file = object::File::parse(elf).unwrap();
        let symbols: Vec<_> = file
            .symbols()
            .filter(|symbol| {
                symbol.name_bytes().ok() == Some(b"__scriptos_m1_assembler_build_profile")
            })
            .collect();
        assert_eq!(symbols.len(), 1);
        let symbol = &symbols[0];
        assert_eq!(
            symbol.size(),
            shared::boot_policy::M1AssemblerRootBuildProfile::ELF_METADATA_BYTES as u64
        );
        let section = file
            .section_by_index(symbol.section_index().unwrap())
            .unwrap();
        assert_eq!(section.name_bytes().unwrap(), b".rodata");
        assert_eq!(
            section.data_range(symbol.address(), symbol.size()).unwrap(),
            Some(profile.elf_metadata().as_slice())
        );
        let mut count = 0;
        for segment in file.segments() {
            if let Some(bytes) = segment.data_range(symbol.address(), symbol.size()).unwrap() {
                assert_eq!(bytes, profile.elf_metadata().as_slice());
                assert_eq!(segment.flags(), SegmentFlags::Elf { p_flags: 4 });
                count += 1;
            }
        }
        assert_eq!(count, 1);
        let mapped = (0..plan.header().mapping_count as usize)
            .map(|index| plan.mapping(index).unwrap().memory_bytes)
            .sum::<u64>();
        let facts = format!("name={name}\nrole={}\nworkspace={}\ngeneration={}\nidentity={}\ncharge={}\nobject={}\ndependencies={}\nelf_bytes={}\nplan_bytes={}\nimage_bytes={}\nmapped_bytes={mapped}\nready={:02x?}\npackage={:02x?}\nmetadata={:02x?}\n", machine.root_role_id, machine.system_workspace_id, machine.workspace_generation, machine.identity_policy_revision, machine.charge_policy_revision, plan.header().root_image_bytes_object, machine.direct_dependency_mask, elf.len(), artifact.plan().len(), artifact.image().len(), artifact.ready_contract_digest(), artifact.package_revision_digest(), profile.elf_metadata());
        println!("{facts}");
        if let Some(output) = &output {
            for (part, bytes) in [
                ("plan", artifact.plan()),
                ("image", artifact.image()),
                ("context", artifact.execution_context()),
                ("handles", artifact.initial_handle_plan()),
                (
                    "provenance",
                    artifact.build_provenance_attestation().as_slice(),
                ),
            ] {
                std::fs::write(output.join(format!("{name}-{part}.bin")), bytes).unwrap();
            }
            std::fs::write(output.join(format!("{name}-facts.txt")), facts).unwrap();
        }
    }
}

#[test]
fn m1_approved_normal_source_and_complete_mm_policy_reach_original_root_builder() {
    use shared::{
        boot_policy::M1AssemblerRootBuildProfile, boot_root::BootHandleSourceKind,
        invocation_policy::MAX_INVOCATION_POLICY_RULES_PER_SET,
    };
    let mm = machine::C4_MM_SYSTEM_MEMORY_ENDPOINT_POLICY;
    assert_eq!(mm.rules.len(), MAX_INVOCATION_POLICY_RULES_PER_SET);
    assert!(mm.is_well_formed());
    assert!(machine::PM_START_ENDPOINT_POLICY.is_well_formed());
    assert_eq!(
        mm.rules
            .iter()
            .filter(|r| r.operation.0 == 14)
            .map(|r| r.ordinary_phase)
            .collect::<Vec<_>>(),
        (1..=10).collect::<Vec<_>>()
    );
    let source = machine::m1_normal_native_source_selection();
    let profile = M1AssemblerRootBuildProfile::new(
        machine::m1_raw_store_root_profile(),
        false,
        machine::M1_NORMAL_ROLES[3],
    )
    .unwrap()
    .with_source(source)
    .unwrap();
    let policy = AssemblerRootBuildPolicy {
        system_workspace_id: source.workspace(),
        workspace_generation: source.workspace_generation(),
        ..normal_assembler_policy()
    };
    let key = SigningKey::from_bytes(&[0xa3; 32]);
    let build = |profile| {
        build_m1_assembler_root_artifact(
            &m1_workspace_assembler_fixture_elf(profile),
            policy,
            provenance(&key),
            catalog(),
            &keys(&key),
            profile,
            &[],
            None,
        )
    };
    let artifact = build(profile).unwrap();
    artifact.m1_machine_boot_root_profile(profile).unwrap();
    let plan = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    let raw = plan
        .intent_at_slot(shared::system_boot::ASSEMBLER_NORMAL_SUPPORT_RAW_SLOT)
        .unwrap();
    assert_eq!(
        raw.source_kind,
        BootHandleSourceKind::M1SystemEndpointClient
    );
    let mut grants = source.named_grants().collect::<Vec<_>>();
    let raw_grant = grants
        .iter_mut()
        .find(|grant| grant.source_slot == raw.target_slot)
        .unwrap();
    raw_grant.interface_revision += 1;
    let wrong = profile
        .with_source(source.with_named_grants(&grants).unwrap())
        .unwrap();
    assert_eq!(
        build(wrong).unwrap_err(),
        AssemblerRootBuildError::InvalidHandlePlan
    );
}
