//! [`FileSystem`] — Asterinas `vfs/fs_apis/file_system.rs` subset.

use super::inode::InodeRef;

/// Per-FS flags. Hand-rolled — this crate has no `bitflags` dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsFlags(u32);

impl FsFlags {
    pub const RDONLY: Self = Self(1 << 0);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// One mounted filesystem instance.
pub trait FileSystem {
    fn name(&self) -> &'static str;

    fn root_inode(&self) -> InodeRef;

    fn flags(&self) -> FsFlags {
        FsFlags::empty()
    }

    fn sync(&self) -> Result<(), super::inode::VfsError> {
        Ok(())
    }
}
