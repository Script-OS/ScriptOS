use std::collections::BTreeMap;

use ed25519_dalek::{Signer, SigningKey};
use packaging::package_record::{check_native_candidate, check_native_record_current, Error};
use packaging::qemu_virt_m1_c3;
use shared::build_provenance::*;
use shared::machine_generation::{MachineGenerationManifest, ProvenanceTrustPolicy};
use shared::package_manifest::{self, PackageManifest};
use shared::package_object_storage::{
    encode_index_page, ReadRequest, RootDescriptor, FRAGMENT_BYTES, IDS_PER_INDEX, INDEX_BYTES,
};
use shared::package_record::{encode, PackageRecord, RecordInput, MAX_BYTES, POLICY_MAX_BYTES};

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
const PROOF: &[u8] = evidence!("consumer.provenance");

fn machine<'a>(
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
fn key(public: [u8; 32]) -> TrustedProvenanceKey {
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()
}
fn fixture_key() -> TrustedProvenanceKey {
    key(evidence!("builder.pub").try_into().unwrap())
}
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS RawStore Object v1\0");
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn original_hash(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS Package Object v1\0");
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
    *h.finalize().as_bytes()
}

// Immutable byte corpus for the storage callback, not a fake durable publication adapter.
#[derive(Default, Clone)]
struct Storage(BTreeMap<[u8; 32], Vec<u8>>);
impl Storage {
    fn insert(&mut self, bytes: &[u8]) -> [u8; 32] {
        let id = raw_id(bytes);
        self.0.insert(id, bytes.to_vec());
        id
    }
    fn map(&mut self, bytes: &[u8]) -> RootDescriptor {
        let fragments: Vec<_> = bytes
            .chunks(FRAGMENT_BYTES as usize)
            .map(|chunk| self.insert(chunk))
            .collect();
        let mut next = [0; 32];
        for (ordinal, ids) in fragments.chunks(IDS_PER_INDEX).enumerate().rev() {
            let mut page = [0; INDEX_BYTES];
            encode_index_page((ordinal * IDS_PER_INDEX) as u64, next, ids, &mut page).unwrap();
            next = self.insert(&page);
        }
        RootDescriptor::new(bytes.len() as u64, original_hash(bytes), next).unwrap()
    }
    fn read(&self, request: ReadRequest) -> Option<(u64, &[u8])> {
        let bytes = self.0.get(&request.object_id)?;
        let start = usize::try_from(request.offset).ok()?;
        Some((
            bytes.len() as u64,
            bytes.get(start..start.checked_add(request.bytes)?)?,
        ))
    }
    fn read_into(&self, request: ReadRequest, output: &mut [u8]) -> Option<(u64, usize)> {
        let (total, bytes) = self.read(request)?;
        if bytes.len() > output.len() {
            return None;
        }
        output[..bytes.len()].copy_from_slice(bytes);
        Some((total, bytes.len()))
    }
}

fn make_record(
    manifest: &[u8],
    objects: &[&[u8]],
    proofs: &[&[u8]],
    policy: ProvenanceTrustPolicy<'_>,
    storage: &mut Storage,
) -> Vec<u8> {
    let maps: Vec<_> = objects.iter().map(|bytes| storage.map(bytes)).collect();
    let provenance = storage.map(&proofs.concat());
    let mut policy_bytes = [0; POLICY_MAX_BYTES];
    let policy_len = policy.write_preimage_component(&mut policy_bytes).unwrap();
    let input = RecordInput {
        manifest,
        objects: &maps,
        policy_component: &policy_bytes[..policy_len],
        attestation_count: proofs.len() as u32,
        provenance,
    };
    let mut output = vec![0xa5; MAX_BYTES + 1];
    let len = encode(&input, &mut output).unwrap();
    assert!(output[len..].iter().all(|byte| *byte == 0xa5));
    output.truncate(len);
    output
}
fn check(
    record: &[u8],
    expected_manifest: &[u8],
    objects: &[&[u8]],
    proofs: &[&[u8]],
    policy: ProvenanceTrustPolicy<'_>,
    storage: &Storage,
) -> Result<(), Error> {
    check_native_candidate(
        &PackageRecord::parse(record).unwrap(),
        PackageManifest::parse(expected_manifest)
            .unwrap()
            .revision_digest(),
        objects,
        proofs,
        policy,
        &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
        |request, output| storage.read_into(request, output),
    )
}
fn check_current(
    record: &[u8],
    expected_manifest: &[u8],
    objects: &[&[u8]],
    proofs: &[&[u8]],
    policy: ProvenanceTrustPolicy<'_>,
    storage: &Storage,
) -> Result<(), Error> {
    check_native_record_current(
        &PackageRecord::parse(record).unwrap(),
        PackageManifest::parse(expected_manifest)
            .unwrap()
            .revision_digest(),
        objects,
        proofs,
        policy,
        &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
        |request, output| storage.read_into(request, output),
    )
}
fn sign(
    signing: &SigningKey,
    mut payload: BuildProvenancePayload,
    revision: [u8; 32],
    sequence: u64,
) -> [u8; BUILD_PROVENANCE_BYTES] {
    payload.package_revision_digest = revision;
    payload.build_environment_digest[..8].copy_from_slice(&sequence.to_le_bytes());
    let prefix = encode_build_provenance_signed_prefix(
        payload,
        provenance_signing_key_id(signing.verifying_key().to_bytes()),
    )
    .unwrap();
    let signature = signing.sign(&prefix).to_bytes();
    encode_build_provenance_attestation(prefix, signature).unwrap()
}

#[test]
fn six_actual_native_records_recheck_every_object_and_signed_proof() {
    let keys = [fixture_key()];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    for (elf, manifest, proof) in [
        (ELF, MANIFEST, PROOF),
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
        let m = PackageManifest::parse(manifest).unwrap();
        let objects = if m.counts()[2] == 0 {
            vec![CONTRACT, elf]
        } else {
            vec![CONTRACT, elf, ENTRY]
        };
        let mut storage = Storage::default();
        let bytes = make_record(manifest, &objects, &[proof], policy, &mut storage);
        check(&bytes, manifest, &objects, &[proof], policy, &storage).unwrap();
        let parsed = PackageRecord::parse(&bytes).unwrap();
        assert_eq!(parsed.manifest_bytes(), manifest);
        assert_eq!(parsed.as_bytes(), bytes);
        assert!(parsed.object_mapping(objects.len()).is_none());
        assert_ne!(raw_id(&bytes), m.revision_digest());
        for mapping in (0..objects.len())
            .map(|i| parsed.object_mapping(i).unwrap())
            .chain([parsed.provenance_mapping()])
        {
            let mut missing = storage.clone();
            assert!(missing.0.remove(&mapping.first_index()).is_some());
            assert_eq!(
                check(&bytes, manifest, &objects, &[proof], policy, &missing),
                Err(Error::Read)
            );
        }
    }
}

#[test]
fn record_full_golden_framing_and_encoder_zero_write() {
    let keys = [fixture_key()];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &[PROOF], policy, &mut storage);
    let mut golden = b"SOSPKR01".to_vec();
    golden.extend(1u16.to_le_bytes());
    golden.extend(32u16.to_le_bytes());
    golden.extend((MANIFEST.len() as u32).to_le_bytes());
    golden.extend(3u16.to_le_bytes());
    golden.extend(80u16.to_le_bytes());
    golden.extend(1u32.to_le_bytes());
    golden.extend((bytes.len() as u64).to_le_bytes());
    golden.extend(MANIFEST);
    // Independently lay out all RootDescriptors instead of calling their encoder.
    let roots: Vec<_> = objects.iter().map(|b| storage.map(b)).collect();
    let proof_map = storage.map(PROOF);
    let append_root = |out: &mut Vec<u8>, root: RootDescriptor| {
        out.extend(b"SOSPOBJ1");
        out.extend(1u16.to_le_bytes());
        out.extend(96u16.to_le_bytes());
        out.extend([0; 4]);
        out.extend(root.byte_length().to_le_bytes());
        out.extend(root.object_hash());
        out.extend(root.first_index());
        out.extend([0; 8]);
    };
    for root in &roots {
        append_root(&mut golden, *root);
    }
    let mut policy_golden = 1u64.to_le_bytes().to_vec();
    policy_golden.extend(1u32.to_le_bytes());
    policy_golden.extend([0; 4]);
    policy_golden.extend(keys[0].key_id());
    policy_golden.extend(keys[0].public_key());
    golden.extend(&policy_golden);
    append_root(&mut golden, proof_map);
    assert_eq!(golden, bytes);
    for length in 0..bytes.len() {
        assert!(PackageRecord::parse(&bytes[..length]).is_err());
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(PackageRecord::parse(&trailing).is_err());
    for offset in [
        0,
        8,
        10,
        12,
        16,
        18,
        20,
        24,
        32,
        32 + MANIFEST.len(),
        32 + MANIFEST.len() + 16,
        32 + MANIFEST.len() + 24,
        bytes.len() - 96 + 16,
    ] {
        let mut bad = bytes.clone();
        bad[offset] ^= 1;
        assert!(PackageRecord::parse(&bad).is_err(), "offset {offset}");
    }
    for (offset, len) in [(12, 4), (16, 2), (18, 2), (20, 4), (24, 8)] {
        let mut bad = bytes.clone();
        bad[offset..offset + len].fill(0xff);
        assert!(PackageRecord::parse(&bad).is_err());
    }
    let input = RecordInput {
        manifest: MANIFEST,
        objects: &roots,
        policy_component: &policy_golden,
        attestation_count: 1,
        provenance: proof_map,
    };
    let mut short = vec![0xa5; bytes.len() - 1];
    assert!(encode(&input, &mut short).is_err());
    assert!(short.iter().all(|b| *b == 0xa5));
    for (maps, policy, count, proof) in [
        (&roots[..2], policy_golden.as_slice(), 1, proof_map),
        (&roots[..], &policy_golden[..79], 1, proof_map),
        (&roots[..], policy_golden.as_slice(), 0, proof_map),
        (&roots[..], policy_golden.as_slice(), 2, proof_map),
    ] {
        let input = RecordInput {
            manifest: MANIFEST,
            objects: maps,
            policy_component: policy,
            attestation_count: count,
            provenance: proof,
        };
        let mut out = vec![0xa5; MAX_BYTES];
        assert!(encode(&input, &mut out).is_err());
        assert!(out.iter().all(|b| *b == 0xa5));
    }
}

#[test]
fn trust_content_and_evidence_fail_before_storage_reads() {
    let keys = [fixture_key()];
    let machine1 = machine(1, &keys);
    let policy = machine1.provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &[PROOF], policy, &mut storage);
    let parsed = PackageRecord::parse(&bytes).unwrap();
    let revision = parsed.manifest().revision_digest();
    let check_no_io = |expected, objects: &[&[u8]], proofs: &[&[u8]], current| {
        check_native_candidate(
            &parsed,
            expected,
            objects,
            proofs,
            current,
            &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
            |_, _| panic!("invalid candidate must not read storage"),
        )
    };
    assert_eq!(
        check_no_io([3; 32], &objects, &[PROOF], policy),
        Err(Error::Revision)
    );
    assert_eq!(
        check_no_io(revision, &objects[..2], &[PROOF], policy),
        Err(Error::Input)
    );
    assert_eq!(
        check_no_io(revision, &objects, &[], policy),
        Err(Error::Input)
    );
    assert_eq!(
        check_no_io(revision, &objects, &[&PROOF[..511]], policy),
        Err(Error::Input)
    );
    assert_eq!(
        check_no_io(
            revision,
            &objects,
            &[PROOF],
            machine(2, &keys).provenance_policy()
        ),
        Err(Error::PolicySnapshot)
    );
    let other_keys = [key(SigningKey::from_bytes(&[41; 32])
        .verifying_key()
        .to_bytes())];
    assert_eq!(
        check_no_io(
            revision,
            &objects,
            &[PROOF],
            machine(1, &other_keys).provenance_policy()
        ),
        Err(Error::PolicySnapshot)
    );
    assert!(matches!(
        check_no_io(
            revision,
            &objects,
            &[evidence!("provider1.provenance")],
            policy
        ),
        Err(Error::Provenance(_))
    ));
    let mut bad = PROOF.to_vec();
    bad[384] ^= 1;
    assert!(matches!(
        check_no_io(revision, &objects, &[&bad], policy),
        Err(Error::Provenance(_))
    ));
    let mut bad_elf = ELF.to_vec();
    bad_elf[0] ^= 1;
    assert!(matches!(
        check_no_io(revision, &[CONTRACT, &bad_elf, ENTRY], &[PROOF], policy),
        Err(Error::Profile(_))
    ));
    let policy_start = 32 + MANIFEST.len() + 3 * 96;
    for offset in [0, 8, 12, 16, 48] {
        let mut bad_record = bytes.clone();
        bad_record[policy_start + offset] ^= 1;
        assert_eq!(
            check(&bad_record, MANIFEST, &objects, &[PROOF], policy, &storage),
            Err(Error::PolicySnapshot)
        );
    }
}

#[test]
fn current_record_check_keeps_old_snapshot_but_requires_current_trust_and_bytes() {
    let old_keys = [fixture_key()];
    let old_machine = machine(1, &old_keys);
    let old_policy = old_machine.provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &[PROOF], old_policy, &mut storage);

    let extra_signing = SigningKey::from_bytes(&[42; 32]);
    let mut current_keys = [fixture_key(), key(extra_signing.verifying_key().to_bytes())];
    current_keys.sort_by_key(|key| key.key_id());
    let current_machine = machine(1, &current_keys);
    let current_policy = current_machine.provenance_policy();
    assert_eq!(
        check(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF],
            current_policy,
            &storage
        ),
        Err(Error::PolicySnapshot)
    );
    check_current(
        &bytes,
        MANIFEST,
        &objects,
        &[PROOF],
        current_policy,
        &storage,
    )
    .unwrap();

    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF],
            machine(2, &current_keys).provenance_policy(),
            &storage,
        ),
        Err(Error::Provenance(_))
    ));
    let revoked_keys = [key(extra_signing.verifying_key().to_bytes())];
    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF],
            machine(1, &revoked_keys).provenance_policy(),
            &storage,
        ),
        Err(Error::Provenance(_))
    ));
    assert_eq!(
        check_native_record_current(
            &PackageRecord::parse(&bytes).unwrap(),
            [3; 32],
            &objects,
            &[PROOF],
            current_policy,
            &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
            |request, output| storage.read_into(request, output),
        ),
        Err(Error::Revision)
    );
    let mut bad_proof = PROOF.to_vec();
    bad_proof[384] ^= 1;
    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[&bad_proof],
            current_policy,
            &storage,
        ),
        Err(Error::Provenance(_))
    ));
    let mut bad_object = ELF.to_vec();
    bad_object[0] ^= 1;
    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &[CONTRACT, &bad_object, ENTRY],
            &[PROOF],
            current_policy,
            &storage,
        ),
        Err(Error::Profile(_))
    ));
    // A different proof may also be trusted, but cannot replace the evidence committed by
    // this immutable record. Current trust does not waive exact stored-byte binding.
    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[evidence!("second-consumer.provenance")],
            current_policy,
            &storage
        ),
        Err(Error::Storage(_))
    ));
    let mut corrupt = storage.clone();
    corrupt.0.get_mut(&raw_id(ELF)).unwrap()[0] ^= 1;
    assert!(matches!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF],
            current_policy,
            &corrupt
        ),
        Err(Error::Storage(_))
    ));
    let mut missing = storage.clone();
    let parsed = PackageRecord::parse(&bytes).unwrap();
    missing.0.remove(&parsed.provenance_mapping().first_index());
    assert_eq!(
        check_current(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF],
            current_policy,
            &missing
        ),
        Err(Error::Read)
    );
}

#[test]
fn actual_storage_must_match_the_same_verified_candidate() {
    let keys = [fixture_key()];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &[PROOF], policy, &mut storage);
    // Authenticated-looking request IDs with wrong payloads must still fail byte verification.
    for original in [CONTRACT, ELF, ENTRY, PROOF] {
        let mut corrupt = storage.clone();
        corrupt.0.get_mut(&raw_id(original)).unwrap()[0] ^= 1;
        assert!(matches!(
            check(&bytes, MANIFEST, &objects, &[PROOF], policy, &corrupt),
            Err(Error::Storage(_))
        ));
    }
    let mut bad = bytes.clone();
    let mut replacement = ELF.to_vec();
    replacement[0] ^= 1;
    let wrong_mapping = storage.map(&replacement);
    // Keep manifest-bound length/hash, but redirect its index source to a different raw closure.
    let start = 32 + MANIFEST.len() + 96 + 56;
    bad[start..start + 32].copy_from_slice(&wrong_mapping.first_index());
    assert!(matches!(
        check(&bad, MANIFEST, &objects, &[PROOF], policy, &storage),
        Err(Error::Storage(_))
    ));
    let second = evidence!("second-consumer.provenance");
    // Both signatures are valid for this package, but the stored evidence commits only PROOF.
    assert!(matches!(
        check(&bytes, MANIFEST, &objects, &[second], policy, &storage),
        Err(Error::Storage(_))
    ));
}

#[test]
fn native_storage_reader_uses_reusable_bounded_scratch() {
    let keys = [fixture_key()];
    let policy = machine(1, &keys).provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &[PROOF], policy, &mut storage);
    let parsed = PackageRecord::parse(&bytes).unwrap();
    let mut scratch = vec![0; shared::package_object_storage::MAX_READ_BYTES];
    let mut address = None;
    let mut calls = 0;
    check_native_candidate(
        &parsed,
        parsed.manifest().revision_digest(),
        &objects,
        &[PROOF],
        policy,
        &mut scratch,
        |request, output| {
            assert_eq!(output.len(), request.bytes);
            let current = output.as_ptr() as usize;
            if let Some(previous) = address {
                assert_eq!(previous, current);
            } else {
                address = Some(current);
            }
            calls += 1;
            storage.read_into(request, output)
        },
    )
    .unwrap();
    assert!(calls > 1);

    let mut too_short = vec![0; shared::package_object_storage::MAX_READ_BYTES - 1];
    let mut called = false;
    assert_eq!(
        check_native_candidate(
            &parsed,
            parsed.manifest().revision_digest(),
            &objects,
            &[PROOF],
            policy,
            &mut too_short,
            |_, _| {
                called = true;
                None
            },
        ),
        Err(Error::Input)
    );
    assert!(!called);

    let mut scratch = vec![0; shared::package_object_storage::MAX_READ_BYTES];
    assert_eq!(
        check_native_candidate(
            &parsed,
            parsed.manifest().revision_digest(),
            &objects,
            &[PROOF],
            policy,
            &mut scratch,
            |_, _| Some((0, shared::package_object_storage::MAX_READ_BYTES + 1)),
        ),
        Err(Error::Read)
    );
    for short_copy in [false, true] {
        let mut calls = 0;
        assert_eq!(
            check_native_record_current(
                &parsed,
                parsed.manifest().revision_digest(),
                &objects,
                &[PROOF],
                policy,
                &mut scratch,
                |request, output| {
                    calls += 1;
                    let (total, copied) = storage.read_into(request, output)?;
                    Some(if short_copy {
                        (total, copied - 1)
                    } else {
                        (total + 1, copied)
                    })
                },
            ),
            Err(Error::Storage(
                shared::package_object_storage::Error::ReadLength
            ))
        );
        assert_eq!(calls, 1, "a malformed reply cannot advance verification");
    }
}

#[test]
fn several_histories_from_one_key_are_ordered_and_all_verified() {
    let keys = [fixture_key()];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let mut proofs = [PROOF, evidence!("second-consumer.provenance")];
    proofs.sort();
    let bytes = make_record(MANIFEST, &objects, &proofs, policy, &mut storage);
    check(&bytes, MANIFEST, &objects, &proofs, policy, &storage).unwrap();
    proofs.reverse();
    assert_eq!(
        check(&bytes, MANIFEST, &objects, &proofs, policy, &storage),
        Err(Error::AttestationOrder)
    );
    assert_eq!(
        check(
            &bytes,
            MANIFEST,
            &objects,
            &[PROOF, PROOF],
            policy,
            &storage
        ),
        Err(Error::AttestationOrder)
    );
    let mut broken = PROOF.to_vec();
    broken[400] ^= 1;
    let mut selected = [evidence!("second-consumer.provenance"), &broken];
    selected.sort();
    let invalid = make_record(MANIFEST, &objects, &selected, policy, &mut storage);
    assert!(matches!(
        check(&invalid, MANIFEST, &objects, &selected, policy, &storage),
        Err(Error::Provenance(_))
    ));
}

#[test]
fn proof_collection_can_cross_raw_object_capacity_without_growing_record() {
    let signing = SigningKey::from_bytes(&[41; 32]);
    let keys = [key(signing.verifying_key().to_bytes())];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let revision = PackageManifest::parse(MANIFEST).unwrap().revision_digest();
    let payload = BuildProvenanceView::parse(PROOF).unwrap().payload();
    let mut signed: Vec<_> = (1..=513)
        .map(|i| sign(&signing, payload, revision, i))
        .collect();
    signed.sort();
    let proofs: Vec<&[u8]> = signed.iter().map(|bytes| bytes.as_slice()).collect();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(MANIFEST, &objects, &proofs, policy, &mut storage);
    let one = make_record(MANIFEST, &objects, &proofs[..1], policy, &mut storage);
    assert_eq!(bytes.len(), one.len());
    let parsed = PackageRecord::parse(&bytes).unwrap();
    assert_eq!(parsed.attestation_count(), 513);
    assert!(parsed.provenance_mapping().byte_length() > FRAGMENT_BYTES);
    check(&bytes, MANIFEST, &objects, &proofs, policy, &storage).unwrap();
}

#[test]
fn honest_rehash_and_resign_do_not_skip_native_self_validation() {
    let signing = SigningKey::from_bytes(&[41; 32]);
    let keys = [key(signing.verifying_key().to_bytes())];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let mut bad_elf = ELF.to_vec();
    bad_elf[0] = 0;
    let mut manifest = MANIFEST.to_vec();
    let hash_offset = 128 + 304 + 16; // actual second Objects row, NativeElf
    manifest[hash_offset..hash_offset + 32].copy_from_slice(&original_hash(&bad_elf));
    let revision = PackageManifest::parse(&manifest).unwrap().revision_digest();
    let signed = sign(
        &signing,
        BuildProvenanceView::parse(PROOF).unwrap().payload(),
        revision,
        1,
    );
    policy.verify(&signed, revision).unwrap();
    let objects = [CONTRACT, bad_elf.as_slice(), ENTRY];
    let mut storage = Storage::default();
    let bytes = make_record(&manifest, &objects, &[&signed], policy, &mut storage);
    assert!(matches!(
        check(&bytes, &manifest, &objects, &[&signed], policy, &storage),
        Err(Error::Profile(_))
    ));
    assert_ne!(
        revision,
        PackageManifest::parse(MANIFEST).unwrap().revision_digest()
    );
    assert_eq!(
        package_manifest::object_hash(&bad_elf),
        original_hash(&bad_elf)
    );
}

#[test]
fn large_declared_evidence_count_is_metadata_not_an_allocation_request() {
    let keys = [fixture_key()];
    let machine = machine(1, &keys);
    let policy = machine.provenance_policy();
    let mut storage = Storage::default();
    let objects = [CONTRACT, ELF, ENTRY];
    let mut maps: Vec<_> = objects.iter().map(|b| storage.map(b)).collect();
    let mut policy_bytes = [0; POLICY_MAX_BYTES];
    let n = policy.write_preimage_component(&mut policy_bytes).unwrap();
    let provenance = RootDescriptor::new(u64::from(u32::MAX) * 512, [1; 32], [2; 32]).unwrap();
    let mut bytes = vec![0xa5; MAX_BYTES];
    let len = encode(
        &RecordInput {
            manifest: MANIFEST,
            objects: &maps,
            policy_component: &policy_bytes[..n],
            attestation_count: u32::MAX,
            provenance,
        },
        &mut bytes,
    )
    .unwrap();
    let parsed = PackageRecord::parse(&bytes[..len]).unwrap();
    assert_eq!(parsed.attestation_count(), u32::MAX);
    assert_eq!(
        check_native_candidate(
            &parsed,
            PackageManifest::parse(MANIFEST).unwrap().revision_digest(),
            &objects,
            &[PROOF],
            policy,
            &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
            |_, _| panic!("count mismatch cannot start a storage read")
        ),
        Err(Error::Input)
    );

    maps.swap(0, 1);
    let mut untouched = vec![0xa5; MAX_BYTES];
    assert!(encode(
        &RecordInput {
            manifest: MANIFEST,
            objects: &maps,
            policy_component: &policy_bytes[..n],
            attestation_count: u32::MAX,
            provenance,
        },
        &mut untouched
    )
    .is_err());
    assert!(untouched.iter().all(|byte| *byte == 0xa5));
}
