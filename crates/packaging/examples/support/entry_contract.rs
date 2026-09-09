use shared::entry_contract::{encode, EnvironmentMode, Input, Presence, Purpose, Slot};
use shared::kernel_abi::HandleType;
use shared::startup_abi::EntryContractId;

/// The corpus entry is deliberately the smallest ordinary entry shape: both
/// core capabilities are required and no environment is requested.
pub fn encode_core(id: [u8; 16]) -> Vec<u8> {
    let id = EntryContractId::new(id).expect("corpus entry id must be nonzero");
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
    let input = Input {
        id,
        environment: EnvironmentMode::NoEnvironment,
        slots: &slots,
        environment_keys: &[],
    };
    let mut bytes = vec![0; shared::entry_contract::MAX_BYTES];
    let length = encode(&input, &mut bytes).expect("core entry contract must encode");
    bytes.truncate(length);
    bytes
}
