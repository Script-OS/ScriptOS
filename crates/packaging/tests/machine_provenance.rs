//! Complete machine trust input and actual ordinary attestation consumption.
use packaging::{native_profile, qemu_virt_m1_c3};
use shared::build_provenance::{
    provenance_signing_key_id, BuildProvenanceError, TrustedProvenanceKey,
};
use shared::machine_generation::MachineGenerationManifest;
use shared::package_manifest::PackageManifest;

const CONTRACT: &[u8] = include_bytes!("fixtures/native-content/answer.contract");
const ENTRY: &[u8] = include_bytes!("fixtures/native-content/consumer.entry-contract");
const PUBLIC: [u8; 32] = *include_bytes!("fixtures/native-provenance/builder.pub");

macro_rules! sample {
    ($name:literal) => {
        (
            include_bytes!(concat!("fixtures/native-content/", $name, ".manifest")).as_slice(),
            include_bytes!(concat!("fixtures/native-content/", $name, ".elf")).as_slice(),
            include_bytes!(concat!("fixtures/native-provenance/", $name, ".provenance")).as_slice(),
        )
    };
}
const SAMPLES: [(&[u8], &[u8], &[u8]); 6] = [
    sample!("consumer"),
    sample!("provider1"),
    sample!("provider2"),
    sample!("consumer-no-sections"),
    sample!("provider1-no-sections"),
    sample!("provider2-no-sections"),
];

fn trusted() -> TrustedProvenanceKey {
    TrustedProvenanceKey::new(provenance_signing_key_id(PUBLIC), PUBLIC).unwrap()
}

fn machine_with_provenance<'a>(
    epoch: u64,
    keys: &'a [TrustedProvenanceKey],
) -> MachineGenerationManifest<'a, 'static> {
    let base = qemu_virt_m1_c3::manifest();
    MachineGenerationManifest::new(
        base.machine_policy_epoch(),
        base.boot_resource(),
        base.block_resource_digest(),
        base.logical_block_bytes(),
        base.control_pages(),
        base.slots(),
        base.kernel_bootstrap_profile()
            .expect("the canonical machine manifest has a single-kernel placement"),
        base.kernel_device_aperture(),
        base.candidate_attempt_ceiling(),
        base.trusted_keys(),
        epoch,
        keys,
        base.boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile"),
        packaging::qemu_virt_m1_c3::bootstrap_catalog_binding(),
    )
    .unwrap()
}

#[test]
fn actual_native_attestations_consume_the_checked_policy_epoch_and_roster() {
    let keys = [trusted()];
    let machine = machine_with_provenance(1, &keys);
    let policy = machine.provenance_policy();
    assert_ne!(machine.machine_policy_epoch(), policy.epoch());
    // The provenance epoch is independent of the protected-boot epoch.
    assert_eq!(policy.epoch(), 1);
    assert_eq!(policy.keys(), keys);
    for (bytes, elf, attestation) in SAMPLES {
        let manifest = PackageManifest::parse(bytes).unwrap();
        let objects = if manifest.counts()[2] == 0 {
            vec![CONTRACT, elf]
        } else {
            vec![CONTRACT, elf, ENTRY]
        };
        native_profile::check_package(&manifest, &objects).unwrap();
        let expected = manifest.revision_digest();
        let fact = policy.verify(attestation, expected).unwrap();
        assert_eq!(fact.expected_package_revision_digest(), expected);
        assert_eq!(fact.expected_trust_policy_epoch(), 1);
        assert_eq!(fact.signing_key_id(), trusted().key_id());
        assert_eq!(fact.payload().package_revision_digest, expected);
    }
}

#[test]
fn valid_signature_does_not_override_current_policy_or_expected_self() {
    let keys = [trusted()];
    let machine = machine_with_provenance(1, &keys);
    let policy = machine.provenance_policy();
    let (bytes, elf, attestation) = SAMPLES[0];
    let manifest = PackageManifest::parse(bytes).unwrap();
    native_profile::check_package(&manifest, &[CONTRACT, elf, ENTRY]).unwrap();
    let revision = manifest.revision_digest();
    let changed_epoch = machine_with_provenance(2, &keys).provenance_policy();
    assert_eq!(
        changed_epoch.verify(attestation, revision),
        Err(BuildProvenanceError::TrustPolicyEpochMismatch)
    );
    let public = ed25519_dalek::SigningKey::from_bytes(&[42; 32])
        .verifying_key()
        .to_bytes();
    let other = [TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()];
    let changed_roster = machine_with_provenance(1, &other).provenance_policy();
    assert_eq!(
        changed_roster.verify(attestation, revision),
        Err(BuildProvenanceError::UnknownSigningKey)
    );
    let wrong_self = PackageManifest::parse(SAMPLES[1].0)
        .unwrap()
        .revision_digest();
    assert_eq!(
        policy.verify(attestation, wrong_self),
        Err(BuildProvenanceError::PackageRevisionMismatch)
    );
    for offset in [200, 384] {
        let mut tampered = attestation.to_vec();
        tampered[offset] ^= 1;
        assert_eq!(
            policy.verify(&tampered, revision),
            Err(BuildProvenanceError::SignatureMismatch)
        );
    }
    let another = include_bytes!("fixtures/native-provenance/second-consumer.provenance");
    assert_ne!(
        policy
            .verify(another, revision)
            .unwrap()
            .attestation_digest(),
        policy
            .verify(attestation, revision)
            .unwrap()
            .attestation_digest()
    );
}
