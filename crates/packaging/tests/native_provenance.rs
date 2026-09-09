use ed25519_dalek::{Signer, SigningKey};
use packaging::native_elf::{verify_package_provenance, Error as ContentError, ProvenanceError};
use shared::build_provenance::*;
use shared::package_manifest::{self as manifest, PackageManifest};
macro_rules! content {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/native-content/", $name)).as_slice()
    };
}
macro_rules! evidence {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/native-provenance/", $name)).as_slice()
    };
}
const CONTRACT: &[u8] = content!("answer.contract");
const ENTRY: &[u8] = content!("consumer.entry-contract");
const ELF: &[u8] = content!("consumer.elf");
const MANIFEST: &[u8] = content!("consumer.manifest");
const ATTESTATION: &[u8] = evidence!("consumer.provenance");
fn trusted() -> TrustedProvenanceKey {
    let public: [u8; 32] = evidence!("builder.pub").try_into().unwrap();
    // Explicit test policy input, never read from the attestation itself.
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()
}
fn input(label: &[u8], bytes: &[u8]) -> [u8; 32] {
    let mut preimage = b"ScriptOS Build Provenance Input v1\0".to_vec();
    preimage.extend_from_slice(&(label.len() as u64).to_le_bytes());
    preimage.extend_from_slice(label);
    preimage.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    preimage.extend_from_slice(bytes);
    *blake3::hash(&preimage).as_bytes()
}
#[test]
fn actual_build_records_bind_six_self_revisions_and_preserve_one_to_many_provenance() {
    for (elf, manifest, attestation) in [
        (ELF, MANIFEST, ATTESTATION),
        (
            content!("consumer-no-sections.elf"),
            content!("consumer-no-sections.manifest"),
            evidence!("consumer-no-sections.provenance"),
        ),
        (
            content!("provider1.elf"),
            content!("provider1.manifest"),
            evidence!("provider1.provenance"),
        ),
        (
            content!("provider1-no-sections.elf"),
            content!("provider1-no-sections.manifest"),
            evidence!("provider1-no-sections.provenance"),
        ),
        (
            content!("provider2.elf"),
            content!("provider2.manifest"),
            evidence!("provider2.provenance"),
        ),
        (
            content!("provider2-no-sections.elf"),
            content!("provider2-no-sections.manifest"),
            evidence!("provider2-no-sections.provenance"),
        ),
    ] {
        let manifest = PackageManifest::parse(manifest).unwrap();
        let objects = if manifest.counts()[2] == 0 {
            vec![CONTRACT, elf]
        } else {
            vec![CONTRACT, elf, ENTRY]
        };
        let fact =
            verify_package_provenance(&manifest, &objects, attestation, 1, &[trusted()]).unwrap();
        assert_eq!(
            fact.expected_package_revision_digest(),
            manifest.revision_digest()
        );
        let p = fact.payload();
        for (actual, label, record) in [
            (
                p.compiler_identity_digest,
                b"compiler".as_slice(),
                evidence!("compiler.record"),
            ),
            (
                p.target_spec_digest,
                b"target-spec".as_slice(),
                evidence!("target-spec.record"),
            ),
            (
                p.cargo_invocation_digest,
                b"cargo".as_slice(),
                evidence!("cargo.record"),
            ),
            (
                p.codegen_flags_digest,
                b"codegen".as_slice(),
                evidence!("codegen.record"),
            ),
            (
                p.linker_script_digest,
                b"linker-script".as_slice(),
                evidence!("linker-script.record"),
            ),
        ] {
            assert_eq!(actual, input(label, record));
        }
        for (actual, record) in [
            (
                p.source_revision_digest,
                evidence!("source-revision.record"),
            ),
            (p.source_content_digest, evidence!("source-content.record")),
            (p.build_environment_digest, evidence!("environment.record")),
            (p.builder_identity, evidence!("builder.record")),
        ] {
            assert_eq!(actual, *blake3::hash(record).as_bytes());
        }
    }
    let cargo = std::str::from_utf8(evidence!("cargo.record")).unwrap();
    assert!(cargo.starts_with("ScriptOS Cargo Input v1\nmode=build\n"));
    assert!(cargo.contains("build-std=core,compiler_builtins"));
    assert!(cargo.contains("native-content-consumer"));
    assert!(std::str::from_utf8(evidence!("target-spec.record"))
        .unwrap()
        .contains("\"os\": \"scriptos\""));
    // The signed snapshot index must describe the actual archived source bytes.
    let archive = evidence!("source-content.record");
    let count = u32::from_le_bytes(archive[..4].try_into().unwrap());
    let mut cursor = 4;
    let mut index = String::from("ScriptOS corpus source snapshot v1\n");
    let mut names = Vec::new();
    for _ in 0..count {
        let n = u32::from_le_bytes(archive[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        let name = std::str::from_utf8(&archive[cursor..cursor + n]).unwrap();
        cursor += n;
        let n = u64::from_le_bytes(archive[cursor..cursor + 8].try_into().unwrap()) as usize;
        cursor += 8;
        index.push_str(&format!(
            "{name}: {}\n",
            blake3::hash(&archive[cursor..cursor + n]).to_hex()
        ));
        cursor += n;
        names.push(name);
    }
    assert_eq!(cursor, archive.len());
    assert_eq!(index.as_bytes(), evidence!("source-revision.record"));
    for required in [
        "consumer.S",
        "provider1.S",
        "provider2.S",
        "consumer-abi.bin",
        "provider-abi.bin",
        "consumer-imports.bin",
        "provider-imports.bin",
        "generator.rs",
        "provenance.rs",
        "entry_contract.rs",
        "consumer.entry-contract",
        "answer.map",
        "answer.contract",
        "native-content-consumer.rs",
        "runtime-native-lib.rs",
        "rust-source-inputs.record",
        "rust-target.json",
    ] {
        assert!(names.contains(&required));
    }
    let manifest = PackageManifest::parse(MANIFEST).unwrap();
    let a = verify_package_provenance(
        &manifest,
        &[CONTRACT, ELF, ENTRY],
        ATTESTATION,
        1,
        &[trusted()],
    )
    .unwrap();
    let b = verify_package_provenance(
        &manifest,
        &[CONTRACT, ELF, ENTRY],
        evidence!("second-consumer.provenance"),
        1,
        &[trusted()],
    )
    .unwrap();
    assert_eq!(
        a.payload().package_revision_digest,
        b.payload().package_revision_digest
    );
    assert_eq!(
        a.payload().source_content_digest,
        b.payload().source_content_digest
    );
    assert_ne!(a.attestation_digest(), b.attestation_digest());
    assert_eq!(
        b.payload().build_environment_digest,
        *blake3::hash(evidence!("second-environment.record")).as_bytes()
    );
    assert_eq!(
        b.payload().codegen_flags_digest,
        input(b"codegen", evidence!("second-codegen.record"))
    );
    assert_eq!(
        b.payload().cargo_invocation_digest,
        input(b"cargo", evidence!("second-cargo.record"))
    );
}
#[test]
fn current_policy_and_computed_revision_cannot_be_selected_by_attestation() {
    use BuildProvenanceError as E;
    let manifest = PackageManifest::parse(MANIFEST).unwrap();
    let check = |attestation: &[u8], epoch, keys: &[TrustedProvenanceKey]| {
        verify_package_provenance(&manifest, &[CONTRACT, ELF, ENTRY], attestation, epoch, keys)
            .err()
            .unwrap()
    };
    for (epoch, keys, error) in [
        (0, vec![trusted()], E::InvalidTrustRoster),
        (2, vec![trusted()], E::TrustPolicyEpochMismatch),
        (1, vec![], E::InvalidTrustRoster),
        (1, vec![trusted(); 2], E::InvalidTrustRoster),
        (1, vec![trusted(); 9], E::InvalidTrustRoster),
    ] {
        assert_eq!(
            check(ATTESTATION, epoch, &keys),
            ProvenanceError::Attestation(error)
        );
    }
    let other = SigningKey::from_bytes(&[41; 32]).verifying_key().to_bytes();
    let other = TrustedProvenanceKey::new(provenance_signing_key_id(other), other).unwrap();
    assert_eq!(
        check(ATTESTATION, 1, &[other]),
        ProvenanceError::Attestation(E::UnknownSigningKey)
    );
    assert_eq!(
        check(evidence!("provider1.provenance"), 1, &[trusted()]),
        ProvenanceError::Attestation(E::PackageRevisionMismatch)
    );
    for offset in [56, 88, 120, 152, 184, 216, 248, 280, 312, 384, 447] {
        let mut bad = ATTESTATION.to_vec();
        bad[offset] ^= 1;
        assert_eq!(
            check(&bad, 1, &[trusted()]),
            ProvenanceError::Attestation(E::SignatureMismatch)
        );
    }
    // A different canonical self version leaves raw objects valid but requires
    // a new signature over that new ordinary revision.
    let mut changed = MANIFEST.to_vec();
    changed[56..60].copy_from_slice(&7u32.to_le_bytes());
    let changed = PackageManifest::parse(&changed).unwrap();
    assert_eq!(
        verify_package_provenance(
            &changed,
            &[CONTRACT, ELF, ENTRY],
            ATTESTATION,
            1,
            &[trusted()]
        )
        .err(),
        Some(ProvenanceError::Attestation(E::PackageRevisionMismatch))
    );
}
fn synthetic_signature(payload: BuildProvenancePayload) -> ([u8; 512], TrustedProvenanceKey) {
    // Deliberately synthetic signatures for adversarial boundary cases only.
    let key = SigningKey::from_bytes(&[42; 32]);
    let public = key.verifying_key().to_bytes();
    let id = provenance_signing_key_id(public);
    let prefix = encode_build_provenance_signed_prefix(payload, id).unwrap();
    (
        encode_build_provenance_attestation(prefix, key.sign(&prefix).to_bytes()).unwrap(),
        TrustedProvenanceKey::new(id, public).unwrap(),
    )
}
#[test]
fn valid_signatures_cannot_bypass_self_checks_or_revision_namespace() {
    let original = PackageManifest::parse(MANIFEST).unwrap();
    let mut payload = BuildProvenanceView::parse(ATTESTATION).unwrap().payload();
    let mut raw = ELF.to_vec();
    raw[7] = 3; // Unsupported OSABI, even if honestly rehashed/signed.
    let mut m = MANIFEST.to_vec();
    let hash = manifest::object_hash(&raw);
    let at = manifest::HEADER_BYTES + manifest::RECORD_BYTES[0] + 16;
    m[at..at + 32].copy_from_slice(&hash);
    let m = PackageManifest::parse(&m).unwrap();
    payload.package_revision_digest = m.revision_digest();
    let (signed, key) = synthetic_signature(payload);
    verify_build_provenance_attestation(&signed, m.revision_digest(), 1, &[key]).unwrap();
    assert_eq!(
        verify_package_provenance(&m, &[CONTRACT, &raw, ENTRY], &signed, 1, &[key]).err(),
        Some(ProvenanceError::Contents(ContentError::UnsupportedHeader))
    );
    // An externally supplied root-domain identity is not an ordinary revision.
    // This is a namespace-negative signature, not a claimed valid C3 artifact.
    let mut root_preimage = b"ScriptOS SYSTEM Root PackageRevision v2\0".to_vec();
    root_preimage.extend_from_slice(ELF);
    payload.package_revision_digest = *blake3::hash(&root_preimage).as_bytes();
    let (signed, key) = synthetic_signature(payload);
    assert_eq!(
        verify_package_provenance(&original, &[CONTRACT, ELF, ENTRY], &signed, 1, &[key]).err(),
        Some(ProvenanceError::Attestation(
            BuildProvenanceError::PackageRevisionMismatch
        ))
    );
    assert_eq!(
        verify_package_provenance(
            &original,
            &[CONTRACT, ELF, ELF],
            ATTESTATION,
            1,
            &[trusted()]
        )
        .err(),
        Some(ProvenanceError::Contents(ContentError::ObjectContent))
    );
}

#[test]
fn full_entry_description_is_package_content_and_signatures_cannot_replace_validation() {
    let original = PackageManifest::parse(MANIFEST).unwrap();
    let entry = original.entry(0).unwrap();
    assert_eq!(entry.contract_object, 2);
    let original_id = entry.contract;
    for malformed in [false, true] {
        let mut description = ENTRY.to_vec();
        if malformed {
            description[43] = 1; // EntryContract header reserved byte.
        } else {
            // Same ID, different declared Namespace slot: valid structure, different self.
            description[128..132].copy_from_slice(&2u32.to_le_bytes());
        }
        assert_ne!(description, ENTRY);
        let mut bytes = MANIFEST.to_vec();
        let at =
            manifest::HEADER_BYTES + entry.contract_object as usize * manifest::RECORD_BYTES[0];
        bytes[at + 16..at + 48].copy_from_slice(&manifest::object_hash(&description));
        let changed = PackageManifest::parse(&bytes).unwrap();
        assert_eq!(changed.entry(0).unwrap().contract, original_id);
        assert_ne!(changed.revision_digest(), original.revision_digest());
        let mut payload = BuildProvenanceView::parse(ATTESTATION).unwrap().payload();
        payload.package_revision_digest = changed.revision_digest();
        let (signed, key) = synthetic_signature(payload);
        verify_build_provenance_attestation(&signed, changed.revision_digest(), 1, &[key]).unwrap();
        let objects = [CONTRACT, ELF, description.as_slice()];
        let result = verify_package_provenance(&changed, &objects, &signed, 1, &[key]);
        if malformed {
            assert_eq!(
                result.err(),
                Some(ProvenanceError::Contents(ContentError::ObjectContent))
            );
            assert!(packaging::native_profile::check_package(&changed, &objects).is_err());
        } else {
            result.unwrap();
            packaging::native_profile::check_package(&changed, &objects).unwrap();
            assert_eq!(
                verify_package_provenance(&changed, &objects, ATTESTATION, 1, &[trusted()]).err(),
                Some(ProvenanceError::Attestation(
                    BuildProvenanceError::PackageRevisionMismatch
                ))
            );
        }
    }
}
