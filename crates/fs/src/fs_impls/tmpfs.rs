//! tmpfs is the RamFs backend selected by the VFS mount table.
//!
//! Asterinas: `pub(crate) type TmpFs = RamFs`.

pub use super::ramfs::{RamFs as TmpFs, RamInode as TmpInode, ARENA, NAME_MAX, NODES};
