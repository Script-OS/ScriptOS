//! The ordinary interactive shell's first launch contract.
use crate::{
    entry_contract::{Presence, Purpose, Slot},
    kernel_abi::{HandleType, RawHandle},
    startup_abi::EntryContractId,
};

pub const ENTRY_ID: EntryContractId = match EntryContractId::new(*b"SOS.SHELL.v1!!!!") {
    Some(id) => id,
    None => panic!("shell Entry"),
};
pub const ENVIRONMENT_KEYS: [&str; 5] = ["FOO", "HOME", "LANG", "PATH", "TERM"];
/// Materialize the same keys at the live PIC base instead of retaining static string pointers.
pub fn environment_keys() -> [&'static str; 5] {
    let bytes = core::hint::black_box(b"FOOHOMELANGPATHTERM");
    [(0, 3), (3, 7), (7, 11), (11, 15), (15, 19)]
        .map(|(start, end)| core::str::from_utf8(&bytes[start..end]).unwrap())
}
pub const GRANTS_PROFILE: &str = "normal.shell.v1";

/// Roles selected by the ordinary Source; their objects come from the live owner.
pub fn initial_handle_specs() -> [crate::namespace::InitialHandleSpec; 7] {
    use crate::{byte_stream::*, kernel_abi::*};
    [
        (2, HandleType::Clock, CLOCK_RIGHT_READ_NOW),
        (3, HandleType::ByteSource, BYTE_SOURCE_RIGHT_READ | BYTE_SOURCE_RIGHT_WAIT),
        (4, HandleType::ByteSink, BYTE_SINK_RIGHT_WRITE | BYTE_SINK_RIGHT_WAIT),
        (5, HandleType::ByteSink, BYTE_SINK_RIGHT_WRITE | BYTE_SINK_RIGHT_WAIT),
        (6, HandleType::Endpoint, ENDPOINT_RIGHT_INVOKE),
        (7, HandleType::Endpoint, ENDPOINT_RIGHT_INVOKE),
        (8, HandleType::Endpoint, ENDPOINT_RIGHT_INVOKE),
    ].map(|(slot, kind, rights)| crate::namespace::InitialHandleSpec::new(slot, kind, rights).unwrap())
}

pub fn initial_handles() -> [RawHandle; 9] {
    let kinds = [
        HandleType::Process,
        HandleType::Namespace,
        HandleType::Clock,
        HandleType::ByteSource,
        HandleType::ByteSink,
        HandleType::ByteSink,
        HandleType::Endpoint,
        HandleType::Endpoint,
        HandleType::Endpoint,
    ];
    core::array::from_fn(|i| RawHandle::new(i as u32, 1, kinds[i]).unwrap())
}

#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn entry_slots() -> [Slot; 9] {
    let handles = initial_handles();
    let purposes = [
        Purpose::ProcessSelf,
        Purpose::Namespace,
        Purpose::EntrySpecific,
        Purpose::StandardInput,
        Purpose::StandardOutput,
        Purpose::StandardError,
        Purpose::EntrySpecific,
        Purpose::EntrySpecific,
        Purpose::EntrySpecific,
    ];
    core::array::from_fn(|i| Slot {
        target_slot: i as u32,
        kind: handles[i].decode().unwrap().kind,
        purpose: purposes[i],
        presence: Presence::Required,
        interface: match i {
            6 => Some(crate::vfs_service::interface()),
            7 => Some(crate::environment_service::interface()),
            8 => Some(crate::service_bindings::mm_bulk_interface()),
            _ => None,
        },
    })
}
