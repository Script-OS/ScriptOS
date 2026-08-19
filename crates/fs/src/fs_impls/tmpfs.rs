//! tmpfs is ramfs with registered name `"tmpfs"`.
//!
//! Asterinas: `pub(crate) type TmpFs = RamFs`.

pub use super::ramfs::{RamFs as TmpFs, RamInode as TmpInode, ARENA, NAME_MAX, NODES};

pub fn init() {
    super::ramfs::init();
}
