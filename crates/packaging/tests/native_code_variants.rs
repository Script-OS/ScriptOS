//! Minimal checked variant fixture: one provider package, two Native ELF
//! objects with separately selected RuntimeCode executable variants.
//! Synthetic metadata and provenance observations do not claim a new build.
use ed25519_dalek::{Signer, SigningKey};
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use shared::build_provenance::*;
use shared::content_abi_contract::ContentAbiContract;
use shared::package_manifest::{
    self as manifest, Export, ManifestInput, Object, ObjectKind, PackageManifest,
};
use shared::package_requirements::RecordKind;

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

const ANSWER: &[u8] = content!("answer.contract");
const PROVIDER_ELF: &[u8] = content!("provider1.elf");

struct Fixture {
    manifest: Vec<u8>,
    objects: Vec<Vec<u8>>,
    provenance: Vec<u8>,
}

fn trusted_keys() -> [TrustedProvenanceKey; 2] {
    let synthetic = SigningKey::from_bytes(&[0x2a; 32])
        .verifying_key()
        .to_bytes();
    let actual: [u8; 32] = *include_bytes!("fixtures/native-provenance/builder.pub");
    [synthetic, actual]
        .map(|public| TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap())
}

impl Fixture {
    fn provider_with_two_variants() -> Self {
        let base = PackageManifest::parse(content!("provider1.manifest")).unwrap();
        let objects = [
            Object {
                path: "contracts/answer",
                kind: ObjectKind::AbiContract,
                byte_length: ANSWER.len() as u64,
                hash: manifest::object_hash(ANSWER),
            },
            Object {
                path: "lib/answer-a.so",
                kind: ObjectKind::NativeElf,
                byte_length: PROVIDER_ELF.len() as u64,
                hash: manifest::object_hash(PROVIDER_ELF),
            },
            Object {
                path: "lib/answer-b.so",
                kind: ObjectKind::NativeElf,
                byte_length: PROVIDER_ELF.len() as u64,
                hash: manifest::object_hash(PROVIDER_ELF),
            },
        ];
        let first = base.executable(0).unwrap();
        let executables = [
            manifest::Executable { object: 1, ..first },
            manifest::Executable { object: 2, ..first },
        ];
        let export = Export {
            name: "answer",
            kind: RecordKind::RuntimeCode,
            objects: [0b110, 0, 0, 0],
            abi_contract: ContentAbiContract::parse(ANSWER).unwrap().digest(),
        };
        let input = ManifestInput {
            package_id: [1; 32],
            version: base.version(),
            objects: &objects,
            executables: &executables,
            entries: &[],
            exports: &[export],
            interfaces: &[],
            states: &[],
            aliases: &[],
            content: base.content(),
            services: base.services(),
        };
        let mut bytes = vec![0; manifest::MAX_BYTES];
        let n = manifest::encode(&input, &mut bytes).unwrap();
        bytes.truncate(n);
        let revision = PackageManifest::parse(&bytes).unwrap().revision_digest();
        let payload = BuildProvenancePayload {
            trust_policy_epoch: 1,
            package_revision_digest: revision,
            source_revision_digest: [1; 32],
            source_content_digest: [2; 32],
            compiler_identity_digest: [3; 32],
            target_spec_digest: [4; 32],
            cargo_invocation_digest: [5; 32],
            codegen_flags_digest: [6; 32],
            linker_script_digest: [7; 32],
            build_environment_digest: [8; 32],
            builder_identity: [9; 32],
        };
        let signing = SigningKey::from_bytes(&[0x2a; 32]);
        let prefix = encode_build_provenance_signed_prefix(
            payload,
            provenance_signing_key_id(signing.verifying_key().to_bytes()),
        )
        .unwrap();
        let provenance =
            encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes())
                .unwrap()
                .to_vec();
        let fixture = Self {
            manifest: bytes,
            objects: vec![
                ANSWER.to_vec(),
                PROVIDER_ELF.to_vec(),
                PROVIDER_ELF.to_vec(),
            ],
            provenance,
        };
        let parsed = PackageManifest::parse(&fixture.manifest).unwrap();
        let objects: Vec<_> = fixture.objects.iter().map(Vec::as_slice).collect();
        packaging::native_profile::check_package(&parsed, &objects).unwrap();
        packaging::native_elf::verify_package_provenance(
            &parsed,
            &objects,
            &fixture.provenance,
            1,
            &trusted_keys(),
        )
        .unwrap();
        fixture
    }
}

fn checked(
    provider: &Fixture,
    executable: u16,
) -> packaging::dependency_bindings::NativeCodeClosure {
    let consumer_objects = [
        ANSWER,
        content!("consumer.elf"),
        content!("consumer.entry-contract"),
    ];
    let provider_objects = [
        provider.objects[0].as_slice(),
        provider.objects[1].as_slice(),
        provider.objects[2].as_slice(),
    ];
    let inputs = [
        PackageInput {
            manifest: content!("consumer.manifest"),
            objects: &consumer_objects,
            provenance: evidence!("consumer.provenance"),
        },
        PackageInput {
            manifest: &provider.manifest,
            objects: &provider_objects,
            provenance: &provider.provenance,
        },
    ];
    DependencyBindings::check(
        &inputs,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(executable),
            }),
        }],
        &[],
        1,
        &trusted_keys(),
    )
    .unwrap()
    .native_code_closure(0, 0, 0)
    .unwrap()
}

#[test]
fn same_provider_node_variants_preserve_selected_executable_and_object() {
    let provider = Fixture::provider_with_two_variants();
    let first = checked(&provider, 0);
    let second = checked(&provider, 1);
    assert_eq!(first.members().len(), 2);
    assert_eq!(second.members().len(), 2);
    assert_eq!(
        (
            first.members()[1].node,
            first.members()[1].executable,
            first.members()[1].object
        ),
        (1, 0, 1)
    );
    assert_eq!(
        (
            second.members()[1].node,
            second.members()[1].executable,
            second.members()[1].object
        ),
        (1, 1, 2)
    );
    assert_eq!(
        first.members()[1].object_hash,
        second.members()[1].object_hash
    );
    assert_ne!(first.code_projection(), second.code_projection());
}
