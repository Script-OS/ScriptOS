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

fn catalog() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn build(policy: AssemblerRootBuildPolicy, key: &SigningKey) -> AssemblerRootArtifact {
    build_assembler_root_artifact(&assembler_fixture_elf(), policy, provenance(key), catalog())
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
        &machine::assembler_initial_handle_policies(profile.initial_handle_plan_digest).unwrap()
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
        (2, 8192u64),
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
    let c = build_assembler_root_artifact(&assembler_fixture_elf(), policy(), history, catalog())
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
    let b =
        build_assembler_root_artifact(&assembler_fixture_elf(), policy(), provenance(&key), other)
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
        build_assembler_root_artifact(&assembler_fixture_elf(), bad, provenance(&key), catalog(),)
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
        bad.machine_handles = machine::assembler_initial_handle_policies(digest).unwrap();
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
        build_assembler_root_artifact(&elf, policy(), provenance(&key), catalog()).unwrap();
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
