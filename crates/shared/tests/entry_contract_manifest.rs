#![cfg(feature = "package-format")]
//! Structural package checks only; the synthetic executable is not a Native ELF.
use shared::entry_contract::{self, EnvironmentMode, Input, Presence, Purpose, Slot};
use shared::kernel_abi::HandleType;
use shared::package_manifest::{
    self as m, Entry, Executable, Format, ManifestInput, Object, ObjectKind, PackageManifest,
    ROLE_ENTRY,
};
use shared::package_requirements::{self as cr, PackageContentRequirements, PackageVersion};
use shared::package_service_requirements::{self as sr, PackageServiceRequirements};
use shared::startup_abi::EntryContractId;

fn with_input(run: impl FnOnce(ManifestInput<'_>, &[&[u8]])) {
    let slots = [
        Slot {
            target_slot: 0,
            kind: HandleType::Process,
            purpose: Purpose::ProcessSelf,
            presence: Presence::Required,
            interface: None,
        },
        Slot {
            target_slot: 1,
            kind: HandleType::Namespace,
            purpose: Purpose::Namespace,
            presence: Presence::Required,
            interface: None,
        },
    ];
    let mut raw = vec![0; entry_contract::MAX_BYTES];
    let n = entry_contract::encode(
        &Input {
            id: EntryContractId::new([1; 16]).unwrap(),
            environment: EnvironmentMode::NoEnvironment,
            slots: &slots,
            environment_keys: &[],
        },
        &mut raw,
    )
    .unwrap();
    raw.truncate(n);
    let native = b"synthetic executable";
    let objects = [
        Object {
            path: "bin/app",
            kind: ObjectKind::NativeElf,
            byte_length: native.len() as u64,
            hash: m::object_hash(native),
        },
        Object {
            path: "entry/first",
            kind: ObjectKind::Metadata,
            byte_length: raw.len() as u64,
            hash: m::object_hash(&raw),
        },
        Object {
            path: "entry/second",
            kind: ObjectKind::Metadata,
            byte_length: raw.len() as u64,
            hash: m::object_hash(&raw),
        },
    ];
    let mut cb = [0; 24];
    cr::encode(&[], &mut cb).unwrap();
    let mut sb = [0; 24];
    sr::encode(&[], &mut sb).unwrap();
    let entries = [
        Entry {
            name: "first",
            contract_object: 1,
            variants: 1,
            contract: [1; 16],
            ready_contract: [0; 32],
        },
        Entry {
            name: "second",
            contract_object: 2,
            variants: 1,
            contract: [1; 16],
            ready_contract: [0; 32],
        },
    ];
    run(
        ManifestInput {
            package_id: [9; 32],
            version: PackageVersion::new(1, 0, 0),
            objects: &objects,
            executables: &[Executable {
                object: 0,
                format: Format::NativeElf,
                roles: ROLE_ENTRY,
                target_profile: [1; 32],
                required_features: 0,
                native_abi: [2; 16],
                kernel_abi: shared::kernel_abi::KERNEL_ABI_REVISION,
                trap_abi: 1,
                startup_abi: shared::startup_abi::STARTUP_ABI_REVISION,
                entry_contract: [1; 16],
                loader_profile: [3; 32],
                abi_requirement: [4; 32],
                derived_policy: [5; 32],
                content_requirements: 0,
                service_requirements: 0,
            }],
            entries: &entries,
            exports: &[],
            interfaces: &[],
            states: &[],
            aliases: &[],
            content: &PackageContentRequirements::parse(&cb).unwrap(),
            services: &PackageServiceRequirements::parse(&sb).unwrap(),
        },
        &[native, &raw, &raw],
    );
}
fn encoded(input: ManifestInput<'_>) -> Vec<u8> {
    let mut out = vec![0xa5; m::MAX_BYTES];
    let n = m::encode(&input, &mut out).unwrap();
    assert!(out[n..].iter().all(|b| *b == 0xa5));
    out.truncate(n);
    out
}
fn reject(input: ManifestInput<'_>) {
    let mut out = vec![0xa5; m::MAX_BYTES];
    assert!(m::encode(&input, &mut out).is_err());
    assert!(out.iter().all(|b| *b == 0xa5));
}
#[test]
fn same_id_allows_shared_object_or_identical_objects_and_reads_each_object_once() {
    with_input(|input, raw| {
        for second_object in [1, 2] {
            let mut entries = input.entries.to_vec();
            entries[1].contract_object = second_object;
            let bytes = encoded(ManifestInput {
                entries: &entries,
                ..input
            });
            let parsed = PackageManifest::parse(&bytes).unwrap();
            assert_eq!(parsed.entry(1).unwrap().contract_object, second_object);
            let mut calls = [0; 3];
            parsed
                .check_objects(|i| {
                    calls[i as usize] += 1;
                    raw.get(i as usize).copied()
                })
                .unwrap();
            assert_eq!(calls, [1, 1, 1]);
        }
    });
}
#[test]
fn contract_references_types_lengths_reserved_and_same_id_conflicts_fail_both_paths() {
    with_input(|input, _| {
        let baseline = encoded(input);
        let entry_at = 128 + 3 * 304 + 208;
        for object in [0u32, 3, u32::MAX] {
            let mut entries = input.entries.to_vec();
            entries[0].contract_object = object;
            reject(ManifestInput {
                entries: &entries,
                ..input
            });
            let mut bytes = baseline.clone();
            bytes[entry_at + 4..entry_at + 8].copy_from_slice(&object.to_le_bytes());
            assert!(PackageManifest::parse(&bytes).is_err());
        }
        for at in [entry_at + 2, entry_at + 3] {
            let mut bytes = baseline.clone();
            bytes[at] = 1;
            assert!(matches!(
                PackageManifest::parse(&bytes),
                Err(m::Error::Reserved)
            ));
        }
        for kind in [
            ObjectKind::Content,
            ObjectKind::StateSchema,
            ObjectKind::Symlink,
        ] {
            let mut objects = input.objects.to_vec();
            objects[1].kind = kind;
            reject(ManifestInput {
                objects: &objects,
                ..input
            });
            let mut bytes = baseline.clone();
            bytes[128 + 304 + 2..128 + 304 + 4].copy_from_slice(&(kind as u16).to_le_bytes());
            assert!(PackageManifest::parse(&bytes).is_err());
        }
        for length in [0u64, 63, 6273] {
            let mut objects = input.objects.to_vec();
            objects[1].byte_length = length;
            reject(ManifestInput {
                objects: &objects,
                ..input
            });
        }
        for change_hash in [false, true] {
            let mut objects = input.objects.to_vec();
            if change_hash {
                objects[2].hash[0] ^= 1;
            } else {
                objects[2].byte_length += 1;
            }
            reject(ManifestInput {
                objects: &objects,
                ..input
            });
            let mut bytes = baseline.clone();
            let at = 128 + 2 * 304 + if change_hash { 16 } else { 8 };
            bytes[at] ^= 1;
            assert!(matches!(
                PackageManifest::parse(&bytes),
                Err(m::Error::Contract)
            ));
        }
        for (at, value) in [(7, b'1'), (8, 1)] {
            let mut bytes = baseline.clone();
            bytes[at] = value;
            assert!(matches!(
                PackageManifest::parse(&bytes),
                Err(m::Error::Framing)
            ));
        }
    });
}
#[test]
fn honest_hash_does_not_hide_malformed_or_mismatched_description() {
    with_input(|input, raw| {
        let entries = &input.entries[..1];
        for (at, value) in [(43, 1u8), (16, 2)] {
            let mut bad = raw[1].to_vec();
            bad[at] = value;
            let mut objects = input.objects.to_vec();
            objects[1].hash = m::object_hash(&bad);
            let bytes = encoded(ManifestInput {
                objects: &objects,
                entries,
                ..input
            });
            let parsed = PackageManifest::parse(&bytes).unwrap();
            assert_eq!(
                parsed.check_objects(|i| Some(if i == 1 { &bad } else { raw[i as usize] })),
                Err(m::Error::Contract)
            );
            // A valid same-ID description is present at object 2; it cannot rescue bad explicit object 1.
            assert_eq!(parsed.entry(0).unwrap().contract_object, 1);
        }
        let bytes = encoded(input);
        let parsed = PackageManifest::parse(&bytes).unwrap();
        assert_eq!(
            parsed.check_objects(|i| if i == 1 {
                None
            } else {
                raw.get(i as usize).copied()
            }),
            Err(m::Error::MissingObject)
        );
        let mut bad = raw[1].to_vec();
        bad[16] ^= 1;
        assert_eq!(
            parsed.check_objects(|i| Some(if i == 1 { &bad } else { raw[i as usize] })),
            Err(m::Error::ObjectContent)
        );
    });
}
#[test]
fn unreferenced_metadata_is_opaque_even_with_entry_magic() {
    with_input(|input, raw| {
        for opaque in [b"SOSECTR1 invalid unreferenced metadata".as_slice(), &[]] {
            let mut objects = input.objects.to_vec();
            objects[2].byte_length = opaque.len() as u64;
            objects[2].hash = m::object_hash(opaque);
            let bytes = encoded(ManifestInput {
                objects: &objects,
                entries: &input.entries[..1],
                ..input
            });
            let parsed = PackageManifest::parse(&bytes).unwrap();
            parsed
                .check_objects(|i| Some(if i == 2 { opaque } else { raw[i as usize] }))
                .unwrap();
        }
    });
}
