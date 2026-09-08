use packaging::{native_dynamic::DynamicSymbols, native_load::NativeLoadRecipe};
use shared::content_abi_contract::{self as abi, ContentAbiContract, Symbol};
use shared::package_manifest::{
    self as manifest, Export, ManifestInput, Object, ObjectKind, PackageManifest,
};
use shared::package_requirements::{
    self as requirements, PackageContentRequirement, PackageContentRequirements, PackageVersion,
    RecordKind, VersionRange,
};
use shared::package_service_requirements::{self as services, PackageServiceRequirements};

const CONSUMER: &[u8] = include_bytes!("fixtures/native-relocations/consumer-relocs.elf");
const PROVIDERS: [&[u8]; 2] = [
    include_bytes!("fixtures/native-symbols/provider1.so"),
    include_bytes!("fixtures/native-symbols/provider2.so"),
];
const ANSWER: Symbol<'static> = Symbol {
    name: b"answer",
    version: b"SOS_TEST_1",
    kind: 2,
    alignment: 2,
    size: 0,
};
const FIELDS: [&str; 6] = [
    "C11 declaration: int answer(void); symbol version SOS_TEST_1.",
    "RISC-V LP64 integer calling convention; no variadic functions, cross-boundary unwind or exceptions.",
    "int: signed 32-bit, alignment 4; no exposed aggregates, pointers, objects or TLS.",
    "No parameters, handles or owned memory are transferred.",
    "No error result; answer returns a nonnegative implementation-defined integer.",
    "Reentrant and thread-safe; no mutable state, constructors, destructors or initialization.",
];
fn contract(symbols: &[Symbol<'_>], fields: &[&str]) -> Vec<u8> {
    let mut out = vec![0; 4096];
    let n = abi::encode(RecordKind::RuntimeCode, symbols, fields, &mut out).unwrap();
    out.truncate(n);
    out
}

#[test]
fn actual_consumer_and_two_providers_satisfy_complete_declared_answer_contract() {
    let raw = contract(&[ANSWER], &FIELDS);
    let declared = ContentAbiContract::parse(&raw).unwrap();
    let consumer = DynamicSymbols::parse(CONSUMER).unwrap();
    assert_eq!(consumer.check_import_contract(0, &declared), Ok(()));
    assert!(consumer.check_import_contract(1, &declared).is_err());
    for raw in PROVIDERS {
        let provider = NativeLoadRecipe::parse(raw).unwrap();
        assert_eq!(provider.check_export_contract(&declared), Ok(()));
    }
    // Only symbol membership/size/alignment and actual placement are proved.
    // These raw fixtures still lack ScriptOS notes and provenance.
    assert!(packaging::native_elf::NativeElfDeclarations::parse(PROVIDERS[0]).is_err());
    for symbol in [
        Symbol {
            version: b"SOS_TEST_2",
            ..ANSWER
        },
        Symbol {
            name: b"absent",
            ..ANSWER
        },
        Symbol {
            kind: 1,
            size: 8,
            alignment: 8,
            ..ANSWER
        },
    ] {
        let raw = contract_bytes(symbol);
        let bad = ContentAbiContract::parse(&raw).unwrap();
        assert!(consumer.check_import_contract(0, &bad).is_err());
        assert!(NativeLoadRecipe::parse(PROVIDERS[0])
            .unwrap()
            .check_export_contract(&bad)
            .is_err());
    }
    let over_aligned = contract_bytes(Symbol {
        alignment: 1 << 20,
        ..ANSWER
    });
    let over_aligned = ContentAbiContract::parse(&over_aligned).unwrap();
    // Imports have no address alignment fact; the provider check enforces it.
    assert_eq!(consumer.check_import_contract(0, &over_aligned), Ok(()));
    assert!(NativeLoadRecipe::parse(PROVIDERS[0])
        .unwrap()
        .check_export_contract(&over_aligned)
        .is_err());
    let extra = contract(
        &[
            ANSWER,
            Symbol {
                name: b"missing",
                ..ANSWER
            },
        ],
        &FIELDS,
    );
    let extra = ContentAbiContract::parse(&extra).unwrap();
    assert_eq!(consumer.check_import_contract(0, &extra), Ok(()));
    assert!(NativeLoadRecipe::parse(PROVIDERS[0])
        .unwrap()
        .check_export_contract(&extra)
        .is_err());
}
fn contract_bytes(symbol: Symbol<'_>) -> Vec<u8> {
    contract(&[symbol], &FIELDS)
}

#[test]
fn manifest_requires_real_self_contracts_for_both_exports_and_content_requirements() {
    let code = contract(&[ANSWER], &FIELDS);
    let code_digest = ContentAbiContract::parse(&code).unwrap().digest();
    let mut resource = vec![0; 1024];
    let n = abi::encode(
        RecordKind::Resource,
        &[],
        &[
            "UTF-8 plain text.",
            "Exact v1 contract.",
            "One exported data/text file; LF line endings.",
            "Reject invalid UTF-8.",
        ],
        &mut resource,
    )
    .unwrap();
    resource.truncate(n);
    let resource_digest = ContentAbiContract::parse(&resource).unwrap().digest();
    let raws: [&[u8]; 3] = [&code, &resource, b"hello\n"];
    let objects: [Object; 3] = core::array::from_fn(|i| Object {
        path: ["contracts/answer", "contracts/text", "data/text"][i],
        kind: if i < 2 {
            ObjectKind::AbiContract
        } else {
            ObjectKind::Content
        },
        byte_length: raws[i].len() as u64,
        hash: manifest::object_hash(raws[i]),
    });
    let requirement = PackageContentRequirement {
        slot: 9,
        kind: RecordKind::RuntimeCode,
        optional: false,
        provider_package_id: [1; 32],
        version: VersionRange::new(PackageVersion::new(1, 0, 0), None),
        abi_contract: code_digest,
        symbol_version_set_digest: DynamicSymbols::parse(CONSUMER)
            .unwrap()
            .requirement_digest(0)
            .unwrap(),
        optional_revision_pin: [0; 32],
    };
    let mut required = [0; 184];
    requirements::encode(&[requirement], &mut required).unwrap();
    let content = PackageContentRequirements::parse(&required).unwrap();
    let mut empty_services = [0; 24];
    services::encode(&[], &mut empty_services).unwrap();
    let service = PackageServiceRequirements::parse(&empty_services).unwrap();
    let exports = [Export {
        name: "text",
        kind: RecordKind::Resource,
        objects: [4, 0, 0, 0],
        abi_contract: resource_digest,
    }];
    let aliases = [manifest::ContentAlias {
        slot: 9,
        name: "answer",
    }];
    let input = ManifestInput {
        package_id: [3; 32],
        version: PackageVersion::new(1, 0, 0),
        objects: &objects,
        executables: &[],
        entries: &[],
        exports: &exports,
        interfaces: &[],
        states: &[],
        aliases: &aliases,
        content: &content,
        services: &service,
    };
    let mut buffer = vec![0; 4096];
    let n = manifest::encode(&input, &mut buffer).unwrap();
    let valid = PackageManifest::parse(&buffer[..n]).unwrap();
    assert_eq!(
        valid.check_objects(|i| raws.get(i as usize).copied()),
        Ok(())
    );
    let original_revision = valid.revision_digest();
    // Correct contract bytes stored under the wrong object kind cannot count.
    let mut changed = objects;
    changed[0].kind = ObjectKind::Content;
    let n = manifest::encode(
        &ManifestInput {
            objects: &changed,
            ..input
        },
        &mut buffer,
    )
    .unwrap();
    assert_eq!(
        PackageManifest::parse(&buffer[..n])
            .unwrap()
            .check_objects(|i| raws.get(i as usize).copied()),
        Err(manifest::Error::Contract)
    );
    let wrong_kind = [Export {
        abi_contract: code_digest,
        ..exports[0]
    }];
    let n = manifest::encode(
        &ManifestInput {
            exports: &wrong_kind,
            ..input
        },
        &mut buffer,
    )
    .unwrap();
    assert_eq!(
        PackageManifest::parse(&buffer[..n])
            .unwrap()
            .check_objects(|i| raws.get(i as usize).copied()),
        Err(manifest::Error::Contract)
    );
    let missing = [Export {
        abi_contract: [9; 32],
        ..exports[0]
    }];
    let n = manifest::encode(
        &ManifestInput {
            exports: &missing,
            ..input
        },
        &mut buffer,
    )
    .unwrap();
    assert_eq!(
        PackageManifest::parse(&buffer[..n])
            .unwrap()
            .check_objects(|i| raws.get(i as usize).copied()),
        Err(manifest::Error::Contract)
    );
    // Updating actual declarations without updating the requirement still fails,
    // even if the raw object's self hash is recomputed honestly.
    let mut changed_fields = FIELDS;
    changed_fields[4] = "Returns signed integer; negative values indicate failure.";
    let changed_code = contract(&[ANSWER], &changed_fields);
    let mut changed = objects;
    changed[0].hash = manifest::object_hash(&changed_code);
    changed[0].byte_length = changed_code.len() as u64;
    let n = manifest::encode(
        &ManifestInput {
            objects: &changed,
            ..input
        },
        &mut buffer,
    )
    .unwrap();
    let changed_manifest = PackageManifest::parse(&buffer[..n]).unwrap();
    assert_ne!(changed_manifest.revision_digest(), original_revision);
    assert_eq!(
        changed_manifest.check_objects(|i| if i == 0 {
            Some(changed_code.as_slice())
        } else {
            raws.get(i as usize).copied()
        }),
        Err(manifest::Error::Contract)
    );
    // Missing object and content tampering remain separate failures.
    let n = manifest::encode(&input, &mut buffer).unwrap();
    let valid = PackageManifest::parse(&buffer[..n]).unwrap();
    assert_eq!(
        valid.check_objects(|i| if i == 0 {
            None
        } else {
            raws.get(i as usize).copied()
        }),
        Err(manifest::Error::MissingObject)
    );
    assert_eq!(
        valid.check_objects(|i| if i == 0 {
            Some(changed_code.as_slice())
        } else {
            raws.get(i as usize).copied()
        }),
        Err(manifest::Error::ObjectContent)
    );
}
