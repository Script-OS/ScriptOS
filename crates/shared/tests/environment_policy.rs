use shared::entry_contract::{
    encode, EntryContract, EnvironmentMode, Input, Presence, Purpose, Slot,
};
use shared::environment_policy::{EnvironmentPolicy, Error};
use shared::kernel_abi::HandleType;
use shared::startup_abi::{EntryContractId, ENV_BLOCK_MAX_BYTES};

fn core_slots() -> [Slot; 2] {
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

fn contract_bytes<'a>(mode: EnvironmentMode, keys: &'a [&'a str]) -> Vec<u8> {
    let slots = core_slots();
    let input = Input {
        id: EntryContractId::new([0x42; 16]).unwrap(),
        environment: mode,
        slots: &slots,
        environment_keys: keys,
    };
    let mut output = vec![0xa5; shared::entry_contract::MAX_BYTES];
    let length = encode(&input, &mut output).unwrap();
    assert!(output[length..].iter().all(|byte| *byte == 0xa5));
    output.truncate(length);
    output
}

#[test]
fn complete_and_sparse_caller_views_are_checked_without_requiring_values() {
    let keys = ["HOME", "PATH", "TERM"];
    let bytes = contract_bytes(EnvironmentMode::Keys, &keys);
    let contract = EntryContract::parse(&bytes).unwrap();
    let before = bytes.clone();
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &keys,
            maximum_block_bytes: 1,
        })
        .check(&contract),
        Ok(())
    );
    let sparse = ["PATH"];
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &sparse,
            maximum_block_bytes: ENV_BLOCK_MAX_BYTES,
        })
        .check(&contract),
        Ok(())
    );
    assert_eq!(bytes, before);
}

#[test]
fn an_empty_allowlist_still_requires_the_environment_mode() {
    let no_keys: [&str; 0] = [];
    let no_bytes = contract_bytes(EnvironmentMode::NoEnvironment, &no_keys);
    let no_environment = EntryContract::parse(&no_bytes).unwrap();
    assert_eq!(
        EnvironmentPolicy::NoEnvironment.check(&no_environment),
        Ok(())
    );
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &no_keys,
            maximum_block_bytes: 1,
        })
        .check(&no_environment),
        Err(Error::Mode)
    );

    let keys = ["PATH"];
    let keys_bytes = contract_bytes(EnvironmentMode::Keys, &keys);
    let with_environment = EntryContract::parse(&keys_bytes).unwrap();
    assert_eq!(
        EnvironmentPolicy::NoEnvironment.check(&with_environment),
        Err(Error::Mode)
    );
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &no_keys,
            maximum_block_bytes: 1,
        })
        .check(&with_environment),
        Ok(())
    );
    let empty_bytes = contract_bytes(EnvironmentMode::Keys, &[]);
    let empty_contract = EntryContract::parse(&empty_bytes).unwrap();
    assert_eq!(
        EnvironmentPolicy::NoEnvironment.check(&empty_contract),
        Err(Error::Mode)
    );
    assert_eq!(
        EnvironmentPolicy::CallerView {
            visible_keys: &[],
            maximum_block_bytes: 1
        }
        .check(&empty_contract),
        Ok(())
    );
    assert_eq!(
        no_bytes,
        contract_bytes(EnvironmentMode::NoEnvironment, &no_keys)
    );
    assert_eq!(keys_bytes, contract_bytes(EnvironmentMode::Keys, &keys));
}

#[test]
fn caller_view_rejects_case_unknown_invalid_order_and_duplicate_keys() {
    let keys = ["PATH", "TERM"];
    let bytes = contract_bytes(EnvironmentMode::Keys, &keys);
    let contract = EntryContract::parse(&bytes).unwrap();
    let cases: [&[&str]; 9] = [
        &["path"],
        &["HOME"],
        &["PATH-NAME"],
        &["TERM", "PATH"],
        &["PATH", "PATH"],
        &[""],
        &["P\0ATH"],
        &["变量"],
        &["1PATH"],
    ];
    for visible_keys in cases {
        assert_eq!(
            (EnvironmentPolicy::CallerView {
                visible_keys,
                maximum_block_bytes: 1,
            })
            .check(&contract),
            Err(Error::Keys)
        );
    }
    assert_eq!(bytes, contract_bytes(EnvironmentMode::Keys, &keys));
    let case_bytes = contract_bytes(EnvironmentMode::Keys, &["PATH", "path"]);
    let case_contract = EntryContract::parse(&case_bytes).unwrap();
    assert_eq!(
        EnvironmentPolicy::CallerView {
            visible_keys: &["PATH", "path"],
            maximum_block_bytes: 1
        }
        .check(&case_contract),
        Ok(())
    );
}

#[test]
fn caller_view_enforces_key_count_and_block_capacity_boundaries() {
    let keys: Vec<String> = (0..64).map(|index| format!("K{index:02}")).collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let bytes = contract_bytes(EnvironmentMode::Keys, &key_refs);
    let contract = EntryContract::parse(&bytes).unwrap();
    let before = bytes.clone();
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &key_refs,
            maximum_block_bytes: 1,
        })
        .check(&contract),
        Ok(())
    );
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &key_refs,
            maximum_block_bytes: ENV_BLOCK_MAX_BYTES,
        })
        .check(&contract),
        Ok(())
    );
    let extra_key = "K64";
    let mut too_many = key_refs.clone();
    too_many.push(extra_key);
    assert_eq!(
        (EnvironmentPolicy::CallerView {
            visible_keys: &too_many,
            maximum_block_bytes: 1,
        })
        .check(&contract),
        Err(Error::Capacity)
    );
    for maximum_block_bytes in [0, ENV_BLOCK_MAX_BYTES + 1] {
        assert_eq!(
            (EnvironmentPolicy::CallerView {
                visible_keys: &key_refs,
                maximum_block_bytes,
            })
            .check(&contract),
            Err(Error::Capacity)
        );
    }
    assert_eq!(bytes, before);
}
