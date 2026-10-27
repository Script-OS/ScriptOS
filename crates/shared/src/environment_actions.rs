//! Public env Action. Only an actual transferred Session reference authorizes access.
use crate::{entry_contract::{Presence, Purpose, Slot}, kernel_abi::{HandleType, RawHandle}, startup_abi::EntryContractId};
pub const ENTRY_ID: EntryContractId = match EntryContractId::new(*b"SOS.ENVACT.v1!!!") { Some(id)=>id,None=>panic!("env Action Entry") };
pub const GRANTS_PROFILE: &str = "normal.environment-actions.v1";
pub fn initial_handles()->[RawHandle;10] { core::array::from_fn(|i| if i==6 {RawHandle::INVALID}
    else if i<9 {crate::shell_entry::initial_handles()[i]} else {RawHandle::new(9,1,HandleType::ServiceReference).unwrap()}) }
#[cfg(any(feature="package-format",feature="boot-handoff"))]
pub fn entry_slots()->[Slot;9] { let base=crate::shell_entry::entry_slots();core::array::from_fn(|i| if i<8 {base[if i<6{i}else{i+1}]}
    else {Slot{target_slot:9,kind:HandleType::ServiceReference,purpose:Purpose::EntrySpecific,presence:Presence::Required,interface:None}}) }
pub fn initial_handle_specs()->[crate::namespace::InitialHandleSpec;7] { let shell=crate::shell_entry::initial_handle_specs();
    [shell[0],shell[1],shell[2],shell[3],shell[5],shell[6],crate::namespace::InitialHandleSpec::new(9,HandleType::ServiceReference,crate::environment_service::SESSION_READ_COMMIT).unwrap()] }
pub const USAGE:&[u8]=b"env [commit]\r\n";
