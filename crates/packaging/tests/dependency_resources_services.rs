//! Synthetic metadata graphs, signed by an explicit test-only key. These tests
//! prove dependency checks and topology, not an implemented/running IPC service.
use ed25519_dalek::{Signer, SigningKey};
use object::read::elf::{FileHeader, ProgramHeader};
use object::{elf, LittleEndian};
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, Error, PackageInput, ServiceBinding,
};
use shared::build_provenance::*;
use shared::content_abi_contract::{self as abi, ContentAbiContract};
use shared::interface_contract::{self as interface, InterfaceContract};
use shared::native_notes::{self, AbiNote};
use shared::package_manifest::{
    self as manifest, ContentAlias, Export, ManifestInput, Object, ObjectKind, PackageManifest,
};
use shared::package_requirements::{
    self as requirements, PackageContentRequirement, PackageContentRequirements, PackageVersion,
    RecordKind, VersionRange,
};
use shared::package_service_requirements::{
    self as services, PackageServiceRequirements, ServiceRequirement,
};

mod allocation_count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;
    thread_local! {
        static COUNT: Cell<Option<usize>> = const { Cell::new(None) };
    }
    fn record() {
        let _ = COUNT.try_with(|count| {
            if let Some(value) = count.get() {
                count.set(Some(value + 1));
            }
        });
    }
    struct Allocator;
    unsafe impl GlobalAlloc for Allocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record();
            unsafe { System.alloc(layout) }
        }
        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            record();
            unsafe { System.alloc_zeroed(layout) }
        }
        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            record();
            unsafe { System.realloc(pointer, layout, size) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            unsafe { System.dealloc(pointer, layout) }
        }
    }
    #[global_allocator]
    static ALLOCATOR: Allocator = Allocator;
    pub fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
        COUNT.with(|count| assert!(count.replace(Some(0)).is_none()));
        let value = f();
        let count = COUNT.with(|count| count.replace(None).unwrap());
        (value, count)
    }
}

const CM: &[u8] = include_bytes!("fixtures/native-content/consumer.manifest");
const ENTRY: &[u8] = include_bytes!("fixtures/native-content/consumer.entry-contract");
const ELF: &[u8] = include_bytes!("fixtures/native-content/consumer.elf");
const ANSWER: &[u8] = include_bytes!("fixtures/native-content/answer.contract");
const V1: PackageVersion = PackageVersion::new(1, 0, 0);
const RESOURCE_ID: [u8; 32] = [20; 32];

#[test]
fn dense_workspace_use_framing_does_not_allocate_recovery_tables() {
    use packaging::native_deployment_bindings::WorkspaceSelectionProjection;
    let fixture = packaging::boot_native_source::qemu_system_source_fixture().unwrap();
    let owner = WorkspaceSelectionProjection::parse(fixture.bytes())
        .unwrap()
        .owner();
    let mut policy = [0; shared::workspace_policy::MAX_BYTES];
    let length = owner.encode_into(&mut policy).unwrap();
    let mut bytes = b"SOSWSEL2".to_vec();
    bytes.extend_from_slice(&policy[..length]);
    bytes.extend_from_slice(&1u32.to_le_bytes()); // One local row.
    let mut forest = vec![1, 0, 0, 0, 1, 0]; // One root, node zero, one node.
    forest.extend_from_slice(&[1; 32]);
    forest.extend_from_slice(&[0; 4]); // No dependency edges.
    bytes.extend_from_slice(&(forest.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&forest);
    bytes.extend_from_slice(&[0; 8]); // Workspace and user table counts.
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&owner.workspace.to_le_bytes());
    bytes.push(1); // SYSTEM realm.
    bytes.extend_from_slice(&0u64.to_le_bytes()); // Empty declaration key.
    bytes.extend_from_slice(&[0; 88]); // Resource fields; framing only.
    bytes.extend_from_slice(&0u16.to_le_bytes()); // Root.
    bytes.extend_from_slice(&0u64.to_le_bytes()); // Empty code projection.
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes()); // One member, node zero.
    bytes.extend_from_slice(&3u64.to_le_bytes());
    bytes.extend_from_slice(&[1, 0, 1]); // Local namespace display.
    bytes.push(0); // No environment.
    bytes.extend_from_slice(&0u32.to_le_bytes()); // No choices.
    let uses_at = bytes.len();
    bytes.extend_from_slice(&10_000u32.to_le_bytes());
    for _ in 0..10_000 {
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&2u64.to_le_bytes());
        bytes.extend_from_slice(&2u32.to_le_bytes());
    }
    bytes.extend_from_slice(&[0; 12]); // Clients, providers, actions.
    assert!(bytes.len() < shared::boot_native_source::MAX_SOURCE_BYTES);
    // This tests complete wire framing, not checked capabilities or publication authority.
    let (retained, allocations) =
        allocation_count::measure(|| WorkspaceSelectionProjection::parse(&bytes).is_ok());
    assert!(retained && allocations > 0);
    for corrupt in [false, true] {
        if corrupt {
            bytes[uses_at + 4..uses_at + 6].copy_from_slice(&1u16.to_le_bytes());
        }
        let expected = WorkspaceSelectionProjection::parse(&bytes).err();
        let (actual, allocations) = allocation_count::measure(|| {
            WorkspaceSelectionProjection::validate_forest(&bytes).err()
        });
        assert_eq!(actual, expected);
        assert_eq!(allocations, 0);
        assert_eq!(actual.is_some(), corrupt);
    }
}

struct Fixture {
    manifest: Vec<u8>,
    objects: Vec<Vec<u8>>,
    provenance: Vec<u8>,
}
fn keys() -> [TrustedProvenanceKey; 2] {
    let synthetic = SigningKey::from_bytes(&[42; 32]).verifying_key().to_bytes();
    let actual = *include_bytes!("fixtures/native-provenance/builder.pub");
    [synthetic, actual]
        .map(|key| TrustedProvenanceKey::new(provenance_signing_key_id(key), key).unwrap())
}
impl Fixture {
    fn synthetic(input: ManifestInput<'_>, objects: Vec<Vec<u8>>) -> Self {
        let mut bytes = vec![0; manifest::MAX_BYTES];
        let n = manifest::encode(&input, &mut bytes).unwrap();
        bytes.truncate(n);
        let m = PackageManifest::parse(&bytes).unwrap();
        // Deliberately synthetic observations. No claim these are build records
        // for the service metadata newly attached to the real consumer ELF.
        let payload = BuildProvenancePayload {
            trust_policy_epoch: 1,
            package_revision_digest: m.revision_digest(),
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
        let key = SigningKey::from_bytes(&[42; 32]);
        let prefix = encode_build_provenance_signed_prefix(
            payload,
            provenance_signing_key_id(key.verifying_key().to_bytes()),
        )
        .unwrap();
        let provenance = encode_build_provenance_attestation(prefix, key.sign(&prefix).to_bytes())
            .unwrap()
            .to_vec();
        let result = Self {
            manifest: bytes,
            objects,
            provenance,
        };
        result.check_self();
        result
    }
    fn provider() -> Self {
        let result = Self {
            manifest: include_bytes!("fixtures/native-content/provider1.manifest").to_vec(),
            objects: vec![
                ANSWER.to_vec(),
                include_bytes!("fixtures/native-content/provider1.elf").to_vec(),
            ],
            provenance: include_bytes!("fixtures/native-provenance/provider1.provenance").to_vec(),
        };
        result.check_self();
        result
    }
    fn check_self(&self) {
        let m = PackageManifest::parse(&self.manifest).unwrap();
        let objects: Vec<_> = self.objects.iter().map(Vec::as_slice).collect();
        packaging::native_profile::check_package(&m, &objects).unwrap();
        packaging::native_elf::verify_package_provenance(
            &m,
            &objects,
            &self.provenance,
            1,
            &keys(),
        )
        .unwrap();
    }
    fn revision(&self) -> [u8; 32] {
        PackageManifest::parse(&self.manifest)
            .unwrap()
            .revision_digest()
    }
}
fn project(
    packages: &[&Fixture],
    content: &[ContentBinding],
    services: &[ServiceBinding],
    root: u16,
) -> Result<Vec<u8>, Error> {
    let objects: Vec<Vec<&[u8]>> = packages
        .iter()
        .map(|p| p.objects.iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<_> = packages
        .iter()
        .zip(&objects)
        .map(|(p, objects)| PackageInput {
            manifest: &p.manifest,
            objects,
            provenance: &p.provenance,
        })
        .collect();
    DependencyBindings::check(&inputs, content, services, 1, &keys())?.dependency_projection(root)
}
fn mount_summary(
    packages: &[&Fixture],
    content: &[ContentBinding],
    services: &[ServiceBinding],
    root: u16,
) -> Result<Vec<(String, [u8; 32], Vec<(u16, ObjectKind)>)>, Error> {
    let objects: Vec<Vec<&[u8]>> = packages
        .iter()
        .map(|p| p.objects.iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<_> = packages
        .iter()
        .zip(&objects)
        .map(|(p, objects)| PackageInput {
            manifest: &p.manifest,
            objects,
            provenance: &p.provenance,
        })
        .collect();
    let mounts =
        DependencyBindings::check(&inputs, content, services, 1, &keys())?.content_mounts(root)?;
    Ok(mounts
        .into_iter()
        .map(|mount| {
            (
                mount.path,
                mount.package_revision,
                mount
                    .objects
                    .into_iter()
                    .map(|(index, object)| (index, object.kind))
                    .collect(),
            )
        })
        .collect())
}
fn resource_contract(semantics: &str) -> Vec<u8> {
    let mut bytes = vec![0; 1024];
    let n = abi::encode(
        RecordKind::Resource,
        &[],
        &[
            semantics,
            "two UTF-8 resource members",
            "immutable values",
            "no implementation state",
        ],
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(n);
    bytes
}
fn resource(
    id: [u8; 32],
    version: PackageVersion,
    contract: &[u8],
    requirement: Option<PackageContentRequirement>,
    mask: u64,
) -> Fixture {
    let raw = vec![
        contract.to_vec(),
        b"first member".to_vec(),
        b"second member".to_vec(),
    ];
    let objects: Vec<_> = ["contract", "resource/a", "resource/b"]
        .iter()
        .enumerate()
        .map(|(i, path)| Object {
            path,
            kind: if i == 0 {
                ObjectKind::AbiContract
            } else {
                ObjectKind::Content
            },
            byte_length: raw[i].len() as u64,
            hash: manifest::object_hash(&raw[i]),
        })
        .collect();
    let exports = [Export {
        name: "tree",
        kind: RecordKind::Resource,
        objects: [mask, 0, 0, 0],
        abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
    }];
    let mut cr = vec![0; requirements::MAX_BYTES];
    let reqs: Vec<_> = requirement.into_iter().collect();
    let n = requirements::encode(&reqs, &mut cr).unwrap();
    let content = PackageContentRequirements::parse(&cr[..n]).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    let service = PackageServiceRequirements::parse(&sr).unwrap();
    let aliases: Vec<_> = requirement
        .map(|r| ContentAlias {
            slot: r.slot,
            name: "resources",
        })
        .into_iter()
        .collect();
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version,
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &exports,
            interfaces: &[],
            states: &[],
            aliases: &aliases,
            content: &content,
            services: &service,
        },
        raw.clone(),
    )
}

fn symlink_resource(
    id: [u8; 32],
    target: &[u8],
    requirement: Option<PackageContentRequirement>,
) -> Fixture {
    let contract = resource_contract("synthetic immutable symlink resource v1");
    let raw = vec![contract.to_vec(), target.to_vec()];
    let objects = [
        Object {
            path: "a.contract",
            kind: ObjectKind::AbiContract,
            byte_length: raw[0].len() as u64,
            hash: manifest::object_hash(&raw[0]),
        },
        Object {
            path: "links/missing",
            kind: ObjectKind::Symlink,
            byte_length: raw[1].len() as u64,
            hash: manifest::object_hash(&raw[1]),
        },
    ];
    let exports = [Export {
        name: "link",
        kind: RecordKind::Resource,
        objects: [2, 0, 0, 0],
        abi_contract: ContentAbiContract::parse(&raw[0]).unwrap().digest(),
    }];
    let mut cr = vec![0; requirements::MAX_BYTES];
    let reqs: Vec<_> = requirement.into_iter().collect();
    let n = requirements::encode(&reqs, &mut cr).unwrap();
    let content = PackageContentRequirements::parse(&cr[..n]).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    let service = PackageServiceRequirements::parse(&sr).unwrap();
    let aliases: Vec<_> = requirement
        .map(|r| ContentAlias {
            slot: r.slot,
            name: "links",
        })
        .into_iter()
        .collect();
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version: V1,
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &exports,
            interfaces: &[],
            states: &[],
            aliases: &aliases,
            content: &content,
            services: &service,
        },
        raw,
    )
}

fn multi_resource_consumer(
    id: [u8; 32],
    contract: &[u8],
    first_provider: [u8; 32],
    second_provider: [u8; 32],
) -> Fixture {
    let raw = vec![
        contract.to_vec(),
        b"first resource".to_vec(),
        b"second resource".to_vec(),
    ];
    let objects = [
        Object {
            path: "a.contract",
            kind: ObjectKind::AbiContract,
            byte_length: raw[0].len() as u64,
            hash: manifest::object_hash(&raw[0]),
        },
        Object {
            path: "data/first",
            kind: ObjectKind::Content,
            byte_length: raw[1].len() as u64,
            hash: manifest::object_hash(&raw[1]),
        },
        Object {
            path: "data/second",
            kind: ObjectKind::Content,
            byte_length: raw[2].len() as u64,
            hash: manifest::object_hash(&raw[2]),
        },
    ];
    let digest = ContentAbiContract::parse(contract).unwrap().digest();
    let requirements = [
        PackageContentRequirement {
            slot: 1,
            kind: RecordKind::Resource,
            optional: true,
            provider_package_id: first_provider,
            version: VersionRange::exact(V1),
            abi_contract: digest,
            symbol_version_set_digest: [0; 32],
            optional_revision_pin: [0; 32],
        },
        PackageContentRequirement {
            slot: 9,
            kind: RecordKind::Resource,
            optional: false,
            provider_package_id: second_provider,
            version: VersionRange::exact(V1),
            abi_contract: digest,
            symbol_version_set_digest: [0; 32],
            optional_revision_pin: [0; 32],
        },
    ];
    let mut cr = vec![0; requirements::MAX_BYTES];
    let n = requirements::encode(&requirements, &mut cr).unwrap();
    let content = PackageContentRequirements::parse(&cr[..n]).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    let service = PackageServiceRequirements::parse(&sr).unwrap();
    let aliases = [
        ContentAlias {
            slot: 1,
            name: "z-first",
        },
        ContentAlias {
            slot: 9,
            name: "a-second",
        },
    ];
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version: V1,
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &[],
            interfaces: &[],
            states: &[],
            aliases: &aliases,
            content: &content,
            services: &service,
        },
        raw,
    )
}

fn wide_resource(id: [u8; 32], contract: &[u8], mask: [u64; 4]) -> Fixture {
    let mut raw = vec![contract.to_vec()];
    let mut paths = vec!["a.contract".to_string()];
    for index in 1..256 {
        paths.push(format!("data/{index:03}"));
        raw.push(format!("member-{index}").into_bytes());
    }
    let objects: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| Object {
            path,
            kind: if index == 0 {
                ObjectKind::AbiContract
            } else {
                ObjectKind::Content
            },
            byte_length: raw[index].len() as u64,
            hash: manifest::object_hash(&raw[index]),
        })
        .collect();
    let exports = [Export {
        name: "wide",
        kind: RecordKind::Resource,
        objects: mask,
        abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
    }];
    let mut cr = [0; requirements::HEADER_BYTES];
    requirements::encode(&[], &mut cr).unwrap();
    let content = PackageContentRequirements::parse(&cr).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    let service = PackageServiceRequirements::parse(&sr).unwrap();
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version: V1,
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &exports,
            interfaces: &[],
            states: &[],
            aliases: &[],
            content: &content,
            services: &service,
        },
        raw,
    )
}
fn resource_requirement(contract: &[u8]) -> PackageContentRequirement {
    PackageContentRequirement {
        slot: 9,
        kind: RecordKind::Resource,
        optional: true,
        provider_package_id: RESOURCE_ID,
        version: VersionRange::exact(V1),
        abi_contract: ContentAbiContract::parse(contract).unwrap().digest(),
        symbol_version_set_digest: [0; 32],
        optional_revision_pin: [0; 32],
    }
}
fn resource_edge() -> ContentBinding {
    ContentBinding {
        consumer: 0,
        slot: 9,
        provider: Some(ContentProvider {
            node: 1,
            export: 0,
            executable: None,
        }),
    }
}
#[test]
fn resource_absence_and_multi_object_export_are_explicit_choices() {
    let contract = resource_contract("synthetic resource format v1");
    let req = resource_requirement(&contract);
    let consumer = resource([21; 32], V1, &contract, Some(req), 6);
    let provider = resource(RESOURCE_ID, V1, &contract, None, 6);
    assert_eq!(
        PackageManifest::parse(&provider.manifest)
            .unwrap()
            .export(0)
            .unwrap()
            .objects,
        [6, 0, 0, 0]
    );
    let present = resource_edge();
    let absent = ContentBinding {
        provider: None,
        ..present
    };
    let without = project(&[&consumer, &provider], &[absent], &[], 0).unwrap();
    let with = project(&[&consumer, &provider], &[present], &[], 0).unwrap();
    assert_eq!(u16::from_le_bytes(without[..2].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(with[..2].try_into().unwrap()), 2);
    assert_ne!(with, without);
    assert_eq!(
        project(&[&consumer, &provider], &[], &[], 0),
        Err(Error::Coverage)
    );
    let required = resource(
        [21; 32],
        V1,
        &contract,
        Some(PackageContentRequirement {
            optional: false,
            ..req
        }),
        6,
    );
    assert_eq!(
        project(&[&required, &provider], &[absent], &[], 0),
        Err(Error::Provider)
    );
    let single_member = resource(RESOURCE_ID, V1, &contract, None, 2);
    assert_ne!(
        with,
        project(&[&consumer, &single_member], &[present], &[], 0).unwrap()
    );
    let bad = ContentBinding {
        provider: Some(ContentProvider {
            executable: Some(0),
            ..present.provider.unwrap()
        }),
        ..present
    };
    assert_eq!(
        project(&[&consumer, &provider], &[bad], &[], 0),
        Err(Error::Variant)
    );
}

#[test]
fn immutable_symlink_resource_is_raw_export_without_follow_or_implicit_dependency() {
    let consumer_contract = resource_contract("synthetic immutable symlink resource v1");
    let provider = symlink_resource(RESOURCE_ID, b"/deps/missing", None);
    let req = PackageContentRequirement {
        provider_package_id: RESOURCE_ID,
        version: VersionRange::exact(V1),
        ..resource_requirement(&consumer_contract)
    };
    let consumer = symlink_resource([21; 32], b"consumer-self", Some(req));
    let consumer_revision = consumer.revision();
    let edge = resource_edge();
    let projected = project(&[&consumer, &provider], &[edge], &[], 0).unwrap();
    // Resource projection carries the provider node/export, not a followed target
    // and not a synthetic dependency for /deps/missing.
    assert_eq!(u16::from_le_bytes(projected[..2].try_into().unwrap()), 2);
    assert!(projected
        .windows(32)
        .any(|window| window == provider.revision()));
    let provider_manifest = PackageManifest::parse(&provider.manifest).unwrap();
    assert_eq!(provider_manifest.content().len(), 0);
    assert_eq!(
        provider_manifest.object(1).unwrap().kind,
        ObjectKind::Symlink
    );
    assert_eq!(provider_manifest.export(0).unwrap().objects, [2, 0, 0, 0]);

    let changed_provider = symlink_resource(RESOURCE_ID, b"/deps/other-missing", None);
    assert_ne!(provider.revision(), changed_provider.revision());
    assert_ne!(
        projected,
        project(&[&consumer, &changed_provider], &[edge], &[], 0).unwrap()
    );
    assert_eq!(consumer.revision(), consumer_revision);

    let mut tampered = provider.objects.clone();
    tampered[1] = b"/deps/changed".to_vec();
    assert_eq!(tampered[1].len(), provider.objects[1].len());
    let tampered = Fixture {
        manifest: provider.manifest.clone(),
        objects: tampered,
        provenance: provider.provenance.clone(),
    };
    assert_eq!(
        project(&[&consumer, &tampered], &[edge], &[], 0),
        Err(Error::Profile(packaging::native_profile::Error::Contents(
            packaging::native_elf::Error::ObjectContent
        )))
    );
}

#[test]
fn content_mounts_filter_resource_masks_and_omit_absent_optional() {
    let contract = resource_contract("synthetic resource mount v1");
    let req = resource_requirement(&contract);
    let consumer = resource([21; 32], V1, &contract, Some(req), 6);
    let provider = resource(RESOURCE_ID, V1, &contract, None, 6);
    let edge = resource_edge();
    let selected = mount_summary(&[&consumer, &provider], &[edge], &[], 0).unwrap();
    assert_eq!(selected.len(), 2);
    assert_eq!(selected[0].0, "/app");
    assert_eq!(selected[1].0, "/deps/resources");
    assert_eq!(
        selected[1]
            .2
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );

    let absent = ContentBinding {
        provider: None,
        ..edge
    };
    let absent_mounts = mount_summary(&[&consumer, &provider], &[absent], &[], 0).unwrap();
    assert_eq!(absent_mounts.len(), 1);
    assert_eq!(absent_mounts[0].0, "/app");

    let symlink_provider = symlink_resource(RESOURCE_ID, b"/deps/missing", None);
    let symlink_contract = resource_contract("synthetic immutable symlink resource v1");
    let symlink_req = PackageContentRequirement {
        provider_package_id: RESOURCE_ID,
        version: VersionRange::exact(V1),
        ..resource_requirement(&symlink_contract)
    };
    let symlink_consumer = symlink_resource([21; 32], b"/deps/self", Some(symlink_req));
    let symlink_mounts =
        mount_summary(&[&symlink_consumer, &symlink_provider], &[edge], &[], 0).unwrap();
    assert_eq!(symlink_mounts.len(), 2);
    assert_eq!(symlink_mounts[1].2.len(), 1);
    assert_eq!(symlink_mounts[1].2[0].0, 1);
    assert_eq!(symlink_mounts[1].2[0].1, ObjectKind::Symlink);

    let transitive_id = [34; 32];
    let intermediate = resource(
        RESOURCE_ID,
        V1,
        &contract,
        Some(PackageContentRequirement {
            provider_package_id: transitive_id,
            ..req
        }),
        6,
    );
    let transitive = resource(transitive_id, V1, &contract, None, 6);
    let chain = [
        edge,
        ContentBinding {
            consumer: 1,
            slot: 9,
            provider: Some(ContentProvider {
                node: 2,
                export: 0,
                executable: None,
            }),
        },
    ];
    let direct = mount_summary(&[&consumer, &intermediate, &transitive], &chain, &[], 0).unwrap();
    assert_eq!(direct.len(), 2);
    assert_eq!(direct[1].1, intermediate.revision());
    let next = mount_summary(&[&consumer, &intermediate, &transitive], &chain, &[], 1).unwrap();
    assert_eq!(next.len(), 2);
    assert_eq!(next[1].1, transitive.revision());
}

#[test]
fn content_mounts_use_manifest_alias_ordinals_before_path_sorting() {
    let contract = resource_contract("synthetic multi-slot resource v1");
    let first_id = [31; 32];
    let second_id = [32; 32];
    let consumer = multi_resource_consumer([21; 32], &contract, first_id, second_id);
    let first = resource(first_id, V1, &contract, None, 6);
    let second = resource(second_id, V1, &contract, None, 6);
    let bindings = [
        ContentBinding {
            consumer: 0,
            slot: 1,
            provider: None,
        },
        ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 2,
                export: 0,
                executable: None,
            }),
        },
    ];
    let mounts = mount_summary(&[&consumer, &first, &second], &bindings, &[], 0).unwrap();
    assert_eq!(
        mounts.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
        vec!["/app", "/deps/a-second"]
    );
    assert_eq!(mounts[1].1, second.revision());
    let mut both = bindings;
    both[0].provider = Some(ContentProvider {
        node: 1,
        export: 0,
        executable: None,
    });
    let mounts = mount_summary(&[&consumer, &first, &second], &both, &[], 0).unwrap();
    assert_eq!(
        mounts.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
        vec!["/app", "/deps/a-second", "/deps/z-first"]
    );
    assert_eq!(mounts[1].1, second.revision());
    assert_eq!(mounts[2].1, first.revision());
}

#[test]
fn content_mounts_preserve_resource_mask_word_boundaries() {
    let contract = resource_contract("synthetic wide resource v1");
    let provider_id = [33; 32];
    let mut mask = [0u64; 4];
    for index in [1usize, 63, 64, 127, 128, 255] {
        mask[index / 64] |= 1u64 << (index % 64);
    }
    let provider = wide_resource(provider_id, &contract, mask);
    let req = PackageContentRequirement {
        provider_package_id: provider_id,
        version: VersionRange::exact(V1),
        ..resource_requirement(&contract)
    };
    let consumer = resource([21; 32], V1, &contract, Some(req), 6);
    let mounts = mount_summary(&[&consumer, &provider], &[resource_edge()], &[], 0).unwrap();
    assert_eq!(
        mounts[1]
            .2
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>(),
        vec![1, 63, 64, 127, 128, 255]
    );
    assert!(mounts[1]
        .2
        .iter()
        .all(|(_, kind)| *kind == ObjectKind::Content));
}

#[test]
fn individually_valid_resources_must_meet_package_version_pin_and_whole_contract() {
    let contract = resource_contract("synthetic resource format v1");
    let req = resource_requirement(&contract);
    let consumer = resource([21; 32], V1, &contract, Some(req), 6);
    let provider = resource(RESOURCE_ID, V1, &contract, None, 6);
    let edge = resource_edge();
    for bad in [
        resource([22; 32], V1, &contract, None, 6),
        resource(
            RESOURCE_ID,
            PackageVersion::new(0, 9, 9),
            &contract,
            None,
            6,
        ),
        resource(
            RESOURCE_ID,
            PackageVersion::new(1, 0, 1),
            &contract,
            None,
            6,
        ),
        resource(
            RESOURCE_ID,
            V1,
            &resource_contract("different resource semantics"),
            None,
            6,
        ),
    ] {
        assert_eq!(
            project(&[&consumer, &bad], &[edge], &[], 0),
            Err(Error::Provider)
        );
    }
    let pinned = resource(
        [21; 32],
        V1,
        &contract,
        Some(PackageContentRequirement {
            optional_revision_pin: provider.revision(),
            ..req
        }),
        6,
    );
    project(&[&pinned, &provider], &[edge], &[], 0).unwrap();
    let other_revision = resource(RESOURCE_ID, V1, &contract, None, 2);
    assert_eq!(
        project(&[&pinned, &other_revision], &[edge], &[], 0),
        Err(Error::Provider)
    );
    // Same logical id/version, but this export is RuntimeCode with a different
    // whole contract. The valid provider is not reinterpreted as a Resource.
    let native = Fixture::provider();
    let native_id = PackageManifest::parse(&native.manifest)
        .unwrap()
        .package_id();
    let wrong_kind = resource(
        [21; 32],
        V1,
        &contract,
        Some(PackageContentRequirement {
            provider_package_id: native_id,
            ..req
        }),
        6,
    );
    assert_eq!(
        project(&[&wrong_kind, &native], &[edge], &[], 0),
        Err(Error::Provider)
    );
}

fn interface_contract(id: [u64; 2], revision: u32, changed: bool) -> Vec<u8> {
    let sample = InterfaceContract::parse(include_bytes!(
        "../../shared/tests/fixtures/interface-contract-v1.bin"
    ))
    .unwrap();
    let mut ops: Vec<_> = (0..sample.operation_count())
        .map(|i| (sample.operation(i).unwrap(), sample.protocol(i).unwrap()))
        .collect();
    if changed {
        ops[0].1[0] = "Synthetic alternative request semantics.\n";
    }
    let mut bytes = vec![0; interface::MAX_BYTES];
    let n = interface::encode(id, revision, &ops, &mut bytes).unwrap();
    bytes.truncate(n);
    bytes
}
fn service_req(contract: &[u8]) -> ServiceRequirement {
    let c = InterfaceContract::parse(contract).unwrap();
    ServiceRequirement {
        interface_id: c.interface_id(),
        interface_revision: c.revision(),
        contract_digest: c.digest(),
    }
}
fn service_node(
    id: [u8; 32],
    own: &[u8],
    required: &[ServiceRequirement],
    alternate_entry: bool,
) -> Fixture {
    let base = PackageManifest::parse(CM).unwrap();
    let mut raw = vec![ANSWER.to_vec(), ELF.to_vec()];
    let mut objects = vec![base.object(0).unwrap(), base.object(1).unwrap()];
    let mut executables = vec![base.executable(0).unwrap()];
    let mut entries = vec![base.entry(0).unwrap()];
    if alternate_entry {
        raw.push(ELF.to_vec());
        objects.push(Object {
            path: "program/other",
            ..objects[1]
        });
        executables.push(manifest::Executable {
            object: 2,
            ..executables[0]
        });
        entries.push(manifest::Entry {
            name: "other",
            variants: 2,
            ..entries[0]
        });
    }
    let entry_object = raw.len() as u32;
    raw.push(ENTRY.to_vec());
    objects.push(base.object(2).unwrap());
    for entry in &mut entries {
        entry.contract_object = entry_object;
    }
    let contract_object = raw.len() as u32;
    raw.push(own.to_vec());
    objects.push(Object {
        path: "zz-interface",
        kind: ObjectKind::InterfaceContract,
        byte_length: own.len() as u64,
        hash: manifest::object_hash(own),
    });
    let own = InterfaceContract::parse(own).unwrap();
    let provided = [manifest::ProvidedInterface {
        interface_id: own.interface_id(),
        revision: own.revision(),
        contract_object,
        entry: 0,
        contract_digest: own.digest(),
    }];
    let mut sr = vec![0; services::MAX_BYTES];
    let n = services::encode(required, &mut sr).unwrap();
    let service = PackageServiceRequirements::parse(&sr[..n]).unwrap();
    // The package declares ServiceRequirements; its ELF selects none. Its native
    // notes remain exact, and this fixture does not pretend to implement IPC.
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version: base.version(),
            objects: &objects,
            executables: &executables,
            entries: &entries,
            exports: &[],
            interfaces: &provided,
            states: &[],
            aliases: &[base.alias(0).unwrap()],
            content: base.content(),
            services: &service,
        },
        raw,
    )
}

fn note_desc(raw: &[u8], kind: u32) -> (usize, usize) {
    let header = elf::FileHeader64::<LittleEndian>::parse(raw).unwrap();
    for program in header
        .program_headers(LittleEndian, raw)
        .unwrap()
        .iter()
        .filter(|p| p.p_type(LittleEndian) == elf::PT_NOTE)
    {
        let mut at = program.p_offset(LittleEndian) as usize;
        let end = at + program.p_filesz(LittleEndian) as usize;
        while at < end {
            let name_len = u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
            let desc_len = u32::from_le_bytes(raw[at + 4..at + 8].try_into().unwrap()) as usize;
            let note_kind = u32::from_le_bytes(raw[at + 8..at + 12].try_into().unwrap());
            let desc = (at + 12 + name_len + 3) & !3;
            if note_kind == kind && &raw[at + 12..at + 12 + name_len] == b"ScriptOS\0" {
                return (desc, desc_len);
            }
            at = (desc + desc_len + 3) & !3;
        }
    }
    panic!("missing native note {kind}");
}

fn selected_service_node(id: [u8; 32], own: &[u8], required: &[ServiceRequirement]) -> Fixture {
    assert_eq!(required.len(), 1);
    let base = PackageManifest::parse(CM).unwrap();
    let source = service_node(id, own, required, false);
    let source_manifest = PackageManifest::parse(&source.manifest).unwrap();
    let mut executable = source_manifest.executable(0).unwrap();
    executable.service_requirements = 1;
    let service_digest = native_notes::service_requirements_digest(source_manifest.services());
    let mut elf_bytes = source.objects[1].clone();
    let (abi_at, abi_len) = note_desc(&elf_bytes, native_notes::NT_SOS_ABI);
    assert_eq!(abi_len, native_notes::ABI_BYTES);
    let mut abi_note = AbiNote::parse(&elf_bytes[abi_at..abi_at + abi_len]).unwrap();
    abi_note.service_requirements_digest = service_digest;
    abi_note
        .encode(&mut elf_bytes[abi_at..abi_at + abi_len])
        .unwrap();
    let mut objects: Vec<_> = (0..source_manifest.counts()[0])
        .map(|i| source_manifest.object(i).unwrap())
        .collect();
    objects[1].byte_length = elf_bytes.len() as u64;
    objects[1].hash = manifest::object_hash(&elf_bytes);
    let mut raw = source.objects.clone();
    raw[1] = elf_bytes;
    Fixture::synthetic(
        ManifestInput {
            package_id: id,
            version: base.version(),
            objects: &objects,
            executables: &[executable],
            entries: &[source_manifest.entry(0).unwrap()],
            exports: &[],
            interfaces: &[source_manifest.interface(0).unwrap()],
            states: &[],
            aliases: &[source_manifest.alias(0).unwrap()],
            content: source_manifest.content(),
            services: source_manifest.services(),
        },
        raw,
    )
}
fn runtime_edge(consumer: u16, provider: u16) -> ContentBinding {
    ContentBinding {
        consumer,
        slot: 9,
        provider: Some(ContentProvider {
            node: provider,
            export: 0,
            executable: Some(0),
        }),
    }
}
fn service_edge(consumer: u16, provider: u16, interface_id: [u64; 2]) -> ServiceBinding {
    ServiceBinding {
        consumer,
        interface_id,
        provider,
        provided_interface: 0,
        executable: 0,
    }
}

fn runtime_consumer(provider: [u8; 32], resource_provider: [u8; 32], content_mask: u64) -> Fixture {
    let base = PackageManifest::parse(CM).unwrap();
    let base_runtime = base.content().get(0).unwrap();
    let runtime_abi = base_runtime.abi_contract;
    let runtime_symbols = base_runtime.symbol_version_set_digest;
    let resource = resource_contract("runtime closure resource");
    let resource_abi = ContentAbiContract::parse(&resource).unwrap().digest();
    let records = [
        PackageContentRequirement {
            slot: 9,
            kind: RecordKind::RuntimeCode,
            optional: false,
            provider_package_id: provider,
            version: base_runtime.version,
            abi_contract: runtime_abi,
            symbol_version_set_digest: runtime_symbols,
            optional_revision_pin: [0; 32],
        },
        PackageContentRequirement {
            slot: 10,
            kind: RecordKind::RuntimeCode,
            optional: false,
            provider_package_id: provider,
            version: base_runtime.version,
            abi_contract: runtime_abi,
            symbol_version_set_digest: runtime_symbols,
            optional_revision_pin: [0; 32],
        },
        PackageContentRequirement {
            slot: 11,
            kind: RecordKind::Resource,
            optional: false,
            provider_package_id: resource_provider,
            version: VersionRange::exact(V1),
            abi_contract: resource_abi,
            symbol_version_set_digest: [0; 32],
            optional_revision_pin: [0; 32],
        },
    ];
    let mut content_bytes = vec![0; requirements::MAX_BYTES];
    let n = requirements::encode(&records, &mut content_bytes).unwrap();
    let content = PackageContentRequirements::parse(&content_bytes[..n]).unwrap();
    let mut executable = base.executable(0).unwrap();
    executable.content_requirements = content_mask;
    let objects = [
        base.object(0).unwrap(),
        base.object(1).unwrap(),
        Object {
            path: "resource/contract",
            kind: ObjectKind::AbiContract,
            byte_length: resource.len() as u64,
            hash: manifest::object_hash(&resource),
        },
        base.object(2).unwrap(),
    ];
    let aliases = [
        ContentAlias {
            slot: 9,
            name: "runtime-a",
        },
        ContentAlias {
            slot: 10,
            name: "runtime-b",
        },
        ContentAlias {
            slot: 11,
            name: "resource",
        },
    ];
    Fixture::synthetic(
        ManifestInput {
            package_id: base.package_id(),
            version: base.version(),
            objects: &objects,
            executables: &[executable],
            entries: &[manifest::Entry {
                contract_object: 3,
                ..base.entry(0).unwrap()
            }],
            exports: &[],
            interfaces: &[],
            states: &[],
            aliases: &aliases,
            content: &content,
            services: base.services(),
        },
        vec![ANSWER.to_vec(), ELF.to_vec(), resource, ENTRY.to_vec()],
    )
}

fn with_checked<R>(
    packages: &[&Fixture],
    content: &[ContentBinding],
    service_bindings: &[ServiceBinding],
    f: impl FnOnce(&DependencyBindings<'_>) -> R,
) -> R {
    let objects: Vec<Vec<&[u8]>> = packages
        .iter()
        .map(|p| p.objects.iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<_> = packages
        .iter()
        .zip(&objects)
        .map(|(p, objects)| PackageInput {
            manifest: &p.manifest,
            objects,
            provenance: &p.provenance,
        })
        .collect();
    let graph = DependencyBindings::check(&inputs, content, service_bindings, 1, &keys()).unwrap();
    f(&graph)
}

#[test]
fn native_code_closure_selects_masked_runtime_and_excludes_resources() {
    let provider = Fixture::provider();
    let provider_id = PackageManifest::parse(&provider.manifest)
        .unwrap()
        .package_id();
    let resource_id = [62; 32];
    let resource = resource(
        resource_id,
        V1,
        &resource_contract("runtime closure resource"),
        None,
        6,
    );
    let content = [
        ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        },
        ContentBinding {
            consumer: 0,
            slot: 10,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        },
        ContentBinding {
            consumer: 0,
            slot: 11,
            provider: Some(ContentProvider {
                node: 2,
                export: 0,
                executable: None,
            }),
        },
    ];
    let selected = runtime_consumer(provider_id, resource_id, 1);
    with_checked(&[&selected, &provider, &resource], &content, &[], |graph| {
        let closure = graph.native_code_closure(0, 0, 0).unwrap();
        assert_eq!(closure.members().len(), 2);
        assert_eq!(closure.members()[1].executable, 0);
        assert_eq!(closure.edges().len(), 1);
        assert_eq!(closure.edges()[0].slot, 9);
        assert!(closure.services().is_empty());
        assert!(!closure.code_projection().is_empty());
    });
}

#[test]
fn code_projection_import_recovers_nonzero_entry_and_executable_selectors() {
    let root = service_node([10; 32], &interface_contract([10, 0], 1, false), &[], true);
    let runtime = Fixture::provider();
    with_checked(&[&root, &runtime], &[runtime_edge(0, 1)], &[], |graph| {
        for (entry, executable) in [(0, 0), (1, 1)] {
            let original = graph.native_code_closure(0, entry, executable).unwrap();
            let bytes = original.code_projection();
            let imported = graph.check_native_code_projection(0, &bytes).unwrap();
            assert_eq!(imported.root_entry(), entry);
            assert_eq!(imported.members()[0].executable, executable);
            assert_eq!(imported.members(), original.members());
            assert_eq!(imported.edges(), original.edges());
        }
        let mut mismatched = graph
            .native_code_closure(0, 1, 1)
            .unwrap()
            .code_projection();
        mismatched[..2].fill(0); // Entry 0 does not select executable 1.
        assert!(graph.check_native_code_projection(0, &mismatched).is_err());
    });
}

#[test]
fn native_code_closure_does_not_follow_service_cycle_into_code() {
    let ca = interface_contract([10, 0], 1, false);
    let cb = interface_contract([11, 0], 1, false);
    let a = service_node([10; 32], &ca, &[service_req(&cb)], false);
    let b = service_node([11; 32], &cb, &[service_req(&ca)], false);
    let provider = Fixture::provider();
    let content = [runtime_edge(0, 2), runtime_edge(1, 2)];
    let services = [service_edge(0, 1, [11, 0]), service_edge(1, 0, [10, 0])];
    with_checked(&[&a, &b, &provider], &content, &services, |graph| {
        let closure = graph.native_code_closure(0, 0, 0).unwrap();
        // service_node uses the existing ELF's zero service mask. The service
        // cycle is therefore retained by the checked graph but not selected by
        // this executable and cannot add either service provider as code.
        assert!(closure.services().is_empty());
        assert_eq!(closure.members().len(), 2);
        assert_eq!(closure.edges().len(), 1);
        assert_eq!(closure.members()[1].node, 2);
    });
    let a = selected_service_node([10; 32], &ca, &[service_req(&cb)]);
    let b = selected_service_node([11; 32], &cb, &[service_req(&ca)]);
    with_checked(&[&a, &b, &provider], &content, &services, |graph| {
        for root in 0..2 {
            let closure = graph.native_code_closure(root, 0, 0).unwrap();
            assert_eq!(closure.members().len(), 2);
            assert_eq!(closure.members()[0].node, root);
            assert_eq!(closure.members()[1].node, 2);
            assert_eq!(closure.edges().len(), 1);
            assert_eq!(closure.services().len(), 1);
            assert_eq!(closure.services()[0].member, 0);
            assert_eq!(closure.services()[0].binding, services[root as usize]);
        }
    });
}

#[test]
fn native_code_closure_keeps_selected_service_use_outside_code() {
    let ca = interface_contract([10, 0], 1, false);
    let cb = interface_contract([11, 0], 1, false);
    let root = selected_service_node([10; 32], &ca, &[service_req(&cb)]);
    let provider_a = service_node([11; 32], &cb, &[], false);
    let provider_b = service_node([12; 32], &cb, &[], false);
    let native = Fixture::provider();
    let content = [runtime_edge(0, 3), runtime_edge(1, 3), runtime_edge(2, 3)];
    let services_a = [service_edge(0, 1, [11, 0])];
    let services_b = [service_edge(0, 2, [11, 0])];
    let closure_a = with_checked(
        &[&root, &provider_a, &provider_b, &native],
        &content,
        &services_a,
        |graph| graph.native_code_closure(0, 0, 0).unwrap(),
    );
    // The derived closure owns its metadata; no checked graph borrow escapes.
    let projection_a = closure_a.code_projection();
    assert_eq!(closure_a.members().len(), 2);
    assert_eq!(closure_a.services().len(), 1);
    assert_eq!(closure_a.services()[0].member, 0);
    assert_eq!(closure_a.services()[0].binding, services_a[0]);
    assert_eq!(closure_a.members()[1].node, 3);
    let projection_b = with_checked(
        &[&root, &provider_a, &provider_b, &native],
        &content,
        &services_b,
        |graph| {
            // The old code-only bytes are valid here, but imported service uses
            // must come from this graph's different provider selection.
            let closure = graph
                .check_native_code_projection(0, &projection_a)
                .unwrap();
            assert_eq!(closure.services().len(), 1);
            assert_eq!(closure.services()[0].member, 0);
            assert_eq!(closure.services()[0].binding, services_b[0]);
            closure.code_projection()
        },
    );
    assert_eq!(projection_a, projection_b);
}

#[test]
fn service_cycle_is_invariant_under_relabelling_and_preserves_shared_nodes() {
    fn check_import(
        packages: &[&Fixture],
        content: &[ContentBinding],
        services: &[ServiceBinding],
        root: u16,
    ) {
        let objects: Vec<Vec<&[u8]>> = packages
            .iter()
            .map(|p| p.objects.iter().map(Vec::as_slice).collect())
            .collect();
        let inputs: Vec<_> = packages
            .iter()
            .zip(&objects)
            .map(|(p, objects)| PackageInput {
                manifest: &p.manifest,
                objects,
                provenance: &p.provenance,
            })
            .collect();
        let graph = DependencyBindings::check(&inputs, content, services, 1, &keys()).unwrap();
        let encoded = graph.dependency_forest(&[root]).unwrap();
        let parsed =
            shared::dependency_forest::DependencyForest::parse(encoded.as_bytes()).unwrap();
        let mut order: Vec<_> = (0..inputs.len())
            .filter(|&i| encoded.node_ordinal(i as u16).is_some())
            .collect();
        order.sort_unstable_by_key(|&i| encoded.node_ordinal(i as u16).unwrap());
        let canonical: Vec<_> = order
            .into_iter()
            .map(|i| PackageInput {
                manifest: inputs[i].manifest,
                objects: inputs[i].objects,
                provenance: inputs[i].provenance,
            })
            .collect();
        let restored = DependencyBindings::check_forest(&parsed, &canonical, 1, &keys()).unwrap();
        assert_eq!(
            restored
                .dependency_forest(&[parsed.root(0).unwrap()])
                .unwrap()
                .as_bytes(),
            encoded.as_bytes()
        );
    }
    let ca = interface_contract([10, 0], 1, false);
    let cb = interface_contract([11, 0], 1, false);
    let a = service_node([10; 32], &ca, &[service_req(&cb)], false);
    let b = service_node([11; 32], &cb, &[service_req(&ca)], false);
    let p = Fixture::provider();
    let content = [runtime_edge(0, 2), runtime_edge(1, 2)];
    let services = [service_edge(0, 1, [11, 0]), service_edge(1, 0, [10, 0])];
    let original = project(&[&a, &b, &p], &content, &services, 0).unwrap();
    let mounts = mount_summary(&[&a, &b, &p], &content, &services, 0).unwrap();
    assert_eq!(
        mounts.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
        vec!["/app", "/deps/answer"]
    );
    assert_eq!(mounts[1].1, p.revision());
    // BFS A, shared runtime P, then B: Content precedes Service. B points
    // back to A and to that same P; no recursive hash and no duplicate P.
    assert_eq!(original.len(), 2 + 3 * 36 + 2 * 12 + 2 * 24);
    assert_eq!(&original[..2], &3u16.to_le_bytes());
    assert_eq!(&original[2..34], &a.revision());
    assert_eq!(&original[74..106], &p.revision());
    assert_eq!(&original[110..142], &b.revision());
    let inputs = [&a, &b, &p];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let index = |old| order.iter().position(|&i| i == old).unwrap() as u16;
        let mut c = [
            runtime_edge(index(0), index(2)),
            runtime_edge(index(1), index(2)),
        ];
        c.sort_by_key(|e| (e.consumer, e.slot));
        let mut s = [
            service_edge(index(0), index(1), [11, 0]),
            service_edge(index(1), index(0), [10, 0]),
        ];
        s.sort_by_key(|e| (e.consumer, e.interface_id));
        assert_eq!(
            project(&order.map(|i| inputs[i]), &c, &s, index(0)),
            Ok(original.clone())
        );
        check_import(&order.map(|i| inputs[i]), &c, &s, index(0));
    }
    // Byte-identical explicit provider nodes remain distinct. The same input
    // set can either share node 2 or split the choices across nodes 2 and 3.
    assert_eq!(
        project(&[&a, &b, &p, &p], &content, &services, 0),
        Ok(original.clone())
    );
    let split = project(
        &[&a, &b, &p, &p],
        &[runtime_edge(0, 2), runtime_edge(1, 3)],
        &services,
        0,
    )
    .unwrap();
    assert_eq!(&split[..2], &4u16.to_le_bytes());
    assert_ne!(original, split);
    let relabelled_split = project(
        &[&p, &b, &p, &a],
        &[runtime_edge(1, 2), runtime_edge(3, 0)],
        &[service_edge(1, 3, [10, 0]), service_edge(3, 1, [11, 0])],
        3,
    )
    .unwrap();
    assert_eq!(split, relabelled_split);
}

#[test]
fn full_capacity_cycle_uses_bounded_back_references() {
    let contract = interface_contract([10, 0], 1, false);
    let node = service_node([10; 32], &contract, &[service_req(&contract)], false);
    let p = Fixture::provider();
    // 63 service nodes plus one shared Native provider; every input is reached.
    let mut inputs = vec![&node; 63];
    inputs.push(&p);
    let content: Vec<_> = (0..63).map(|n| runtime_edge(n, 63)).collect();
    let services: Vec<_> = (0..63)
        .map(|n| service_edge(n, (n + 1) % 63, [10, 0]))
        .collect();
    let bytes = project(&inputs, &content, &services, 62).unwrap();
    assert_eq!(&bytes[..2], &64u16.to_le_bytes());
    assert_eq!(bytes.len(), 2 + 64 * 36 + 63 * (12 + 24));
    assert_eq!(project(&inputs, &content, &services, 0), Ok(bytes));
}
#[test]
fn service_choices_require_exact_contract_and_the_declared_entry_variant() {
    let ca = interface_contract([10, 0], 1, false);
    let cb = interface_contract([11, 0], 1, false);
    let a = service_node([10; 32], &ca, &[service_req(&cb)], false);
    let b = service_node([11; 32], &cb, &[], true);
    let p = Fixture::provider();
    let content = [runtime_edge(0, 2), runtime_edge(1, 2)];
    let edge = service_edge(0, 1, [11, 0]);
    project(&[&a, &b, &p], &content, &[edge], 0).unwrap();
    for bad_contract in [
        interface_contract([12, 0], 1, false),
        interface_contract([11, 0], 2, false),
        interface_contract([11, 0], 1, true),
    ] {
        let wrong = service_node([11; 32], &bad_contract, &[], true);
        assert_eq!(
            project(&[&a, &wrong, &p], &content, &[edge], 0),
            Err(Error::Provider)
        );
    }
    for executable in [1, 64, u16::MAX] {
        assert_eq!(
            project(
                &[&a, &b, &p],
                &content,
                &[ServiceBinding { executable, ..edge }],
                0
            ),
            Err(Error::Variant)
        );
    }
    for bad in [
        ServiceBinding {
            provider: 3,
            ..edge
        },
        ServiceBinding {
            provided_interface: 1,
            ..edge
        },
    ] {
        assert_eq!(
            project(&[&a, &b, &p], &content, &[bad], 0),
            Err(Error::Reference)
        );
    }
    assert_eq!(
        project(&[&a, &b, &p], &content, &[], 0),
        Err(Error::Coverage)
    );
    assert_eq!(
        project(&[&a, &b, &p], &content, &[edge, edge], 0),
        Err(Error::Order)
    );
    assert_eq!(
        project(
            &[&a, &b, &p],
            &content,
            &[ServiceBinding {
                interface_id: [11, 1],
                ..edge
            }],
            0
        ),
        Err(Error::Coverage)
    );
}

#[test]
fn resource_policy_changes_leave_the_same_complete_package_and_provenance_valid() {
    use shared::interface_policy::{resolve_resources, OperationResourceLimits};
    use shared::invocation_policy::{
        encode_invocation_policy_rule, InvocationBudgetProfile as Budget,
        InvocationPolicyDecisionProfile, InvocationPolicyRuleProfile,
    };
    let interface = interface_contract([10, 0], 1, false);
    let contract = InterfaceContract::parse(&interface).unwrap();
    let package = service_node([10; 32], &interface, &[], false);
    let self_revision = package.revision();
    let provenance = package.provenance.clone();
    let candidates: Vec<_> = (0..contract.operation_count())
        .map(|i| {
            let op = contract.operation(i).unwrap();
            InvocationPolicyRuleProfile {
                ordinary_phase: 0,
                operation: op.operation,
                mode: op.semantics.kernel_mode(),
                call_kind: op.call_kind,
                minimum_inline_words: op.request_inline[0],
                maximum_inline_words: op.request_inline[1],
                minimum_descriptor_words: op.request_descriptor[0],
                maximum_descriptor_words: op.request_descriptor[1],
                attachment_count: op.request_attachment_count,
                attachments: op.request_attachments,
                decision: InvocationPolicyDecisionProfile {
                    operation_units: 1,
                    maximum_call_ticks: 100,
                    reservation: Budget::new(10, 1, 0, 0),
                    per_origin_outstanding_limit: 4,
                    per_origin_budget_limit: Budget::new(40, 4, 0, 0),
                    maximum_delegation_depth: 0,
                    bulk_terminal_disposition: op.bulk_terminal,
                },
            }
        })
        .collect();
    let mut limits: Vec<_> = candidates
        .iter()
        .map(|rule| OperationResourceLimits {
            operation: rule.operation,
            mode: rule.mode,
            call_kind: rule.call_kind,
            maximum_call_ticks: 100,
            maximum_reservation: rule.decision.reservation,
            per_origin_outstanding_limit: 4,
            per_origin_budget_limit: rule.decision.per_origin_budget_limit,
            maximum_delegation_depth: 0,
        })
        .collect();
    let mut first = candidates.clone();
    resolve_resources(&contract, &candidates, &limits, &mut first).unwrap();
    limits[0].per_origin_outstanding_limit = 2;
    limits[0].per_origin_budget_limit = Budget::new(20, 2, 0, 0);
    let mut second = candidates.clone();
    resolve_resources(&contract, &candidates, &limits, &mut second).unwrap();
    assert_ne!(
        encode_invocation_policy_rule(first[0]),
        encode_invocation_policy_rule(second[0])
    );
    assert_eq!(
        first[0].decision.reservation,
        second[0].decision.reservation
    );
    // Both deployment choices use the same complete manifest, original objects
    // and signature. Only the synthetic interface metadata has been introduced
    // by this fixture; this does not claim a running service or installed policy.
    package.check_self();
    assert_eq!(package.revision(), self_revision);
    assert_eq!(package.provenance, provenance);
}

#[test]
fn native_self_binds_full_state_declaration_scope_and_migration_choice() {
    use shared::package_manifest::{State, StateScope};
    use shared::state_schema::{self, Field, StateSchema};
    const SCHEMA: &[u8] = include_bytes!("../../shared/tests/fixtures/state-schema-v1.bin");
    let make = |schema: &[u8], scope, migration_entry| {
        let base = PackageManifest::parse(CM).unwrap();
        let objects = [
            base.object(0).unwrap(),
            base.object(1).unwrap(),
            Object {
                path: "state/schema",
                kind: ObjectKind::StateSchema,
                byte_length: schema.len() as u64,
                hash: manifest::object_hash(schema),
            },
            base.object(2).unwrap(),
        ];
        Fixture::synthetic(
            ManifestInput {
                package_id: base.package_id(),
                version: base.version(),
                objects: &objects,
                executables: &[base.executable(0).unwrap()],
                entries: &[manifest::Entry {
                    contract_object: 3,
                    ..base.entry(0).unwrap()
                }],
                exports: &[],
                interfaces: &[],
                states: &[State {
                    scope,
                    schema_object: 2,
                    migration_entry,
                }],
                aliases: &[base.alias(0).unwrap()],
                content: base.content(),
                services: base.services(),
            },
            vec![
                ANSWER.to_vec(),
                ELF.to_vec(),
                schema.to_vec(),
                ENTRY.to_vec(),
            ],
        )
    };
    // Metadata/synthetic provenance only: the real consumer ELF is not claimed
    // to implement this counter schema or a migration entry's business logic.
    let baseline = make(SCHEMA, StateScope::User, None);
    let scope_changed = make(SCHEMA, StateScope::Workspace, None);
    let migration_changed = make(SCHEMA, StateScope::User, Some(0));
    let original = StateSchema::parse(SCHEMA).unwrap();
    let mut fields = [
        Field::Layout,
        Field::Invariants,
        Field::Initialization,
        Field::Compatibility,
        Field::Migration,
        Field::Concurrency,
    ]
    .map(|f| original.field(f));
    fields[2] =
        "An empty branch initializes counter.dat with counter one in one state transaction.\n";
    let mut schema = vec![0; state_schema::MAX_BYTES];
    let n = state_schema::encode(1, fields, &mut schema).unwrap();
    let schema_changed = make(&schema[..n], StateScope::User, None);
    let provider = Fixture::provider();
    let first = project(&[&baseline, &provider], &[runtime_edge(0, 1)], &[], 0).unwrap();
    for changed in [&scope_changed, &migration_changed, &schema_changed] {
        assert_eq!(baseline.objects[1], changed.objects[1]);
        assert_ne!(baseline.revision(), changed.revision());
        assert_ne!(
            first,
            project(&[changed, &provider], &[runtime_edge(0, 1)], &[], 0).unwrap()
        );
        let m = PackageManifest::parse(&changed.manifest).unwrap();
        let raw: Vec<_> = changed.objects.iter().map(Vec::as_slice).collect();
        assert_eq!(
            packaging::native_elf::verify_package_provenance(
                &m,
                &raw,
                &baseline.provenance,
                1,
                &keys()
            )
            .err(),
            Some(packaging::native_elf::ProvenanceError::Attestation(
                BuildProvenanceError::PackageRevisionMismatch
            ))
        );
    }
}

#[test]
fn native_capabilities_reject_cross_instance_state_writers() {
    use packaging::external_views::ExternalViews;
    use packaging::initial_capability_bindings::{
        Deployment, DeploymentRealm, GrantChoice, GrantLimits, SlotChoice, Source,
    };
    use packaging::namespace_bindings::{
        ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, TmpPolicy,
    };
    use packaging::native_capability_bindings::{
        Error as JointError, InstanceInput, NativeCapabilityBindings,
    };
    use packaging::native_deployment_bindings::{
        ImportError, NativeDeploymentBindings, NativeSelectionProjection, UserLimits,
        WorkspaceIsolation, WorkspacePolicy,
    };
    use packaging::state_bindings::{
        Access, BranchRef, PackageInput as StatePackageInput, StateBinding, StateBindings,
    };
    use shared::environment_policy::EnvironmentPolicy;
    use shared::package_manifest::{State, StateScope};
    use shared::resource_policy::ResourceLimits;
    use shared::state_schema::StateSchema;

    const SCHEMA: &[u8] = include_bytes!("../../shared/tests/fixtures/state-schema-v1.bin");
    let base = PackageManifest::parse(CM).unwrap();
    let make = |scope, id, version| {
        let objects = [
            base.object(0).unwrap(),
            base.object(1).unwrap(),
            Object {
                path: "state/schema",
                kind: ObjectKind::StateSchema,
                byte_length: SCHEMA.len() as u64,
                hash: manifest::object_hash(SCHEMA),
            },
            base.object(2).unwrap(),
        ];
        let entry = manifest::Entry {
            contract_object: 3,
            ..base.entry(0).unwrap()
        };
        Fixture::synthetic(
            ManifestInput {
                package_id: id,
                version,
                objects: &objects,
                executables: &[base.executable(0).unwrap()],
                entries: &[
                    manifest::Entry {
                        name: "first",
                        ..entry
                    },
                    manifest::Entry {
                        name: "second",
                        ..entry
                    },
                ],
                exports: &[],
                interfaces: &[],
                states: &[State {
                    scope,
                    schema_object: 2,
                    migration_entry: Some(0),
                }],
                aliases: &[base.alias(0).unwrap()],
                content: base.content(),
                services: base.services(),
            },
            vec![
                ANSWER.to_vec(),
                ELF.to_vec(),
                SCHEMA.to_vec(),
                ENTRY.to_vec(),
            ],
        )
    };
    let limits = GrantLimits {
        rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
        operation_budget: 10,
        max_lease_ticks: 100,
        delegation_depth: 0,
    };
    let choices = [
        SlotChoice {
            target_slot: 0,
            grant: Some(GrantChoice {
                source: Source::ProcessSelf,
                limits,
            }),
        },
        SlotChoice {
            target_slot: 1,
            grant: Some(GrantChoice {
                source: Source::Namespace,
                limits,
            }),
        },
    ];
    for scope in [StateScope::User, StateScope::Workspace] {
        let left_package = make(scope, base.package_id(), V1);
        // Same self at distinct nodes; changed revision; another logical package;
        // two entries on one graph node. None of these is a branch writer key.
        for variant in 0..4 {
            let right_package = make(
                scope,
                if variant == 2 {
                    [0x55; 32]
                } else {
                    base.package_id()
                },
                if variant == 1 {
                    PackageVersion::new(2, 0, 0)
                } else {
                    V1
                },
            );
            if variant == 1 {
                assert_ne!(left_package.revision(), right_package.revision());
            }
            let runtime = Fixture::provider();
            let packages = if variant == 3 {
                vec![&left_package, &runtime]
            } else {
                vec![&left_package, &right_package, &runtime]
            };
            let roots = [0u16, if variant == 3 { 0 } else { 1 }];
            let runtime_node = (packages.len() - 1) as u16;
            let objects: Vec<Vec<_>> = packages
                .iter()
                .map(|p| p.objects.iter().map(Vec::as_slice).collect())
                .collect();
            let graph_inputs: Vec<_> = packages
                .iter()
                .zip(&objects)
                .map(|(p, objects)| PackageInput {
                    manifest: &p.manifest,
                    objects,
                    provenance: &p.provenance,
                })
                .collect();
            let content: Vec<_> = (0..runtime_node)
                .map(|node| runtime_edge(node, runtime_node))
                .collect();
            let graph =
                DependencyBindings::check(&graph_inputs, &content, &[], 1, &keys()).unwrap();
            let external = ExternalViews::check(&[]).unwrap();
            use Access::{ReadOnly as RO, ReadWrite as RW};
            // Access pair, right workspace/user/branch, conflict for same logical
            // package. Workspace-scoped state ignores the deployment's user.
            let cases = [
                (RW, RW, 7, 11, 1, true),
                (RW, RO, 7, 11, 1, false),
                (RO, RW, 7, 11, 1, false),
                (RO, RO, 7, 11, 1, false),
                (RW, RW, 7, 11, 2, false),
                (RW, RW, 8, 11, 1, false),
                (RW, RW, 7, 12, 1, scope == StateScope::Workspace),
            ];
            for (case, (left_access, right_access, workspace, user, branch, conflict)) in
                cases.into_iter().enumerate()
            {
                let deployments = [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "left",
                    },
                    Deployment {
                        workspace,
                        realm: DeploymentRealm::User(user),
                        key: "right",
                    },
                ];
                let state_for = |index: usize, access| {
                    let deployment = deployments[index];
                    let inputs: Vec<_> = graph_inputs
                        .iter()
                        .map(|p| StatePackageInput {
                            manifest: p.manifest,
                            objects: p.objects,
                            workspace: deployment.workspace,
                            user: Some(deployment.realm.user().expect("fixture uses User realm")),
                        })
                        .collect();
                    // All actual packages are checked in each independent state
                    // input; only the namespace's root selects a writer here.
                    let bindings: Vec<_> = (0..runtime_node)
                        .map(|node| StateBinding {
                            node,
                            target: BranchRef {
                                workspace: deployment.workspace,
                                user: (scope == StateScope::User).then_some(
                                    deployment.realm.user().expect("fixture uses User realm"),
                                ),
                                package_id: PackageManifest::parse(
                                    graph_inputs[usize::from(node)].manifest,
                                )
                                .unwrap()
                                .package_id(),
                                branch: if index == 0 { 1 } else { branch },
                            },
                            schema_digest: StateSchema::parse(SCHEMA).unwrap().digest(),
                            access: if node == roots[index] { access } else { RO },
                            migration_executable: Some(0),
                        })
                        .collect();
                    StateBindings::check(&inputs, &bindings).unwrap()
                };
                let states = [state_for(0, left_access), state_for(1, right_access)];
                let namespace_for = |index: usize, state: &StateBindings| {
                    let deployment = deployments[index];
                    NamespaceBindings::check(
                        &graph,
                        state,
                        &external,
                        NamespaceInput {
                            node: roots[index],
                            workspace: deployment.workspace,
                            user: Some(deployment.realm.user().expect("fixture uses User realm")),
                            deployment: deployment.key,
                            actions: ActionView {
                                assembler_deployment: "assembler",
                                visibility: ActionVisibility::AllAuthorized,
                            },
                            tmp: TmpPolicy {
                                max_bytes: 0,
                                max_entries: 0,
                            },
                            aliases: &[],
                            data: &[],
                            mounts: &[],
                        },
                    )
                    .unwrap()
                };
                let namespaces = [namespace_for(0, &states[0]), namespace_for(1, &states[1])];
                let inputs = [0, 1].map(|index| InstanceInput {
                    root: roots[index],
                    entry: if variant == 3 && index == 1 { 1 } else { 0 },
                    executable: 0,
                    deployment: deployments[index],
                    namespace: &namespaces[index],
                    uses: &[],
                    policies: &[],
                    choices: &choices,
                    environment: EnvironmentPolicy::NoEnvironment,
                });
                for input in &inputs {
                    NativeCapabilityBindings::check(&graph, &[*input], &[]).unwrap();
                }
                let expected = if conflict && variant != 2 {
                    Some(JointError::State(
                        packaging::state_bindings::Error::DuplicateWriter,
                    ))
                } else {
                    None
                };
                assert_eq!(
                    NativeCapabilityBindings::check(&graph, &inputs, &[]).err(),
                    expected,
                    "scope={scope:?} variant={variant} case={case}"
                );
                assert_eq!(
                    NativeCapabilityBindings::check(&graph, &[inputs[1], inputs[0]], &[]).err(),
                    expected
                );

                if scope == StateScope::User && variant == 0 && case == 1 {
                    // Importing a byte-consistent selection must run the same
                    // joint writer gate, even when both namespaces were rebuilt
                    // successfully using independent state inputs.
                    let resources = ResourceLimits {
                        period_ns: 1000,
                        cpu_time_ns: 100,
                        io_bytes: 100,
                        virtual_pages: 100,
                        preserve_pages: 100,
                        resident_pages: 100,
                        io_queue_entries: 10,
                        processes: 10,
                        threads: 10,
                        handle_entries: 10,
                        inbound_invocations: 10,
                    };
                    let workspaces = [WorkspacePolicy {
                        workspace: 7,
                        isolation: WorkspaceIsolation::VirtualMachine,
                        assembler_deployment: "assembler",
                        limits: resources,
                    }];
                    let users = [UserLimits {
                        workspace: 7,
                        user: 11,
                        limits: resources,
                    }];
                    let caps = NativeCapabilityBindings::check(&graph, &inputs, &[]).unwrap();
                    let selection = NativeDeploymentBindings::check(
                        &caps,
                        &workspaces,
                        &users,
                        &[resources; 2],
                        &[],
                        &[],
                    )
                    .unwrap();
                    let bytes = selection.selection_projection();
                    NativeSelectionProjection::parse(&bytes)
                        .unwrap()
                        .with_checked(&graph, &[&namespaces[0], &namespaces[1]], |checked| {
                            assert_eq!(checked.selection_projection(), bytes)
                        })
                        .unwrap();
                    let writable_state = state_for(1, RW);
                    let writable_namespace = namespace_for(1, &writable_state);
                    let original_namespace = namespaces[1].namespace_projection();
                    let replacement = writable_namespace.namespace_projection();
                    assert_eq!(original_namespace.len(), replacement.len());
                    let at = bytes
                        .windows(original_namespace.len())
                        .position(|part| part == original_namespace)
                        .unwrap();
                    let mut forged = bytes.clone();
                    forged[at..at + replacement.len()].copy_from_slice(&replacement);
                    let called = std::cell::Cell::new(false);
                    assert_eq!(
                        NativeSelectionProjection::parse(&forged)
                            .unwrap()
                            .with_checked(&graph, &[&namespaces[0], &writable_namespace], |_| {
                                called.set(true)
                            }),
                        Err(ImportError::Capabilities(JointError::State(
                            packaging::state_bindings::Error::DuplicateWriter
                        )))
                    );
                    assert!(!called.get());
                }
            }
        }
    }
}

// The following fixtures reuse real ELF code with explicitly synthetic declaration
// changes and signatures. They test assembly inputs, not an implemented IPC service.
mod native_service_assembly {
    mod joint_provider {
        use super::*;
        use packaging::native_capability_bindings::{
            Error as JointError, InstanceInput, NativeCapabilityBindings, ProviderPolicy, SlotRef,
            MAX_INSTANCES,
        };
        use packaging::native_deployment_bindings::BoundaryPolicy;
        use shared::environment_policy::EnvironmentPolicy;

        mod service_boundaries {
            use super::*;
            use packaging::native_deployment_bindings::{BoundaryPolicy, NativeAction};

            fn with_mixed_clients(run: impl FnOnce(&NativeCapabilityBindings<'_>)) {
                with_deployments(
                    None,
                    [
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "app",
                        },
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "provider",
                        },
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "other",
                        },
                    ],
                    |graph, inputs, policies| {
                        let capabilities =
                            NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                        run(&capabilities);
                    },
                );
            }

            fn boundary<'a, 'b>(
                capabilities: &'b NativeCapabilityBindings<'a>,
            ) -> BoundaryPolicy<'a, 'b> {
                let slot = &capabilities.instances()[0].initial().services().slots()[0];
                BoundaryPolicy {
                    client: SlotRef {
                        instance: 0,
                        target_slot: 2,
                    },
                    gateway: GrantRef {
                        workspace: 7,
                        deployment: "gateway-access",
                        grant: 17,
                    },
                    candidates: &slot.candidates,
                    limits: &slot.limits,
                }
            }

            fn check<'a, 'b>(
                capabilities: &'b NativeCapabilityBindings<'a>,
                boundaries: &[BoundaryPolicy<'a, '_>],
            ) -> Result<NativeDeploymentBindings<'a, 'b>, ResourceError> {
                let limits = resource_limits(1_000, 5);
                NativeDeploymentBindings::check(
                    capabilities,
                    &[7, 8].map(|workspace| WorkspacePolicy {
                        workspace,
                        isolation: WorkspaceIsolation::TrustedSandbox,
                        assembler_deployment: "assembler",
                        limits,
                    }),
                    &[7, 8].map(|workspace| UserLimits {
                        workspace,
                        user: 11,
                        limits,
                    }),
                    &[limits; 3],
                    &[],
                    boundaries,
                )
            }

            #[test]
            fn external_targets_recheck_aggregate_inputs_and_exact_declarations() {
                use packaging::native_deployment_bindings::{
                    ImportError, WorkspaceSelectionProjection,
                };
                let deployments = [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    Deployment {
                        workspace: 8,
                        realm: DeploymentRealm::User(11),
                        key: "provider",
                    },
                    Deployment {
                        workspace: 8,
                        realm: DeploymentRealm::User(11),
                        key: "other",
                    },
                ];
                with_deployments(None, deployments, |graph, inputs, policies| {
                    let capabilities =
                        NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                    let selected = check(&capabilities, &[boundary(&capabilities)]).unwrap();
                    let expected = vec![NativeInstanceMatch {
                        previous: 1,
                        current: 1,
                    }];
                    assert_eq!(
                        selected.check_external_targets(7, &selected).unwrap(),
                        expected
                    );

                    // A client's original policy changes without narrowing the
                    // shared result. Its own choices are not target P's choices.
                    let mut limits = inputs[0].policies[0].limits.to_vec();
                    limits[0].maximum_call_ticks -= 1;
                    let client_policy = [ServiceSlotPolicy {
                        limits: &limits,
                        ..inputs[0].policies[0]
                    }];
                    let mut changed = inputs.to_vec();
                    changed[0].policies = &client_policy;
                    let checked =
                        NativeCapabilityBindings::check(graph, &changed, policies).unwrap();
                    let evidence = check(&checked, &[boundary(&checked)]).unwrap();
                    assert_eq!(
                        capabilities.providers()[0].effective,
                        checked.providers()[0].effective
                    );
                    // Workspace 8 owns P and its local client, but not the
                    // incoming workspace 7 client whose original limit changed.
                    let owner = selected.workspaces()[1];
                    assert_eq!(
                        selected.workspace_selection_projection(owner),
                        evidence.workspace_selection_projection(owner)
                    );
                    let owner_bytes = selected.workspace_selection_projection(owner).unwrap();
                    WorkspaceSelectionProjection::parse(&owner_bytes)
                        .unwrap()
                        .check(owner, &evidence)
                        .unwrap();
                    let remote_owner = selected.workspaces()[0];
                    let remote_source = selected
                        .workspace_selection_projection(remote_owner)
                        .unwrap();
                    let remote = WorkspaceSelectionProjection::parse(&remote_source).unwrap();
                    assert!(!remote.remote_instances().is_empty());
                    assert_eq!(
                        remote.with_checked_local(remote_owner, graph, &[], |_| {
                            panic!("remote witness reached local callback")
                        }),
                        Err(ImportError::Mismatch)
                    );
                    let empty_owner = WorkspacePolicy {
                        workspace: 99,
                        ..owner
                    };
                    let empty_source = selected
                        .workspace_selection_projection(empty_owner)
                        .unwrap();
                    WorkspaceSelectionProjection::parse(&empty_source)
                        .unwrap()
                        .with_checked_local(empty_owner, graph, &[], |empty| {
                            assert!(empty.capabilities().instances().is_empty());
                            assert!(empty.actions().is_empty());
                        })
                        .unwrap();
                    assert_ne!(
                        selected.selection_projection(),
                        evidence.selection_projection()
                    );
                    assert_eq!(
                        selected.check_external_targets(7, &evidence).unwrap(),
                        expected
                    );

                    // A contributing client actually tightens P. A checked but
                    // different final is not a replacement for the pinned target.
                    let mut tight_limits = inputs[2].policies[0].limits.to_vec();
                    tight_limits[0].maximum_call_ticks -= 1;
                    let tight_policy = [ServiceSlotPolicy {
                        limits: &tight_limits,
                        ..inputs[2].policies[0]
                    }];
                    let mut tighter = inputs.to_vec();
                    tighter[2].policies = &tight_policy;
                    let checked =
                        NativeCapabilityBindings::check(graph, &tighter, policies).unwrap();
                    let evidence = check(&checked, &[boundary(&checked)]).unwrap();
                    assert_ne!(
                        capabilities.providers()[0].effective,
                        checked.providers()[0].effective
                    );
                    let owner = selected.workspaces()[0];
                    assert_ne!(
                        selected.workspace_selection_projection(owner),
                        evidence.workspace_selection_projection(owner)
                    );
                    let owner_bytes = selected.workspace_selection_projection(owner).unwrap();
                    assert_eq!(
                        WorkspaceSelectionProjection::parse(&owner_bytes)
                            .unwrap()
                            .check(owner, &evidence),
                        Err(ImportError::Deployment(ResourceError::WorkspaceSelection))
                    );
                    assert_eq!(
                        selected.check_external_targets(7, &evidence),
                        Err(ResourceError::ExternalTarget)
                    );

                    // P's original policy is part of its own exact selection,
                    // even when another client's bound leaves final unchanged.
                    let mut provider_candidates = policies[0].candidates.to_vec();
                    provider_candidates[0].decision.maximum_call_ticks += 1;
                    let mut changed_policies = policies.to_vec();
                    changed_policies[0].candidates = &provider_candidates;
                    let checked =
                        NativeCapabilityBindings::check(graph, inputs, &changed_policies).unwrap();
                    let evidence = check(&checked, &[boundary(&checked)]).unwrap();
                    assert_ne!(
                        selected.workspace_selection_projection(selected.workspaces()[0]),
                        evidence.workspace_selection_projection(evidence.workspaces()[0])
                    );
                    assert_eq!(
                        capabilities.providers()[0].effective,
                        checked.providers()[0].effective
                    );
                    assert_eq!(
                        selected.check_external_targets(7, &evidence),
                        Err(ResourceError::ExternalTarget)
                    );

                    let empty = NativeCapabilityBindings::check(graph, &[], &[]).unwrap();
                    let empty =
                        NativeDeploymentBindings::check(&empty, &[], &[], &[], &[], &[]).unwrap();
                    assert_eq!(
                        selected.check_external_targets(7, &empty),
                        Err(ResourceError::ExternalTarget)
                    );
                    assert_eq!(
                        empty.check_external_targets(7, &selected),
                        Err(ResourceError::Reference)
                    );
                    assert_eq!(
                        selected.check_external_targets(0, &selected),
                        Err(ResourceError::Reference)
                    );
                    assert_eq!(
                        selected.check_external_targets(9, &selected),
                        Err(ResourceError::Reference)
                    );
                    // Workspace 8 has only a local client, hence no external targets.
                    assert_eq!(selected.check_external_targets(8, &empty).unwrap(), []);

                    let mut renamed = deployments;
                    renamed[1].key = "renamed-provider";
                    with_deployments(None, renamed, |graph, inputs, policies| {
                        let checked =
                            NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                        let evidence = check(&checked, &[boundary(&checked)]).unwrap();
                        // Related bytes omit declaration names. The target check
                        // must still bind the exact workspace/declaration key.
                        assert_eq!(
                            selected.related_projection(1),
                            evidence.related_projection(1)
                        );
                        assert_eq!(
                            selected.check_external_targets(7, &evidence),
                            Err(ResourceError::ExternalTarget)
                        );
                    });
                });
            }

            #[test]
            fn boundary_coverage_is_exact_even_for_two_trusted_sandboxes() {
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    assert!(check(capabilities, &[route]).is_ok());
                    assert_eq!(
                        check(capabilities, &[]).err(),
                        Some(ResourceError::BoundaryCoverage)
                    );
                    assert_eq!(
                        check(capabilities, &[route, route]).err(),
                        Some(ResourceError::BoundaryCoverage)
                    );
                    for client in [
                        SlotRef {
                            instance: 2,
                            target_slot: 2,
                        }, // Local client of the same provider.
                        SlotRef {
                            instance: 1,
                            target_slot: 4,
                        }, // Receiving slot, not a client.
                        SlotRef {
                            instance: 0,
                            target_slot: 9,
                        }, // Undeclared client slot.
                        SlotRef {
                            instance: 3,
                            target_slot: 2,
                        },
                    ] {
                        assert_eq!(
                            check(capabilities, &[BoundaryPolicy { client, ..route }]).err(),
                            Some(ResourceError::BoundaryCoverage)
                        );
                    }
                    for gateway in [
                        GrantRef {
                            workspace: 0,
                            ..route.gateway
                        },
                        GrantRef {
                            grant: 0,
                            ..route.gateway
                        },
                        GrantRef {
                            deployment: "bad/source",
                            ..route.gateway
                        },
                    ] {
                        assert_eq!(
                            check(capabilities, &[BoundaryPolicy { gateway, ..route }]).err(),
                            Some(ResourceError::BoundarySource)
                        );
                    }
                });
            }

            #[test]
            fn complete_selection_pin_rejects_added_external_reverse_client() {
                use packaging::initial_capability_bindings::{Deployment, GrantRef};
                use packaging::native_capability_bindings::NativeCapabilityBindings;
                use packaging::native_capability_bindings::SlotRef;
                use packaging::native_deployment_bindings::{
                    BoundaryPolicy, NativeDeploymentBindings, UserLimits, WorkspaceIsolation,
                    WorkspacePolicy,
                };
                use shared::boot_native_source::{BootNativeSourceSelection, Error as SourceError};
                use shared::native_action::{DeploymentRealm, NativeActionReference};
                use shared::raw_store::{raw_store_object_id, RawStoreDomainId};
                use shared::startup_abi::EntryContractId;

                let deployments = [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "provider",
                    },
                    Deployment {
                        workspace: 8,
                        realm: DeploymentRealm::User(11),
                        key: "other",
                    },
                ];
                with_deployment_sources(
                    None,
                    deployments,
                    ["assembler"; 3],
                    |graph, inputs, provider_policies, _packages| {
                        // Baseline: owner-local app and provider only.
                        let baseline_capabilities =
                            NativeCapabilityBindings::check(graph, &inputs[..2], provider_policies)
                                .unwrap();

                        // Add the existing external client. Reuse the owner's exact per-client
                        // policy: intersecting the same checked bounds twice is idempotent.
                        let mut with_external = inputs.to_vec();
                        with_external[2].policies = inputs[0].policies;
                        let added_capabilities = NativeCapabilityBindings::check(
                            graph,
                            &with_external,
                            provider_policies,
                        )
                        .unwrap();

                        let aggregate = |capabilities: &NativeCapabilityBindings<'_>| {
                            capabilities
                                .providers()
                                .iter()
                                .map(|provider| {
                                    (
                                        provider.slot,
                                        provider.provided_interface,
                                        provider.candidates.clone(),
                                        provider.limits.clone(),
                                        provider.effective.clone(),
                                    )
                                })
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(
                            aggregate(&baseline_capabilities),
                            aggregate(&added_capabilities)
                        );
                        let shared_provider = |capabilities: &NativeCapabilityBindings<'_>| {
                            capabilities
                                .providers()
                                .iter()
                                .find(|provider| {
                                    provider
                                        .clients
                                        .iter()
                                        .any(|client| client.target_slot == 2)
                                })
                                .unwrap()
                                .clients
                                .clone()
                        };
                        assert_eq!(shared_provider(&baseline_capabilities).len(), 1);
                        assert!(shared_provider(&added_capabilities).contains(&SlotRef {
                            instance: 2,
                            target_slot: 2,
                        }));

                        let limits = resource_limits(1_000, 5);
                        let owner = WorkspacePolicy {
                            workspace: 7,
                            isolation: WorkspaceIsolation::TrustedSandbox,
                            assembler_deployment: "assembler",
                            limits,
                        };
                        let baseline = NativeDeploymentBindings::check(
                            &baseline_capabilities,
                            &[owner],
                            &[UserLimits {
                                workspace: 7,
                                user: 11,
                                limits,
                            }],
                            &[limits; 2],
                            &[],
                            &[],
                        )
                        .unwrap();

                        // This is the only new cross-workspace client slot (instance 2 ->
                        // provider instance 1); deployment checking requires its boundary row.
                        let external_slot = &added_capabilities.instances()[2]
                            .initial()
                            .services()
                            .slots()[0];
                        let external_boundary = BoundaryPolicy {
                            client: SlotRef {
                                instance: 2,
                                target_slot: 2,
                            },
                            gateway: GrantRef {
                                workspace: 8,
                                deployment: "gateway-access",
                                grant: 17,
                            },
                            candidates: &external_slot.candidates,
                            limits: &external_slot.limits,
                        };
                        let added = check(&added_capabilities, &[external_boundary]).unwrap();

                        let baseline_owner =
                            baseline.workspace_selection_projection(owner).unwrap();
                        let added_owner = added.workspace_selection_projection(owner).unwrap();
                        assert_eq!(baseline_owner, added_owner);
                        let baseline_complete = baseline.selection_projection();
                        let added_complete = added.selection_projection();
                        assert_ne!(baseline_complete, added_complete);

                        // The test composition remains User(11). This selector is an
                        // independently constructed SYSTEM pin fixture solely for exercising
                        // complete-selection ObjectId mismatch behavior; it proves no F1
                        // local-System, package-owner, or empty-set admission premise.
                        let source = BootNativeSourceSelection::new(
                            owner,
                            1,
                            RawStoreDomainId::new(4).unwrap(),
                            baseline_owner.len() as u64,
                            NativeActionReference {
                                source_object_id: raw_store_object_id(&baseline_owner),
                                realm: DeploymentRealm::System,
                                name: "run",
                            },
                            EntryContractId::new([0x61; 16]).unwrap(),
                            limits,
                            raw_store_object_id(&baseline_complete),
                        )
                        .unwrap();
                        assert_eq!(source.check_complete_selection(&baseline_complete), Ok(()));
                        assert_eq!(
                            source.check_complete_selection(&added_complete),
                            Err(SourceError::Composition)
                        );
                    },
                );
            }

            #[test]
            fn external_targets_deduplicate_multiple_cross_workspace_clients() {
                with_deployments(
                    None,
                    [
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "app",
                        },
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "provider",
                        },
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "other",
                        },
                    ],
                    |graph, inputs, policies| {
                        let capabilities =
                            NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                        let first = boundary(&capabilities);
                        let slot = &capabilities.instances()[2].initial().services().slots()[0];
                        let second = BoundaryPolicy {
                            client: SlotRef {
                                instance: 2,
                                target_slot: 2,
                            },
                            candidates: &slot.candidates,
                            limits: &slot.limits,
                            ..first
                        };
                        let selected = check(&capabilities, &[first, second]).unwrap();
                        assert_eq!(selected.boundaries().len(), 2);
                        assert_eq!(
                            selected.check_external_targets(7, &selected).unwrap(),
                            [NativeInstanceMatch {
                                previous: 1,
                                current: 1
                            }]
                        );
                    },
                );
            }

            #[test]
            fn boundary_uses_complete_contract_and_never_rewrites_shared_provider() {
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    let original_providers: Vec<_> = capabilities
                        .providers()
                        .iter()
                        .map(|p| p.effective.clone())
                        .collect();
                    let base = check(capabilities, &[route]).unwrap();
                    let receiving = capabilities
                        .providers()
                        .iter()
                        .find(|p| {
                            p.slot
                                == SlotRef {
                                    instance: 1,
                                    target_slot: 4,
                                }
                        })
                        .unwrap();
                    assert_eq!(base.boundaries()[0].effective, receiving.effective);
                    assert!(receiving
                        .effective
                        .iter()
                        .all(|r| r.decision.maximum_call_ticks == 25));
                    let mut limits = route.limits.to_vec();
                    for row in &mut limits {
                        row.maximum_call_ticks = 20;
                    }
                    let narrow = check(
                        capabilities,
                        &[BoundaryPolicy {
                            limits: &limits,
                            ..route
                        }],
                    )
                    .unwrap();
                    assert!(narrow.boundaries()[0]
                        .effective
                        .iter()
                        .all(|r| r.decision.maximum_call_ticks == 20));
                    assert_eq!(
                        capabilities
                            .providers()
                            .iter()
                            .map(|p| p.effective.clone())
                            .collect::<Vec<_>>(),
                        original_providers
                    );

                    assert_eq!(
                        check(
                            capabilities,
                            &[BoundaryPolicy {
                                candidates: &route.candidates[1..],
                                ..route
                            }]
                        )
                        .err(),
                        Some(ResourceError::Policy(
                            shared::interface_policy::Error::Coverage
                        ))
                    );
                    assert_eq!(
                        check(
                            capabilities,
                            &[BoundaryPolicy {
                                limits: &route.limits[1..],
                                ..route
                            }]
                        )
                        .err(),
                        Some(ResourceError::Policy(
                            shared::interface_policy::Error::Coverage
                        ))
                    );
                    let mut wrong_limits = route.limits.to_vec();
                    wrong_limits[0].maximum_reservation = Budget::new(9, 1, 0, 0);
                    assert_eq!(
                        check(
                            capabilities,
                            &[BoundaryPolicy {
                                limits: &wrong_limits,
                                ..route
                            }]
                        )
                        .err(),
                        Some(ResourceError::Policy(
                            shared::interface_policy::Error::Resources
                        ))
                    );
                    let mut wrong_contract = route.candidates.to_vec();
                    wrong_contract[0].operation = shared::kernel_abi::OperationId(u32::MAX);
                    assert!(check(
                        capabilities,
                        &[BoundaryPolicy {
                            candidates: &wrong_contract,
                            ..route
                        }]
                    )
                    .is_err());
                    let mut wrong_cost = route.candidates.to_vec();
                    wrong_cost[0].decision.operation_units += 1;
                    assert!(check(
                        capabilities,
                        &[BoundaryPolicy {
                            candidates: &wrong_cost,
                            ..route
                        }]
                    )
                    .is_err());
                    assert_eq!(
                        capabilities
                            .providers()
                            .iter()
                            .map(|p| p.effective.clone())
                            .collect::<Vec<_>>(),
                        original_providers
                    );
                });
            }

            #[test]
            fn boundary_changes_only_its_forward_dependents_even_when_final_is_equal() {
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    let base = check(capabilities, &[route]).unwrap();
                    let mut candidates = route.candidates.to_vec();
                    candidates[0].decision.maximum_call_ticks += 1;
                    let mut limits = route.limits.to_vec();
                    limits[0].maximum_call_ticks += 1;
                    let mut narrowed = route.limits.to_vec();
                    narrowed[0].maximum_call_ticks = 20;
                    let changes = [
                        BoundaryPolicy {
                            gateway: GrantRef {
                                grant: 18,
                                ..route.gateway
                            },
                            ..route
                        },
                        BoundaryPolicy {
                            gateway: GrantRef {
                                workspace: 9,
                                ..route.gateway
                            },
                            ..route
                        },
                        BoundaryPolicy {
                            gateway: GrantRef {
                                deployment: "another-gateway-access",
                                ..route.gateway
                            },
                            ..route
                        },
                        BoundaryPolicy {
                            candidates: &candidates,
                            ..route
                        },
                        BoundaryPolicy {
                            limits: &limits,
                            ..route
                        },
                        BoundaryPolicy {
                            limits: &narrowed,
                            ..route
                        },
                    ];
                    for (index, changed) in changes.iter().enumerate() {
                        let next = check(capabilities, &[*changed]).unwrap();
                        if index != changes.len() - 1 {
                            assert_eq!(
                                base.boundaries()[0].effective,
                                next.boundaries()[0].effective
                            );
                        } else {
                            assert_ne!(
                                base.boundaries()[0].effective,
                                next.boundaries()[0].effective
                            );
                        }
                        assert_ne!(base.selection_projection(), next.selection_projection());
                        assert_ne!(base.related_projection(0), next.related_projection(0));
                        assert_eq!(base.related_projection(1), next.related_projection(1));
                        assert_eq!(base.related_projection(2), next.related_projection(2));
                        assert_eq!(
                            next.correspondence(&base),
                            vec![
                                NativeInstanceMatch {
                                    previous: 2,
                                    current: 2
                                },
                                NativeInstanceMatch {
                                    previous: 1,
                                    current: 1
                                },
                            ]
                        );
                    }
                });
            }

            #[test]
            fn workspace_forest_validation_matches_complete_parser_without_allocating() {
                use packaging::native_deployment_bindings::WorkspaceSelectionProjection;
                with_mixed_clients(|capabilities| {
                    let checked = check(capabilities, &[boundary(capabilities)]).unwrap();
                    let empty = WorkspacePolicy {
                        workspace: 99,
                        ..checked.workspaces()[0]
                    };
                    for owner in checked.workspaces().iter().copied().chain([empty]) {
                        let bytes = checked.workspace_selection_projection(owner).unwrap();
                        let compare = |input: &[u8]| {
                            let expected = WorkspaceSelectionProjection::parse(input)
                                .map(|parsed| (parsed.owner(), parsed.forest().as_bytes()));
                            let (actual, allocations) = crate::allocation_count::measure(|| {
                                WorkspaceSelectionProjection::validate_forest(input)
                                    .map(|(owner, forest)| (owner, forest.as_bytes()))
                            });
                            assert_eq!(actual, expected);
                            assert_eq!(allocations, 0);
                        };
                        compare(&bytes);
                        for length in 0..bytes.len() {
                            compare(&bytes[..length]);
                        }
                        let mut changed = bytes.clone();
                        for index in 0..bytes.len() {
                            changed[index] ^= 0xff;
                            compare(&changed);
                            changed[index] ^= 0xff;
                        }
                        changed.push(0);
                        compare(&changed);
                    }
                });
            }

            #[test]
            fn workspace_selection_projection_is_owner_scoped_and_canonical() {
                use packaging::native_deployment_bindings::{
                    ImportError, NativeSelectionProjection, WorkspaceSelectionProjection,
                };
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    let checked = check(capabilities, &[route]).unwrap();
                    let owner = checked.workspaces()[0];
                    let bytes = checked.workspace_selection_projection(owner).unwrap();
                    assert_eq!(checked.check_workspace_selection(owner, &bytes), Ok(()));

                    let actions = [
                        NativeAction {
                            name: "local",
                            instance: 0,
                        },
                        NativeAction {
                            name: "remote",
                            instance: 1,
                        },
                    ];
                    let with_actions = NativeDeploymentBindings::check(
                        capabilities,
                        checked.workspaces(),
                        checked.users(),
                        checked.instances(),
                        &actions,
                        &[route],
                    )
                    .unwrap();
                    let owner7 = with_actions.workspaces()[0];
                    let owner8 = with_actions.workspaces()[1];
                    let owner7_bytes = with_actions.workspace_selection_projection(owner7).unwrap();
                    let owner8_bytes = with_actions.workspace_selection_projection(owner8).unwrap();
                    let parsed7 =
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &owner7_bytes,
                        )
                        .unwrap();
                    assert_eq!(parsed7.owner(), owner7);
                    assert_eq!(parsed7.local_instances().len(), 1);
                    assert_eq!(parsed7.remote_instances().len(), 1);
                    parsed7.check(owner7, &with_actions).unwrap();
                    let parsed8 =
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &owner8_bytes,
                        )
                        .unwrap();
                    assert_eq!(parsed8.owner(), owner8);
                    assert_eq!(parsed8.local_instances().len(), 2);
                    assert_eq!(parsed8.remote_instances().len(), 0);
                    parsed8.check(owner8, &with_actions).unwrap();
                    for length in 0..owner7_bytes.len() {
                        assert!(
                            WorkspaceSelectionProjection::parse(&owner7_bytes[..length]).is_err(),
                            "length={length}"
                        );
                    }
                    let mut trailing = owner7_bytes.clone();
                    trailing.push(0);
                    assert!(WorkspaceSelectionProjection::parse(&trailing).is_err());
                    assert!(WorkspaceSelectionProjection::parse(
                        &with_actions.selection_projection()
                    )
                    .is_err());
                    assert!(WorkspaceSelectionProjection::parse(
                        &with_actions.related_projection(0).unwrap()
                    )
                    .is_err());
                    assert!(NativeSelectionProjection::parse(&owner7_bytes).is_err());

                    // Finals and in-range references are only claims at parse
                    // time; complete evidence must reproduce every one of them.
                    let final_rule = shared::invocation_policy::encode_invocation_policy_rule(
                        *capabilities.providers()[0].effective.last().unwrap(),
                    )
                    .unwrap();
                    let at = owner7_bytes
                        .windows(final_rule.len())
                        .rposition(|part| part == final_rule)
                        .unwrap();
                    let mut forged = owner7_bytes.clone();
                    forged[at + 216] ^= 1;
                    assert_eq!(
                        WorkspaceSelectionProjection::parse(&forged)
                            .unwrap()
                            .check(owner7, &with_actions),
                        Err(ImportError::Deployment(ResourceError::WorkspaceSelection))
                    );

                    let client = &capabilities.instances()[0].initial().services().slots()[0];
                    let candidate = shared::invocation_policy::encode_invocation_policy_rule(
                        client.candidates[0],
                    )
                    .unwrap();
                    let at = owner7_bytes
                        .windows(candidate.len())
                        .position(|part| part == candidate)
                        .unwrap()
                        - 16;
                    assert_eq!(&owner7_bytes[at - 4..at], &2u32.to_le_bytes());
                    assert_eq!(&owner7_bytes[at..at + 2], &1u16.to_le_bytes());
                    let mut forged = owner7_bytes.clone();
                    forged[at..at + 2].copy_from_slice(&0u16.to_le_bytes());
                    assert_eq!(
                        WorkspaceSelectionProjection::parse(&forged)
                            .unwrap()
                            .check(owner7, &with_actions),
                        Err(ImportError::Deployment(ResourceError::WorkspaceSelection))
                    );
                    forged[at..at + 2].copy_from_slice(&u16::MAX.to_le_bytes());
                    assert!(WorkspaceSelectionProjection::parse(&forged).is_err());

                    let code = capabilities.instances()[0]
                        .initial()
                        .services()
                        .code()
                        .code_projection();
                    let at = owner7_bytes
                        .windows(code.len())
                        .position(|part| part == code)
                        .unwrap()
                        + code.len()
                        + 4;
                    let mut bad_member = owner7_bytes.clone();
                    bad_member[at..at + 2].copy_from_slice(&u16::MAX.to_le_bytes());
                    assert!(WorkspaceSelectionProjection::parse(&bad_member).is_err());
                    let remote = parsed7.remote_instances()[0].namespace;
                    let at = owner7_bytes
                        .windows(remote.len())
                        .position(|part| part == remote)
                        .unwrap();
                    let mut wrong_display = owner7_bytes.clone();
                    wrong_display[at + 2] = 1;
                    assert!(WorkspaceSelectionProjection::parse(&wrong_display).is_err());
                    let mut remote_action = owner7_bytes.clone();
                    let at = remote_action.len() - 2;
                    remote_action[at..].copy_from_slice(&1u16.to_le_bytes());
                    assert!(WorkspaceSelectionProjection::parse(&remote_action).is_err());
                    let renamed_remote = [
                        NativeAction {
                            name: "local",
                            instance: 0,
                        },
                        NativeAction {
                            name: "remote-renamed",
                            instance: 1,
                        },
                    ];
                    let remote_changed = NativeDeploymentBindings::check(
                        capabilities,
                        checked.workspaces(),
                        checked.users(),
                        checked.instances(),
                        &renamed_remote,
                        &[route],
                    )
                    .unwrap();
                    assert_eq!(
                        owner7_bytes,
                        remote_changed
                            .workspace_selection_projection(remote_changed.workspaces()[0])
                            .unwrap()
                    );
                    assert_ne!(
                        owner8_bytes,
                        remote_changed
                            .workspace_selection_projection(remote_changed.workspaces()[1])
                            .unwrap()
                    );
                    let renamed_local = [
                        NativeAction {
                            name: "local-renamed",
                            instance: 0,
                        },
                        NativeAction {
                            name: "remote",
                            instance: 1,
                        },
                    ];
                    let local_changed = NativeDeploymentBindings::check(
                        capabilities,
                        checked.workspaces(),
                        checked.users(),
                        checked.instances(),
                        &renamed_local,
                        &[route],
                    )
                    .unwrap();
                    assert_ne!(
                        owner7_bytes,
                        local_changed
                            .workspace_selection_projection(local_changed.workspaces()[0])
                            .unwrap()
                    );
                    assert_eq!(
                        owner8_bytes,
                        local_changed
                            .workspace_selection_projection(local_changed.workspaces()[1])
                            .unwrap()
                    );
                    assert_ne!(
                        with_actions.selection_projection(),
                        remote_changed.selection_projection()
                    );

                    let mut changed = bytes.clone();
                    *changed.last_mut().unwrap() ^= 1;
                    assert_eq!(
                        checked.check_workspace_selection(owner, &changed),
                        Err(ResourceError::WorkspaceSelection)
                    );

                    let empty_owner = WorkspacePolicy {
                        workspace: 99,
                        ..owner
                    };
                    let empty_bytes = checked.workspace_selection_projection(empty_owner).unwrap();
                    let mut golden = b"SOSWSEL2".to_vec();
                    golden.extend_from_slice(&99u64.to_le_bytes());
                    golden.push(2); // TrustedSandbox.
                    golden.extend_from_slice(&9u64.to_le_bytes());
                    golden.extend_from_slice(b"assembler");
                    for value in [1000u64, 100, 100, 100, 100, 100, 100, 100, 100, 100, 5] {
                        golden.extend_from_slice(&value.to_le_bytes());
                    }
                    golden.extend_from_slice(&0u32.to_le_bytes()); // Local seeds.
                    golden.extend_from_slice(&4u64.to_le_bytes()); // Forest blob.
                    golden.extend_from_slice(&[0u8; 24]); // Empty forest + five tables.
                    assert_eq!(empty_bytes, golden);
                    assert_eq!(empty_bytes.len(), 158);
                    assert_ne!(empty_bytes, bytes);
                    let empty_parsed =
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &empty_bytes,
                        )
                        .unwrap();
                    assert_eq!(empty_parsed.owner(), empty_owner);
                    assert!(empty_parsed.local_instances().is_empty());
                    assert!(empty_parsed.remote_instances().is_empty());
                    empty_parsed.check(empty_owner, &checked).unwrap();
                    for length in 0..empty_bytes.len() {
                        assert!(packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(&empty_bytes[..length]).is_err());
                    }
                    let mut trailing = empty_bytes.clone();
                    trailing.push(0);
                    assert!(
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &trailing
                        )
                        .is_err()
                    );
                    let mut wrong_magic = empty_bytes.clone();
                    wrong_magic[..8].copy_from_slice(b"SOSNSEL2");
                    assert!(
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &wrong_magic
                        )
                        .is_err()
                    );
                    let mut too_many_local = owner7_bytes.clone();
                    too_many_local[122..126].copy_from_slice(&65u32.to_le_bytes());
                    assert!(
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &too_many_local
                        )
                        .is_err()
                    );
                    let mut missing_local = owner7_bytes.clone();
                    missing_local[122..126].copy_from_slice(&0u32.to_le_bytes());
                    assert!(
                        packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(
                            &missing_local
                        )
                        .is_err()
                    );
                    assert!(parsed7.check(owner8, &with_actions).is_err());
                    for alternative in [
                        WorkspacePolicy {
                            workspace: 100,
                            ..empty_owner
                        },
                        WorkspacePolicy {
                            isolation: WorkspaceIsolation::VirtualMachine,
                            ..empty_owner
                        },
                        WorkspacePolicy {
                            assembler_deployment: "other",
                            ..empty_owner
                        },
                        WorkspacePolicy {
                            limits: resource_limits(1001, 5),
                            ..empty_owner
                        },
                    ] {
                        assert_ne!(
                            empty_bytes,
                            checked.workspace_selection_projection(alternative).unwrap()
                        );
                    }
                    assert_eq!(
                        checked.check_workspace_selection(empty_owner, &empty_bytes),
                        Ok(())
                    );
                    let wrong_limits = WorkspacePolicy {
                        limits: resource_limits(1_001, 5),
                        ..owner
                    };
                    assert_eq!(
                        checked.workspace_selection_projection(wrong_limits),
                        Err(ResourceError::WorkspacePolicy)
                    );
                    assert_eq!(
                        checked.workspace_selection_projection(WorkspacePolicy {
                            assembler_deployment: "another",
                            ..owner
                        }),
                        Err(ResourceError::WorkspacePolicy)
                    );
                    assert_eq!(
                        checked.workspace_selection_projection(WorkspacePolicy {
                            workspace: 0,
                            ..owner
                        }),
                        Err(ResourceError::Reference)
                    );
                    assert_eq!(
                        checked.workspace_selection_projection(WorkspacePolicy {
                            assembler_deployment: "",
                            ..owner
                        }),
                        Err(ResourceError::Assembler)
                    );
                    assert_eq!(
                        checked.workspace_selection_projection(WorkspacePolicy {
                            isolation: WorkspaceIsolation::VirtualMachine,
                            ..owner
                        }),
                        Err(ResourceError::WorkspacePolicy)
                    );
                    assert_eq!(
                        checked.workspace_selection_projection(WorkspacePolicy {
                            limits: resource_limits(0, 5),
                            ..owner
                        }),
                        Err(ResourceError::Limits)
                    );
                });
            }

            #[test]
            fn native_identity_digests_use_canonical_selection_and_action_bytes() {
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    let actions = [
                        NativeAction {
                            name: "local",
                            instance: 0,
                        },
                        NativeAction {
                            name: "local-two",
                            instance: 0,
                        },
                        NativeAction {
                            name: "remote",
                            instance: 1,
                        },
                    ];
                    let checked = NativeDeploymentBindings::check(
                        capabilities,
                        &[
                            WorkspacePolicy {
                                workspace: 7,
                                isolation: WorkspaceIsolation::VirtualMachine,
                                assembler_deployment: "assembler",
                                limits: resource_limits(1_000, 5),
                            },
                            WorkspacePolicy {
                                workspace: 8,
                                isolation: WorkspaceIsolation::VirtualMachine,
                                assembler_deployment: "assembler",
                                limits: resource_limits(1_000, 5),
                            },
                        ],
                        &[
                            UserLimits {
                                workspace: 7,
                                user: 11,
                                limits: resource_limits(1_000, 5),
                            },
                            UserLimits {
                                workspace: 8,
                                user: 11,
                                limits: resource_limits(1_000, 5),
                            },
                        ],
                        &[resource_limits(1_000, 5); 3],
                        &actions,
                        &[route],
                    )
                    .unwrap();
                    let owner = checked.workspaces()[0];
                    let assembly = checked.workspace_selection_projection(owner).unwrap();
                    let assembly_digest = checked.assembly_content_digest(owner).unwrap();
                    let mut expected = Vec::new();
                    expected.extend_from_slice(b"ScriptOS Ordinary Native Assembly Content v2\0");
                    expected.extend_from_slice(&(assembly.len() as u64).to_le_bytes());
                    expected.extend_from_slice(&assembly);
                    assert_eq!(assembly_digest, *blake3::hash(&expected).as_bytes());

                    let related = checked.related_projection(0).unwrap();
                    let related_digest = checked.related_selection_digest(0).unwrap();
                    let mut expected = Vec::new();
                    expected.extend_from_slice(b"ScriptOS Ordinary Native Related Selection v2\0");
                    expected.extend_from_slice(&(related.len() as u64).to_le_bytes());
                    expected.extend_from_slice(&related);
                    assert_eq!(related_digest, *blake3::hash(&expected).as_bytes());

                    let action = checked
                        .action_binding_projection(owner, DeploymentRealm::User(11), "local")
                        .unwrap();
                    let target = capabilities.instances()[0].initial().deployment();
                    let mut expected = Vec::new();
                    expected.extend_from_slice(b"SOSNACT2");
                    expected.extend_from_slice(&assembly_digest);
                    expected.extend_from_slice(&7u64.to_le_bytes());
                    expected.push(2); // User realm.
                    expected.extend_from_slice(&11u64.to_le_bytes());
                    expected.extend_from_slice(&(5u64).to_le_bytes());
                    expected.extend_from_slice(b"local");
                    expected.extend_from_slice(&(target.key.len() as u64).to_le_bytes());
                    expected.extend_from_slice(target.key.as_bytes());
                    expected.extend_from_slice(&related_digest);
                    let namespace = capabilities.instances()[0].initial().namespace_projection();
                    expected.extend_from_slice(&(namespace.len() as u64).to_le_bytes());
                    expected.extend_from_slice(namespace);
                    assert_eq!(action, expected);
                    let digest = checked
                        .action_binding_digest(owner, DeploymentRealm::User(11), "local")
                        .unwrap();
                    let mut hash_input = Vec::new();
                    hash_input.extend_from_slice(b"ScriptOS Ordinary Native Action Binding v2\0");
                    hash_input.extend_from_slice(&(action.len() as u64).to_le_bytes());
                    hash_input.extend_from_slice(&action);
                    assert_eq!(digest, *blake3::hash(&hash_input).as_bytes());

                    let mut renamed = actions;
                    renamed[1].name = "local-three";
                    let changed = NativeDeploymentBindings::check(
                        capabilities,
                        checked.workspaces(),
                        checked.users(),
                        checked.instances(),
                        &renamed,
                        &[route],
                    )
                    .unwrap();
                    assert_ne!(
                        changed
                            .action_binding_digest(owner, DeploymentRealm::User(11), "local")
                            .unwrap(),
                        digest
                    );
                    assert_eq!(changed.related_selection_digest(0), Ok(related_digest));

                    assert_eq!(
                        checked.action_binding_projection(
                            owner,
                            DeploymentRealm::User(99),
                            "local"
                        ),
                        Err(ResourceError::ActionTarget)
                    );
                    assert_eq!(
                        checked.action_binding_projection(
                            owner,
                            DeploymentRealm::User(11),
                            "missing"
                        ),
                        Err(ResourceError::ActionTarget)
                    );
                    assert_eq!(
                        checked.assembly_content_digest(WorkspacePolicy {
                            assembler_deployment: "other",
                            ..owner
                        }),
                        Err(ResourceError::WorkspacePolicy)
                    );

                    let mut remote_renamed = actions;
                    remote_renamed[2].name = "remote-renamed";
                    let remote_changed = NativeDeploymentBindings::check(
                        capabilities,
                        checked.workspaces(),
                        checked.users(),
                        checked.instances(),
                        &remote_renamed,
                        &[route],
                    )
                    .unwrap();
                    assert_eq!(
                        remote_changed.action_binding_digest(
                            owner,
                            DeploymentRealm::User(11),
                            "local"
                        ),
                        checked.action_binding_digest(owner, DeploymentRealm::User(11), "local")
                    );
                    assert_ne!(
                        remote_changed.action_binding_digest(
                            checked.workspaces()[1],
                            DeploymentRealm::User(11),
                            "remote-renamed"
                        ),
                        checked.action_binding_digest(
                            checked.workspaces()[1],
                            DeploymentRealm::User(11),
                            "remote"
                        )
                    );
                });
            }

            #[test]
            fn same_action_name_is_resolved_by_workspace_and_user_domain() {
                with_mixed_clients(|capabilities| {
                    let route = boundary(capabilities);
                    let actions = [
                        NativeAction {
                            name: "run",
                            instance: 0,
                        },
                        NativeAction {
                            name: "run",
                            instance: 1,
                        },
                    ];
                    let checked = NativeDeploymentBindings::check(
                        capabilities,
                        &[7, 8].map(|workspace| WorkspacePolicy {
                            workspace,
                            isolation: WorkspaceIsolation::VirtualMachine,
                            assembler_deployment: "assembler",
                            limits: resource_limits(1_000, 5),
                        }),
                        &[7, 8].map(|workspace| UserLimits {
                            workspace,
                            user: 11,
                            limits: resource_limits(1_000, 5),
                        }),
                        &[resource_limits(1_000, 5); 3],
                        &actions,
                        &[route],
                    )
                    .unwrap();
                    let first = checked
                        .action_binding_projection(
                            checked.workspaces()[0],
                            DeploymentRealm::User(11),
                            "run",
                        )
                        .unwrap();
                    let second = checked
                        .action_binding_projection(
                            checked.workspaces()[1],
                            DeploymentRealm::User(11),
                            "run",
                        )
                        .unwrap();
                    assert_ne!(first, second);
                    // Distinct source headers alone would not prove lookup
                    // selected the right target; inspect each target binding.
                    for (index, bytes) in [first, second].iter().enumerate() {
                        let initial = capabilities.instances()[index].initial();
                        let key = initial.deployment().key.as_bytes();
                        assert_eq!(&bytes[57..68], b"\x03\0\0\0\0\0\0\0run");
                        assert_eq!(&bytes[68..76], &(key.len() as u64).to_le_bytes());
                        assert_eq!(&bytes[76..76 + key.len()], key);
                        let at = 76 + key.len();
                        assert_eq!(
                            &bytes[at..at + 32],
                            &checked.related_selection_digest(index as u16).unwrap()
                        );
                        assert_eq!(&bytes[at + 40..], initial.namespace_projection());
                    }
                    assert_eq!(
                        checked.action_binding_projection(
                            checked.workspaces()[0],
                            DeploymentRealm::User(12),
                            "run"
                        ),
                        Err(ResourceError::ActionTarget)
                    );
                    assert_eq!(
                        checked.action_binding_projection(
                            WorkspacePolicy {
                                workspace: 99,
                                ..checked.workspaces()[0]
                            },
                            DeploymentRealm::User(11),
                            "run"
                        ),
                        Err(ResourceError::ActionTarget)
                    );
                });
            }

            #[test]
            fn native_content_and_related_digests_survive_relabelling_but_track_runtime_split() {
                let actions = [
                    NativeAction {
                        name: "a",
                        instance: 0,
                    },
                    NativeAction {
                        name: "b",
                        instance: 2,
                    },
                    NativeAction {
                        name: "p",
                        instance: 1,
                    },
                    NativeAction {
                        name: "q",
                        instance: 3,
                    },
                ];
                with_two_external_targets_ordered(
                    false,
                    7,
                    [0, 1, 2, 3, 4, 5],
                    [0, 1, 2, 3],
                    &actions,
                    |base| {
                        with_two_external_targets_ordered(
                            true,
                            7,
                            [0, 1, 2, 3, 4, 5],
                            [0, 1, 2, 3],
                            &actions,
                            |split| {
                                for instance in 0..4 {
                                    assert_eq!(
                                        base.related_selection_digest(instance).unwrap(),
                                        split.related_selection_digest(instance).unwrap()
                                    );
                                }
                                for owner in base.workspaces() {
                                    assert_ne!(
                                        base.assembly_content_digest(*owner).unwrap(),
                                        split.assembly_content_digest(*owner).unwrap()
                                    );
                                }
                                for action in actions {
                                    let workspace = base.capabilities().instances()
                                        [usize::from(action.instance)]
                                    .initial()
                                    .deployment()
                                    .workspace;
                                    let owner = *base
                                        .workspaces()
                                        .iter()
                                        .find(|row| row.workspace == workspace)
                                        .unwrap();
                                    assert_ne!(
                                        base.action_binding_digest(
                                            owner,
                                            DeploymentRealm::User(11),
                                            action.name
                                        )
                                        .unwrap(),
                                        split
                                            .action_binding_digest(
                                                owner,
                                                DeploymentRealm::User(11),
                                                action.name
                                            )
                                            .unwrap()
                                    );
                                }
                                assert!(base.correspondence(split).is_empty());
                            },
                        );
                        for native_order in [[2, 0, 3, 1], [3, 2, 1, 0]] {
                            let remap = |logical: u16| {
                                native_order
                                    .iter()
                                    .position(|&index| index == usize::from(logical))
                                    .unwrap() as u16
                            };
                            let remapped_actions = actions.map(|action| NativeAction {
                                instance: remap(action.instance),
                                ..action
                            });
                            with_two_external_targets_ordered(
                                false,
                                7,
                                [5, 4, 3, 2, 1, 0],
                                native_order,
                                &remapped_actions,
                                |renumbered| {
                                    for instance in 0..4 {
                                        assert_eq!(
                                            base.related_selection_digest(instance).unwrap(),
                                            renumbered
                                                .related_selection_digest(remap(instance))
                                                .unwrap()
                                        );
                                    }
                                    for owner in base.workspaces() {
                                        assert_eq!(
                                            base.assembly_content_digest(*owner).unwrap(),
                                            renumbered.assembly_content_digest(*owner).unwrap()
                                        );
                                    }
                                    for action in actions {
                                        let workspace = base.capabilities().instances()
                                            [usize::from(action.instance)]
                                        .initial()
                                        .deployment()
                                        .workspace;
                                        let owner = *base
                                            .workspaces()
                                            .iter()
                                            .find(|row| row.workspace == workspace)
                                            .unwrap();
                                        assert_eq!(
                                            base.action_binding_digest(
                                                owner,
                                                DeploymentRealm::User(11),
                                                action.name
                                            )
                                            .unwrap(),
                                            renumbered
                                                .action_binding_digest(
                                                    owner,
                                                    DeploymentRealm::User(11),
                                                    action.name
                                                )
                                                .unwrap()
                                        );
                                    }
                                },
                            );
                        }
                    },
                );
            }

            fn with_two_external_targets(
                split_runtime: bool,
                workspace_b: u64,
                run: impl FnOnce(&NativeDeploymentBindings<'_, '_>),
            ) {
                with_two_external_targets_ordered(
                    split_runtime,
                    workspace_b,
                    [0, 1, 2, 3, 4, 5],
                    [0, 1, 2, 3],
                    &[],
                    run,
                );
            }

            fn with_two_external_targets_ordered(
                split_runtime: bool,
                workspace_b: u64,
                package_order: [usize; 6],
                native_order: [usize; 4],
                actions: &[NativeAction<'_>],
                run: impl FnOnce(&NativeDeploymentBindings<'_, '_>),
            ) {
                let (root, provider, _, interface) = fixtures(false);
                let runtime = Fixture::provider();
                let logical_packages = [&root, &provider, &runtime, &provider, &root, &runtime];
                let packages = package_order.map(|index| logical_packages[index]);
                let package_index = |logical| {
                    package_order
                        .iter()
                        .position(|&index| index == logical)
                        .unwrap() as u16
                };
                let native_index = |logical| {
                    native_order
                        .iter()
                        .position(|&index| index == logical)
                        .unwrap() as u16
                };
                let mut content = [
                    runtime_edge(package_index(0), package_index(2)),
                    runtime_edge(package_index(1), package_index(2)),
                    runtime_edge(
                        package_index(3),
                        package_index(if split_runtime { 5 } else { 2 }),
                    ),
                    runtime_edge(
                        package_index(4),
                        package_index(if split_runtime { 5 } else { 2 }),
                    ),
                ];
                content.sort_by_key(|edge| (edge.consumer, edge.slot));
                let mut services = [
                    service_edge(package_index(0), package_index(1), [11, 0]),
                    service_edge(package_index(4), package_index(3), [11, 0]),
                ];
                services.sort_by_key(|edge| (edge.consumer, edge.interface_id));
                with_graph(&packages, &content, &services, |graph| {
                    let deployments = [
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "a",
                        },
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "p",
                        },
                        Deployment {
                            workspace: workspace_b,
                            realm: DeploymentRealm::User(11),
                            key: "b",
                        },
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "q",
                        },
                    ];
                    let namespaces = [0, 1, 4, 3]
                        .iter()
                        .enumerate()
                        .map(|(i, &node)| {
                            namespace_with_assembler(
                                graph,
                                &packages,
                                package_index(node),
                                deployments[i],
                                TmpPolicy {
                                    max_bytes: 0,
                                    max_entries: 0,
                                },
                                "assembler",
                            )
                        })
                        .collect::<Vec<_>>();
                    let (candidates, limits) = rules(&interface);
                    let uses = [uses(2)[0]];
                    let client_policy = [ServiceSlotPolicy {
                        target_slot: 2,
                        provider_slot: 4,
                        candidates: &candidates,
                        limits: &limits,
                    }];
                    let choices = full_choices();
                    let mut provider_choices = choices[..2].to_vec();
                    provider_choices.extend([4, 9].map(|target_slot| SlotChoice {
                        target_slot,
                        grant: Some(GrantChoice {
                            source: Source::ServiceProvider {
                                provided_interface: 0,
                            },
                            limits: grant_limits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE, 1),
                        }),
                    }));
                    let logical_inputs = [
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: 0,
                            entry: 0,
                            executable: 0,
                            deployment: deployments[0],
                            namespace: &namespaces[0],
                            uses: &uses,
                            policies: &client_policy,
                            choices: &choices,
                        },
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: 1,
                            entry: 0,
                            executable: 0,
                            deployment: deployments[1],
                            namespace: &namespaces[1],
                            uses: &[],
                            policies: &[],
                            choices: &provider_choices,
                        },
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: 4,
                            entry: 0,
                            executable: 0,
                            deployment: deployments[2],
                            namespace: &namespaces[2],
                            uses: &uses,
                            policies: &client_policy,
                            choices: &choices,
                        },
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: 3,
                            entry: 0,
                            executable: 0,
                            deployment: deployments[3],
                            namespace: &namespaces[3],
                            uses: &[],
                            policies: &[],
                            choices: &provider_choices,
                        },
                    ];
                    let inputs = native_order.map(|index| InstanceInput {
                        root: package_index(usize::from(logical_inputs[index].root)),
                        ..logical_inputs[index]
                    });
                    let mut providers = [1, 3]
                        .into_iter()
                        .flat_map(|logical| {
                            [4u32, 9].map(|target_slot| ProviderPolicy {
                                slot: SlotRef {
                                    instance: native_index(logical),
                                    target_slot,
                                },
                                candidates: &candidates,
                                limits: &limits,
                            })
                        })
                        .collect::<Vec<_>>();
                    providers.sort_by_key(|policy| policy.slot);
                    let capabilities =
                        NativeCapabilityBindings::check(graph, &inputs, &providers).unwrap();
                    let resource = resource_limits(1_000, 5);
                    let workspaces = [7, 8].map(|workspace| WorkspacePolicy {
                        workspace,
                        isolation: WorkspaceIsolation::TrustedSandbox,
                        assembler_deployment: "assembler",
                        limits: resource,
                    });
                    let users = [7, 8].map(|workspace| UserLimits {
                        workspace,
                        user: 11,
                        limits: resource,
                    });
                    let mut boundaries = if workspace_b == 7 {
                        vec![
                            BoundaryPolicy {
                                client: SlotRef {
                                    instance: native_index(0),
                                    target_slot: 2,
                                },
                                gateway: grant_ref(),
                                candidates: &candidates,
                                limits: &limits,
                            },
                            BoundaryPolicy {
                                client: SlotRef {
                                    instance: native_index(2),
                                    target_slot: 2,
                                },
                                gateway: grant_ref(),
                                candidates: &candidates,
                                limits: &limits,
                            },
                        ]
                    } else {
                        vec![BoundaryPolicy {
                            client: SlotRef {
                                instance: native_index(0),
                                target_slot: 2,
                            },
                            gateway: grant_ref(),
                            candidates: &candidates,
                            limits: &limits,
                        }]
                    };
                    boundaries.sort_by_key(|boundary| boundary.client);
                    let checked = NativeDeploymentBindings::check(
                        &capabilities,
                        &workspaces,
                        &users,
                        &[resource; 4],
                        actions,
                        &boundaries,
                    )
                    .unwrap();
                    run(&checked);
                });
            }

            #[test]
            fn external_targets_are_bounded_per_provider_root() {
                with_two_external_targets(false, 7, |previous| {
                    with_two_external_targets(false, 7, |current| {
                        assert_eq!(
                            previous.check_external_targets(7, current).unwrap(),
                            vec![
                                NativeInstanceMatch {
                                    previous: 1,
                                    current: 1
                                },
                                NativeInstanceMatch {
                                    previous: 3,
                                    current: 3
                                },
                            ]
                        );
                    });
                    with_two_external_targets(true, 7, |split| {
                        assert_eq!(previous.related_projection(1), split.related_projection(1));
                        assert_eq!(previous.related_projection(3), split.related_projection(3));
                        assert_eq!(
                            previous.check_external_targets(7, split),
                            Err(ResourceError::ExternalTarget)
                        );
                    });
                });
                with_two_external_targets(true, 7, |previous| {
                    with_two_external_targets(false, 7, |current| {
                        assert_eq!(
                            previous.check_external_targets(7, current),
                            Err(ResourceError::ExternalTarget)
                        );
                    });
                });
                with_two_external_targets(false, 8, |previous| {
                    with_two_external_targets(true, 8, |current| {
                        assert!(!current
                            .correspondence(previous)
                            .iter()
                            .any(|pair| pair.current == 1));
                        assert_eq!(
                            previous.check_external_targets(7, current).unwrap(),
                            vec![NativeInstanceMatch {
                                previous: 1,
                                current: 1
                            },]
                        );
                        assert_eq!(
                            current.check_external_targets(7, previous).unwrap(),
                            vec![NativeInstanceMatch {
                                previous: 1,
                                current: 1
                            },]
                        );
                    });
                });
            }

            #[test]
            fn external_targets_preserve_package_and_native_relabelling() {
                for split in [false, true] {
                    with_two_external_targets(split, 7, |base| {
                        for package_order in [[5, 4, 3, 2, 1, 0], [1, 0, 5, 4, 3, 2]] {
                            for native_order in [[3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
                                let index = |logical| {
                                    native_order
                                        .iter()
                                        .position(|&node| node == logical)
                                        .unwrap() as u16
                                };
                                with_two_external_targets_ordered(
                                    split,
                                    7,
                                    package_order,
                                    native_order,
                                    &[],
                                    |renumbered| {
                                        assert_eq!(
                                            base.selection_projection(),
                                            renumbered.selection_projection()
                                        );
                                        assert_eq!(
                                            renumbered.check_external_targets(7, base).unwrap(),
                                            [
                                                NativeInstanceMatch {
                                                    previous: 1,
                                                    current: index(1)
                                                },
                                                NativeInstanceMatch {
                                                    previous: 3,
                                                    current: index(3)
                                                },
                                            ]
                                        );
                                        assert_eq!(
                                            base.check_external_targets(7, renumbered).unwrap(),
                                            [
                                                NativeInstanceMatch {
                                                    previous: index(1),
                                                    current: 1
                                                },
                                                NativeInstanceMatch {
                                                    previous: index(3),
                                                    current: 3
                                                },
                                            ]
                                        );
                                    },
                                );
                            }
                        }
                    });
                }
            }
        }

        fn with_inputs(
            run: impl FnOnce(&DependencyBindings<'_>, &[InstanceInput<'_, '_>], &[ProviderPolicy<'_>]),
        ) {
            with_environment_inputs(None, run);
        }

        fn with_environment_inputs(
            keys: Option<&[&str]>,
            run: impl FnOnce(&DependencyBindings<'_>, &[InstanceInput<'_, '_>], &[ProviderPolicy<'_>]),
        ) {
            with_deployments(
                keys,
                [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "provider",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "other",
                    },
                ],
                run,
            );
        }

        fn with_deployments(
            keys: Option<&[&str]>,
            deployments: [Deployment<'_>; 3],
            run: impl FnOnce(&DependencyBindings<'_>, &[InstanceInput<'_, '_>], &[ProviderPolicy<'_>]),
        ) {
            with_deployments_and_assemblers(keys, deployments, ["assembler"; 3], run);
        }

        fn with_deployments_and_assemblers(
            keys: Option<&[&str]>,
            deployments: [Deployment<'_>; 3],
            assemblers: [&str; 3],
            run: impl FnOnce(&DependencyBindings<'_>, &[InstanceInput<'_, '_>], &[ProviderPolicy<'_>]),
        ) {
            with_deployment_sources(
                keys,
                deployments,
                assemblers,
                |graph, inputs, policies, _| run(graph, inputs, policies),
            );
        }

        fn with_deployment_sources(
            keys: Option<&[&str]>,
            deployments: [Deployment<'_>; 3],
            assemblers: [&str; 3],
            run: impl FnOnce(
                &DependencyBindings<'_>,
                &[InstanceInput<'_, '_>],
                &[ProviderPolicy<'_>],
                &[&Fixture],
            ),
        ) {
            let (root, provider, _, interface) = fixtures(false);
            let (root, environment) = if let Some(keys) = keys {
                let manifest = PackageManifest::parse(&root.manifest).unwrap();
                let entry = manifest.entry(0).unwrap();
                let contract =
                    EntryContract::parse(&root.objects[entry.contract_object as usize]).unwrap();
                let extra: Vec<_> = (2..contract.slot_count())
                    .map(|i| contract.slot(i).unwrap())
                    .collect();
                (
                    declare_startup_contract(&root, 0x95, &extra, EnvironmentMode::Keys, keys),
                    EnvironmentPolicy::CallerView {
                        visible_keys: keys,
                        maximum_block_bytes: 4096,
                    },
                )
            } else {
                (root, EnvironmentPolicy::NoEnvironment)
            };
            let runtime = Fixture::provider();
            // Equal self bytes deliberately remain two graph nodes/deployments.
            let packages = [&root, &provider, &runtime, &root];
            let content = [runtime_edge(0, 2), runtime_edge(1, 2), runtime_edge(3, 2)];
            let services = [service_edge(0, 1, [11, 0]), service_edge(3, 1, [11, 0])];
            with_graph(&packages, &content, &services, |graph| {
                let namespaces = [0, 1, 2].map(|i| {
                    namespace_with_assembler(
                        graph,
                        &packages,
                        [0, 1, 3][i],
                        deployments[i],
                        TmpPolicy {
                            max_bytes: 0,
                            max_entries: 0,
                        },
                        assemblers[i],
                    )
                });
                let (candidates, limits) = rules(&interface);
                let mut provider_limits = limits.clone();
                let mut second_limits = limits.clone();
                for limit in &mut provider_limits {
                    limit.maximum_call_ticks = 35;
                }
                for limit in &mut second_limits {
                    limit.maximum_call_ticks = 25;
                    limit.per_origin_outstanding_limit = 1;
                    limit.per_origin_budget_limit = Budget::new(10, 1, 0, 0);
                }
                let client_policies = [ServiceSlotPolicy {
                    target_slot: 2,
                    provider_slot: 4,
                    candidates: &candidates,
                    limits: &limits,
                }];
                let second_policies = [ServiceSlotPolicy {
                    limits: &second_limits,
                    ..client_policies[0]
                }];
                let uses = [uses(2)[0]];
                let choices = full_choices();
                let mut provider_choices = choices[..2].to_vec();
                provider_choices.extend([4, 9].map(|target_slot| SlotChoice {
                    target_slot,
                    grant: Some(GrantChoice {
                        source: Source::ServiceProvider {
                            provided_interface: 0,
                        },
                        limits: grant_limits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE, 1),
                    }),
                }));
                let inputs = [
                    InstanceInput {
                        environment,
                        root: 0,
                        entry: 0,
                        executable: 0,
                        deployment: deployments[0],
                        namespace: &namespaces[0],
                        uses: &uses,
                        policies: &client_policies,
                        choices: &choices,
                    },
                    InstanceInput {
                        environment: EnvironmentPolicy::NoEnvironment,
                        root: 1,
                        entry: 0,
                        executable: 0,
                        deployment: deployments[1],
                        namespace: &namespaces[1],
                        uses: &[],
                        policies: &[],
                        choices: &provider_choices,
                    },
                    InstanceInput {
                        environment,
                        root: 3,
                        entry: 0,
                        executable: 0,
                        deployment: deployments[2],
                        namespace: &namespaces[2],
                        uses: &uses,
                        policies: &second_policies,
                        choices: &choices,
                    },
                ];
                let providers = [4, 9].map(|target_slot| ProviderPolicy {
                    slot: SlotRef {
                        instance: 1,
                        target_slot,
                    },
                    candidates: &candidates,
                    limits: &provider_limits,
                });
                run(graph, &inputs, &providers, &packages);
            });
        }

        fn resource_limits(period_ns: u64, inbound_invocations: u64) -> ResourceLimits {
            ResourceLimits {
                period_ns,
                cpu_time_ns: 100,
                io_bytes: 100,
                virtual_pages: 100,
                preserve_pages: 100,
                resident_pages: 100,
                io_queue_entries: 100,
                processes: 100,
                threads: 100,
                handle_entries: 100,
                inbound_invocations,
            }
        }

        // Uniform policy for the single workspace/User fixtures; deliberately
        // independent of input ordinals, including which row hosts a provider.
        fn checked_deployment<'a, 'b>(
            capabilities: &'b NativeCapabilityBindings<'a>,
        ) -> NativeDeploymentBindings<'a, 'b> {
            checked_deployment_with_assembler(capabilities, "assembler")
        }

        fn checked_deployment_with_assembler<'a, 'b>(
            capabilities: &'b NativeCapabilityBindings<'a>,
            assembler_deployment: &'a str,
        ) -> NativeDeploymentBindings<'a, 'b> {
            let limits = resource_limits(1_000, 5);
            NativeDeploymentBindings::check(
                capabilities,
                &[WorkspacePolicy {
                    workspace: 7,
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment,
                    limits,
                }],
                &[UserLimits {
                    workspace: 7,
                    user: 11,
                    limits,
                }],
                &vec![limits; capabilities.instances().len()],
                &[],
                &[],
            )
            .unwrap()
        }

        fn selection(capabilities: &NativeCapabilityBindings<'_>) -> Vec<u8> {
            checked_deployment(capabilities).selection_projection()
        }

        fn with_imported_selection<R>(
            bytes: &[u8],
            sources: &[&Fixture],
            original_forest: &packaging::dependency_bindings::DependencyForest,
            run: impl FnOnce(&NativeDeploymentBindings<'_, '_>) -> R,
        ) -> Result<R, packaging::native_deployment_bindings::ImportError> {
            use packaging::namespace_bindings::NamespaceProjection;
            use packaging::native_deployment_bindings::{ImportError, NativeSelectionProjection};
            let parsed = NativeSelectionProjection::parse(bytes)?;
            let ordered: Vec<_> = (0..parsed.forest().node_count())
                .map(|ordinal| {
                    sources
                        .iter()
                        .enumerate()
                        .find(|(original, _)| {
                            original_forest.node_ordinal(*original as u16) == Some(ordinal as u16)
                        })
                        .unwrap()
                        .1
                })
                .collect();
            let objects: Vec<Vec<_>> = ordered
                .iter()
                .map(|package| package.objects.iter().map(Vec::as_slice).collect())
                .collect();
            let packages: Vec<_> = ordered
                .iter()
                .zip(&objects)
                .map(|(package, objects)| PackageInput {
                    manifest: &package.manifest,
                    objects,
                    provenance: &package.provenance,
                })
                .collect();
            let graph = DependencyBindings::check_forest(parsed.forest(), &packages, 1, &keys())
                .map_err(ImportError::Dependency)?;
            let external = packaging::external_views::ExternalViews::check(&[]).unwrap();
            let namespace_inputs: Vec<_> = parsed
                .instances()
                .iter()
                .map(|instance| {
                    NamespaceProjection::parse(instance.namespace, &external)
                        .map_err(|_| ImportError::Mismatch)
                })
                .collect::<Result<_, _>>()?;
            // This fixture has one deployment per root and no state on its
            // remaining runtime package. Reconstruct all root choices together.
            let state_inputs: Vec<_> = packages
                .iter()
                .enumerate()
                .map(|(node, package)| {
                    let deployment = parsed
                        .instances()
                        .iter()
                        .find(|instance| usize::from(instance.root) == node)
                        .unwrap_or(&parsed.instances()[0])
                        .deployment;
                    packaging::state_bindings::PackageInput {
                        manifest: package.manifest,
                        objects: package.objects,
                        workspace: deployment.workspace,
                        user: Some(deployment.realm.user().expect("fixture uses User realm")),
                    }
                })
                .collect();
            let mut state_projections = vec![&[0u8, 0][..]; packages.len()];
            for (instance, namespace) in parsed.instances().iter().zip(&namespace_inputs) {
                state_projections[usize::from(instance.root)] = namespace.state_projection();
            }
            let states = packaging::state_bindings::StateBindings::check_projections(
                &state_inputs,
                &state_projections,
            )
            .map_err(|_| ImportError::Mismatch)?;
            let namespaces: Vec<_> = parsed
                .instances()
                .iter()
                .zip(&namespace_inputs)
                .map(|(instance, namespace)| {
                    namespace
                        .check(
                            &graph,
                            &states,
                            &external,
                            instance.root,
                            instance.deployment,
                        )
                        .map_err(|_| ImportError::Mismatch)
                })
                .collect::<Result<_, _>>()?;
            let namespaces: Vec<_> = namespaces.iter().collect();
            parsed.with_checked(&graph, &namespaces, |checked| {
                if let [owner] = checked.workspaces() {
                    let bytes = checked.workspace_selection_projection(*owner).unwrap();
                    packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(&bytes)
                        .unwrap()
                        .with_checked_local(*owner, &graph, &namespaces, |local| {
                            assert_eq!(local.selection_projection(), checked.selection_projection());
                            assert_eq!(local.capabilities().providers(), checked.capabilities().providers());
                        })
                        .unwrap();
                    if let Some(provider) = checked.capabilities().providers().first() {
                        let final_rule = shared::invocation_policy::encode_invocation_policy_rule(
                            *provider.effective.last().unwrap(),
                        ).unwrap();
                        let at = bytes.windows(final_rule.len()).rposition(|part| part == final_rule).unwrap();
                        let mut forged = bytes.clone();
                        forged[at + 216] ^= 1;
                        assert_eq!(
                            packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(&forged)
                                .unwrap()
                                .with_checked_local(*owner, &graph, &namespaces, |_| {
                                    panic!("forged local aggregate reached callback")
                                }),
                            Err(packaging::native_deployment_bindings::ImportError::Deployment(
                                ResourceError::WorkspaceSelection
                            ))
                        );
                    }
                }
                run(checked)
            })
        }

        #[test]
        fn local_workspace_import_reconstructs_provider_aggregate_and_reverse_clients() {
            let deployments = ["app", "provider", "other"].map(|key| Deployment {
                workspace: 7,
                realm: DeploymentRealm::User(11),
                key,
            });
            with_deployment_sources(
                None,
                deployments,
                ["assembler"; 3],
                |graph, inputs, policies, packages| {
                    let capabilities =
                        NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                    let original = checked_deployment(&capabilities);
                    let bytes = original.selection_projection();
                    with_imported_selection(
                        &bytes,
                        packages,
                        capabilities.dependency_forest(),
                        |imported| {
                            assert_eq!(imported.capabilities().instances().len(), 3);
                            let providers = imported.capabilities().providers();
                            assert_eq!(providers.len(), 2);
                            assert_eq!(providers.iter().map(|p| p.clients.len()).sum::<usize>(), 2);
                            assert!(providers.iter().any(|p| p.clients.len() == 2));
                            assert!(providers.iter().any(|p| p.clients.is_empty()));
                        },
                    )
                    .unwrap();
                },
            );
        }

        #[test]
        fn complete_native_selection_import_rebuilds_all_checked_inputs_before_callback() {
            use packaging::native_deployment_bindings::{ImportError, NativeSelectionProjection};
            let deployments = [
                Deployment {
                    workspace: 7,
                    realm: DeploymentRealm::User(11),
                    key: "app",
                },
                Deployment {
                    workspace: 8,
                    realm: DeploymentRealm::User(11),
                    key: "provider",
                },
                Deployment {
                    workspace: 7,
                    realm: DeploymentRealm::User(11),
                    key: "other",
                },
            ];
            with_deployment_sources(
                Some(&["LANG", "TERM"]),
                deployments,
                ["assembler-a", "assembler-b", "assembler-a"],
                |graph, inputs, policies, packages| {
                    let capabilities =
                        NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                    let limits = resource_limits(1_000, 5);
                    let workspaces = [
                        WorkspacePolicy {
                            workspace: 7,
                            isolation: WorkspaceIsolation::VirtualMachine,
                            assembler_deployment: "assembler-a",
                            limits,
                        },
                        WorkspacePolicy {
                            workspace: 8,
                            isolation: WorkspaceIsolation::TrustedSandbox,
                            assembler_deployment: "assembler-b",
                            limits,
                        },
                    ];
                    let users = [7, 8].map(|workspace| UserLimits {
                        workspace,
                        user: 11,
                        limits,
                    });
                    let boundaries: Vec<_> = [0, 2]
                        .into_iter()
                        .map(|instance| BoundaryPolicy {
                            client: SlotRef {
                                instance,
                                target_slot: 2,
                            },
                            gateway: grant_ref(),
                            candidates: inputs[usize::from(instance)].policies[0].candidates,
                            limits: inputs[usize::from(instance)].policies[0].limits,
                        })
                        .collect();
                    let actions = [
                        NativeAction {
                            name: "other",
                            instance: 2,
                        },
                        NativeAction {
                            name: "run",
                            instance: 0,
                        },
                        NativeAction {
                            name: "serve",
                            instance: 1,
                        },
                    ];
                    let original = NativeDeploymentBindings::check(
                        &capabilities,
                        &workspaces,
                        &users,
                        &[limits; 3],
                        &actions,
                        &boundaries,
                    )
                    .unwrap();
                    let bytes = original.selection_projection();
                    let forest = capabilities.dependency_forest();
                    with_imported_selection(&bytes, packages, forest, |imported| {
                        assert_eq!(imported.selection_projection(), bytes);
                        assert_eq!(imported.actions().len(), 3);
                        assert_eq!(imported.boundaries().len(), 2);
                        assert_eq!(
                            imported.correspondence(&original),
                            [
                                NativeInstanceMatch {
                                    previous: 0,
                                    current: 0
                                },
                                NativeInstanceMatch {
                                    previous: 2,
                                    current: 1
                                },
                                NativeInstanceMatch {
                                    previous: 1,
                                    current: 2
                                },
                            ]
                        );
                        assert_eq!(
                            imported.check_external_targets(7, &original).unwrap(),
                            [NativeInstanceMatch {
                                previous: 1,
                                current: 2
                            }]
                        );
                    })
                    .unwrap();

                    // Claimed finals are never inputs to policy composition. A
                    // well-formed alternate final must fail before the callback.
                    let final_rule = shared::invocation_policy::encode_invocation_policy_rule(
                        capabilities.providers()[0].effective[0],
                    )
                    .unwrap();
                    let at = bytes
                        .windows(final_rule.len())
                        .rposition(|part| part == final_rule)
                        .unwrap();
                    let mut forged = bytes.clone();
                    forged[at + 216] ^= 1;
                    let called = std::cell::Cell::new(false);
                    let result =
                        with_imported_selection(&forged, packages, forest, |_| called.set(true));
                    assert_eq!(result, Err(ImportError::Mismatch));
                    assert!(!called.get());

                    let code = capabilities.instances()[0]
                        .initial()
                        .services()
                        .code()
                        .code_projection();
                    let at = bytes
                        .windows(code.len())
                        .position(|part| part == code)
                        .unwrap()
                        + code.len();
                    let mut forged = bytes.clone();
                    forged[at + 4..at + 6].copy_from_slice(&u16::MAX.to_le_bytes());
                    assert_eq!(
                        with_imported_selection(&forged, packages, forest, |_| ()),
                        Err(ImportError::Mismatch)
                    );

                    let final_rule = shared::invocation_policy::encode_invocation_policy_rule(
                        *capabilities.providers()[0].effective.last().unwrap(),
                    )
                    .unwrap();
                    let at = bytes
                        .windows(final_rule.len())
                        .rposition(|part| part == final_rule)
                        .unwrap()
                        + final_rule.len();
                    assert_eq!(&bytes[at..at + 4], &2u32.to_le_bytes());
                    let mut forged = bytes.clone();
                    forged[at + 4..at + 6].copy_from_slice(&u16::MAX.to_le_bytes());
                    assert_eq!(
                        with_imported_selection(&forged, packages, forest, |_| ()),
                        Err(ImportError::Mismatch)
                    );

                    let mut wrong_environment = bytes.clone();
                    let at = bytes.windows(4).position(|part| part == b"LANG").unwrap();
                    wrong_environment[at] = b'X';
                    assert!(matches!(
                        with_imported_selection(&wrong_environment, packages, forest, |_| ()),
                        Err(ImportError::Capabilities(JointError::Environment(_)))
                    ));

                    let mut instance_prefix = Vec::new();
                    instance_prefix.extend_from_slice(&7u64.to_le_bytes());
                    instance_prefix.push(2); // User realm.
                    instance_prefix.extend_from_slice(&11u64.to_le_bytes());
                    instance_prefix.extend_from_slice(&3u64.to_le_bytes());
                    instance_prefix.extend_from_slice(b"app");
                    let at = bytes
                        .windows(instance_prefix.len())
                        .position(|part| part == instance_prefix)
                        .unwrap()
                        + instance_prefix.len();
                    let mut excessive_resources = bytes.clone();
                    excessive_resources[at + 8..at + 16].copy_from_slice(&u64::MAX.to_le_bytes());
                    assert_eq!(
                        with_imported_selection(&excessive_resources, packages, forest, |_| ()),
                        Err(ImportError::Deployment(ResourceError::Limits))
                    );

                    // The final three action records are other/run/serve. A
                    // decoder cannot silently sort a persisted noncanonical list.
                    let at = bytes.len() - (15 + 13 + 15);
                    let mut unordered_actions = bytes.clone();
                    unordered_actions[at..at + 13].copy_from_slice(&bytes[at + 15..at + 28]);
                    unordered_actions[at + 13..at + 28].copy_from_slice(&bytes[at..at + 15]);
                    assert_eq!(
                        with_imported_selection(&unordered_actions, packages, forest, |_| ()),
                        Err(ImportError::Deployment(ResourceError::ActionOrder))
                    );

                    for length in 0..bytes.len() {
                        assert!(
                            NativeSelectionProjection::parse(&bytes[..length]).is_err(),
                            "length={length}"
                        );
                    }
                    let mut trailing = bytes.clone();
                    trailing.push(0);
                    assert!(NativeSelectionProjection::parse(&trailing).is_err());
                    assert!(NativeSelectionProjection::parse(
                        &original.related_projection(0).unwrap()
                    )
                    .is_err());
                },
            );
        }

        fn related(capabilities: &NativeCapabilityBindings<'_>, root: u16) -> Vec<u8> {
            checked_deployment(capabilities)
                .related_projection(root)
                .unwrap()
        }

        fn with_shared_runtime_case(
            split: bool,
            package_order: [usize; 6],
            native_order: [usize; 3],
            run: impl FnOnce(&NativeDeploymentBindings<'_, '_>),
        ) {
            let interface = interface_contract([10, 0], 1, false);
            let root = service_node([10; 32], &interface, &[], false);
            let runtime = Fixture::provider();
            let logical_packages = [&root, &root, &runtime, &runtime, &root, &runtime];
            let remap = |logical: usize| {
                package_order
                    .iter()
                    .position(|&node| node == logical)
                    .unwrap() as u16
            };
            let packages = package_order.map(|node| logical_packages[node]);
            let mut edges = [
                runtime_edge(0, 2),
                runtime_edge(1, if split { 3 } else { 2 }),
                runtime_edge(4, 5),
            ]
            .map(|edge| ContentBinding {
                consumer: remap(usize::from(edge.consumer)),
                provider: edge.provider.map(|provider| ContentProvider {
                    node: remap(usize::from(provider.node)),
                    ..provider
                }),
                ..edge
            });
            edges.sort_by_key(|edge| (edge.consumer, edge.slot));
            with_graph(&packages, &edges, &[], |graph| {
                let namespaces = [0usize, 1, 4].map(|logical| {
                    namespace_in(
                        graph,
                        &packages,
                        remap(logical),
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: match logical {
                                0 => "a",
                                1 => "b",
                                4 => "c",
                                _ => unreachable!(),
                            },
                        },
                    )
                });
                let choices = full_choices();
                let inputs: Vec<_> = native_order
                    .iter()
                    .map(|&logical| InstanceInput {
                        environment: EnvironmentPolicy::NoEnvironment,
                        root: remap(logical),
                        entry: 0,
                        executable: 0,
                        deployment: Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: match logical {
                                0 => "a",
                                1 => "b",
                                4 => "c",
                                _ => unreachable!(),
                            },
                        },
                        namespace: &namespaces[match logical {
                            0 => 0,
                            1 => 1,
                            4 => 2,
                            _ => unreachable!(),
                        }],
                        uses: &[],
                        policies: &[],
                        choices: &choices[..2],
                    })
                    .collect();
                let capabilities = NativeCapabilityBindings::check(graph, &inputs, &[]).unwrap();
                let deployment = checked_deployment(&capabilities);
                run(&deployment);
            });
        }

        #[test]
        fn correspondence_rejects_runtime_node_share_split_but_keeps_independent_root() {
            let previous_package_order = [0, 1, 2, 3, 4, 5];
            let previous_native_order = [0, 1, 4];
            for package_order in [[0, 1, 2, 3, 4, 5], [1, 0, 3, 2, 4, 5], [5, 4, 2, 3, 1, 0]] {
                for native_order in [
                    [0, 1, 4],
                    [1, 4, 0],
                    [4, 0, 1],
                    [0, 4, 1],
                    [1, 0, 4],
                    [4, 1, 0],
                ] {
                    let ordinal = |logical: usize| {
                        native_order
                            .iter()
                            .position(|&node| node == logical)
                            .unwrap() as u16
                    };
                    for (previous_split, current_split) in
                        [(false, false), (false, true), (true, false)]
                    {
                        with_shared_runtime_case(
                            previous_split,
                            previous_package_order,
                            previous_native_order,
                            |previous| {
                                with_shared_runtime_case(
                                    current_split,
                                    package_order,
                                    native_order,
                                    |current| {
                                        for (old, logical) in [(0, 0), (1, 1), (2, 4)] {
                                            assert_eq!(
                                                previous.related_projection(old).unwrap(),
                                                current
                                                    .related_projection(ordinal(logical))
                                                    .unwrap()
                                            );
                                        }
                                        let matches = current.correspondence(previous);
                                        assert_eq!(
                                            current.correspondence_projection().correspondence(
                                                &previous.correspondence_projection()
                                            ),
                                            matches
                                        );
                                        let old_workspace = previous
                                            .workspace_selection_projection(
                                                previous.workspaces()[0],
                                            )
                                            .unwrap();
                                        let new_workspace = current
                                            .workspace_selection_projection(current.workspaces()[0])
                                            .unwrap();
                                        assert_eq!(
                                            old_workspace == new_workspace,
                                            previous_split == current_split
                                        );
                                        assert_eq!(
                                            matches
                                                .iter()
                                                .map(|m| (m.previous, m.current))
                                                .collect::<Vec<_>>(),
                                            if previous_split == current_split {
                                                vec![
                                                    (0, ordinal(0)),
                                                    (1, ordinal(1)),
                                                    (2, ordinal(4)),
                                                ]
                                            } else {
                                                vec![(2, ordinal(4))]
                                            }
                                        );
                                    },
                                );
                            },
                        );
                    }
                }
            }
        }

        #[test]
        fn related_projection_preserves_a_bidirectional_native_service_cycle() {
            let interface = interface_contract([11, 0], 1, false);
            let required = service_req(&interface);
            let source_a = selected_service_node([10; 32], &interface, &[required]);
            let source_b = selected_service_node([11; 32], &interface, &[required]);
            let slots = [
                Slot {
                    target_slot: 2,
                    kind: HandleType::Endpoint,
                    presence: Presence::Required,
                    purpose: Purpose::ServiceClient,
                    interface: Some(required),
                },
                Slot {
                    target_slot: 4,
                    kind: HandleType::Endpoint,
                    presence: Presence::Required,
                    purpose: Purpose::ServiceProvider,
                    interface: Some(required),
                },
            ];
            let a = declare_contract_slots(&source_a, 0xa1, &slots);
            let b = declare_contract_slots(&source_b, 0xb1, &slots);
            let runtime = Fixture::provider();
            let original = [&a, &b, &runtime];
            let (candidates, limits) = rules(&interface);
            let client_policy = [ServiceSlotPolicy {
                target_slot: 2,
                provider_slot: 4,
                candidates: &candidates,
                limits: &limits,
            }];
            let mut a_choices = full_choices().to_vec();
            a_choices.push(SlotChoice {
                target_slot: 4,
                grant: Some(GrantChoice {
                    source: Source::ServiceProvider {
                        provided_interface: 0,
                    },
                    limits: grant_limits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE, 1),
                }),
            });
            let b_choices = a_choices.clone();
            let a_uses = [ServiceUseBinding {
                member: 0,
                interface_id: [11, 0],
                target_slot: 2,
            }];
            let b_uses = a_uses;
            let mut baseline = None;

            for (iteration, order) in [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ]
            .into_iter()
            .enumerate()
            {
                let packages = order.map(|i| original[i]);
                let mut remap = [0u16; 3];
                for (new, &old) in order.iter().enumerate() {
                    remap[old] = new as u16;
                }
                let mut content = [
                    runtime_edge(remap[0], remap[2]),
                    runtime_edge(remap[1], remap[2]),
                ];
                content.sort_by_key(|edge| (edge.consumer, edge.slot));
                let mut services = [
                    service_edge(remap[0], remap[1], [11, 0]),
                    service_edge(remap[1], remap[0], [11, 0]),
                ];
                services.sort_by_key(|edge| (edge.consumer, edge.interface_id));

                with_graph(&packages, &content, &services, |graph| {
                    let a_namespace = namespace_in(
                        graph,
                        &packages,
                        remap[0],
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "a",
                        },
                    );
                    let b_namespace = namespace_in(
                        graph,
                        &packages,
                        remap[1],
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "b",
                        },
                    );
                    let a_input = InstanceInput {
                        environment: EnvironmentPolicy::NoEnvironment,
                        root: remap[0],
                        entry: 0,
                        executable: 0,
                        deployment: Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "a",
                        },
                        namespace: &a_namespace,
                        uses: &a_uses,
                        policies: &client_policy,
                        choices: &a_choices,
                    };
                    let b_input = InstanceInput {
                        environment: EnvironmentPolicy::NoEnvironment,
                        root: remap[1],
                        entry: 0,
                        executable: 0,
                        deployment: Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "b",
                        },
                        namespace: &b_namespace,
                        uses: &b_uses,
                        policies: &client_policy,
                        choices: &b_choices,
                    };
                    let (inputs, a_index, b_index) = if iteration % 2 == 0 {
                        ([a_input, b_input], 0u16, 1u16)
                    } else {
                        ([b_input, a_input], 1u16, 0u16)
                    };
                    let provider_policies = [0u16, 1u16].map(|instance| ProviderPolicy {
                        slot: SlotRef {
                            instance,
                            target_slot: 4,
                        },
                        candidates: &candidates,
                        limits: &limits,
                    });
                    let checked =
                        NativeCapabilityBindings::check(graph, &inputs, &provider_policies)
                            .unwrap();
                    let a_provider = checked
                        .providers()
                        .iter()
                        .find(|provider| {
                            provider.slot.instance == a_index && provider.slot.target_slot == 4
                        })
                        .unwrap();
                    let b_provider = checked
                        .providers()
                        .iter()
                        .find(|provider| {
                            provider.slot.instance == b_index && provider.slot.target_slot == 4
                        })
                        .unwrap();
                    assert_eq!(
                        a_provider.clients,
                        [SlotRef {
                            instance: b_index,
                            target_slot: 2,
                        }]
                    );
                    assert_eq!(
                        b_provider.clients,
                        [SlotRef {
                            instance: a_index,
                            target_slot: 2,
                        }]
                    );
                    let a_related = related(&checked, a_index);
                    let b_related = related(&checked, b_index);
                    let deployment = checked_deployment(&checked);
                    let workspace = deployment
                        .workspace_selection_projection(deployment.workspaces()[0])
                        .unwrap();
                    // The same bidirectional service graph also crosses two
                    // independent owners. Each owner seeds only its own Native;
                    // the remote back edge must refer to that seed, not copy it.
                    let cross_namespace = namespace_in(
                        graph,
                        &packages,
                        remap[1],
                        Deployment {
                            workspace: 8,
                            realm: DeploymentRealm::User(11),
                            key: "b",
                        },
                    );
                    let mut cross_inputs = inputs;
                    cross_inputs[usize::from(b_index)].deployment.workspace = 8;
                    cross_inputs[usize::from(b_index)].namespace = &cross_namespace;
                    let cross_caps =
                        NativeCapabilityBindings::check(graph, &cross_inputs, &provider_policies)
                            .unwrap();
                    let resource = resource_limits(1_000, 5);
                    let domains = [7, 8].map(|workspace| WorkspacePolicy {
                        workspace,
                        isolation: WorkspaceIsolation::VirtualMachine,
                        assembler_deployment: "assembler",
                        limits: resource,
                    });
                    let users = [7, 8].map(|workspace| UserLimits {
                        workspace,
                        user: 11,
                        limits: resource,
                    });
                    let routes = [0, 1].map(|instance| BoundaryPolicy {
                        client: SlotRef {
                            instance,
                            target_slot: 2,
                        },
                        gateway: grant_ref(),
                        candidates: &candidates,
                        limits: &limits,
                    });
                    let cross = NativeDeploymentBindings::check(
                        &cross_caps,
                        &domains,
                        &users,
                        &[resource; 2],
                        &[],
                        &routes,
                    )
                    .unwrap();
                    let cross_workspaces =
                        domains.map(|owner| cross.workspace_selection_projection(owner).unwrap());
                    for (index, (owner, bytes)) in
                        domains.iter().copied().zip(&cross_workspaces).enumerate()
                    {
                        let parsed =
                            packaging::native_deployment_bindings::WorkspaceSelectionProjection::parse(bytes)
                                .unwrap();
                        assert_eq!(parsed.owner().workspace, owner.workspace);
                        assert_eq!(parsed.local_instances().len(), 1);
                        assert_eq!(parsed.remote_instances().len(), 1);
                        assert_eq!(parsed.forest().root_count(), 2);
                        assert_eq!(parsed.forest().node_count(), 3);
                        parsed.check(cross.workspaces()[index], &cross).unwrap();
                    }
                    let remote_full = cross_namespace.namespace_projection();
                    let remote_related = cross_namespace.related_projection();
                    let local_full = a_namespace.namespace_projection();
                    assert!(cross_workspaces[0]
                        .windows(local_full.len())
                        .any(|part| part == local_full));
                    assert!(cross_workspaces[0]
                        .windows(remote_related.len())
                        .any(|part| part == remote_related));
                    assert!(!cross_workspaces[0]
                        .windows(remote_full.len())
                        .any(|part| part == remote_full));
                    assert!(cross_workspaces[1]
                        .windows(remote_full.len())
                        .any(|part| part == remote_full));
                    for bytes in &cross_workspaces {
                        let at = 8 + 105 + "assembler".len();
                        assert_eq!(&bytes[at..at + 4], &1u32.to_le_bytes());
                        let forest_len =
                            u64::from_le_bytes(bytes[at + 4..at + 12].try_into().unwrap()) as usize;
                        let forest = shared::dependency_forest::DependencyForest::parse(
                            &bytes[at + 12..at + 12 + forest_len],
                        )
                        .unwrap();
                        assert_eq!(forest.root_count(), 2);
                        assert_eq!(forest.node_count(), 3);
                    }
                    assert_ne!(cross_workspaces[0], cross_workspaces[1]);
                    assert_eq!(
                        deployment.correspondence(&deployment),
                        [
                            NativeInstanceMatch {
                                previous: a_index,
                                current: a_index
                            },
                            NativeInstanceMatch {
                                previous: b_index,
                                current: b_index
                            },
                        ]
                    );
                    let renamed_namespace = namespace_in(
                        graph,
                        &packages,
                        remap[1],
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "renamed-b",
                        },
                    );
                    let mut renamed_inputs = inputs;
                    renamed_inputs[usize::from(b_index)].deployment.key = "renamed-b";
                    renamed_inputs[usize::from(b_index)].namespace = &renamed_namespace;
                    let renamed =
                        NativeCapabilityBindings::check(graph, &renamed_inputs, &provider_policies)
                            .unwrap();
                    assert_eq!(a_related, related(&renamed, a_index));
                    assert_eq!(b_related, related(&renamed, b_index));
                    let renamed_deployment = checked_deployment(&renamed);
                    assert_ne!(
                        workspace,
                        renamed_deployment
                            .workspace_selection_projection(renamed_deployment.workspaces()[0])
                            .unwrap()
                    );
                    // A cycle cannot retain only A when its exact B declaration
                    // has no default correspondence in the next composition.
                    assert!(checked_deployment(&renamed)
                        .correspondence(&deployment)
                        .is_empty());
                    assert_ne!(a_related, b_related);
                    let projections = (a_related, b_related, workspace, cross_workspaces);
                    if let Some(expected) = &baseline {
                        assert_eq!(expected, &projections);
                    } else {
                        baseline = Some(projections);
                    }
                });
            }
        }

        #[test]
        fn related_projection_follows_providers_without_absorbing_other_clients() {
            with_inputs(|graph, inputs, policies| {
                let original = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let mut choices = inputs[2].choices.to_vec();
                choices[2].grant.as_mut().unwrap().limits.operation_budget += 1;
                let mut changed = inputs.to_vec();
                changed[2].choices = &choices;
                let checked = NativeCapabilityBindings::check(graph, &changed, policies).unwrap();
                assert_ne!(selection(&original), selection(&checked));
                assert_eq!(related(&original, 0), related(&checked, 0));
                assert_eq!(related(&original, 1), related(&checked, 1));
                assert_ne!(related(&original, 2), related(&checked, 2));
                assert_eq!(
                    checked_deployment(&checked).correspondence(&checked_deployment(&original)),
                    [
                        NativeInstanceMatch {
                            previous: 0,
                            current: 0
                        },
                        NativeInstanceMatch {
                            previous: 1,
                            current: 1
                        },
                    ]
                );

                let mut tighter = inputs[2].policies[0].limits.to_vec();
                tighter[0].maximum_call_ticks -= 1;
                let client_policy = [ServiceSlotPolicy {
                    limits: &tighter,
                    ..inputs[2].policies[0]
                }];
                let mut changed = inputs.to_vec();
                changed[2].policies = &client_policy;
                let checked = NativeCapabilityBindings::check(graph, &changed, policies).unwrap();
                assert_ne!(
                    original.providers()[0].effective,
                    checked.providers()[0].effective
                );
                assert_ne!(related(&original, 0), related(&checked, 0));
                assert_ne!(related(&original, 1), related(&checked, 1));
                assert!(checked_deployment(&checked)
                    .correspondence(&checked_deployment(&original))
                    .is_empty());

                // Adding/removing a non-binding client does not change the
                // provider or an existing consumer's rooted choices.
                let mut broad = inputs.to_vec();
                broad[2].policies = inputs[0].policies;
                let all = NativeCapabilityBindings::check(graph, &broad, policies).unwrap();
                let fewer = NativeCapabilityBindings::check(graph, &inputs[..2], policies).unwrap();
                assert_eq!(all.providers()[0].effective, fewer.providers()[0].effective);
                assert_ne!(selection(&all), selection(&fewer));
                for root in [0, 1] {
                    assert_eq!(related(&all, root), related(&fewer, root));
                }
                let expected = [
                    NativeInstanceMatch {
                        previous: 0,
                        current: 0,
                    },
                    NativeInstanceMatch {
                        previous: 1,
                        current: 1,
                    },
                ];
                assert_eq!(
                    checked_deployment(&fewer).correspondence(&checked_deployment(&all)),
                    expected
                );
                assert_eq!(
                    checked_deployment(&all).correspondence(&checked_deployment(&fewer)),
                    expected
                );
            });
        }

        #[test]
        fn correspondence_requires_the_selected_provider_to_have_a_declaration_match() {
            with_inputs(|old_graph, old_inputs, old_policies| {
                let previous =
                    NativeCapabilityBindings::check(old_graph, old_inputs, old_policies).unwrap();
                with_deployments(
                    None,
                    [
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "app",
                        },
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "renamed-provider",
                        },
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "other",
                        },
                    ],
                    |graph, inputs, policies| {
                        let current =
                            NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                        for root in 0..3 {
                            assert_eq!(related(&previous, root), related(&current, root));
                        }
                        // There is no implicit rename operation. Although every
                        // rooted choice matches, both consumers need this provider.
                        let previous = checked_deployment(&previous);
                        let current = checked_deployment(&current);
                        assert!(current.correspondence(&previous).is_empty());
                        assert!(current
                            .correspondence_projection()
                            .correspondence(&previous.correspondence_projection())
                            .is_empty());
                    },
                );
            });
        }

        #[test]
        fn owned_correspondence_propagates_actual_provider_reuse_veto_to_both_consumers() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let checked = checked_deployment(&capabilities);
                let previous = checked.correspondence_projection();
                let current = checked.correspondence_projection();
                assert_eq!(
                    current.correspondence(&previous),
                    checked.correspondence(&checked)
                );
                assert!(current
                    .correspondence_with(&previous, |pair| pair.previous != 1)
                    .is_empty());
                let matches = current.correspondence_with(&previous, |pair| pair.previous != 2);
                assert_eq!(
                    matches
                        .iter()
                        .map(|m| (m.previous, m.current))
                        .collect::<Vec<_>>(),
                    vec![(0, 0), (1, 1)]
                );
            });
        }

        #[test]
        fn related_projection_ignores_declaration_keys_and_action_table() {
            let mut baseline = None;
            for key in ["app", "renamed-app"] {
                with_deployments(
                    None,
                    [
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key,
                        },
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "provider",
                        },
                        Deployment {
                            workspace: 7,
                            realm: DeploymentRealm::User(11),
                            key: "other",
                        },
                    ],
                    |graph, inputs, policies| {
                        let capabilities =
                            NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                        let full = selection(&capabilities);
                        let rooted = related(&capabilities, 0);
                        assert_eq!(&rooted[..8], b"SOSNREL2");
                        if let Some((before_full, before_rooted)) = &baseline {
                            assert_ne!(before_full, &full);
                            assert_eq!(before_rooted, &rooted);
                        } else {
                            baseline = Some((full, rooted));
                        }
                        let base = checked_deployment(&capabilities);
                        let actions = [NativeAction {
                            name: "launch",
                            instance: 0,
                        }];
                        let named = NativeDeploymentBindings::check(
                            &capabilities,
                            base.workspaces(),
                            base.users(),
                            base.instances(),
                            &actions,
                            &[],
                        )
                        .unwrap();
                        assert_ne!(base.selection_projection(), named.selection_projection());
                        assert_eq!(base.related_projection(0), named.related_projection(0));
                        let expected_order = if key == "app" {
                            [0u16, 2, 1]
                        } else {
                            [2, 1, 0]
                        };
                        assert_eq!(
                            named.correspondence(&base),
                            expected_order.map(|index| NativeInstanceMatch {
                                previous: index,
                                current: index
                            })
                        );
                        assert_eq!(
                            named
                                .correspondence_projection()
                                .correspondence(&base.correspondence_projection()),
                            named.correspondence(&base)
                        );
                        assert_eq!(base.related_projection(3), Err(ResourceError::Reference));
                        assert_eq!(
                            base.related_projection(u16::MAX),
                            Err(ResourceError::Reference)
                        );
                    },
                );
            }
        }

        #[test]
        fn selection_commits_each_resource_ceiling_period_and_action_target() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let fields: [fn(&mut ResourceLimits) -> &mut u64; 10] = [
                    |r| &mut r.cpu_time_ns,
                    |r| &mut r.io_bytes,
                    |r| &mut r.virtual_pages,
                    |r| &mut r.preserve_pages,
                    |r| &mut r.resident_pages,
                    |r| &mut r.io_queue_entries,
                    |r| &mut r.processes,
                    |r| &mut r.threads,
                    |r| &mut r.handle_entries,
                    |r| &mut r.inbound_invocations,
                ];
                let workspace = WorkspacePolicy {
                    workspace: 7,
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    limits: resource_limits(1_000, 100),
                };
                let mut user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: workspace.limits,
                };
                let mut instances = [workspace.limits; 3];
                for field in fields {
                    *field(&mut user.limits) = 90;
                    for instance in &mut instances {
                        *field(instance) = 80;
                    }
                }
                let action = NativeAction {
                    name: "run",
                    instance: 0,
                };
                let project = |workspace, user, instances: &[ResourceLimits], action| {
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        instances,
                        &[action],
                        &[],
                    )
                    .unwrap()
                    .selection_projection()
                };
                let baseline = project(workspace, user, &instances, action);
                // Each level is retained, including limits that never bind a child.
                for field in fields {
                    let mut changed = workspace;
                    *field(&mut changed.limits) += 1;
                    assert_ne!(baseline, project(changed, user, &instances, action));
                    let mut changed = user;
                    *field(&mut changed.limits) += 1;
                    assert_ne!(baseline, project(workspace, changed, &instances, action));
                    for i in 0..instances.len() {
                        let mut changed = instances;
                        *field(&mut changed[i]) += 1;
                        assert_ne!(baseline, project(workspace, user, &changed, action));
                    }
                }
                let mut next_workspace = workspace;
                let mut next_user = user;
                let mut next_instances = instances;
                next_workspace.limits.period_ns += 1;
                next_user.limits.period_ns += 1;
                for instance in &mut next_instances {
                    instance.period_ns += 1;
                }
                assert_ne!(
                    baseline,
                    project(next_workspace, next_user, &next_instances, action)
                );
                assert_ne!(
                    baseline,
                    project(
                        workspace,
                        user,
                        &instances,
                        NativeAction {
                            name: "other",
                            ..action
                        }
                    )
                );
                assert_ne!(
                    baseline,
                    project(
                        workspace,
                        user,
                        &instances,
                        NativeAction {
                            instance: 2,
                            ..action
                        }
                    )
                );
            });
        }

        #[test]
        fn selection_commits_grant_source_and_limits_without_changing_code() {
            with_inputs(|graph, inputs, policies| {
                let original = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let baseline = selection(&original);
                for mutation in 0..7 {
                    let mut choices = inputs[0].choices.to_vec();
                    let grant = choices[2].grant.as_mut().unwrap();
                    let Source::ServiceClient { grant: source } = &mut grant.source else {
                        unreachable!()
                    };
                    match mutation {
                        0 => source.workspace += 1,
                        1 => source.deployment = "different-source",
                        2 => source.grant += 1,
                        3 => grant.limits.operation_budget += 1,
                        4 => grant.limits.max_lease_ticks += 1,
                        5 => grant.limits.delegation_depth += 1,
                        6 => grant.limits.rights = shared::kernel_abi::ENDPOINT_RIGHT_INVOKE,
                        _ => unreachable!(),
                    }
                    let mut changed = inputs.to_vec();
                    changed[0].choices = &choices;
                    let checked =
                        NativeCapabilityBindings::check(graph, &changed, policies).unwrap();
                    assert_eq!(original.providers(), checked.providers());
                    assert_eq!(
                        original.instances()[0]
                            .initial()
                            .services()
                            .code()
                            .code_projection(),
                        checked.instances()[0]
                            .initial()
                            .services()
                            .code()
                            .code_projection()
                    );
                    assert_ne!(baseline, selection(&checked), "mutation {mutation}");
                }
            });
        }

        #[test]
        fn selection_retains_original_policy_even_when_effective_intersection_is_equal() {
            with_inputs(|graph, inputs, policies| {
                let original = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let baseline = selection(&original);
                for provider_side in [false, true] {
                    for candidate_side in [false, true] {
                        let (source_candidates, source_limits) = if provider_side {
                            (policies[0].candidates, policies[0].limits)
                        } else {
                            (
                                inputs[0].policies[0].candidates,
                                inputs[0].policies[0].limits,
                            )
                        };
                        let mut candidates = source_candidates.to_vec();
                        let mut limits = source_limits.to_vec();
                        if candidate_side {
                            candidates[0].decision.maximum_call_ticks -= 1;
                        } else {
                            limits[0].maximum_call_ticks += 1;
                        }
                        let mut providers = policies.to_vec();
                        let mut clients = inputs[0].policies.to_vec();
                        if provider_side {
                            providers[0].candidates = &candidates;
                            providers[0].limits = &limits;
                        } else {
                            clients[0].candidates = &candidates;
                            clients[0].limits = &limits;
                        }
                        let mut changed = inputs.to_vec();
                        changed[0].policies = &clients;
                        let checked =
                            NativeCapabilityBindings::check(graph, &changed, &providers).unwrap();
                        for (before, after) in original.providers().iter().zip(checked.providers())
                        {
                            assert_eq!(before.effective, after.effective);
                        }
                        assert_ne!(baseline, selection(&checked));
                    }
                }
            });
        }

        #[test]
        fn selection_retains_optional_grants_and_namespace_choices() {
            let source = service_node([10; 32], &interface_contract([10, 0], 1, false), &[], false);
            let root = append_contract_slots(
                &source,
                0x95,
                &[Slot {
                    target_slot: 2,
                    kind: HandleType::File,
                    purpose: Purpose::EntrySpecific,
                    presence: Presence::Optional,
                    interface: None,
                }],
            );
            let runtime = Fixture::provider();
            with_graph(&[&root, &runtime], &[runtime_edge(0, 1)], &[], |graph| {
                let namespace = namespace_for(graph, &[&root, &runtime]);
                let mut choices = full_choices()[..2].to_vec();
                choices.push(SlotChoice {
                    target_slot: 2,
                    grant: None,
                });
                let project = |choices, namespace| {
                    let capabilities = NativeCapabilityBindings::check(
                        graph,
                        &[InstanceInput {
                            root: 0,
                            entry: 0,
                            executable: 0,
                            deployment: Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "app",
                            },
                            namespace,
                            uses: &[],
                            policies: &[],
                            choices,
                            environment: EnvironmentPolicy::NoEnvironment,
                        }],
                        &[],
                    )
                    .unwrap();
                    selection(&capabilities)
                };
                let absent = project(&choices, &namespace);
                let mut enabled = choices.clone();
                enabled[2].grant = Some(GrantChoice {
                    source: Source::NamedGrant {
                        grant: grant_ref(),
                        object: GrantObject {
                            object: 10,
                            kind: HandleType::File,
                            interface: None,
                        },
                        mode: shared::kernel_abi::TransferMode::Move,
                    },
                    limits: grant_limits(0, 0),
                });
                assert_ne!(absent, project(&enabled, &namespace));
                let changed_namespace = namespace_with_tmp(
                    graph,
                    &[&root, &runtime],
                    0,
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    TmpPolicy {
                        max_bytes: 4096,
                        max_entries: 1,
                    },
                );
                assert_ne!(absent, project(&choices, &changed_namespace));
            });
        }

        #[test]
        fn resource_bindings_retain_capabilities_and_allow_overlapping_children() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = resource_limits(1_000, 10);
                let user = resource_limits(1_000, 9);
                let instances = [
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                let bindings = NativeDeploymentBindings::check(
                    &capabilities,
                    &[WorkspacePolicy {
                        isolation: WorkspaceIsolation::VirtualMachine,
                        assembler_deployment: "assembler",
                        workspace: 7,
                        limits: workspace,
                    }],
                    &[UserLimits {
                        workspace: 7,
                        user: 11,
                        limits: user,
                    }],
                    &instances,
                    &[],
                    &[],
                )
                .unwrap();
                assert!(std::ptr::eq(bindings.capabilities(), &capabilities));
                assert_eq!(
                    bindings.workspaces(),
                    &[WorkspacePolicy {
                        isolation: WorkspaceIsolation::VirtualMachine,
                        assembler_deployment: "assembler",
                        workspace: 7,
                        limits: workspace,
                    }]
                );
                assert_eq!(
                    bindings.users(),
                    &[UserLimits {
                        workspace: 7,
                        user: 11,
                        limits: user,
                    }]
                );
                assert_eq!(bindings.instances(), &instances);
                assert!(
                    instances[0].processes + instances[1].processes + instances[2].processes
                        > workspace.processes
                );
            });
        }

        #[test]
        fn workspace_isolation_is_retained_without_changing_checked_capabilities() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let limits = resource_limits(1_000, 10);
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let instances = [
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                let policy = |isolation| WorkspacePolicy {
                    workspace: 7,
                    isolation,
                    assembler_deployment: "assembler",
                    limits,
                };
                let vm = NativeDeploymentBindings::check(
                    &capabilities,
                    &[policy(WorkspaceIsolation::VirtualMachine)],
                    &[user],
                    &instances,
                    &[],
                    &[],
                )
                .unwrap();
                let sandbox = NativeDeploymentBindings::check(
                    &capabilities,
                    &[policy(WorkspaceIsolation::TrustedSandbox)],
                    &[user],
                    &instances,
                    &[],
                    &[],
                )
                .unwrap();
                assert_ne!(vm.selection_projection(), sandbox.selection_projection());
                assert_eq!(
                    vm.workspaces()[0].isolation,
                    WorkspaceIsolation::VirtualMachine
                );
                assert_eq!(
                    sandbox.workspaces()[0].isolation,
                    WorkspaceIsolation::TrustedSandbox
                );
                assert!(std::ptr::eq(vm.capabilities(), &capabilities));
                assert!(std::ptr::eq(sandbox.capabilities(), &capabilities));
                assert_eq!(
                    vm.capabilities().providers(),
                    sandbox.capabilities().providers()
                );
                assert_eq!(
                    vm.capabilities().instances().len(),
                    sandbox.capabilities().instances().len()
                );
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[
                            policy(WorkspaceIsolation::VirtualMachine),
                            policy(WorkspaceIsolation::TrustedSandbox)
                        ],
                        &[user],
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
            });
        }

        #[test]
        fn action_aliases_are_retained_for_checked_instances() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = WorkspacePolicy {
                    workspace: 7,
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    limits: resource_limits(1_000, 10),
                };
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let instances = [
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                let actions = [
                    NativeAction {
                        name: "app",
                        instance: 0,
                    },
                    NativeAction {
                        name: "run",
                        instance: 0,
                    },
                    NativeAction {
                        name: "serve",
                        instance: 1,
                    },
                    NativeAction {
                        name: "view",
                        instance: 2,
                    },
                ];
                let bindings = NativeDeploymentBindings::check(
                    &capabilities,
                    &[workspace],
                    &[user],
                    &instances,
                    &actions,
                    &[],
                )
                .unwrap();
                assert_eq!(bindings.actions(), &actions);
                assert!(std::ptr::eq(bindings.capabilities(), &capabilities));
                assert_eq!(
                    bindings.capabilities().providers().len(),
                    capabilities.providers().len()
                );
            });
        }

        #[test]
        fn action_aliases_require_valid_targets_order_and_capacity() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = WorkspacePolicy {
                    workspace: 7,
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    limits: resource_limits(1_000, 10),
                };
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let instances = [
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                let check = |actions: &[NativeAction<'_>]| {
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        &instances,
                        actions,
                        &[],
                    )
                    .err()
                };
                for name in [
                    "",
                    ".",
                    "..",
                    "bad/name",
                    "bad\\name",
                    "bad\0name",
                    "\u{7f}",
                ] {
                    assert_eq!(
                        check(&[NativeAction { name, instance: 0 }]),
                        Some(ResourceError::ActionName)
                    );
                }
                let exact = "é".repeat(32);
                assert_eq!(
                    check(&[NativeAction {
                        name: &exact,
                        instance: 0
                    }]),
                    None
                );
                let long = "é".repeat(33);
                assert_eq!(
                    check(&[NativeAction {
                        name: &long,
                        instance: 0
                    }]),
                    Some(ResourceError::ActionName)
                );
                assert_eq!(
                    check(&[NativeAction {
                        name: "missing",
                        instance: 3
                    }]),
                    Some(ResourceError::ActionTarget)
                );
                assert_eq!(
                    check(&[
                        NativeAction {
                            name: "same",
                            instance: 0
                        },
                        NativeAction {
                            name: "same",
                            instance: 2
                        },
                    ]),
                    Some(ResourceError::ActionOrder)
                );
                assert_eq!(
                    check(&[
                        NativeAction {
                            name: "z",
                            instance: 0
                        },
                        NativeAction {
                            name: "a",
                            instance: 0
                        },
                    ]),
                    Some(ResourceError::ActionOrder)
                );
                let names: Vec<_> = (0..=MAX_ACTIONS).map(|i| format!("a{i:03}")).collect();
                let actions: Vec<_> = names
                    .iter()
                    .map(|name| NativeAction { name, instance: 0 })
                    .collect();
                assert_eq!(check(&actions[..MAX_ACTIONS]), None);
                assert_eq!(check(&actions), Some(ResourceError::Capacity));
            });
        }

        #[test]
        fn resource_bindings_require_exact_coverage_and_instance_count() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = WorkspacePolicy {
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    workspace: 7,
                    limits: resource_limits(1_000, 10),
                };
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let instances = vec![
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[],
                        &[user],
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace, workspace],
                        &[user],
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[],
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        &instances[..2],
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
                let mut extra = instances.clone();
                extra.push(resource_limits(800, 0));
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        &extra,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
            });
        }

        #[test]
        fn resource_bindings_enforce_two_level_shrink_and_equal_periods() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = WorkspacePolicy {
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    workspace: 7,
                    limits: resource_limits(1_000, 10),
                };
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let instances = [
                    resource_limits(1_000, 0),
                    resource_limits(1_000, 1),
                    resource_limits(1_000, 0),
                ];
                assert!(NativeDeploymentBindings::check(
                    &capabilities,
                    &[workspace],
                    &[user],
                    &instances,
                    &[],
                    &[]
                )
                .is_ok());

                let mut rows = [user];
                rows[0].limits.cpu_time_ns = workspace.limits.cpu_time_ns + 1;
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &rows,
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Limits)
                );
                rows[0] = user;
                rows[0].limits.period_ns -= 1;
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &rows,
                        &instances,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Limits)
                );
                let mut child = instances;
                child[0].period_ns = user.limits.period_ns - 1;
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        &child,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Limits)
                );
            });
        }

        #[test]
        fn resource_bindings_enforce_native_minimums_and_allow_zero_client_inbound() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let workspace = WorkspacePolicy {
                    isolation: WorkspaceIsolation::VirtualMachine,
                    assembler_deployment: "assembler",
                    workspace: 7,
                    limits: resource_limits(1_000, 10),
                };
                let user = UserLimits {
                    workspace: 7,
                    user: 11,
                    limits: resource_limits(1_000, 9),
                };
                let base = [
                    {
                        let mut limits = resource_limits(1_000, 0);
                        limits.handle_entries = 3;
                        limits
                    },
                    {
                        let mut limits = resource_limits(1_000, 1);
                        limits.handle_entries = 4;
                        limits
                    },
                    {
                        let mut limits = resource_limits(1_000, 0);
                        limits.handle_entries = 3;
                        limits
                    },
                ];
                assert!(NativeDeploymentBindings::check(
                    &capabilities,
                    &[workspace],
                    &[user],
                    &base,
                    &[],
                    &[]
                )
                .is_ok());
                for mutate in [
                    |v: &mut ResourceLimits| v.processes = 0,
                    |v: &mut ResourceLimits| v.threads = 0,
                    |v: &mut ResourceLimits| v.virtual_pages = 0,
                    |v: &mut ResourceLimits| v.preserve_pages = 0,
                    |v: &mut ResourceLimits| v.resident_pages = 0,
                    |v: &mut ResourceLimits| v.handle_entries = 2,
                ] as [fn(&mut ResourceLimits); 6]
                {
                    let mut candidate = base;
                    mutate(&mut candidate[0]);
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &[workspace],
                            &[user],
                            &candidate,
                            &[],
                            &[]
                        )
                        .err(),
                        Some(ResourceError::Minimum)
                    );
                }
                let mut provider = base;
                provider[1].inbound_invocations = 0;
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[workspace],
                        &[user],
                        &provider,
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Minimum)
                );
            });
        }

        #[test]
        fn resource_bindings_select_correct_parent_for_multiple_workspaces_and_users() {
            with_deployments_and_assemblers(
                None,
                [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    Deployment {
                        workspace: 8,
                        realm: DeploymentRealm::User(11),
                        key: "provider",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(33),
                        key: "other",
                    },
                ],
                ["assembler-seven", "assembler-eight", "assembler-seven"],
                |graph, inputs, policies| {
                    let capabilities =
                        NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                    let first = resource_limits(1_000, 10);
                    let second = {
                        let mut limits = resource_limits(2_000, 10);
                        limits.cpu_time_ns = 200;
                        limits
                    };
                    let workspaces = [
                        WorkspacePolicy {
                            isolation: WorkspaceIsolation::VirtualMachine,
                            assembler_deployment: "assembler-seven",
                            workspace: 7,
                            limits: first,
                        },
                        WorkspacePolicy {
                            isolation: WorkspaceIsolation::TrustedSandbox,
                            assembler_deployment: "assembler-eight",
                            workspace: 8,
                            limits: second,
                        },
                    ];
                    let users = [
                        UserLimits {
                            workspace: 7,
                            user: 11,
                            limits: {
                                let mut limits = resource_limits(1_000, 9);
                                limits.cpu_time_ns = 80;
                                limits
                            },
                        },
                        UserLimits {
                            workspace: 7,
                            user: 33,
                            limits: {
                                let mut limits = resource_limits(1_000, 9);
                                limits.cpu_time_ns = 60;
                                limits
                            },
                        },
                        UserLimits {
                            workspace: 8,
                            user: 11,
                            limits: {
                                let mut limits = resource_limits(2_000, 9);
                                limits.cpu_time_ns = 150;
                                limits
                            },
                        },
                    ];
                    let instances = [
                        {
                            let mut limits = resource_limits(1_000, 0);
                            limits.cpu_time_ns = 70;
                            limits
                        },
                        {
                            let mut limits = resource_limits(2_000, 1);
                            limits.cpu_time_ns = 140;
                            limits
                        },
                        {
                            let mut limits = resource_limits(1_000, 0);
                            limits.cpu_time_ns = 50;
                            limits
                        },
                    ];
                    let boundary_interface = interface_contract([11, 0], 1, false);
                    let (boundary_candidates, boundary_limits) = rules(&boundary_interface);
                    let boundaries = [
                        BoundaryPolicy {
                            client: SlotRef {
                                instance: 0,
                                target_slot: 2,
                            },
                            gateway: GrantRef {
                                grant: 101,
                                ..grant_ref()
                            },
                            candidates: &boundary_candidates,
                            limits: &boundary_limits,
                        },
                        BoundaryPolicy {
                            client: SlotRef {
                                instance: 2,
                                target_slot: 2,
                            },
                            gateway: GrantRef {
                                grant: 102,
                                ..grant_ref()
                            },
                            candidates: &boundary_candidates,
                            limits: &boundary_limits,
                        },
                    ];
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &workspaces,
                            &users,
                            &instances,
                            &[],
                            &[boundaries[1], boundaries[0]],
                        )
                        .err(),
                        Some(ResourceError::BoundaryCoverage),
                    );
                    let result = NativeDeploymentBindings::check(
                        &capabilities,
                        &workspaces,
                        &users,
                        &instances,
                        &[
                            NativeAction {
                                name: "run",
                                instance: 0,
                            },
                            NativeAction {
                                name: "run",
                                instance: 2,
                            },
                            NativeAction {
                                name: "run",
                                instance: 1,
                            },
                        ],
                        &boundaries,
                    );
                    let bindings = result.unwrap();
                    assert_eq!(
                        bindings.workspaces()[0].isolation,
                        WorkspaceIsolation::VirtualMachine
                    );
                    assert_eq!(
                        bindings.workspaces()[1].isolation,
                        WorkspaceIsolation::TrustedSandbox
                    );
                    assert_eq!(bindings.actions()[0].instance, 0);
                    assert_eq!(bindings.actions()[1].instance, 2);
                    assert_eq!(bindings.actions()[2].instance, 1);

                    let mut swapped_sources = workspaces;
                    swapped_sources[0].assembler_deployment = "assembler-eight";
                    swapped_sources[1].assembler_deployment = "assembler-seven";
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &swapped_sources,
                            &users,
                            &instances,
                            bindings.actions(),
                            &boundaries,
                        )
                        .err(),
                        Some(ResourceError::Assembler),
                    );

                    // Input ordinals change; the names retain the same domain and exact target.
                    let order = [2usize, 0, 1];
                    let remap = |old: u16| {
                        order.iter().position(|&i| i == usize::from(old)).unwrap() as u16
                    };
                    let moved_inputs = order.map(|i| inputs[i]);
                    let moved_policies: Vec<_> = policies
                        .iter()
                        .map(|p| ProviderPolicy {
                            slot: SlotRef {
                                instance: remap(p.slot.instance),
                                ..p.slot
                            },
                            ..*p
                        })
                        .collect();
                    let moved_capabilities =
                        NativeCapabilityBindings::check(graph, &moved_inputs, &moved_policies)
                            .unwrap();
                    let moved_actions: Vec<_> = bindings
                        .actions()
                        .iter()
                        .map(|a| NativeAction {
                            instance: remap(a.instance),
                            ..*a
                        })
                        .collect();
                    let mut moved_boundaries: Vec<_> = boundaries
                        .iter()
                        .map(|boundary| BoundaryPolicy {
                            client: SlotRef {
                                instance: remap(boundary.client.instance),
                                ..boundary.client
                            },
                            ..*boundary
                        })
                        .collect();
                    moved_boundaries.sort_unstable_by_key(|boundary| boundary.client);
                    let moved = NativeDeploymentBindings::check(
                        &moved_capabilities,
                        &workspaces,
                        &users,
                        &order.map(|i| instances[i]),
                        &moved_actions,
                        &moved_boundaries,
                    )
                    .unwrap();
                    assert_eq!(
                        bindings.selection_projection(),
                        moved.selection_projection()
                    );
                    for root in 0..3u16 {
                        assert_eq!(
                            bindings.related_projection(root),
                            moved.related_projection(remap(root))
                        );
                    }
                    assert_eq!(
                        moved.correspondence(&bindings),
                        [0u16, 2, 1].map(|previous| NativeInstanceMatch {
                            previous,
                            current: remap(previous)
                        })
                    );
                    for (before, after) in bindings.actions().iter().zip(moved.actions()) {
                        assert_eq!(before.name, after.name);
                        let old = &capabilities.instances()[usize::from(before.instance)];
                        let new = &moved_capabilities.instances()[usize::from(after.instance)];
                        assert_eq!(old.initial().deployment(), new.initial().deployment());
                        assert_eq!(
                            old.initial().services().code().code_projection(),
                            new.initial().services().code().code_projection()
                        );
                        assert_eq!(old.initial().choices(), new.initial().choices());
                        assert_eq!(
                            bindings.instances()[usize::from(before.instance)],
                            moved.instances()[usize::from(after.instance)]
                        );
                    }

                    let mut unrelated_user = users;
                    unrelated_user[1].limits.cpu_time_ns += 1;
                    let changed = NativeDeploymentBindings::check(
                        &capabilities,
                        &workspaces,
                        &unrelated_user,
                        &instances,
                        bindings.actions(),
                        &boundaries,
                    )
                    .unwrap();
                    assert_ne!(
                        bindings.selection_projection(),
                        changed.selection_projection()
                    );
                    assert_eq!(
                        bindings.related_projection(0),
                        changed.related_projection(0)
                    );
                    assert_eq!(
                        bindings.related_projection(1),
                        changed.related_projection(1)
                    );
                    assert_ne!(
                        bindings.related_projection(2),
                        changed.related_projection(2)
                    );

                    let mut wrong_user = users;
                    wrong_user[1].user = 11;
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &workspaces,
                            &wrong_user,
                            &instances,
                            &[],
                            &boundaries,
                        )
                        .err(),
                        Some(ResourceError::Coverage)
                    );
                    let mut wrong_instance = instances;
                    wrong_instance[2].cpu_time_ns = 61;
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &workspaces,
                            &users,
                            &wrong_instance,
                            &[],
                            &boundaries,
                        )
                        .err(),
                        Some(ResourceError::Limits)
                    );

                    let mut wrong_parent = workspaces;
                    wrong_parent[0].limits.cpu_time_ns = 1;
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &wrong_parent,
                            &users,
                            &instances,
                            &[],
                            &boundaries,
                        )
                        .err(),
                        Some(ResourceError::Limits)
                    );
                    let unsorted = [workspaces[1], workspaces[0]];
                    assert_eq!(
                        NativeDeploymentBindings::check(
                            &capabilities,
                            &unsorted,
                            &users,
                            &instances,
                            &[],
                            &boundaries,
                        )
                        .err(),
                        Some(ResourceError::Coverage)
                    );
                },
            );
        }

        #[test]
        fn empty_native_selection_accepts_empty_policy_and_rejects_extra_rows() {
            let (root, provider, runtime, _) = fixtures(false);
            let (content, service) = edges();
            with_graph(&[&root, &provider, &runtime], &content, &service, |graph| {
                let capabilities = NativeCapabilityBindings::check(graph, &[], &[]).unwrap();
                let empty_binding =
                    NativeDeploymentBindings::check(&capabilities, &[], &[], &[], &[], &[])
                        .unwrap();
                assert_eq!(
                    empty_binding.related_projection(0),
                    Err(ResourceError::Reference)
                );
                let empty = empty_binding.selection_projection();
                assert!(empty_binding.correspondence(&empty_binding).is_empty());
                // Magic, u64-sized four-byte empty forest, five empty u32 tables.
                let mut expected = [0u8; 40];
                expected[..8].copy_from_slice(b"SOSNSEL2");
                expected[8] = 4;
                assert_eq!(empty, expected);
                let parsed =
                    packaging::native_deployment_bindings::NativeSelectionProjection::parse(
                        &expected,
                    )
                    .unwrap();
                parsed
                    .with_checked(graph, &[], |imported| {
                        assert_eq!(imported.selection_projection(), expected);
                        assert!(imported.actions().is_empty());
                    })
                    .unwrap();
                for offset in [8, 20, 24, 28, 32, 36] {
                    let mut oversized = expected;
                    oversized[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
                    assert!(
                        packaging::native_deployment_bindings::NativeSelectionProjection::parse(
                            &oversized,
                        )
                        .is_err()
                    );
                }
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[],
                        &[],
                        &[],
                        &[NativeAction {
                            name: "orphan",
                            instance: 0
                        }],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::ActionTarget)
                );
                assert_eq!(
                    NativeDeploymentBindings::check(
                        &capabilities,
                        &[WorkspacePolicy {
                            isolation: WorkspaceIsolation::VirtualMachine,
                            assembler_deployment: "assembler",
                            workspace: 7,
                            limits: resource_limits(1_000, 1)
                        }],
                        &[],
                        &[],
                        &[],
                        &[]
                    )
                    .err(),
                    Some(ResourceError::Coverage)
                );
            });
        }

        #[test]
        fn workspace_assembler_must_match_each_native_namespace() {
            with_inputs(|graph, inputs, policies| {
                let capabilities =
                    NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let limits = resource_limits(1_000, 5);
                let error = NativeDeploymentBindings::check(
                    &capabilities,
                    &[WorkspacePolicy {
                        workspace: 7,
                        isolation: WorkspaceIsolation::VirtualMachine,
                        assembler_deployment: "other-assembler",
                        limits,
                    }],
                    &[UserLimits {
                        workspace: 7,
                        user: 11,
                        limits,
                    }],
                    &vec![limits; capabilities.instances().len()],
                    &[],
                    &[],
                )
                .err()
                .unwrap();
                assert_eq!(error, ResourceError::Assembler);
            });
        }

        #[test]
        fn external_workspace_assembler_changes_projection_and_correspondence() {
            with_deployments_and_assemblers(
                None,
                [
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "provider",
                    },
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "other",
                    },
                ],
                ["assembler"; 3],
                |graph, inputs, policies| {
                    let previous =
                        NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                    let previous = checked_deployment_with_assembler(&previous, "assembler");
                    with_deployments_and_assemblers(
                        None,
                        [
                            Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "app",
                            },
                            Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "provider",
                            },
                            Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "other",
                            },
                        ],
                        ["external-assembler"; 3],
                        |graph, inputs, policies| {
                            let current =
                                NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                            let current =
                                checked_deployment_with_assembler(&current, "external-assembler");
                            assert_ne!(
                                current.selection_projection(),
                                previous.selection_projection()
                            );
                            assert_ne!(
                                current.related_projection(0).unwrap(),
                                previous.related_projection(0).unwrap()
                            );
                            assert!(current.correspondence(&previous).is_empty());
                        },
                    );
                },
            );
        }

        #[test]
        fn environment_selection_is_retained_without_changing_code_namespace_or_provider_policy() {
            with_environment_inputs(Some(&["A", "PATH", "Z"]), |graph, inputs, policies| {
                let original = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                for environment in [
                    EnvironmentPolicy::CallerView {
                        visible_keys: &["PATH"],
                        maximum_block_bytes: 4096,
                    },
                    EnvironmentPolicy::CallerView {
                        visible_keys: &["A", "PATH", "Z"],
                        maximum_block_bytes: 1024,
                    },
                ] {
                    let mut changed = inputs.to_vec();
                    changed[0].environment = environment;
                    let checked =
                        NativeCapabilityBindings::check(graph, &changed, policies).unwrap();
                    assert_ne!(selection(&original), selection(&checked));
                }
                let mut narrowed = inputs.to_vec();
                narrowed[0].environment = EnvironmentPolicy::CallerView {
                    visible_keys: &["PATH"],
                    maximum_block_bytes: 1024,
                };
                let checked = NativeCapabilityBindings::check(graph, &narrowed, policies).unwrap();
                assert_ne!(selection(&original), selection(&checked));
                assert_eq!(
                    checked.instances()[0].environment(),
                    narrowed[0].environment
                );
                assert_ne!(
                    checked.instances()[0].environment(),
                    original.instances()[0].environment()
                );
                assert_eq!(checked.providers(), original.providers());
                for (old, new) in original.instances().iter().zip(checked.instances()) {
                    assert_eq!(
                        old.initial().services().code().code_projection(),
                        new.initial().services().code().code_projection()
                    );
                    assert_eq!(
                        old.initial().namespace_projection(),
                        new.initial().namespace_projection()
                    );
                    assert_eq!(old.initial().choices(), new.initial().choices());
                }
                let reordered = [narrowed[2], narrowed[0], narrowed[1]];
                let provider_rows: Vec<_> = policies
                    .iter()
                    .map(|p| ProviderPolicy {
                        slot: SlotRef {
                            instance: 2,
                            ..p.slot
                        },
                        ..*p
                    })
                    .collect();
                let moved =
                    NativeCapabilityBindings::check(graph, &reordered, &provider_rows).unwrap();
                assert_eq!(selection(&checked), selection(&moved));
                assert_eq!(
                    moved.instances()[0].environment(),
                    checked.instances()[2].environment()
                );
                assert_eq!(
                    moved.instances()[1].environment(),
                    checked.instances()[0].environment()
                );
                assert_eq!(
                    moved.instances()[2].environment(),
                    EnvironmentPolicy::NoEnvironment
                );
            });
        }

        #[test]
        fn environment_mode_key_and_capacity_errors_reject_the_whole_joint_input() {
            use shared::environment_policy::Error as EnvError;
            with_environment_inputs(Some(&["PATH", "TERM"]), |graph, inputs, policies| {
                let bad = [
                    (EnvironmentPolicy::NoEnvironment, EnvError::Mode),
                    (
                        EnvironmentPolicy::CallerView {
                            visible_keys: &["HOME"],
                            maximum_block_bytes: 10,
                        },
                        EnvError::Keys,
                    ),
                    (
                        EnvironmentPolicy::CallerView {
                            visible_keys: &["TERM", "PATH"],
                            maximum_block_bytes: 10,
                        },
                        EnvError::Keys,
                    ),
                    (
                        EnvironmentPolicy::CallerView {
                            visible_keys: &["PATH"],
                            maximum_block_bytes: 0,
                        },
                        EnvError::Capacity,
                    ),
                ];
                for (environment, expected) in bad {
                    let mut altered = inputs.to_vec();
                    altered[2].environment = environment; // Fail after two otherwise valid instances.
                    assert!(
                        matches!(NativeCapabilityBindings::check(graph, &altered, policies),
                        Err(JointError::Environment(error)) if error == expected)
                    );
                }
                NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
            });
            with_inputs(|graph, inputs, policies| {
                let mut altered = inputs.to_vec();
                altered[0].environment = EnvironmentPolicy::CallerView {
                    visible_keys: &[],
                    maximum_block_bytes: 1,
                };
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &altered, policies),
                    Err(JointError::Environment(EnvError::Mode))
                ));
            });
        }

        #[test]
        fn empty_environment_allowlist_does_not_become_no_environment() {
            with_environment_inputs(Some(&[]), |graph, inputs, policies| {
                let checked = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                assert_eq!(
                    checked.instances()[0].environment(),
                    EnvironmentPolicy::CallerView {
                        visible_keys: &[],
                        maximum_block_bytes: 4096,
                    }
                );
                assert_eq!(
                    checked.instances()[0]
                        .initial()
                        .services()
                        .contract()
                        .environment(),
                    EnvironmentMode::Keys
                );
                assert_eq!(
                    checked.instances()[1].environment(),
                    EnvironmentPolicy::NoEnvironment
                );
            });
        }

        #[test]
        fn all_clients_share_one_provider_result_and_unreferenced_slots_keep_their_own_policy() {
            with_inputs(|graph, inputs, policies| {
                let joint = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                assert_eq!(joint.instances().len(), 3);
                assert_eq!(joint.providers().len(), 2);
                assert_eq!(joint.declaration_order(), [0, 2, 1]);
                let forest = joint.dependency_forest();
                assert_eq!(&forest.as_bytes()[..10], &[3, 0, 0, 0, 1, 0, 2, 0, 4, 0]);
                for (node, ordinal) in [(0, 0), (3, 1), (1, 2), (2, 3)] {
                    assert_eq!(forest.node_ordinal(node), Some(ordinal));
                }
                assert_eq!(forest.node_ordinal(u16::MAX), None);
                assert_eq!(
                    forest.as_bytes(),
                    graph.dependency_forest(&[0, 3, 1]).unwrap().as_bytes()
                );
                let shared = &joint.providers()[0];
                assert_eq!(shared.slot, policies[0].slot);
                assert_eq!(shared.provided_interface, 0);
                assert_eq!(
                    shared.clients,
                    [
                        SlotRef {
                            instance: 0,
                            target_slot: 2
                        },
                        SlotRef {
                            instance: 2,
                            target_slot: 2
                        },
                    ]
                );
                assert_eq!(shared.candidates, policies[0].candidates);
                assert_eq!(shared.limits, policies[0].limits);
                for rule in &shared.effective {
                    assert_eq!(rule.decision.maximum_call_ticks, 25);
                    assert_eq!(rule.decision.per_origin_outstanding_limit, 1);
                    assert_eq!(
                        rule.decision.per_origin_budget_limit,
                        Budget::new(10, 1, 0, 0)
                    );
                }
                assert!(joint.providers()[1].clients.is_empty());
                assert!(joint.providers()[1].effective.iter().all(|rule| rule
                    .decision
                    .maximum_call_ticks
                    == 35
                    && rule.decision.per_origin_outstanding_limit == 2));
                // Every client input is retained, not silently overwritten by the final policy.
                for (bound, input) in joint.instances().iter().zip(inputs) {
                    assert_eq!(bound.environment(), input.environment);
                    let initial = bound.initial();
                    assert_eq!(initial.deployment(), input.deployment);
                    assert_eq!(initial.choices(), input.choices);
                    assert_eq!(
                        initial.namespace_projection(),
                        input.namespace.namespace_projection()
                    );
                    assert_eq!(
                        initial.related_namespace_projection(),
                        input.namespace.related_projection()
                    );
                }
                assert_eq!(
                    joint.instances()[0].initial().services().slots()[0].effective[0]
                        .decision
                        .maximum_call_ticks,
                    50
                );
            });
        }

        #[test]
        fn every_provider_slot_requires_exact_canonical_policy_coverage() {
            with_inputs(|graph, inputs, policies| {
                for bad in [
                    vec![],
                    policies[..1].to_vec(),
                    vec![policies[1], policies[0]],
                    vec![policies[0], policies[0]],
                    vec![policies[0], policies[1], policies[1]],
                    vec![
                        ProviderPolicy {
                            slot: SlotRef {
                                instance: 0,
                                target_slot: 2,
                            },
                            ..policies[0]
                        },
                        policies[1],
                    ],
                ] {
                    assert!(matches!(
                        NativeCapabilityBindings::check(graph, inputs, &bad),
                        Err(JointError::Coverage)
                    ));
                }
                let bad = [
                    ProviderPolicy {
                        candidates: &[],
                        ..policies[0]
                    },
                    policies[1],
                ];
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, inputs, &bad),
                    Err(JointError::Policy(
                        shared::interface_policy::Error::Coverage
                    ))
                ));
                // Even the unreferenced receiving slot must pass full resource validation.
                let mut limits = policies[1].limits.to_vec();
                limits.last_mut().unwrap().maximum_call_ticks = 0;
                let bad = [
                    policies[0],
                    ProviderPolicy {
                        limits: &limits,
                        ..policies[1]
                    },
                ];
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, inputs, &bad),
                    Err(JointError::Policy(
                        shared::interface_policy::Error::Resources
                    ))
                ));
            });
        }

        #[test]
        fn missing_or_wrong_provider_instance_cannot_satisfy_a_client() {
            with_inputs(|graph, inputs, policies| {
                let missing = [inputs[0], inputs[2]];
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &missing, &[]),
                    Err(JointError::Provider)
                ));
                let mut wrong_variant = inputs.to_vec();
                wrong_variant[1].executable = 1; // Valid provider variant; the service selects 0.
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &wrong_variant, policies),
                    Err(JointError::Provider)
                ));
                let mut wrong_entry = inputs.to_vec();
                wrong_entry[1].entry = 1;
                wrong_entry[1].executable = 1;
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &wrong_entry, policies),
                    Err(JointError::Initial(
                        packaging::initial_capability_bindings::Error::Source
                    ))
                ));
            });
        }

        #[test]
        fn joint_input_rejects_ambiguous_selection_domain_and_namespace() {
            with_inputs(|graph, inputs, policies| {
                let mut duplicate = inputs.to_vec();
                duplicate.push(inputs[0]);
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &duplicate, policies),
                    Err(JointError::DuplicateInstance)
                ));
                let mut duplicate = inputs.to_vec();
                duplicate[1].deployment.key = "app";
                duplicate[1].deployment.realm = DeploymentRealm::User(12);
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &duplicate, policies),
                    Err(JointError::DuplicateDeployment)
                ));
                let mut wrong_namespace = inputs.to_vec();
                wrong_namespace[1].namespace = inputs[0].namespace;
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &wrong_namespace, policies),
                    Err(JointError::Initial(_))
                ));
                assert!(matches!(
                    NativeCapabilityBindings::check(
                        graph,
                        &vec![inputs[0]; MAX_INSTANCES + 1],
                        policies
                    ),
                    Err(JointError::Capacity)
                ));
                let empty = NativeCapabilityBindings::check(graph, &[], &[]).unwrap();
                assert!(empty.instances().is_empty() && empty.providers().is_empty());
                assert!(empty.declaration_order().is_empty());
                assert_eq!(empty.dependency_forest().as_bytes(), &[0, 0, 0, 0]);
                assert_eq!(empty.dependency_forest().node_ordinal(0), None);
            });
        }

        #[test]
        fn locally_valid_client_cannot_change_the_providers_cost() {
            with_inputs(|graph, inputs, policies| {
                let mut cost = inputs[2].policies[0].candidates.to_vec();
                cost.last_mut().unwrap().decision.operation_units = 2;
                let client = [ServiceSlotPolicy {
                    candidates: &cost,
                    ..inputs[2].policies[0]
                }];
                let mut altered = inputs.to_vec();
                altered[2].policies = &client;
                let input = altered[2];
                InitialCapabilityBindings::check(
                    graph,
                    input.root,
                    input.entry,
                    input.executable,
                    input.deployment,
                    input.namespace,
                    input.uses,
                    input.policies,
                    input.choices,
                )
                .unwrap();
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, &altered, policies),
                    Err(JointError::Policy(
                        shared::interface_policy::Error::Contract
                    ))
                ));
                let bad_provider = [
                    ProviderPolicy {
                        candidates: &cost,
                        ..policies[0]
                    },
                    policies[1],
                ];
                assert!(matches!(
                    NativeCapabilityBindings::check(graph, inputs, &bad_provider),
                    Err(JointError::Policy(
                        shared::interface_policy::Error::Contract
                    ))
                ));
            });
        }

        #[test]
        fn distinct_receiving_slots_remain_distinct_even_with_equal_rules() {
            with_inputs(|graph, inputs, policies| {
                let second = [ServiceSlotPolicy {
                    provider_slot: 9,
                    ..inputs[0].policies[0]
                }];
                let mut separate = inputs.to_vec();
                separate[2].policies = &second;
                let joint = NativeCapabilityBindings::check(graph, &separate, policies).unwrap();
                assert_eq!(
                    joint.providers()[0].effective,
                    joint.providers()[1].effective
                );
                assert_eq!(
                    joint.providers()[0].clients,
                    [SlotRef {
                        instance: 0,
                        target_slot: 2
                    }]
                );
                assert_eq!(
                    joint.providers()[1].clients,
                    [SlotRef {
                        instance: 2,
                        target_slot: 2
                    }]
                );
                assert_ne!(joint.providers()[0].slot, joint.providers()[1].slot);
            });
        }

        #[test]
        fn instance_row_order_only_renumbers_references_and_not_shared_policy() {
            with_inputs(|graph, inputs, policies| {
                let original = NativeCapabilityBindings::check(graph, inputs, policies).unwrap();
                let projection = selection(&original);
                for order in [
                    [0, 1, 2],
                    [0, 2, 1],
                    [1, 0, 2],
                    [1, 2, 0],
                    [2, 0, 1],
                    [2, 1, 0],
                ] {
                    let reordered = order.map(|i| inputs[i]);
                    let provider_index = order.iter().position(|&i| i == 1).unwrap() as u16;
                    let moved_policies: Vec<_> = policies
                        .iter()
                        .map(|p| ProviderPolicy {
                            slot: SlotRef {
                                instance: provider_index,
                                ..p.slot
                            },
                            ..*p
                        })
                        .collect();
                    let checked =
                        NativeCapabilityBindings::check(graph, &reordered, &moved_policies)
                            .unwrap();
                    assert_eq!(projection, selection(&checked));
                    assert_eq!(
                        checked_deployment(&checked).correspondence(&checked_deployment(&original)),
                        [0u16, 2, 1].map(|previous| NativeInstanceMatch {
                            previous,
                            current: order
                                .iter()
                                .position(|&i| i == usize::from(previous))
                                .unwrap() as u16,
                        })
                    );
                    for old in 0..3 {
                        let new = order.iter().position(|&i| i == old).unwrap() as u16;
                        assert_eq!(related(&original, old as u16), related(&checked, new));
                    }
                    assert_eq!(
                        original.dependency_forest().as_bytes(),
                        checked.dependency_forest().as_bytes()
                    );
                    let names: Vec<_> = checked
                        .declaration_order()
                        .into_iter()
                        .map(|i| {
                            checked.instances()[usize::from(i)]
                                .initial()
                                .deployment()
                                .key
                        })
                        .collect();
                    assert_eq!(names, ["app", "other", "provider"]);
                    for (before, after) in original.providers().iter().zip(checked.providers()) {
                        assert_eq!(before.effective, after.effective);
                        assert_eq!(before.candidates, after.candidates);
                        assert_eq!(before.limits, after.limits);
                        assert_eq!(before.provided_interface, after.provided_interface);
                        assert_eq!(before.slot.target_slot, after.slot.target_slot);
                        let mut old_clients: Vec<_> = before
                            .clients
                            .iter()
                            .map(|c| (inputs[c.instance as usize].deployment.key, c.target_slot))
                            .collect();
                        let mut new_clients: Vec<_> = after
                            .clients
                            .iter()
                            .map(|c| (reordered[c.instance as usize].deployment.key, c.target_slot))
                            .collect();
                        old_clients.sort();
                        new_clients.sort();
                        assert_eq!(old_clients, new_clients);
                    }
                    for (new, &old) in order.iter().enumerate() {
                        assert_eq!(
                            original.instances()[old].environment(),
                            checked.instances()[new].environment()
                        );
                        let before = original.instances()[old].initial();
                        let after = checked.instances()[new].initial();
                        assert_eq!(
                            before.services().code().code_projection(),
                            after.services().code().code_projection()
                        );
                        assert_eq!(before.choices(), after.choices());
                        assert_eq!(before.namespace_projection(), after.namespace_projection());
                    }
                }
            });
        }

        #[test]
        fn runtime_shared_use_and_provider_self_cycle_survive_all_node_permutations() {
            let (root, base_provider, runtime, interface) = fixtures(false);
            let required = service_req(&interface);
            let provider = declare_contract_slots(
                &base_provider,
                0x92,
                &[
                    Slot {
                        target_slot: 2,
                        kind: HandleType::Endpoint,
                        presence: Presence::Required,
                        purpose: Purpose::ServiceClient,
                        interface: Some(required),
                    },
                    Slot {
                        target_slot: 4,
                        kind: HandleType::Endpoint,
                        presence: Presence::Required,
                        purpose: Purpose::ServiceProvider,
                        interface: Some(required),
                    },
                    Slot {
                        target_slot: 9,
                        kind: HandleType::Endpoint,
                        presence: Presence::Required,
                        purpose: Purpose::ServiceProvider,
                        interface: Some(required),
                    },
                ],
            );
            let original = [&root, &provider, &runtime];
            let (candidates, limits) = rules(&interface);
            let client_policies = [ServiceSlotPolicy {
                target_slot: 2,
                provider_slot: 4,
                candidates: &candidates,
                limits: &limits,
            }];
            let provider_policies = [4, 9].map(|target_slot| ProviderPolicy {
                slot: SlotRef {
                    instance: 1,
                    target_slot,
                },
                candidates: &candidates,
                limits: &limits,
            });
            let choices = full_choices();
            let mut provider_choices = choices.to_vec();
            provider_choices.extend([4, 9].map(|target_slot| SlotChoice {
                target_slot,
                grant: Some(GrantChoice {
                    source: Source::ServiceProvider {
                        provided_interface: 0,
                    },
                    limits: grant_limits(shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE, 1),
                }),
            }));
            let mut baseline = None;
            for order in [
                [0, 1, 2],
                [0, 2, 1],
                [1, 0, 2],
                [1, 2, 0],
                [2, 0, 1],
                [2, 1, 0],
            ] {
                let packages = order.map(|i| original[i]);
                let mut remap = [0u16; 3];
                for (new, &old) in order.iter().enumerate() {
                    remap[old] = new as u16;
                }
                let mut content = [
                    runtime_edge(remap[0], remap[2]),
                    runtime_edge(remap[1], remap[2]),
                ];
                content.sort_by_key(|edge| (edge.consumer, edge.slot));
                let mut service = [
                    service_edge(remap[0], remap[1], [11, 0]),
                    service_edge(remap[2], remap[1], [11, 0]),
                ];
                service.sort_by_key(|edge| (edge.consumer, edge.interface_id));
                with_graph(&packages, &content, &service, |graph| {
                    let namespaces = [
                        namespace_at(graph, &packages, remap[0], "app"),
                        namespace_at(graph, &packages, remap[1], "provider"),
                    ];
                    let root_uses = uses(2);
                    let provider_uses = [root_uses[1]]; // Its RuntimeCode calls this provider itself.
                    let inputs = [
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: remap[0],
                            entry: 0,
                            executable: 0,
                            deployment: Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "app",
                            },
                            namespace: &namespaces[0],
                            uses: &root_uses,
                            policies: &client_policies,
                            choices: &choices,
                        },
                        InstanceInput {
                            environment: EnvironmentPolicy::NoEnvironment,
                            root: remap[1],
                            entry: 0,
                            executable: 0,
                            deployment: Deployment {
                                workspace: 7,
                                realm: DeploymentRealm::User(11),
                                key: "provider",
                            },
                            namespace: &namespaces[1],
                            uses: &provider_uses,
                            policies: &client_policies,
                            choices: &provider_choices,
                        },
                    ];
                    let joint = NativeCapabilityBindings::check(graph, &inputs, &provider_policies)
                        .unwrap();
                    assert_eq!(joint.instances()[0].initial().services().uses().len(), 2);
                    assert_eq!(
                        joint.providers()[0].clients,
                        [
                            SlotRef {
                                instance: 0,
                                target_slot: 2
                            },
                            SlotRef {
                                instance: 1,
                                target_slot: 2
                            }
                        ]
                    );
                    let snapshot = (
                        related(&joint, 0),
                        related(&joint, 1),
                        selection(&joint),
                        joint.dependency_forest().as_bytes().to_vec(),
                        joint.providers()[0].effective.clone(),
                        joint.providers()[0].clients.clone(),
                        joint
                            .instances()
                            .iter()
                            .map(|bound| {
                                let i = bound.initial();
                                (
                                    i.services().code().code_projection(),
                                    i.namespace_projection().to_vec(),
                                    i.related_namespace_projection().to_vec(),
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    if let Some(before) = &baseline {
                        assert_eq!(before, &snapshot);
                    } else {
                        baseline = Some(snapshot);
                    }
                });
            }
        }
    }
    use super::*;
    use packaging::external_views::ExternalViews;
    use packaging::initial_capability_bindings::{
        Deployment, DeploymentRealm, GrantChoice, GrantLimits, GrantObject, GrantRef,
        InitialCapabilityBindings, SlotChoice, Source,
    };
    use packaging::namespace_bindings::{
        ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, TmpPolicy,
    };
    use packaging::native_deployment_bindings::{
        Error as ResourceError, NativeAction, NativeDeploymentBindings, NativeInstanceMatch,
        UserLimits, WorkspaceIsolation, WorkspacePolicy, MAX_ACTIONS,
    };
    use packaging::native_service_bindings::{
        Error as BindError, NativeServiceBindings, ServiceSlotPolicy, ServiceUseBinding,
    };
    use packaging::state_bindings::{self, StateBindings};
    use shared::entry_contract::{
        self as ec, EntryContract, EnvironmentMode, Input, Presence, Purpose, Slot,
    };
    use shared::interface_policy::OperationResourceLimits;
    use shared::invocation_policy::{
        InvocationBudgetProfile as Budget, InvocationPolicyDecisionProfile,
        InvocationPolicyRuleProfile as Rule,
    };
    use shared::kernel_abi::HandleType;
    use shared::resource_policy::ResourceLimits;
    use shared::startup_abi::EntryContractId;

    fn rebuild(
        source: &Fixture,
        raw: Vec<Vec<u8>>,
        execs: &[manifest::Executable],
        entries: &[manifest::Entry<'_>],
        service: &PackageServiceRequirements<'_>,
    ) -> Fixture {
        let base = PackageManifest::parse(&source.manifest).unwrap();
        let objects: Vec<_> = raw
            .iter()
            .enumerate()
            .map(|(i, b)| Object {
                byte_length: b.len() as u64,
                hash: manifest::object_hash(b),
                ..base.object(i).unwrap()
            })
            .collect();
        let exports: Vec<_> = (0..base.counts()[3])
            .map(|i| base.export(i).unwrap())
            .collect();
        let interfaces: Vec<_> = (0..base.counts()[4])
            .map(|i| base.interface(i).unwrap())
            .collect();
        let states: Vec<_> = (0..base.counts()[5])
            .map(|i| base.state(i).unwrap())
            .collect();
        let aliases: Vec<_> = (0..base.counts()[6])
            .map(|i| base.alias(i).unwrap())
            .collect();
        Fixture::synthetic(
            ManifestInput {
                package_id: base.package_id(),
                version: base.version(),
                objects: &objects,
                executables: execs,
                entries,
                exports: &exports,
                interfaces: &interfaces,
                states: &states,
                aliases: &aliases,
                content: base.content(),
                services: service,
            },
            raw,
        )
    }
    fn declare_slots(
        source: &Fixture,
        id: u8,
        purpose: Purpose,
        slots: &[(u32, ServiceRequirement)],
    ) -> Fixture {
        let declared: Vec<_> = slots
            .iter()
            .map(|&(target_slot, requirement)| Slot {
                target_slot,
                kind: HandleType::Endpoint,
                purpose,
                presence: Presence::Required,
                interface: Some(requirement),
            })
            .collect();
        declare_contract_slots(source, id, &declared)
    }
    fn declare_contract_slots(source: &Fixture, id: u8, slots: &[Slot]) -> Fixture {
        declare_startup_contract(source, id, slots, EnvironmentMode::NoEnvironment, &[])
    }

    fn declare_startup_contract(
        source: &Fixture,
        id: u8,
        slots: &[Slot],
        environment: EnvironmentMode,
        environment_keys: &[&str],
    ) -> Fixture {
        let base = PackageManifest::parse(&source.manifest).unwrap();
        let entry = base.entry(0).unwrap();
        let previous =
            EntryContract::parse(&source.objects[entry.contract_object as usize]).unwrap();
        let mut declared = vec![previous.slot(0).unwrap(), previous.slot(1).unwrap()];
        declared.extend_from_slice(slots);
        let mut description = vec![0; ec::MAX_BYTES];
        let n = ec::encode(
            &Input {
                id: EntryContractId::new([id; 16]).unwrap(),
                environment,
                slots: &declared,
                environment_keys,
            },
            &mut description,
        )
        .unwrap();
        description.truncate(n);
        let mut raw = source.objects.clone();
        raw[entry.contract_object as usize] = description;
        let mut entries: Vec<_> = (0..base.counts()[2])
            .map(|i| base.entry(i).unwrap())
            .collect();
        for e in &mut entries {
            assert_eq!(e.contract_object, entry.contract_object);
            e.contract = [id; 16];
        }
        let mut execs: Vec<_> = (0..base.counts()[1])
            .map(|i| base.executable(i).unwrap())
            .collect();
        for exec in &mut execs {
            if exec.roles & manifest::ROLE_ENTRY != 0 {
                exec.entry_contract = [id; 16];
                let bytes = &mut raw[exec.object as usize];
                let (at, n) = note_desc(bytes, native_notes::NT_SOS_ABI);
                let mut abi = AbiNote::parse(&bytes[at..at + n]).unwrap();
                abi.entry_contract = [id; 16];
                abi.encode(&mut bytes[at..at + n]).unwrap();
            }
        }
        rebuild(source, raw, &execs, &entries, base.services())
    }
    fn declare_clients(source: &Fixture, id: u8, slots: &[(u32, ServiceRequirement)]) -> Fixture {
        declare_slots(source, id, Purpose::ServiceClient, slots)
    }
    fn append_contract_slots(source: &Fixture, id: u8, slots: &[Slot]) -> Fixture {
        let manifest = PackageManifest::parse(&source.manifest).unwrap();
        let entry = manifest.entry(0).unwrap();
        let contract =
            EntryContract::parse(&source.objects[entry.contract_object as usize]).unwrap();
        let mut extra: Vec<_> = (2..contract.slot_count())
            .map(|i| contract.slot(i).unwrap())
            .collect();
        extra.extend_from_slice(slots);
        declare_contract_slots(source, id, &extra)
    }
    fn runtime_with_service(required: ServiceRequirement) -> Fixture {
        let source = Fixture::provider();
        let base = PackageManifest::parse(&source.manifest).unwrap();
        let mut sr = vec![0; services::MAX_BYTES];
        let n = services::encode(&[required], &mut sr).unwrap();
        let service = PackageServiceRequirements::parse(&sr[..n]).unwrap();
        let mut exec = base.executable(0).unwrap();
        exec.service_requirements = 1;
        let mut raw = source.objects.clone();
        let (at, n) = note_desc(&raw[1], native_notes::NT_SOS_ABI);
        let mut abi = AbiNote::parse(&raw[1][at..at + n]).unwrap();
        abi.service_requirements_digest = native_notes::service_requirements_digest(&service);
        abi.encode(&mut raw[1][at..at + n]).unwrap();
        rebuild(&source, raw, &[exec], &[], &service)
    }
    fn provider_with_slots(
        interface: &[u8],
        purpose: Purpose,
        slots: &[(u32, ServiceRequirement)],
    ) -> Fixture {
        let source = service_node([11; 32], interface, &[], true);
        let source = declare_slots(&source, 0x92, purpose, slots);
        let base = PackageManifest::parse(&source.manifest).unwrap();
        let entries = [
            manifest::Entry {
                variants: 3,
                ..base.entry(0).unwrap()
            },
            base.entry(1).unwrap(),
        ];
        rebuild(
            &source,
            source.objects.clone(),
            &[base.executable(0).unwrap(), base.executable(1).unwrap()],
            &entries,
            base.services(),
        )
    }
    fn provider_slot_only_on_other_entry(
        interface: &[u8],
        required: ServiceRequirement,
        provided_entry: u32,
    ) -> Fixture {
        let source = service_node([11; 32], interface, &[], true);
        let declared = declare_slots(&source, 0x92, Purpose::ServiceProvider, &[(4, required)]);
        let base = PackageManifest::parse(&declared.manifest).unwrap();
        let selected = base.entry(0).unwrap();
        let contract =
            EntryContract::parse(&declared.objects[selected.contract_object as usize]).unwrap();
        let mut missing = vec![0; ec::MAX_BYTES];
        let n = ec::encode(
            &Input {
                id: EntryContractId::new([0x93; 16]).unwrap(),
                environment: EnvironmentMode::NoEnvironment,
                slots: &[contract.slot(0).unwrap(), contract.slot(1).unwrap()],
                environment_keys: &[],
            },
            &mut missing,
        )
        .unwrap();
        missing.truncate(n);
        let mut raw = declared.objects.clone();
        let missing_object = raw.len();
        raw.push(missing);
        let mut executables: Vec<_> = (0..base.counts()[1])
            .map(|i| base.executable(i).unwrap())
            .collect();
        executables[0].entry_contract = [0x93; 16];
        let bytes = &mut raw[executables[0].object as usize];
        let (at, n) = note_desc(bytes, native_notes::NT_SOS_ABI);
        let mut abi = AbiNote::parse(&bytes[at..at + n]).unwrap();
        abi.entry_contract = [0x93; 16];
        abi.encode(&mut bytes[at..at + n]).unwrap();
        let mut objects: Vec<_> = (0..base.counts()[0])
            .map(|i| Object {
                byte_length: raw[i].len() as u64,
                hash: manifest::object_hash(&raw[i]),
                ..base.object(i).unwrap()
            })
            .collect();
        objects.push(Object {
            path: "zzz-entry-missing-provider-slot",
            kind: ObjectKind::Metadata,
            byte_length: raw[missing_object].len() as u64,
            hash: manifest::object_hash(&raw[missing_object]),
        });
        let mut entries: Vec<_> = (0..base.counts()[2])
            .map(|i| base.entry(i).unwrap())
            .collect();
        entries[0].contract_object = missing_object as u32;
        entries[0].contract = [0x93; 16];
        let exports: Vec<_> = (0..base.counts()[3])
            .map(|i| base.export(i).unwrap())
            .collect();
        let mut interfaces: Vec<_> = (0..base.counts()[4])
            .map(|i| base.interface(i).unwrap())
            .collect();
        interfaces[0].entry = provided_entry;
        let states: Vec<_> = (0..base.counts()[5])
            .map(|i| base.state(i).unwrap())
            .collect();
        let aliases: Vec<_> = (0..base.counts()[6])
            .map(|i| base.alias(i).unwrap())
            .collect();
        Fixture::synthetic(
            ManifestInput {
                package_id: base.package_id(),
                version: base.version(),
                objects: &objects,
                executables: &executables,
                entries: &entries,
                exports: &exports,
                interfaces: &interfaces,
                states: &states,
                aliases: &aliases,
                content: base.content(),
                services: base.services(),
            },
            raw,
        )
    }
    fn fixtures(two_slots: bool) -> (Fixture, Fixture, Fixture, Vec<u8>) {
        let interface = interface_contract([11, 0], 1, false);
        let required = service_req(&interface);
        let source = selected_service_node(
            [10; 32],
            &interface_contract([10, 0], 1, false),
            &[required],
        );
        let slots = if two_slots {
            vec![(2, required), (3, required)]
        } else {
            vec![(2, required)]
        };
        let root = declare_clients(&source, 0x91, &slots);
        let provider = provider_with_slots(
            &interface,
            Purpose::ServiceProvider,
            &[(4, required), (9, required)],
        );
        (root, provider, runtime_with_service(required), interface)
    }
    fn rules(raw: &[u8]) -> (Vec<Rule>, Vec<OperationResourceLimits>) {
        let contract = InterfaceContract::parse(raw).unwrap();
        let candidates: Vec<_> = (0..contract.operation_count())
            .map(|i| {
                let op = contract.operation(i).unwrap();
                Rule {
                    ordinary_phase: 0,
                    operation: op.operation,
                    mode: op.semantics.kernel_mode(),
                    call_kind: op.call_kind,
                    minimum_inline_words: op.request_inline[0],
                    maximum_inline_words: op.request_inline[1],
                    minimum_descriptor_words: op.request_descriptor[0],
                    maximum_descriptor_words: op.request_descriptor[1],
                    attachment_count: op.request_attachment_count,
                    attachments: op.request_attachments,
                    decision: InvocationPolicyDecisionProfile {
                        operation_units: 1,
                        maximum_call_ticks: 100,
                        reservation: Budget::new(10, 1, 0, 0),
                        per_origin_outstanding_limit: 4,
                        per_origin_budget_limit: Budget::new(40, 4, 0, 0),
                        maximum_delegation_depth: 0,
                        bulk_terminal_disposition: op.bulk_terminal,
                    },
                }
            })
            .collect();
        let limits = candidates
            .iter()
            .map(|r| OperationResourceLimits {
                operation: r.operation,
                mode: r.mode,
                call_kind: r.call_kind,
                maximum_call_ticks: 50,
                maximum_reservation: r.decision.reservation,
                per_origin_outstanding_limit: 2,
                per_origin_budget_limit: Budget::new(20, 2, 0, 0),
                maximum_delegation_depth: 0,
            })
            .collect();
        (candidates, limits)
    }
    fn with_graph(
        packages: &[&Fixture],
        content: &[ContentBinding],
        service: &[ServiceBinding],
        run: impl FnOnce(&DependencyBindings<'_>),
    ) {
        let objects: Vec<Vec<&[u8]>> = packages
            .iter()
            .map(|p| p.objects.iter().map(Vec::as_slice).collect())
            .collect();
        let inputs: Vec<_> = packages
            .iter()
            .zip(&objects)
            .map(|(p, objects)| PackageInput {
                manifest: &p.manifest,
                objects,
                provenance: &p.provenance,
            })
            .collect();
        let graph = DependencyBindings::check(&inputs, content, service, 1, &keys()).unwrap();
        run(&graph);
    }
    fn uses(second_slot: u32) -> [ServiceUseBinding; 2] {
        [
            ServiceUseBinding {
                member: 0,
                interface_id: [11, 0],
                target_slot: 2,
            },
            ServiceUseBinding {
                member: 1,
                interface_id: [11, 0],
                target_slot: second_slot,
            },
        ]
    }
    fn edges() -> ([ContentBinding; 2], [ServiceBinding; 2]) {
        (
            [runtime_edge(0, 2), runtime_edge(1, 2)],
            [service_edge(0, 1, [11, 0]), service_edge(2, 1, [11, 0])],
        )
    }

    fn namespace_for<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
    ) -> NamespaceBindings<'a> {
        namespace_at(graph, packages, 0, "app")
    }

    fn namespace_at<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
        node: u16,
        deployment: &'a str,
    ) -> NamespaceBindings<'a> {
        namespace_in(
            graph,
            packages,
            node,
            Deployment {
                workspace: 7,
                realm: DeploymentRealm::User(11),
                key: deployment,
            },
        )
    }

    fn namespace_in<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
        node: u16,
        deployment: Deployment<'a>,
    ) -> NamespaceBindings<'a> {
        namespace_with_tmp(
            graph,
            packages,
            node,
            deployment,
            TmpPolicy {
                max_bytes: 0,
                max_entries: 0,
            },
        )
    }

    fn namespace_with_tmp<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
        node: u16,
        deployment: Deployment<'a>,
        tmp: TmpPolicy,
    ) -> NamespaceBindings<'a> {
        namespace_with_assembler(graph, packages, node, deployment, tmp, "assembler")
    }

    fn namespace_with_assembler<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
        node: u16,
        deployment: Deployment<'a>,
        tmp: TmpPolicy,
        assembler_deployment: &'a str,
    ) -> NamespaceBindings<'a> {
        let objects: Vec<Vec<&[u8]>> = packages
            .iter()
            .map(|p| p.objects.iter().map(Vec::as_slice).collect())
            .collect();
        let inputs: Vec<_> = packages
            .iter()
            .zip(&objects)
            .map(|(p, objects)| state_bindings::PackageInput {
                manifest: &p.manifest,
                objects,
                workspace: deployment.workspace,
                user: Some(deployment.realm.user().expect("fixture uses User realm")),
            })
            .collect();
        let states = StateBindings::check(&inputs, &[]).unwrap();
        let views = ExternalViews::check(&[]).unwrap();
        NamespaceBindings::check(
            graph,
            &states,
            &views,
            NamespaceInput {
                node,
                workspace: deployment.workspace,
                user: Some(deployment.realm.user().expect("fixture uses User realm")),
                deployment: deployment.key,
                actions: ActionView {
                    assembler_deployment,
                    visibility: ActionVisibility::AllAuthorized,
                },
                tmp,
                aliases: &[],
                data: &[],
                mounts: &[],
            },
        )
        .unwrap()
    }

    fn grant_limits(rights: u64, operation_budget: u64) -> GrantLimits {
        GrantLimits {
            rights,
            operation_budget,
            max_lease_ticks: 1,
            delegation_depth: 0,
        }
    }

    fn grant_ref() -> GrantRef<'static> {
        GrantRef {
            workspace: 7,
            deployment: "source",
            grant: 1,
        }
    }

    fn initial_check<'a>(
        graph: &DependencyBindings<'a>,
        packages: &[&'a Fixture],
        choices: &[SlotChoice<'a>],
    ) -> Result<InitialCapabilityBindings<'a>, packaging::initial_capability_bindings::Error> {
        let namespace = namespace_for(graph, packages);
        let (candidates, limits) = rules(&interface_contract([11, 0], 1, false));
        let uses = uses(2);
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        InitialCapabilityBindings::check(
            graph,
            0,
            0,
            0,
            Deployment {
                workspace: 7,
                realm: DeploymentRealm::User(11),
                key: "app",
            },
            &namespace,
            &uses,
            &policies,
            choices,
        )
    }

    fn full_choices<'a>() -> [SlotChoice<'a>; 3] {
        [
            SlotChoice {
                target_slot: 0,
                grant: Some(GrantChoice {
                    source: Source::ProcessSelf,
                    limits: grant_limits(
                        shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                        1,
                    ),
                }),
            },
            SlotChoice {
                target_slot: 1,
                grant: Some(GrantChoice {
                    source: Source::Namespace,
                    limits: grant_limits(0, 0),
                }),
            },
            SlotChoice {
                target_slot: 2,
                grant: Some(GrantChoice {
                    source: Source::ServiceClient { grant: grant_ref() },
                    limits: grant_limits(
                        shared::kernel_abi::ENDPOINT_RIGHT_INVOKE
                            | shared::kernel_abi::ENDPOINT_RIGHT_SEND,
                        10,
                    ),
                }),
            },
        ]
    }

    #[test]
    fn initial_capability_bindings_retain_complete_core_service_and_namespace_inputs() {
        let (root, provider, runtime, _) = fixtures(false);
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            let choices = full_choices();
            let checked = initial_check(graph, &[&root, &provider, &runtime], &choices).unwrap();
            assert_eq!(checked.choices(), &choices);
            assert_eq!(
                checked.deployment(),
                Deployment {
                    workspace: 7,
                    realm: DeploymentRealm::User(11),
                    key: "app"
                }
            );
            assert!(!checked.namespace_projection().is_empty());
            assert!(!checked.related_namespace_projection().is_empty());
            assert_eq!(checked.services().slots().len(), 1);
            assert_eq!(checked.services().slots()[0].provider.target_slot, 4);
        });
    }

    #[test]
    fn initial_capability_bindings_require_exact_coverage_and_required_presence() {
        let (root, provider, runtime, _) = fixtures(false);
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            let choices = full_choices();
            for bad in [
                vec![choices[0], choices[1]],
                vec![choices[0], choices[1], choices[2], choices[2]],
            ] {
                assert_eq!(
                    initial_check(graph, &[&root, &provider, &runtime], &bad).err(),
                    Some(packaging::initial_capability_bindings::Error::Coverage)
                );
            }
            let reordered = vec![choices[0], choices[2], choices[1]];
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &reordered).err(),
                Some(packaging::initial_capability_bindings::Error::Slot)
            );
            let mut missing = choices;
            missing[0].grant = None;
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &missing).err(),
                Some(packaging::initial_capability_bindings::Error::Coverage)
            );

            let optional = append_contract_slots(
                &root,
                0x94,
                &[Slot {
                    target_slot: 3,
                    kind: HandleType::ByteSource,
                    purpose: Purpose::StandardInput,
                    presence: Presence::Optional,
                    interface: None,
                }],
            );
            with_graph(&[&optional, &provider, &runtime], &c, &s, |graph| {
                let mut disabled = full_choices().to_vec();
                disabled.push(SlotChoice {
                    target_slot: 3,
                    grant: None,
                });
                assert!(initial_check(graph, &[&optional, &provider, &runtime], &disabled).is_ok());
            });
        });
    }

    #[test]
    fn initial_capability_bindings_reject_domain_namespace_and_source_mismatches() {
        let (root, provider, runtime, _) = fixtures(false);
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            let choices = full_choices();
            let namespace = namespace_for(graph, &[&root, &provider, &runtime]);
            let (candidates, limits) = rules(&interface_contract([11, 0], 1, false));
            let uses = uses(2);
            let policies = [ServiceSlotPolicy {
                target_slot: 2,
                provider_slot: 4,
                candidates: &candidates,
                limits: &limits,
            }];
            for deployment in [
                Deployment {
                    workspace: 0,
                    realm: DeploymentRealm::User(11),
                    key: "app",
                },
                Deployment {
                    workspace: 7,
                    realm: DeploymentRealm::User(0),
                    key: "app",
                },
                Deployment {
                    workspace: 7,
                    realm: DeploymentRealm::User(11),
                    key: "bad key",
                },
            ] {
                assert!(matches!(
                    InitialCapabilityBindings::check(
                        graph, 0, 0, 0, deployment, &namespace, &uses, &policies, &choices
                    ),
                    Err(packaging::initial_capability_bindings::Error::Domain)
                        | Err(packaging::initial_capability_bindings::Error::Namespace(_))
                ));
            }
            for (index, source) in [
                Source::Namespace,
                Source::Caller {
                    mode: shared::kernel_abi::TransferMode::Move,
                },
                Source::NamedGrant {
                    grant: grant_ref(),
                    object: GrantObject {
                        object: 1,
                        kind: HandleType::Endpoint,
                        interface: None,
                    },
                    mode: shared::kernel_abi::TransferMode::Move,
                },
            ]
            .into_iter()
            .enumerate()
            {
                let mut bad = choices;
                bad[index].grant.as_mut().unwrap().source = source;
                assert_eq!(
                    initial_check(graph, &[&root, &provider, &runtime], &bad).err(),
                    Some(packaging::initial_capability_bindings::Error::Source)
                );
            }
        });
    }

    #[test]
    fn initial_capability_bindings_check_named_grant_types_refs_and_transfer_modes() {
        let (root, provider, runtime, interface) = fixtures(false);
        let req = service_req(&interface);
        let extra = [
            Slot {
                target_slot: 3,
                kind: HandleType::ByteSource,
                purpose: Purpose::StandardInput,
                presence: Presence::Required,
                interface: None,
            },
            Slot {
                target_slot: 4,
                kind: HandleType::Endpoint,
                purpose: Purpose::EntrySpecific,
                presence: Presence::Required,
                interface: Some(req),
            },
            Slot {
                target_slot: 5,
                kind: HandleType::StartPermit,
                purpose: Purpose::EntrySpecific,
                presence: Presence::Required,
                interface: None,
            },
        ];
        let root = append_contract_slots(&root, 0x95, &extra);
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            let mut choices = full_choices().to_vec();
            choices.extend([
                SlotChoice {
                    target_slot: 3,
                    grant: Some(GrantChoice {
                        source: Source::NamedGrant {
                            grant: grant_ref(),
                            object: GrantObject {
                                object: 10,
                                kind: HandleType::ByteSource,
                                interface: None,
                            },
                            mode: shared::kernel_abi::TransferMode::Delegate,
                        },
                        limits: grant_limits(0, 0),
                    }),
                },
                SlotChoice {
                    target_slot: 4,
                    grant: Some(GrantChoice {
                        source: Source::NamedGrant {
                            grant: grant_ref(),
                            object: GrantObject {
                                object: 11,
                                kind: HandleType::Endpoint,
                                interface: Some(req),
                            },
                            mode: shared::kernel_abi::TransferMode::Move,
                        },
                        limits: grant_limits(0, 0),
                    }),
                },
                SlotChoice {
                    target_slot: 5,
                    grant: Some(GrantChoice {
                        source: Source::Caller {
                            mode: shared::kernel_abi::TransferMode::Move,
                        },
                        limits: grant_limits(0, 0),
                    }),
                },
            ]);
            assert!(initial_check(graph, &[&root, &provider, &runtime], &choices).is_ok());

            let mut wrong_kind = choices.clone();
            if let Source::NamedGrant { object, .. } =
                &mut wrong_kind[3].grant.as_mut().unwrap().source
            {
                object.kind = HandleType::File;
            }
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &wrong_kind).err(),
                Some(packaging::initial_capability_bindings::Error::Source)
            );
            let mut wrong_interface = choices.clone();
            if let Source::NamedGrant { object, .. } =
                &mut wrong_interface[4].grant.as_mut().unwrap().source
            {
                object.interface = None;
            }
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &wrong_interface).err(),
                Some(packaging::initial_capability_bindings::Error::Interface)
            );
            for grant in [
                GrantRef {
                    workspace: 0,
                    ..grant_ref()
                },
                GrantRef {
                    grant: 0,
                    ..grant_ref()
                },
                GrantRef {
                    deployment: "",
                    ..grant_ref()
                },
            ] {
                let mut bad = choices.clone();
                if let Source::NamedGrant {
                    grant: selected, ..
                } = &mut bad[3].grant.as_mut().unwrap().source
                {
                    *selected = grant;
                }
                assert_eq!(
                    initial_check(graph, &[&root, &provider, &runtime], &bad).err(),
                    Some(packaging::initial_capability_bindings::Error::Source)
                );
            }
            let mut named_start = choices.clone();
            named_start[5].grant.as_mut().unwrap().source = Source::NamedGrant {
                grant: grant_ref(),
                object: GrantObject {
                    object: 10,
                    kind: HandleType::StartPermit,
                    interface: None,
                },
                mode: shared::kernel_abi::TransferMode::Move,
            };
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &named_start).err(),
                Some(packaging::initial_capability_bindings::Error::Transfer)
            );
            let mut delegate_start = choices;
            delegate_start[5].grant.as_mut().unwrap().source = Source::Caller {
                mode: shared::kernel_abi::TransferMode::Delegate,
            };
            assert_eq!(
                initial_check(graph, &[&root, &provider, &runtime], &delegate_start).err(),
                Some(packaging::initial_capability_bindings::Error::Transfer)
            );
        });
    }

    #[test]
    fn initial_capability_limits_preserve_cap_transfer_and_rpc_depth_as_separate_domains() {
        use packaging::initial_capability_bindings::Error as E;
        use shared::kernel_abi::*;
        let (root, provider, runtime, interface) = fixtures(false);
        let (c, s) = edges();
        let packages = [&root, &provider, &runtime];
        with_graph(&packages, &c, &s, |graph| {
            let choices = full_choices();
            for index in 0..3 {
                let mut bad = choices;
                bad[index].grant.as_mut().unwrap().limits.max_lease_ticks = 0;
                assert_ne!(bad, choices);
                assert_eq!(initial_check(graph, &packages, &bad).err(), Some(E::Limits));
            }
            for (rights, budget, depth) in [(0, 1, 0), (2, 1, 0), (3, 1, 0), (1, 0, 0), (1, 1, 1)] {
                let mut bad = choices;
                bad[0].grant.as_mut().unwrap().limits = GrantLimits {
                    rights,
                    operation_budget: budget,
                    delegation_depth: depth,
                    ..choices[0].grant.unwrap().limits
                };
                assert_ne!(bad, choices);
                assert_eq!(initial_check(graph, &packages, &bad).err(), Some(E::Limits));
            }
            for rights in [
                0,
                ENDPOINT_RIGHT_RECEIVE,
                ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_RECEIVE,
                u64::MAX,
            ] {
                let mut bad = choices;
                bad[2].grant.as_mut().unwrap().limits.rights = rights;
                assert_eq!(initial_check(graph, &packages, &bad).err(), Some(E::Limits));
            }
            let mut transfer = choices;
            transfer[2].grant.as_mut().unwrap().limits.delegation_depth = 3;
            let bound = initial_check(graph, &packages, &transfer).unwrap();
            assert!(bound.services().slots()[0]
                .effective
                .iter()
                .all(|r| r.decision.maximum_delegation_depth == 0));
            assert_eq!(bound.choices()[2].grant.unwrap().limits.delegation_depth, 3);
            let namespace = namespace_for(graph, &packages);
            let (mut candidates, limits) = rules(&interface);
            candidates[0].decision.operation_units = 11;
            let policies = [ServiceSlotPolicy {
                target_slot: 2,
                provider_slot: 4,
                candidates: &candidates,
                limits: &limits,
            }];
            assert!(NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).is_ok());
            assert_eq!(
                InitialCapabilityBindings::check(
                    graph,
                    0,
                    0,
                    0,
                    bound.deployment(),
                    &namespace,
                    &uses(2),
                    &policies,
                    &choices
                )
                .err(),
                Some(E::Limits)
            );
            for grant in [
                GrantRef {
                    workspace: 0,
                    ..grant_ref()
                },
                GrantRef {
                    grant: 0,
                    ..grant_ref()
                },
                GrantRef {
                    deployment: "",
                    ..grant_ref()
                },
            ] {
                let mut bad = choices;
                bad[2].grant.as_mut().unwrap().source = Source::ServiceClient { grant };
                assert_eq!(initial_check(graph, &packages, &bad).err(), Some(E::Source));
            }
            assert_eq!(choices, full_choices());
        });
    }

    #[test]
    fn initial_capability_transfer_rejects_borrow_and_boot_only_handles() {
        use packaging::initial_capability_bindings::Error as E;
        use shared::kernel_abi::TransferMode::*;
        let (source, provider, runtime, _) = fixtures(false);
        let (c, s) = edges();
        for kind in [
            HandleType::File,
            HandleType::StartPermit,
            HandleType::BootMemoryHandoff,
            HandleType::MemoryControl,
            HandleType::AuditStream,
        ] {
            let root = append_contract_slots(
                &source,
                0x96,
                &[Slot {
                    target_slot: 3,
                    kind,
                    purpose: Purpose::EntrySpecific,
                    presence: Presence::Required,
                    interface: None,
                }],
            );
            let packages = [&root, &provider, &runtime];
            with_graph(&packages, &c, &s, |graph| {
                for mode in [Move, Delegate, Borrow, DelegateExact] {
                    let mut choices = full_choices().to_vec();
                    choices.push(SlotChoice {
                        target_slot: 3,
                        grant: Some(GrantChoice {
                            source: Source::Caller { mode },
                            limits: grant_limits(0, 0),
                        }),
                    });
                    let expected = match kind {
                        HandleType::File => matches!(mode, Move | Delegate),
                        HandleType::StartPermit => mode == Move,
                        _ => false,
                    };
                    let result = initial_check(graph, &packages, &choices);
                    if expected {
                        assert!(result.is_ok());
                    } else {
                        assert_eq!(result.err(), Some(E::Transfer));
                    }
                    choices[3].grant.as_mut().unwrap().source = Source::NamedGrant {
                        grant: grant_ref(),
                        object: GrantObject {
                            object: 1,
                            kind,
                            interface: None,
                        },
                        mode,
                    };
                    let result = initial_check(graph, &packages, &choices);
                    if kind == HandleType::File && matches!(mode, Move | Delegate) {
                        assert!(result.is_ok());
                    } else {
                        assert_eq!(result.err(), Some(E::Transfer));
                    }
                }
            });
        }
    }

    #[test]
    fn initial_capability_provider_source_matches_exact_entry_interface_and_receiving_rights() {
        use packaging::initial_capability_bindings::Error as E;
        use shared::kernel_abi::*;
        let interface = interface_contract([11, 0], 1, false);
        let req = service_req(&interface);
        let runtime = Fixture::provider();
        let deployment = Deployment {
            workspace: 7,
            realm: DeploymentRealm::User(11),
            key: "app",
        };
        for selected in 0..2 {
            let root = provider_slot_only_on_other_entry(&interface, req, selected);
            let packages = [&root, &runtime];
            with_graph(&packages, &[runtime_edge(0, 1)], &[], |graph| {
                let namespace = namespace_for(graph, &packages);
                let mut choices = full_choices()[..2].to_vec();
                choices.push(SlotChoice {
                    target_slot: 4,
                    grant: Some(GrantChoice {
                        source: Source::ServiceProvider {
                            provided_interface: 0,
                        },
                        limits: grant_limits(ENDPOINT_RIGHT_RECEIVE, 1),
                    }),
                });
                // Execute entry 1 in both cases. Only the ProvidedInterface's declared
                // entry changes; both complete selves and variants remain valid.
                let result = InitialCapabilityBindings::check(
                    graph,
                    0,
                    1,
                    1,
                    deployment,
                    &namespace,
                    &[],
                    &[],
                    &choices,
                );
                if selected == 0 {
                    assert_eq!(result.err(), Some(E::Source));
                    return;
                }
                let good = result.unwrap();
                assert_eq!(good.choices(), choices);
                for rights in [
                    0,
                    ENDPOINT_RIGHT_INVOKE,
                    ENDPOINT_RIGHT_WAIT_RECEIVE,
                    ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_SEND,
                    u64::MAX,
                ] {
                    let mut bad = choices.clone();
                    bad[2].grant.as_mut().unwrap().limits.rights = rights;
                    assert_eq!(
                        InitialCapabilityBindings::check(
                            graph,
                            0,
                            1,
                            1,
                            deployment,
                            &namespace,
                            &[],
                            &[],
                            &bad
                        )
                        .err(),
                        Some(E::Limits)
                    );
                }
                let mut unknown = choices.clone();
                unknown[2].grant.as_mut().unwrap().source = Source::ServiceProvider {
                    provided_interface: u16::MAX,
                };
                assert!(matches!(
                    InitialCapabilityBindings::check(
                        graph,
                        0,
                        1,
                        1,
                        deployment,
                        &namespace,
                        &[],
                        &[],
                        &unknown
                    ),
                    Err(E::Dependency(_))
                ));
            });
        }
        for bad in [
            ServiceRequirement {
                interface_id: [12, 0],
                ..req
            },
            ServiceRequirement {
                interface_revision: 2,
                ..req
            },
            ServiceRequirement {
                contract_digest: [3; 32],
                ..req
            },
        ] {
            let root = provider_slot_only_on_other_entry(&interface, bad, 1);
            let packages = [&root, &runtime];
            with_graph(&packages, &[runtime_edge(0, 1)], &[], |graph| {
                let namespace = namespace_for(graph, &packages);
                let mut choices = full_choices()[..2].to_vec();
                choices.push(SlotChoice {
                    target_slot: 4,
                    grant: Some(GrantChoice {
                        source: Source::ServiceProvider {
                            provided_interface: 0,
                        },
                        limits: grant_limits(ENDPOINT_RIGHT_RECEIVE, 1),
                    }),
                });
                assert_eq!(
                    InitialCapabilityBindings::check(
                        graph,
                        0,
                        1,
                        1,
                        deployment,
                        &namespace,
                        &[],
                        &[],
                        &choices
                    )
                    .err(),
                    Some(E::Interface)
                );
            });
        }
    }

    #[test]
    fn initial_capability_service_choice_changes_do_not_invalidate_equal_namespace_content() {
        let (root, provider, runtime, interface) = fixtures(false);
        let packages = [&root, &provider, &runtime, &provider];
        let c = [runtime_edge(0, 2), runtime_edge(1, 2), runtime_edge(3, 2)];
        let a = [service_edge(0, 1, [11, 0]), service_edge(2, 1, [11, 0])];
        let b = [service_edge(0, 3, [11, 0]), service_edge(2, 3, [11, 0])];
        with_graph(&packages, &c, &a, |graph_a| {
            let namespace = namespace_for(graph_a, &packages);
            with_graph(&packages, &c, &b, |graph_b| {
                let own = namespace_for(graph_b, &packages);
                assert_eq!(own.namespace_projection(), namespace.namespace_projection());
                let (candidates, limits) = rules(&interface);
                let policies = [ServiceSlotPolicy {
                    target_slot: 2,
                    provider_slot: 4,
                    candidates: &candidates,
                    limits: &limits,
                }];
                let bound = InitialCapabilityBindings::check(
                    graph_b,
                    0,
                    0,
                    0,
                    Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "app",
                    },
                    &namespace,
                    &uses(2),
                    &policies,
                    &full_choices(),
                )
                .unwrap();
                assert_eq!(bound.services().slots()[0].provider.node, 3);
                assert_eq!(
                    bound.namespace_projection(),
                    namespace.namespace_projection()
                );
            });
        });
    }

    #[test]
    fn checked_service_uses_bind_full_policy_and_retain_host_code_under_all_node_permutations() {
        let (root, provider, runtime, interface) = fixtures(false);
        let packages = [&root, &provider, &runtime];
        let (candidates, limits) = rules(&interface);
        let before = (candidates.clone(), limits.clone());
        let mappings = uses(2);
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        let (content, service) = edges();
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let mut inverse = [0u16; 3];
            for (i, &old) in order.iter().enumerate() {
                inverse[old] = i as u16;
            }
            let reordered = order.map(|i| packages[i]);
            let mut c = content.map(|e| ContentBinding {
                consumer: inverse[e.consumer as usize],
                provider: e.provider.map(|p| ContentProvider {
                    node: inverse[p.node as usize],
                    ..p
                }),
                ..e
            });
            c.sort_by_key(|e| (e.consumer, e.slot));
            let mut s = service.map(|e| ServiceBinding {
                consumer: inverse[e.consumer as usize],
                provider: inverse[e.provider as usize],
                ..e
            });
            s.sort_by_key(|e| (e.consumer, e.interface_id));
            with_graph(&reordered, &c, &s, |graph| {
                let bound =
                    NativeServiceBindings::check(graph, inverse[0], 0, 0, &mappings, &policies)
                        .unwrap();
                assert_eq!(bound.code().members().len(), 2);
                assert_eq!(bound.code().members()[0].node, inverse[0]);
                assert_eq!(bound.code().members()[1].node, inverse[2]);
                assert_eq!(bound.uses(), mappings);
                assert_eq!(bound.slots().len(), 1);
                let slot = &bound.slots()[0];
                assert_eq!(slot.provider.node, inverse[1]);
                assert_eq!(slot.provider.executable, 0);
                assert_eq!(slot.provider.provided_interface, 0);
                assert_eq!(slot.provider.target_slot, 4);
                assert_eq!(slot.provider_revision, provider.revision());
                assert_eq!(slot.candidates, candidates);
                assert_eq!(slot.limits, limits);
                assert_eq!(
                    bound.contract().as_bytes().as_ptr(),
                    root.objects[2].as_ptr()
                );
                for (actual, source) in slot.effective.iter().zip(&candidates) {
                    assert_eq!(actual.decision.reservation, source.decision.reservation);
                    assert_eq!(actual.decision.maximum_call_ticks, 50);
                    assert_eq!(actual.decision.per_origin_outstanding_limit, 2);
                    assert_eq!(
                        actual.decision.per_origin_budget_limit,
                        Budget::new(20, 2, 0, 0)
                    );
                }
            });
        }
        assert_eq!((candidates, limits), before);
    }
    #[test]
    fn coverage_rejects_missing_extra_reordered_uses_and_undeclared_slots() {
        let (root, provider, runtime, interface) = fixtures(false);
        let (candidates, limits) = rules(&interface);
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        let mapping = uses(2);
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            for bad in [
                vec![],
                vec![mapping[0]],
                vec![mapping[0], mapping[0]],
                vec![mapping[1], mapping[0]],
                vec![mapping[0], mapping[1], mapping[1]],
            ] {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &bad, &policies).err(),
                    Some(BindError::Coverage)
                );
            }
            for member in [2, u16::MAX] {
                let mut bad = mapping;
                bad[1].member = member;
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &bad, &policies).err(),
                    Some(BindError::Coverage)
                );
            }
            let mut bad = mapping;
            bad[0].interface_id = [12, 0];
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &bad, &policies).err(),
                Some(BindError::Coverage)
            );
            for target_slot in [0, 1, 3, u32::MAX] {
                let mut bad = mapping;
                bad[0].target_slot = target_slot;
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &bad, &policies).err(),
                    Some(BindError::Slot)
                );
            }
            for p in [&[][..], &[policies[0], policies[0]][..]] {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &mapping, p).err(),
                    Some(BindError::Coverage)
                );
            }
            let bad = [ServiceSlotPolicy {
                target_slot: 1,
                provider_slot: 4,
                ..policies[0]
            }];
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &mapping, &bad).err(),
                Some(BindError::Slot)
            );
            for (root, entry, exec) in [(3, 0, 0), (0, 1, 0), (0, 0, 64), (0, 0, u16::MAX)] {
                assert!(matches!(
                    NativeServiceBindings::check(graph, root, entry, exec, &mapping, &policies),
                    Err(BindError::Dependency(_))
                ));
            }
        });
        let (root, provider, runtime, _) = fixtures(true);
        let policies = [
            policies[0],
            ServiceSlotPolicy {
                target_slot: 3,
                ..policies[0]
            },
        ];
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &mapping, &policies).err(),
                Some(BindError::Coverage)
            );
            let reversed = [policies[1], policies[0]];
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &uses(3), &reversed).err(),
                Some(BindError::Slot)
            );
        });
    }
    #[test]
    fn same_interface_cannot_merge_different_provider_nodes_or_executable_variants() {
        for different_node in [false, true] {
            let (root, provider, runtime, interface) = fixtures(true);
            let (candidates, limits) = rules(&interface);
            // Use the exact same self as provider when testing separate graph nodes.
            let packages = if different_node {
                vec![&root, &provider, &runtime, &provider]
            } else {
                vec![&root, &provider, &runtime]
            };
            let (mut c, mut s) = {
                let (c, s) = edges();
                (c.to_vec(), s)
            };
            if different_node {
                c.push(runtime_edge(3, 2));
                s[1].provider = 3;
            } else {
                s[1].executable = 1;
            }
            let policies = [
                ServiceSlotPolicy {
                    target_slot: 2,
                    provider_slot: 4,
                    candidates: &candidates,
                    limits: &limits,
                },
                ServiceSlotPolicy {
                    target_slot: 3,
                    provider_slot: 4,
                    candidates: &candidates,
                    limits: &limits,
                },
            ];
            with_graph(&packages, &c, &s, |graph| {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).err(),
                    Some(BindError::Provider)
                );
                let bound =
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(3), &policies).unwrap();
                assert_ne!(bound.slots()[0].provider, bound.slots()[1].provider);
                assert_eq!(
                    bound.slots()[0].provider_revision,
                    bound.slots()[1].provider_revision
                );
            });
        }
    }
    #[test]
    fn client_slot_requires_exact_whole_interface_and_complete_resource_policy() {
        let (root, provider, runtime, interface) = fixtures(false);
        let (candidates, limits) = rules(&interface);
        let (c, s) = edges();
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        let req = service_req(&interface);
        for bad in [
            ServiceRequirement {
                interface_id: [12, 0],
                ..req
            },
            ServiceRequirement {
                interface_revision: 2,
                ..req
            },
            ServiceRequirement {
                contract_digest: [3; 32],
                ..req
            },
        ] {
            let changed = declare_clients(&root, 0x91, &[(2, bad)]);
            with_graph(&[&changed, &provider, &runtime], &c, &s, |graph| {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).err(),
                    Some(BindError::Interface)
                );
            });
        }
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            for (rules, ceilings) in [
                (&candidates[..0], limits.as_slice()),
                (candidates.as_slice(), &limits[..0]),
            ] {
                let bad = [ServiceSlotPolicy {
                    target_slot: 2,
                    provider_slot: 4,
                    candidates: rules,
                    limits: ceilings,
                }];
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &bad).err(),
                    Some(BindError::Policy(shared::interface_policy::Error::Coverage))
                );
            }
            let mut narrow = limits.clone();
            narrow[0].maximum_reservation = Budget::new(9, 1, 0, 0);
            let bad = [ServiceSlotPolicy {
                limits: &narrow,
                ..policies[0]
            }];
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &bad).err(),
                Some(BindError::Policy(
                    shared::interface_policy::Error::Resources
                ))
            );
            let mut wrong = candidates.clone();
            wrong[0].maximum_inline_words = 7;
            let bad = [ServiceSlotPolicy {
                candidates: &wrong,
                ..policies[0]
            }];
            assert!(matches!(
                NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &bad),
                Err(BindError::Policy(_))
            ));
            assert_eq!(policies[0].candidates, candidates);
            assert_eq!(policies[0].limits, limits);
        });
    }
    #[test]
    fn provider_slot_requires_declared_service_provider_with_exact_interface() {
        let (root, _, runtime, interface) = fixtures(false);
        let req = service_req(&interface);
        let (c, s) = edges();
        let (candidates, limits) = rules(&interface);
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        let absent = service_node([11; 32], &interface, &[], true);
        with_graph(&[&root, &absent, &runtime], &c, &s, |graph| {
            assert_eq!(
                NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).err(),
                Some(BindError::ProviderSlot)
            );
        });
        for purpose in [Purpose::ServiceClient, Purpose::EntrySpecific] {
            let provider = provider_with_slots(&interface, purpose, &[(4, req)]);
            with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).err(),
                    Some(BindError::ProviderSlot)
                );
            });
        }
        let unknown = provider_with_slots(&interface, Purpose::ServiceProvider, &[(9, req)]);
        with_graph(&[&root, &unknown, &runtime], &c, &s, |graph| {
            // Slot 0/1 are the actual core declarations; 2 is the receiver's
            // record ordinal, not its sparse target slot 9.
            for provider_slot in [0, 1, 2, 4, u32::MAX] {
                let bad = [ServiceSlotPolicy {
                    provider_slot,
                    ..policies[0]
                }];
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &bad).err(),
                    Some(BindError::ProviderSlot)
                );
            }
        });
        for bad in [
            ServiceRequirement {
                interface_id: [12, 0],
                ..req
            },
            ServiceRequirement {
                interface_revision: 2,
                ..req
            },
            ServiceRequirement {
                contract_digest: [3; 32],
                ..req
            },
        ] {
            let provider = provider_with_slots(&interface, Purpose::ServiceProvider, &[(4, bad)]);
            with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
                assert_eq!(
                    NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies).err(),
                    Some(BindError::ProviderSlot)
                );
            });
        }
    }
    #[test]
    fn clients_select_provider_slots_independently_and_preserve_root_contract() {
        let (root, provider, runtime, interface) = fixtures(true);
        let (candidates, limits) = rules(&interface);
        let policies = [
            ServiceSlotPolicy {
                target_slot: 2,
                provider_slot: 4,
                candidates: &candidates,
                limits: &limits,
            },
            ServiceSlotPolicy {
                target_slot: 3,
                provider_slot: 9,
                candidates: &candidates,
                limits: &limits,
            },
        ];
        let (c, s) = edges();
        with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
            let bound = NativeServiceBindings::check(graph, 0, 0, 0, &uses(3), &policies).unwrap();
            assert_eq!(bound.slots()[0].provider.target_slot, 4);
            assert_eq!(bound.slots()[1].provider.target_slot, 9);
            assert_ne!(bound.slots()[0].provider, bound.slots()[1].provider);
            assert_eq!(bound.slots()[0].provider_revision, provider.revision());
            assert_eq!(bound.slots()[1].provider_revision, provider.revision());
            let same = [
                policies[0],
                ServiceSlotPolicy {
                    provider_slot: 4,
                    ..policies[1]
                },
            ];
            let shared = NativeServiceBindings::check(graph, 0, 0, 0, &uses(3), &same).unwrap();
            assert_eq!(shared.slots()[0].provider, shared.slots()[1].provider);
            assert_eq!(
                shared.code().code_projection(),
                bound.code().code_projection()
            );
            assert_eq!(shared.contract().as_bytes(), bound.contract().as_bytes());
            assert_ne!(shared.slots()[1], bound.slots()[1]);
            assert_eq!(
                bound.contract().as_bytes().as_ptr(),
                root.objects[2].as_ptr()
            );
            assert_eq!(bound.code().members()[0].node, 0);
        });
    }
    #[test]
    fn selected_provider_entry_cannot_scan_another_entry_for_provider_slot() {
        let (root, _, runtime, interface) = fixtures(false);
        let req = service_req(&interface);
        let (candidates, limits) = rules(&interface);
        let policies = [ServiceSlotPolicy {
            target_slot: 2,
            provider_slot: 4,
            candidates: &candidates,
            limits: &limits,
        }];
        for provided_entry in 0..2 {
            let provider = provider_slot_only_on_other_entry(&interface, req, provided_entry);
            let manifest = PackageManifest::parse(&provider.manifest).unwrap();
            let zero = manifest.entry(0).unwrap();
            let one = manifest.entry(1).unwrap();
            assert_ne!(zero.contract, one.contract);
            assert_ne!(zero.contract_object, one.contract_object);
            assert_eq!(
                EntryContract::parse(&provider.objects[zero.contract_object as usize])
                    .unwrap()
                    .slot_count(),
                2
            );
            assert_eq!(
                EntryContract::parse(&provider.objects[one.contract_object as usize])
                    .unwrap()
                    .slot(2)
                    .unwrap()
                    .target_slot,
                4
            );
            let (c, mut s) = edges();
            for service in &mut s {
                service.executable = provided_entry as u16;
            }
            with_graph(&[&root, &provider, &runtime], &c, &s, |graph| {
                let result = NativeServiceBindings::check(graph, 0, 0, 0, &uses(2), &policies);
                if provided_entry == 0 {
                    assert_eq!(result.err(), Some(BindError::ProviderSlot));
                } else {
                    assert_eq!(result.unwrap().slots()[0].provider.target_slot, 4);
                }
            });
        }
    }
    #[test]
    fn graph_rejects_conflicting_descriptions_even_when_no_entry_or_service_use_is_selected() {
        let interface = interface_contract([11, 0], 1, false);
        let req = service_req(&interface);
        let plain = service_node(
            [10; 32],
            &interface_contract([10, 0], 1, false),
            &[req],
            false,
        );
        let provider = service_node([11; 32], &interface, &[], false);
        let runtime = Fixture::provider();
        let c = [runtime_edge(0, 2), runtime_edge(1, 2)];
        let s = [service_edge(0, 1, [11, 0])];
        project(&[&plain, &provider, &runtime], &c, &s, 0).unwrap();
        // Both individual selves are valid and signed; same ID now describes different slots.
        let conflict = declare_clients(&plain, 0x77, &[(2, req)]);
        conflict.check_self();
        assert_eq!(
            project(&[&conflict, &provider, &runtime], &c, &s, 0),
            Err(Error::EntryContract)
        );
        assert_eq!(
            project(
                &[&provider, &conflict, &runtime],
                &[runtime_edge(0, 2), runtime_edge(1, 2)],
                &[service_edge(1, 0, [11, 0])],
                0
            ),
            Err(Error::EntryContract)
        );
        // Choosing a distinct ID is an explicit new contract, not an implicit merge.
        let distinct = declare_clients(&plain, 0x92, &[(2, req)]);
        project(&[&distinct, &provider, &runtime], &c, &s, 0).unwrap();
        with_graph(&[&plain, &provider, &runtime], &c, &s, |graph| {
            let checked = NativeServiceBindings::check(graph, 0, 0, 0, &[], &[]).unwrap();
            assert!(checked.uses().is_empty());
            assert!(checked.slots().is_empty());
        });
    }
}
