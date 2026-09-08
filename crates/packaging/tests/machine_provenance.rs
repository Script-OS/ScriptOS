//! Proposed C4 trust input and actual ordinary attestation consumption. This
//! does not claim the frozen C3 manifest has embedded a provenance roster.
use packaging::{native_profile, qemu_virt_m1_c3};
use shared::build_provenance::{
    provenance_signing_key_id, BuildProvenanceError, TrustedProvenanceKey,
};
use shared::package_manifest::PackageManifest;

const CONTRACT: &[u8] = include_bytes!("fixtures/native-content/answer.contract");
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

#[test]
fn actual_native_attestations_consume_the_checked_policy_epoch_and_roster() {
    let machine = qemu_virt_m1_c3::manifest();
    let keys = [trusted()];
    let policy = machine.check_provenance_policy(1, &keys).unwrap();
    // The provenance epoch is independent of the protected-boot epoch.
    assert_eq!(policy.epoch(), 1);
    assert_eq!(policy.keys(), keys);
    for (bytes, elf, attestation) in SAMPLES {
        let manifest = PackageManifest::parse(bytes).unwrap();
        native_profile::check_package(&manifest, &[CONTRACT, elf]).unwrap();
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
    let machine = qemu_virt_m1_c3::manifest();
    let keys = [trusted()];
    let policy = machine.check_provenance_policy(1, &keys).unwrap();
    let (bytes, elf, attestation) = SAMPLES[0];
    let manifest = PackageManifest::parse(bytes).unwrap();
    native_profile::check_package(&manifest, &[CONTRACT, elf]).unwrap();
    let revision = manifest.revision_digest();
    let changed_epoch = machine.check_provenance_policy(2, &keys).unwrap();
    assert_eq!(
        changed_epoch.verify(attestation, revision),
        Err(BuildProvenanceError::TrustPolicyEpochMismatch)
    );
    let public = ed25519_dalek::SigningKey::from_bytes(&[42; 32])
        .verifying_key()
        .to_bytes();
    let other = [TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()];
    let changed_roster = machine.check_provenance_policy(1, &other).unwrap();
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
