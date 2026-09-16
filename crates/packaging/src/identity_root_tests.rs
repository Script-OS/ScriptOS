use super::*;
use crate::root_elf::tests::identity_fixture_elf;
use crate::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};
use ed25519_dalek::SigningKey;
use shared::boot_bundle::{boot_object_digest, BootObjectKind};
use shared::boot_root::{BootExecutionContextPlan, InitialHandlePlanView, RootImagePlanView};
use shared::build_provenance::BuildProvenanceView;
use shared::system_boot::{IDENTITY_GRANT_POLICY_REVISION, IDENTITY_INITIAL_HANDLE_COUNT};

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

fn build(policy: IdentityRootBuildPolicy, key: &SigningKey) -> IdentityRootArtifact {
    build_identity_root_artifact(&identity_fixture_elf(), policy, provenance(key)).unwrap()
}

fn policy() -> IdentityRootBuildPolicy {
    IdentityRootBuildPolicy {
        root_image_bytes_object: 35,
        stack_bytes: 256 * 1024,
        system_workspace_id: 1,
        workspace_generation: 1,
        identity_policy_revision: 1,
        charge_policy_revision: 1,
    }
}

#[test]
fn identity_artifact_rechecks_four_object_digests_and_exact_machine_shape() {
    let key = SigningKey::from_bytes(&[0x80; 32]);
    let artifact = build(policy(), &key);
    let profile = artifact.machine_boot_root_profile().unwrap();
    assert_eq!(profile.initial_handles.len(), IDENTITY_INITIAL_HANDLE_COUNT);
    assert_eq!(profile.bulk_buffer_windows.len(), 1);
    assert_eq!(profile.root_role_id, 9);
    assert_eq!(
        profile.direct_dependency_mask,
        shared::system_boot::IDENTITY_START_AFTER_MASK
    );
    assert_eq!(profile.entry_contract, IDENTITY_ENTRY_CONTRACT_ID);
    assert_eq!(
        profile.ready_contract_digest,
        identity_ready_contract_digest()
    );
    let handles = InitialHandlePlanView::parse(artifact.initial_handle_plan()).unwrap();
    for (index, expected) in machine::IDENTITY_INITIAL_HANDLE_INTENTS.iter().enumerate() {
        assert_eq!(handles.intent(index).unwrap(), *expected);
    }
    assert_eq!(
        profile.initial_handles,
        &machine::identity_initial_handle_policies(profile.initial_handle_plan_digest).unwrap()
    );
    let bulk = profile.bulk_buffer_windows[0];
    assert_eq!(bulk, machine::identity_raw_bulk_profile(2).unwrap());
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let raw = plan.mapping(artifact.raw_mapping_index() as usize).unwrap();
    assert_eq!(raw.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(raw.memory_bytes, ROOT_PAGE_BYTES);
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
        IDENTITY_GRANT_POLICY_REVISION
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
fn malformed_policy_and_inconsistent_artifact_facts_are_rejected() {
    let key = SigningKey::from_bytes(&[0x82; 32]);
    let mut bad = policy();
    bad.stack_bytes = 255 * 1024;
    assert_eq!(
        build_identity_root_artifact(&identity_fixture_elf(), bad, provenance(&key)).unwrap_err(),
        IdentityRootBuildError::InvalidPolicy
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
        + security.raw_mapping_index as usize * shared::boot_root::ROOT_IMAGE_MAPPING_BYTES
        + 3;
    security.plan[offset] = MemorySecurityClass::SystemSecret.raw();
    assert!(security.machine_boot_root_profile().is_err());
    let mut grants = artifact.clone();
    grants.initial_handle_plan[24] ^= 2;
    assert!(grants.machine_boot_root_profile().is_err());
    let mut bulk = artifact.clone();
    bulk.raw_bulk_profile.page_count ^= 1;
    assert!(bulk.machine_boot_root_profile().is_err());
    let mut machine = artifact.clone();
    machine.machine_handles[0].handle_index ^= 1;
    assert!(machine.machine_boot_root_profile().is_err());
}

#[test]
#[ignore = "requires the formal producer ELF supplied through SCRIPTOS_FORMAL_IDENTITY_ELF"]
fn formal_identity_elf_is_checked_when_explicitly_supplied() {
    let path = std::env::var_os("SCRIPTOS_FORMAL_IDENTITY_ELF").expect("formal identity ELF path");
    let elf = std::fs::read(path).expect("formal identity ELF must remain readable");
    let key = SigningKey::from_bytes(&[0x83; 32]);
    let artifact = build_identity_root_artifact(&elf, policy(), provenance(&key)).unwrap();
    // Real ELF input with a test-only provenance signer/build fixture. This does not attest the
    // real compiler environment or claim acceptance by the generation's trusted key roster.
    let profile = artifact.machine_boot_root_profile().unwrap();
    let plan = RootImagePlanView::parse(artifact.plan()).unwrap();
    let raw = plan.mapping(artifact.raw_mapping_index() as usize).unwrap();
    assert_eq!(raw.kind, RootImageMappingKind::ZeroedPrivate);
    assert_eq!(raw.memory_bytes, ROOT_PAGE_BYTES);
    assert_eq!(raw.source_bytes, 0);
    assert_eq!(raw.security_class, MemorySecurityClass::Ordinary);
    assert_eq!(
        profile.bulk_buffer_windows[0].owner_mapping_index,
        artifact.raw_mapping_index()
    );
    assert_eq!(
        profile.bulk_buffer_windows[0].endpoint_client_slot,
        shared::system_boot::IDENTITY_RAW_CLIENT_SLOT
    );
    println!("real Identity ELF: {} bytes; plan: {} bytes; image: {} bytes; raw mapping: {}; package: {:02x?}",
        elf.len(), artifact.plan().len(), artifact.image().len(), artifact.raw_mapping_index(), artifact.package_revision_digest());
}
