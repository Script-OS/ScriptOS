//! Ordinary UART adapter's fixed startup tuple. Device authority is installed separately by
//! the trusted post-StartCommit adapter; neither namespace bytes nor the tuple mint a lease.

use crate::{
    byte_stream::{BYTE_SINK_KNOWN_RIGHTS, BYTE_SOURCE_KNOWN_RIGHTS},
    device_gateway::{DEVICE_RIGHT_CONTROL, DEVICE_RIGHT_MAP_MMIO},
    entry_contract::{Presence, Purpose, Slot},
    kernel_abi::{HandleType, RawHandle, CLOCK_RIGHT_READ_NOW, ENDPOINT_RIGHT_INVOKE},
    namespace::InitialHandleSpec,
    package_service_requirements::ServiceRequirement,
    startup_abi::EntryContractId,
};

pub const UART_ENTRY_CONTRACT_ID: EntryContractId = match EntryContractId::new(*b"SOS.UART.v1!!!!!")
{
    Some(id) => id,
    None => panic!("UART entry"),
};
pub const UART_GRANTS_PROFILE: &str = "system.uart.v1";
pub const UART_DEVICE_SLOT: u32 = 6;
pub const UART_DEVICE_RIGHTS: u64 = DEVICE_RIGHT_MAP_MMIO | DEVICE_RIGHT_CONTROL;
pub const UART_BUFFER_BYTES: usize = 480;
pub const UART_IO_BYTES_PER_TURN: usize = 64;
pub const UART_CALL_TICKS: u64 = 100_000_000;
/// Source-owned foundation grant names; these numbers are not live object IDs.
pub const UART_CLOCK_GRANT: u64 = 1;
pub const UART_MM_GRANT: u64 = 2;

pub fn initial_handles() -> [RawHandle; 6] {
    let kinds = [
        HandleType::Process,
        HandleType::Namespace,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::ByteSink,
        HandleType::ByteSource,
    ];
    core::array::from_fn(|slot| RawHandle::new(slot as u32, 1, kinds[slot]).unwrap())
}

pub fn initial_handle_specs() -> [InitialHandleSpec; 4] {
    [
        (2, HandleType::Clock, CLOCK_RIGHT_READ_NOW),
        (3, HandleType::Endpoint, ENDPOINT_RIGHT_INVOKE),
        (4, HandleType::ByteSink, BYTE_SINK_KNOWN_RIGHTS),
        (5, HandleType::ByteSource, BYTE_SOURCE_KNOWN_RIGHTS),
    ]
    .map(|(slot, kind, rights)| InitialHandleSpec::new(slot, kind, rights).unwrap())
}

pub fn matches_initial_plan(plan: crate::namespace::CoreInitialPlan) -> bool {
    plan.entry_contract_id() == UART_ENTRY_CONTRACT_ID
        && plan.process_self_slot() == 0 && plan.namespace_slot() == 1
        && plan.process_self_rights() == crate::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
        && plan.namespace_rights() == (crate::namespace::RIGHT_READ | crate::namespace::RIGHT_REPORT_NODE_READY)
        && plan.extra_count() == 4
        && initial_handle_specs().iter().enumerate().all(|(index, spec)| plan.extra(index) == Some(*spec))
}

pub fn device_handle() -> RawHandle {
    RawHandle::new(UART_DEVICE_SLOT, 1, HandleType::Device).unwrap()
}

pub fn entry_slots(mm_interface: ServiceRequirement) -> [Slot; 6] {
    let kinds = [
        HandleType::Process,
        HandleType::Namespace,
        HandleType::Clock,
        HandleType::Endpoint,
        HandleType::ByteSink,
        HandleType::ByteSource,
    ];
    let purposes = [
        Purpose::ProcessSelf,
        Purpose::Namespace,
        Purpose::EntrySpecific,
        Purpose::EntrySpecific,
        Purpose::EntrySpecific,
        Purpose::EntrySpecific,
    ];
    core::array::from_fn(|slot| Slot {
        target_slot: slot as u32,
        kind: kinds[slot],
        purpose: purposes[slot],
        presence: Presence::Required,
        interface: if slot == 3 { Some(mm_interface) } else { None },
    })
}

/// Canonical declaration of the existing MM device-layout subset used by this foundation
/// client. The live endpoint and sealed Device binding still decide actual authority.
#[cfg(feature = "package-format")]
pub fn mm_interface() -> ServiceRequirement {
    crate::service_bindings::mm_bulk_interface()
}
