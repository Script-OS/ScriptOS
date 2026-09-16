use super::*;
use crate::root_elf::tests::credential_fixture_elf;
use crate::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};
use ed25519_dalek::SigningKey;
use shared::boot_bundle::{boot_object_digest, BootObjectKind};
use shared::boot_root::{
    BootExecutionContextPlan, InitialHandlePlanView, RootImageMappingKind, RootImagePlanView,
};
use shared::build_provenance::BuildProvenanceView;
use shared::memory_security::MemorySecurityClass;
use shared::system_boot::{CREDENTIAL_GRANT_POLICY_REVISION, CREDENTIAL_INITIAL_HANDLE_COUNT};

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

fn build(policy: CredentialRootBuildPolicy, key: &SigningKey) -> CredentialRootArtifact {
    build_credential_root_artifact(&credential_fixture_elf(), policy, provenance(key)).unwrap()
}

fn policy() -> CredentialRootBuildPolicy {
    CredentialRootBuildPolicy {
        root_image_bytes_object: 39,
        stack_bytes: 512 * 1024,
        system_workspace_id: 1,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    }
}

#[test]
fn credential_objects_bind_the_five_slot_consumer_and_both_classified_windows() {
    use shared::boot_policy::MachineHandlePublicationProfile;
    use shared::boot_root::BootHandleSourceKind;
    let artifact = build(policy(), &SigningKey::from_bytes(&[0x85; 32]));
    let profile = artifact.machine_boot_root_profile().unwrap();
    assert_eq!(profile.root_role_id, 10);
    assert_eq!(
        profile.direct_dependency_mask,
        shared::system_boot::CREDENTIAL_START_AFTER_MASK
    );
    assert!(!profile.pm_genesis && !profile.memory_handoff_recipient);
    assert!(profile.driver_dma_windows.is_empty());
    assert_eq!(profile.entry_contract, CREDENTIAL_ENTRY_CONTRACT_ID);
    assert_eq!(
        profile.ready_contract_digest,
        credential_ready_contract_digest()
    );
    assert_eq!(profile.initial_handle_count, 5);
    assert_eq!(
        profile.grant_policy_revision,
        CREDENTIAL_GRANT_POLICY_REVISION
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
        (BootHandleSourceKind::EndpointClient, 5),
        (BootHandleSourceKind::EndpointClient, 1),
        (BootHandleSourceKind::EndpointClient, 8),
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
        assert_eq!(intent, machine::CREDENTIAL_INITIAL_HANDLE_INTENTS[index]);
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
        CREDENTIAL_INITIAL_HANDLE_COUNT
    );
    assert_eq!(
        profile.initial_handles,
        &machine::credential_initial_handle_policies(profile.initial_handle_plan_digest).unwrap()
    );
    assert_eq!(artifact.mapping_indices(), [2, 3, 4]);
    assert_eq!(
        artifact.bulk_profiles(),
        &machine::credential_bulk_profiles(3, 4).unwrap()
    );
    assert_eq!(profile.bulk_buffer_windows.len(), 2);
    for (i, slot) in [2u32, 4].into_iter().enumerate() {
        let bulk = profile.bulk_buffer_windows[i];
        assert_eq!(bulk.profile_key.raw(), i as u64 + 1);
        assert_eq!(bulk.endpoint_client_slot, slot);
        assert_eq!(bulk.owner_mapping_index, i as u32 + 3);
        assert_eq!(bulk.page_count, 1);
        assert_eq!(
            bulk.mode,
            shared::boot_policy::MachineBulkBufferMode::WriteTransferred
        );
        assert_eq!(bulk.buffer_operation_budget, 1);
        assert_eq!(bulk.buffer_deadline_window_ticks, u64::MAX / 2);
    }
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    for (index, bytes, class) in [
        (2, 96 * 1024, MemorySecurityClass::SystemSecret),
        (3, 4096, MemorySecurityClass::SystemSecret),
        (4, 4096, MemorySecurityClass::Ordinary),
        (
            plan.header().stack_mapping_index,
            policy().stack_bytes,
            MemorySecurityClass::SystemSecret,
        ),
    ] {
        let mapping = plan.mapping(index as usize).unwrap();
        assert_eq!(mapping.security_class, class);
        assert_eq!(mapping.memory_bytes, bytes);
        assert_eq!(mapping.source_bytes, 0);
        assert_eq!(mapping.permissions.bits(), 0b11);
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
    other.stack_bytes = 1024 * 1024;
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
    let c = build_credential_root_artifact(&credential_fixture_elf(), policy(), history).unwrap();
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
    for (index, class) in [
        (2, MemorySecurityClass::Ordinary),
        (3, MemorySecurityClass::Ordinary),
        (4, MemorySecurityClass::SystemSecret),
        (stack, MemorySecurityClass::Ordinary),
    ] {
        let mut bad = artifact.clone();
        bad.plan[mapping_offset(index) + 3] = class.raw();
        // These remain valid generic root plans. The Credential-specific gate must reject them.
        RootImagePlanView::parse(&bad.plan).unwrap();
        assert_eq!(
            bad.machine_boot_root_profile().unwrap_err(),
            CredentialRootBuildError::InvalidMapping
        );
    }
    let mut short_state = artifact.clone();
    let size = mapping_offset(2) + 16;
    short_state.plan[size..size + 8].copy_from_slice(&(92u64 * 1024).to_le_bytes());
    RootImagePlanView::parse(&short_state.plan).unwrap();
    assert_eq!(
        short_state.machine_boot_root_profile().unwrap_err(),
        CredentialRootBuildError::InvalidMapping
    );
    let mut extra_writable = artifact.clone();
    let rodata = mapping_offset(1);
    extra_writable.plan[rodata..rodata + 2]
        .copy_from_slice(&(RootImageMappingKind::PrivateImage as u16).to_le_bytes());
    extra_writable.plan[rodata + 2] = 0b11;
    RootImagePlanView::parse(&extra_writable.plan).unwrap();
    assert_eq!(
        extra_writable.machine_boot_root_profile().unwrap_err(),
        CredentialRootBuildError::InvalidMapping
    );
    for i in 0..2 {
        for field in 0..6 {
            let mut bad = artifact.clone();
            match field {
                0 => bad.bulk_profiles[i].endpoint_client_slot = 3,
                1 => bad.bulk_profiles[i].owner_mapping_index = 2,
                2 => bad.bulk_profiles[i].page_count = 2,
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
    swapped.mapping_indices.swap(1, 2);
    swapped.bulk_profiles = machine::credential_bulk_profiles(4, 3).unwrap();
    assert!(swapped.machine_boot_root_profile().is_err());
    let mut alias = artifact.clone();
    alias.mapping_indices[2] = alias.mapping_indices[1];
    assert!(alias.machine_boot_root_profile().is_err());
    assert!(machine::credential_bulk_profiles(3, 3).is_none());
    assert!(machine::credential_bulk_profiles(
        shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32,
        4
    )
    .is_none());
    assert!(machine::credential_bulk_profiles(
        3,
        shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS as u32
    )
    .is_none());
    assert!(machine::credential_initial_handle_policies([0; 32]).is_none());
}

#[test]
fn invalid_policy_and_inconsistent_original_objects_are_rejected() {
    let key = SigningKey::from_bytes(&[0x88; 32]);
    for field in 0..6 {
        let mut p = policy();
        match field {
            0 => p.stack_bytes = 0,
            1 => p.stack_bytes -= 1,
            2 => p.system_workspace_id = 0,
            3 => p.workspace_generation = 0,
            4 => p.identity_policy_revision = 0,
            _ => p.charge_policy_revision = 0,
        }
        assert_eq!(
            build_credential_root_artifact(&credential_fixture_elf(), p, provenance(&key))
                .unwrap_err(),
            CredentialRootBuildError::InvalidPolicy
        );
    }
    let artifact = build(policy(), &key);
    for field in 0..6 {
        let mut bad = artifact.clone();
        match field {
            0 => bad.plan[12] ^= 1,
            1 => {
                let plan = RootImagePlanView::parse(&bad.plan).unwrap();
                let startup = plan
                    .mapping(plan.header().startup_mapping_index as usize)
                    .unwrap();
                let offset =
                    startup.source_offset as usize + plan.header().startup_data_offset as usize;
                bad.image[offset] ^= 1;
            }
            2 => bad.execution_context[16] ^= 1,
            3 => bad.initial_handle_plan[24] ^= 2,
            4 => bad.build_provenance_attestation[40] ^= 1,
            _ => bad.machine_handles[0].handle_index ^= 1,
        }
        assert!(
            bad.machine_boot_root_profile().is_err(),
            "object field {field}"
        );
    }
}

#[test]
#[ignore = "requires the Native Credential ELF supplied through SCRIPTOS_FORMAL_CREDENTIAL_ELF"]
fn formal_credential_elf_builds_the_complete_original_root_artifact() {
    let path = std::env::var_os("SCRIPTOS_FORMAL_CREDENTIAL_ELF").expect("Credential ELF path");
    assert!(std::path::Path::new(&path).is_absolute());
    let elf = std::fs::read(path).unwrap();
    let artifact = build_credential_root_artifact(
        &elf,
        policy(),
        provenance(&SigningKey::from_bytes(&[0x89; 32])),
    )
    .unwrap();
    let profile = artifact.machine_boot_root_profile().unwrap();
    assert_eq!(profile.bulk_buffer_windows.len(), 2);
    assert_eq!(
        profile.direct_dependency_mask,
        shared::system_boot::CREDENTIAL_START_AFTER_MASK
    );
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    for (position, class) in [
        MemorySecurityClass::SystemSecret,
        MemorySecurityClass::SystemSecret,
        MemorySecurityClass::Ordinary,
    ]
    .into_iter()
    .enumerate()
    {
        let mapping = plan
            .mapping(artifact.mapping_indices()[position] as usize)
            .unwrap();
        assert_eq!(mapping.kind, RootImageMappingKind::ZeroedPrivate);
        assert_eq!(mapping.security_class, class);
        assert_eq!(mapping.source_bytes, 0);
    }
    assert_eq!(
        profile.bulk_buffer_windows[0].endpoint_client_slot,
        shared::system_boot::CREDENTIAL_RAW_CLIENT_SLOT
    );
    assert_eq!(
        profile.bulk_buffer_windows[1].endpoint_client_slot,
        shared::system_boot::CREDENTIAL_IDENTITY_CLIENT_SLOT
    );
    // This signs synthetic build provenance around real ELF bytes; the generation's trusted
    // builder roster and actual compiler environment remain the joint producer's responsibility.
    println!("real Credential ELF: {} bytes; plan: {} bytes; image: {} bytes; mappings: {:?}; package: {:02x?}",
        elf.len(), artifact.plan().len(), artifact.image().len(), artifact.mapping_indices(), artifact.package_revision_digest());
}
