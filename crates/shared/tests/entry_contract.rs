use shared::entry_contract::{
    encode, EntryContract, EnvironmentMode, Error, Presence, Purpose, Slot,
};
use shared::kernel_abi::{HandleType, KERNEL_ABI_REVISION};
use shared::package_service_requirements::ServiceRequirement;
use shared::startup_abi::{EntryContractId, STARTUP_ABI_REVISION};

fn id(value: u8) -> EntryContractId {
    EntryContractId::new([value; 16]).unwrap()
}

fn endpoint(target_slot: u32, purpose: Purpose, interface: Option<ServiceRequirement>) -> Slot {
    Slot {
        target_slot,
        kind: HandleType::Endpoint,
        purpose,
        presence: Presence::Required,
        interface,
    }
}

fn base_input<'a>(
    slots: &'a [Slot],
    environment: EnvironmentMode,
    environment_keys: &'a [&'a str],
) -> shared::entry_contract::Input<'a> {
    shared::entry_contract::Input {
        id: id(0x11),
        environment,
        slots,
        environment_keys,
    }
}

fn service(interface_id: [u64; 2], revision: u32, digest: [u8; 32]) -> ServiceRequirement {
    ServiceRequirement {
        interface_id,
        interface_revision: revision,
        contract_digest: digest,
    }
}

fn required_core_slots() -> [Slot; 2] {
    [
        Slot {
            target_slot: 1,
            kind: HandleType::Process,
            purpose: Purpose::ProcessSelf,
            presence: Presence::Required,
            interface: None,
        },
        Slot {
            target_slot: 2,
            kind: HandleType::Namespace,
            purpose: Purpose::Namespace,
            presence: Presence::Required,
            interface: None,
        },
    ]
}

#[test]
fn independent_golden_covers_header_slots_endpoint_and_environment_key() {
    let contract = service([10, 11], 7, [0x22; 32]);
    let slots = [
        required_core_slots()[0],
        required_core_slots()[1],
        endpoint(3, Purpose::ServiceClient, Some(contract)),
    ];
    let keys = ["PATH", "TERM"];
    let input = base_input(&slots, EnvironmentMode::Keys, &keys);
    let mut output = [0u8; 6272];
    let length = encode(&input, &mut output).unwrap();
    let mut expected = [0u8; 266];
    expected[..8].copy_from_slice(b"SOSECTR1");
    expected[8..10].copy_from_slice(&1u16.to_le_bytes());
    expected[10..12].copy_from_slice(&64u16.to_le_bytes());
    expected[12..16].copy_from_slice(&(266u32).to_le_bytes());
    expected[16..32].copy_from_slice(&[0x11; 16]);
    expected[32..36].copy_from_slice(&KERNEL_ABI_REVISION.to_le_bytes());
    expected[36..38].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
    expected[38..40].copy_from_slice(&3u16.to_le_bytes());
    expected[40..42].copy_from_slice(&64u16.to_le_bytes());
    expected[42] = EnvironmentMode::Keys as u8;
    expected[44..46].copy_from_slice(&2u16.to_le_bytes());
    expected[48..52].copy_from_slice(&10u32.to_le_bytes());
    expected[64..68].copy_from_slice(&1u32.to_le_bytes());
    expected[68..70].copy_from_slice(&(HandleType::Process as u16).to_le_bytes());
    expected[70] = Purpose::ProcessSelf as u8;
    expected[71] = Presence::Required as u8;
    expected[128..132].copy_from_slice(&2u32.to_le_bytes());
    expected[132..134].copy_from_slice(&(HandleType::Namespace as u16).to_le_bytes());
    expected[134] = Purpose::Namespace as u8;
    expected[135] = Presence::Required as u8;
    expected[192..196].copy_from_slice(&3u32.to_le_bytes());
    expected[196..198].copy_from_slice(&(HandleType::Endpoint as u16).to_le_bytes());
    expected[198] = Purpose::ServiceClient as u8;
    expected[199] = Presence::Required as u8;
    expected[200..208].copy_from_slice(&10u64.to_le_bytes());
    expected[208..216].copy_from_slice(&11u64.to_le_bytes());
    expected[216..220].copy_from_slice(&7u32.to_le_bytes());
    expected[224..256].copy_from_slice(&[0x22; 32]);
    expected[256..266].copy_from_slice(b"\x04PATH\x04TERM");
    assert_eq!(&output[..length], &expected);
    let parsed = EntryContract::parse(&output[..length]).unwrap();
    assert_eq!(parsed.id(), id(0x11));
    assert_eq!(parsed.slot_count(), 3);
    assert_eq!(parsed.environment_key_count(), 2);
}

fn encoded(slots: &[Slot], mode: EnvironmentMode, keys: &[&str]) -> Vec<u8> {
    let mut out = vec![0xA5; 6288];
    let n = encode(&base_input(slots, mode, keys), &mut out).unwrap();
    assert!(out[n..].iter().all(|b| *b == 0xA5));
    out.truncate(n);
    out
}

fn reject_input(slots: &[Slot], mode: EnvironmentMode, keys: &[&str]) {
    let mut out = [0xA5; 6288];
    assert!(encode(&base_input(slots, mode, keys), &mut out).is_err());
    assert_eq!(out, [0xA5; 6288]);
}

fn reject_mutation(bytes: &[u8], at: usize, replacement: &[u8]) {
    assert_ne!(
        &bytes[at..at + replacement.len()],
        replacement,
        "ineffective mutation at {at}"
    );
    let mut bad = bytes.to_vec();
    bad[at..at + replacement.len()].copy_from_slice(replacement);
    assert!(
        EntryContract::parse(&bad).is_err(),
        "accepted mutation at {at}"
    );
}

#[test]
fn purposes_enforce_type_uniqueness_and_presence_on_both_paths() {
    let core = required_core_slots();
    let cases = [
        (Purpose::ProcessSelf, HandleType::Process),
        (Purpose::Namespace, HandleType::Namespace),
        (Purpose::StandardInput, HandleType::ByteSource),
        (Purpose::StandardOutput, HandleType::ByteSink),
        (Purpose::StandardError, HandleType::ByteSink),
        (Purpose::WorkingDirectory, HandleType::Directory),
        (Purpose::ServiceClient, HandleType::Endpoint),
        (Purpose::ServiceProvider, HandleType::Endpoint),
        (Purpose::EntrySpecific, HandleType::Buffer),
    ];
    for (purpose, kind) in cases {
        let mut slots = core.to_vec();
        let index = match purpose {
            Purpose::ProcessSelf => 0,
            Purpose::Namespace => 1,
            _ => {
                slots.push(Slot {
                    target_slot: 3,
                    kind,
                    purpose,
                    presence: Presence::Required,
                    interface: (kind == HandleType::Endpoint).then(|| service([0, 1], 1, [1; 32])),
                });
                2
            }
        };
        let bytes = encoded(&slots, EnvironmentMode::NoEnvironment, &[]);
        let parsed = EntryContract::parse(&bytes).unwrap();
        assert_eq!(parsed.slot(index), Some(slots[index]));
        assert_eq!(parsed.slot(slots.len()), None);
        let mandatory = matches!(
            purpose,
            Purpose::ProcessSelf
                | Purpose::Namespace
                | Purpose::ServiceClient
                | Purpose::ServiceProvider
        );
        slots[index].presence = Presence::Optional;
        if mandatory {
            reject_input(&slots, EnvironmentMode::NoEnvironment, &[]);
            reject_mutation(&bytes, 64 + index * 64 + 7, &[2]);
        } else {
            assert!(
                EntryContract::parse(&encoded(&slots, EnvironmentMode::NoEnvironment, &[])).is_ok()
            );
        }
        slots[index].presence = Presence::Required;
        if purpose != Purpose::EntrySpecific {
            slots[index].kind = HandleType::File;
            slots[index].interface = None;
            reject_input(&slots, EnvironmentMode::NoEnvironment, &[]);
            if kind != HandleType::Endpoint {
                reject_mutation(&bytes, 64 + index * 64 + 4, &15u16.to_le_bytes());
            }
        }
        slots[index].kind = kind;
        slots[index].interface =
            (kind == HandleType::Endpoint).then(|| service([0, 1], 1, [1; 32]));
        let duplicate = Slot {
            target_slot: 4,
            ..slots[index]
        };
        slots.push(duplicate);
        if (purpose as u8) <= 6 {
            reject_input(&slots, EnvironmentMode::NoEnvironment, &[]);
        } else {
            assert!(
                EntryContract::parse(&encoded(&slots, EnvironmentMode::NoEnvironment, &[])).is_ok()
            );
        }
    }
    for slots in [&core[..1], &core[1..], &[]] {
        reject_input(slots, EnvironmentMode::NoEnvironment, &[]);
    }
}

#[test]
fn entry_specific_covers_all_known_types_and_unknown_wire_tags() {
    let core = required_core_slots();
    let mut slots = vec![
        core[0],
        core[1],
        Slot {
            target_slot: 3,
            purpose: Purpose::EntrySpecific,
            presence: Presence::Optional,
            ..core[0]
        },
    ];
    let baseline = encoded(&slots, EnvironmentMode::NoEnvironment, &[]);
    for tag in 0..=34 {
        if let Some(kind) = HandleType::from_tag(tag) {
            slots[2].kind = kind;
            slots[2].interface =
                (kind == HandleType::Endpoint).then(|| service([1, 0], 1, [1; 32]));
            let bytes = encoded(&slots, EnvironmentMode::NoEnvironment, &[]);
            assert_eq!(
                EntryContract::parse(&bytes).unwrap().slot(2),
                Some(slots[2])
            );
        } else {
            reject_mutation(&baseline, 196, &tag.to_le_bytes());
        }
    }
    reject_mutation(&baseline, 196, &u16::MAX.to_le_bytes());
}

#[test]
fn endpoint_requires_each_interface_component_and_other_types_forbid_them() {
    let core = required_core_slots();
    for purpose in [
        Purpose::ServiceClient,
        Purpose::ServiceProvider,
        Purpose::EntrySpecific,
    ] {
        let mut slots = [
            core[0],
            core[1],
            endpoint(3, purpose, Some(service([1, 2], 3, [4; 32]))),
        ];
        let bytes = encoded(&slots, EnvironmentMode::NoEnvironment, &[]);
        for invalid in [
            None,
            Some(service([0, 0], 3, [4; 32])),
            Some(service([1, 2], 0, [4; 32])),
            Some(service([1, 2], 3, [0; 32])),
        ] {
            slots[2].interface = invalid;
            reject_input(&slots, EnvironmentMode::NoEnvironment, &[]);
        }
        reject_mutation(&bytes, 200, &[0; 16]);
        reject_mutation(&bytes, 216, &[0; 4]);
        reject_mutation(&bytes, 224, &[0; 32]);
    }
    let bytes = encoded(&core, EnvironmentMode::NoEnvironment, &[]);
    for at in [72, 80, 88, 96] {
        reject_mutation(&bytes, at, &[1]);
    }
    let mut bad = core;
    bad[0].interface = Some(service([1, 2], 1, [1; 32]));
    reject_input(&bad, EnvironmentMode::NoEnvironment, &[]);
}

#[test]
fn malformed_headers_slots_lengths_and_truncated_bodies_never_panic() {
    let core = required_core_slots();
    let bytes = encoded(&core, EnvironmentMode::Keys, &["A", "B"]);
    for (at, replacement) in [
        (0, vec![0]),
        (8, 2u16.to_le_bytes().to_vec()),
        (10, 63u16.to_le_bytes().to_vec()),
        (12, 0u32.to_le_bytes().to_vec()),
        (16, vec![0; 16]),
        (32, 0u32.to_le_bytes().to_vec()),
        (36, 0u16.to_le_bytes().to_vec()),
        (38, 33u16.to_le_bytes().to_vec()),
        (40, 63u16.to_le_bytes().to_vec()),
        (42, vec![0]),
        (42, vec![1]),
        (44, 65u16.to_le_bytes().to_vec()),
        (44, 1u16.to_le_bytes().to_vec()),
        (44, 3u16.to_le_bytes().to_vec()),
        (48, 3u32.to_le_bytes().to_vec()),
        (48, u32::MAX.to_le_bytes().to_vec()),
        (70, vec![0]),
        (70, vec![10]),
        (71, vec![0]),
        (71, vec![3]),
        (128, 1u32.to_le_bytes().to_vec()),
        (128, 0u32.to_le_bytes().to_vec()),
        (64, 0x0100_0000u32.to_le_bytes().to_vec()),
    ] {
        reject_mutation(&bytes, at, &replacement);
    }
    for at in [43, 46, 47]
        .into_iter()
        .chain(52..64)
        .chain(92..96)
        .chain(156..160)
    {
        reject_mutation(&bytes, at, &[1]);
    }
    // Honest total length with a truncated slot or key body must return an error before slicing.
    for n in 0..bytes.len() {
        let mut short = bytes[..n].to_vec();
        if n >= 16 {
            short[12..16].copy_from_slice(&(n as u32).to_le_bytes());
        }
        assert!(
            EntryContract::parse(&short).is_err(),
            "accepted truncation {n}"
        );
    }
    let mut duplicate_purpose = bytes.clone();
    duplicate_purpose[132..136].copy_from_slice(&bytes[68..72]);
    assert!(EntryContract::parse(&duplicate_purpose).is_err());
    for count in [0u16, 1] {
        let mut missing = encoded(&core, EnvironmentMode::NoEnvironment, &[]);
        missing.truncate(64 + count as usize * 64);
        let n = missing.len() as u32;
        missing[12..16].copy_from_slice(&n.to_le_bytes());
        missing[38..40].copy_from_slice(&count.to_le_bytes());
        assert!(EntryContract::parse(&missing).is_err());
    }
    for target_slot in [0, 1, 0x0100_0000] {
        reject_input(
            &[
                core[0],
                Slot {
                    target_slot,
                    ..core[1]
                },
            ],
            EnvironmentMode::NoEnvironment,
            &[],
        );
    }
}

#[test]
fn exact_capacities_and_24_bit_slots_preserve_output_atomicity() {
    let mut slots = required_core_slots().to_vec();
    slots[0].target_slot = 0;
    for target_slot in 3..33 {
        slots.push(Slot {
            target_slot,
            purpose: Purpose::EntrySpecific,
            ..slots[0]
        });
    }
    slots[31].target_slot = 0x00ff_ffff;
    let names: Vec<_> = (0..64)
        .map(|i| format!("K{i:02}{}", "A".repeat(61)))
        .collect();
    let keys: Vec<_> = names.iter().map(String::as_str).collect();
    let bytes = encoded(&slots, EnvironmentMode::Keys, &keys);
    assert_eq!(bytes.len(), 6272);
    let parsed = EntryContract::parse(&bytes).unwrap();
    for (i, slot) in slots.iter().enumerate() {
        assert_eq!(parsed.slot(i), Some(*slot));
    }
    for (i, key) in keys.iter().enumerate() {
        assert_eq!(parsed.environment_key(i), Some(*key));
    }
    assert_eq!(parsed.environment_key(64), None);
    let mut too_small = [0xA5; 6271];
    assert!(encode(
        &base_input(&slots, EnvironmentMode::Keys, &keys),
        &mut too_small
    )
    .is_err());
    assert_eq!(too_small, [0xA5; 6271]);
    let mut excess_bytes = bytes.clone();
    excess_bytes.push(0);
    excess_bytes[12..16].copy_from_slice(&6273u32.to_le_bytes());
    assert!(EntryContract::parse(&excess_bytes).is_err());
    let mut excess_slots = slots.clone();
    excess_slots.insert(
        31,
        Slot {
            target_slot: 33,
            ..slots[2]
        },
    );
    reject_input(&excess_slots, EnvironmentMode::Keys, &keys);
    let mut excess_keys = keys.clone();
    excess_keys.push("Z");
    reject_input(&slots, EnvironmentMode::Keys, &excess_keys);
}

#[test]
fn environment_keys_are_exact_sorted_ascii_and_no_environment_has_no_table() {
    let slots = required_core_slots();
    for keys in [
        vec![""],
        vec!["1A"],
        vec!["bad-key"],
        vec!["é"],
        vec![" A"],
        vec!["A\0"],
        vec!["A", "A"],
        vec!["B", "A"],
    ] {
        reject_input(&slots, EnvironmentMode::Keys, &keys);
    }
    let long = "A".repeat(65);
    reject_input(&slots, EnvironmentMode::Keys, &[&long]);
    reject_input(&slots, EnvironmentMode::NoEnvironment, &["A"]);
    let bytes = encoded(&slots, EnvironmentMode::Keys, &["A", "B"]);
    for (at, value) in [
        (192, 0),
        (192, 65),
        (193, b'1'),
        (193, 0xff),
        (195, b'A'),
        (193, b'C'),
    ] {
        reject_mutation(&bytes, at, &[value]);
    }
    for mode in [EnvironmentMode::Keys, EnvironmentMode::NoEnvironment] {
        let bytes = encoded(&slots, mode, &[]);
        let contract = EntryContract::parse(&bytes).unwrap();
        assert_eq!(contract.environment(), mode);
        assert_eq!(contract.environment_key_count(), 0);
        assert_eq!(contract.environment_key(0), None);
    }
    let bytes = encoded(&slots, EnvironmentMode::Keys, &["A0", "_", "a"]);
    let contract = EntryContract::parse(&bytes).unwrap();
    assert_eq!(contract.environment_key(0), Some("A0"));
    assert_eq!(contract.environment_key(1), Some("_"));
    assert_eq!(contract.environment_key(2), Some("a"));
}

#[test]
fn startup_check_matches_id_environment_and_rejects_boot_provisioning() {
    use shared::startup_abi::StartupDataView;
    for contract_mode in [EnvironmentMode::NoEnvironment, EnvironmentMode::Keys] {
        let bytes = encoded(&required_core_slots(), contract_mode, &[]);
        let contract = EntryContract::parse(&bytes).unwrap();
        for startup_has_env in [false, true] {
            let mut startup = [0u8; 128];
            startup[..8].copy_from_slice(b"SOSSTRT1");
            startup[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
            startup[10..12].copy_from_slice(&128u16.to_le_bytes());
            startup[12..16]
                .copy_from_slice(&(if startup_has_env { 2u32 } else { 1u32 }).to_le_bytes());
            startup[16..20].copy_from_slice(&128u32.to_le_bytes());
            startup[24..26].copy_from_slice(&8u16.to_le_bytes());
            startup[28..32].copy_from_slice(&128u32.to_le_bytes());
            startup[32..36].copy_from_slice(&128u32.to_le_bytes());
            startup[40..56].copy_from_slice(&[0x11; 16]);
            if startup_has_env {
                startup[56..64].copy_from_slice(&4096u64.to_le_bytes());
                startup[64..68].copy_from_slice(&128u32.to_le_bytes());
                startup[68..70].copy_from_slice(&1u16.to_le_bytes());
                startup[72..80].copy_from_slice(&1u64.to_le_bytes());
                startup[80..112].fill(1);
            }
            let header = StartupDataView::parse(&startup).unwrap().header();
            assert_eq!(
                contract.check_startup_header(&header).is_ok(),
                startup_has_env == (contract_mode == EnvironmentMode::Keys)
            );
            let binding =
                shared::bootstrap_catalog::CatalogBinding::new([1; 32], [2; 32], 146, [3; 32])
                    .unwrap();
            let mut provisioned = startup.to_vec();
            provisioned.extend_from_slice(&binding.to_bytes());
            let provisioning_bytes = shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES;
            provisioned.resize(128 + provisioning_bytes, 0);
            let mut trust = [0u8; 80];
            trust[..8].copy_from_slice(&7u64.to_le_bytes());
            trust[8..12].copy_from_slice(&1u32.to_le_bytes());
            trust[16..].fill(1);
            provisioned.extend_from_slice(&trust);
            let provisioning_bytes = provisioning_bytes + trust.len();
            provisioned[16..20].copy_from_slice(&((128 + provisioning_bytes) as u32).to_le_bytes());
            provisioned[120..124].copy_from_slice(&2u32.to_le_bytes());
            provisioned[124..126].copy_from_slice(&128u16.to_le_bytes());
            provisioned[126..128].copy_from_slice(&(provisioning_bytes as u16).to_le_bytes());
            let header = StartupDataView::parse(&provisioned).unwrap().header();
            assert_eq!(
                contract.check_startup_header(&header),
                Err(Error::StartupMismatch)
            );
            startup[40] = 0x12;
            let wrong = StartupDataView::parse(&startup).unwrap().header();
            assert!(contract.check_startup_header(&wrong).is_err());
        }
    }
}
