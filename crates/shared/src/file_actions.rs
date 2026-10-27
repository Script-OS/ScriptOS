//! Ordinary public File Actions. argv[0] selects code; only actual VFS/cwd caps authorize it.
use crate::{
    entry_contract::{Presence, Purpose, Slot},
    kernel_abi::{HandleType, RawHandle},
    startup_abi::EntryContractId,
};
pub const ENTRY_ID: EntryContractId = match EntryContractId::new(*b"SOS.FILE.v1!!!!!") {
    Some(id) => id,
    None => panic!("File Entry"),
};
pub const GRANTS_PROFILE: &str = "normal.file-actions.v1";
pub fn initial_handles() -> [RawHandle; 10] {
    core::array::from_fn(|i| {
        if i == 7 {
            RawHandle::INVALID
        } else if i < 9 {
            crate::shell_entry::initial_handles()[i]
        } else {
            RawHandle::new(9, 1, HandleType::ServiceReference).unwrap()
        }
    })
}
#[cfg(any(feature = "package-format", feature = "boot-handoff"))]
pub fn entry_slots() -> [Slot; 9] {
    let base = crate::shell_entry::entry_slots();
    core::array::from_fn(|i| {
        if i < 8 {
            base[if i < 7 { i } else { 8 }]
        } else {
            Slot {
                target_slot: 9,
                kind: HandleType::ServiceReference,
                purpose: Purpose::EntrySpecific,
                presence: Presence::Required,
                interface: None,
            }
        }
    })
}
pub fn initial_handle_specs() -> [crate::namespace::InitialHandleSpec; 7] {
    let shell = crate::shell_entry::initial_handle_specs();
    [shell[0],shell[1],shell[2],shell[3],shell[4],shell[6],
        crate::namespace::InitialHandleSpec::new(9,HandleType::ServiceReference,3).unwrap()]
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Ls,
    Cat,
    Mkdir,
    Touch,
    Write,
    Cp,
    Mv,
    Rm,
    Ln,
}
impl Command {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "ls" => Self::Ls,
            "cat" => Self::Cat,
            "mkdir" => Self::Mkdir,
            "touch" => Self::Touch,
            "write" => Self::Write,
            "cp" => Self::Cp,
            "mv" => Self::Mv,
            "rm" => Self::Rm,
            "ln" => Self::Ln,
            _ => return None,
        })
    }
    pub const fn usage(self) -> &'static [u8] {
        match self {
            Self::Ls => b"ls [PATH]\r\n",
            Self::Cat => b"cat [PATH]\r\n",
            Self::Mkdir => b"mkdir PATH\r\n",
            Self::Touch => b"touch PATH\r\n",
            Self::Write => b"write PATH [TEXT]\r\n",
            Self::Cp => b"cp SOURCE DESTINATION\r\n",
            Self::Mv => b"mv SOURCE DESTINATION\r\n",
            Self::Rm => b"rm PATH\r\n",
            Self::Ln => b"ln -s TARGET LINK\r\n",
        }
    }
    pub fn valid(self, argc: usize) -> bool {
        match self {
            Self::Ls | Self::Cat => matches!(argc, 1 | 2),
            Self::Write => matches!(argc, 2 | 3),
            Self::Cp | Self::Mv => argc == 3,
            Self::Ln => argc == 4,
            _ => argc == 2,
        }
    }
}
