//! VFS SuperBlock (`FileSystem`) abstraction & filesystem-wide statistics (`StatFs`).
//!
//! Modeled after Linux `struct super_block` + `struct kstatfs`:
//! decouples volume-level lifecycle, flags, and capacity accounting from individual inodes
//! and from per-principal mount namespaces.

use alloc::rc::Rc;

use super::inode::{InodeRef, VfsError};

/// Reference-counted handle to a mounted filesystem (`SuperBlock`) instance.
pub type FsRef = Rc<dyn FileSystem>;

/// SuperBlock / mount capability flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FsFlags(u32);

impl FsFlags {
    /// Read-only filesystem or read-only mount view (`MS_RDONLY`).
    pub const RDONLY: Self = Self(1 << 0);
    /// Volatile in-memory backing (`ramfs` / `tmpfs`); discarded on reboot or VFS restart.
    pub const VOLATILE: Self = Self(1 << 1);
    /// Synthetic / pseudo filesystem (`romfs`, `mntfs`, `appfs`, `depsfs`).
    pub const SYNTHETIC: Self = Self(1 << 2);
    /// Content-addressed versioned filesystem (`lorefs`).
    pub const VERSIONED: Self = Self(1 << 3);

    #[inline]
    pub const fn empty() -> Self {
        Self(0)
    }

    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
    }

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    #[inline]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[inline]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[inline]
    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// Filesystem-level capacity and inode statistics (analogous to Linux `struct kstatfs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatFs {
    /// Short driver type name (e.g. `"lorefs"`, `"ramfs"`, `"fat32"`, `"sysimg"`, `"pkgfs"`).
    pub fs_type: &'static str,
    /// Fundamental block size in bytes (`512` or `4096`; `1` for byte-accounted arenas).
    pub bsize: u32,
    /// Total data blocks in filesystem / quota (`0` if synthetic/unbounded).
    pub blocks: u64,
    /// Free blocks in filesystem.
    pub bfree: u64,
    /// Free blocks available to unprivileged callers.
    pub bavail: u64,
    /// Total live file/directory nodes (or total slots when bounded).
    pub files: u64,
    /// Free inode slots (`0` if dynamically allocated or read-only).
    pub ffree: u64,
    /// Effective filesystem flags.
    pub flags: FsFlags,
    /// Maximum single component filename length in bytes.
    pub namelen: u32,
}

impl StatFs {
    #[inline]
    pub const fn synthetic(fs_type: &'static str, flags: FsFlags, files: u64, bytes: u64) -> Self {
        Self {
            fs_type,
            bsize: 1,
            blocks: bytes,
            bfree: 0,
            bavail: 0,
            files,
            ffree: 0,
            flags: flags.union(FsFlags::SYNTHETIC),
            namelen: 127,
        }
    }
}

/// Mounted filesystem (`SuperBlock`) contract.
pub trait FileSystem {
    /// Filesystem driver identifier (`"lorefs"`, `"ramfs"`, `"fat32"`, etc.).
    fn fs_type(&self) -> &'static str;

    /// Root directory inode of this filesystem instance.
    fn root_inode(&self) -> InodeRef;

    /// Intrinsic superblock flags (combined with per-mount flags by `MountNamespace`).
    fn flags(&self) -> FsFlags {
        FsFlags::empty()
    }

    /// Query live capacity, block usage, and inode counts.
    fn statfs(&self) -> Result<StatFs, VfsError> {
        Ok(StatFs::synthetic(self.fs_type(), self.flags(), 0, 0))
    }

    /// Flush any buffered dirty state to underlying storage.
    fn sync_fs(&self) -> Result<(), VfsError> {
        Ok(())
    }
}
