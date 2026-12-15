//! VFS `Inode` abstraction — metadata, directory namespace ops, and random-access data I/O.
//!
//! Modeled after Linux `struct inode` + `inode_operations`:
//! - Separates stateless byte-addressed `Inode` operations (`read_at`, `write_at`, `truncate`)
//!   from stateful cursor/flags `OpenFile` descriptions (`vfs::file::OpenFile`).
//! - Separates `unlink` (non-directory removal) from `rmdir` (empty directory removal) and
//!   supports atomic within-superblock `rename`.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

/// Shared reference to an in-memory or synthesized VFS inode.
pub type InodeRef = Rc<dyn Inode>;

/// Fundamental VFS node type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NodeKind {
    File = 1,
    Dir = 2,
}

/// Uniform VFS inode attributes (`getattr`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeMeta {
    pub kind: NodeKind,
    pub size: u64,
    pub mtime: u64,
    pub ino: u64,
}

/// Typed directory entry returned by `Inode::readdir`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub ino: u64,
    pub name: String,
    pub kind: NodeKind,
}

impl DirEntry {
    #[inline]
    pub fn new(ino: u64, name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            ino,
            name: name.into(),
            kind,
        }
    }
}

/// Canonical VFS error taxonomy (maps 1-to-1 onto ScriptOS VFS wire error codes and POSIX errno).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfsError {
    /// `ENOENT`: No such file or directory.
    NotFound,
    /// `ENOTDIR`: Component or target is not a directory.
    NotADirectory,
    /// `EISDIR`: Target is a directory where a file was required.
    IsADirectory,
    /// `EEXIST`: Target entry already exists.
    AlreadyExists,
    /// `ENOTEMPTY`: Directory is not empty.
    NotEmpty,
    /// `ENOSPC`: Volume, quota, or node table exhausted.
    NoSpace,
    /// `EINVAL`: Malformed path, invalid offset/seek, or invalid flags.
    BadPath,
    /// `ENAMETOOLONG`: Path or filename exceeds maximum length.
    NameTooLong,
    /// `EROFS`: Mutation attempted on a read-only superblock or mount.
    ReadOnly,
    /// `EXDEV`: Cross-mount / cross-superblock link or rename.
    CrossDevice,
    /// `EBADF`: Invalid open file descriptor or incompatible open access mode.
    BadFd,
    /// `EMFILE`: Per-process or system open file table full.
    TooManyOpenFiles,
    /// `EACCES` / `CapDenied`: Outside confined principal's namespace fence or capability scope.
    PermissionDenied,
    /// `EIO`: Underlying block or CAS storage failure.
    Backend,
}

/// Decoupled VFS `Inode` contract.
///
/// Concrete filesystem drivers implement `Inode` without knowing about mount tables,
/// per-principal namespaces, capability checks, or open file cursors.
pub trait Inode: Any {
    /// Concrete `Any` reference enabling safe within-driver `rename` downcasting (`0` `unsafe`).
    fn as_any(&self) -> &dyn Any;

    /// Query canonical inode metadata (`ino`, `kind`, `size`, `mtime`).
    fn metadata(&self) -> Result<NodeMeta, VfsError>;

    #[inline]
    fn ino(&self) -> u64 {
        self.metadata().map(|m| m.ino).unwrap_or(0)
    }

    #[inline]
    fn kind(&self) -> NodeKind {
        self.metadata().map(|m| m.kind).unwrap_or(NodeKind::File)
    }

    #[inline]
    fn size(&self) -> u64 {
        self.metadata().map(|m| m.size).unwrap_or(0)
    }

    #[inline]
    fn mtime(&self) -> u64 {
        self.metadata().map(|m| m.mtime).unwrap_or(0)
    }

    // ---- Directory namespace operations ----

    /// Look up direct child `name` inside this directory inode.
    fn lookup(&self, _name: &str) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// Create a new direct child (`NodeKind::File` or `NodeKind::Dir`) inside this directory.
    fn create(&self, _name: &str, _kind: NodeKind, _mtime: u64) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// Remove a direct non-directory child entry from this directory.
    fn unlink(&self, _name: &str, _mtime: u64) -> Result<(), VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// Remove an empty direct child directory from this directory.
    fn rmdir(&self, _name: &str, _mtime: u64) -> Result<(), VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// Atomically rename/move `old_name` under `self` to `new_name` under `new_dir`
    /// within the same `FileSystem` superblock.
    fn rename(
        &self,
        _old_name: &str,
        _new_dir: &dyn Inode,
        _new_name: &str,
        _mtime: u64,
    ) -> Result<(), VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// Enumerate directory entries starting from `offset` (excluding `.` and `..`).
    fn readdir(&self, _offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        Err(VfsError::NotADirectory)
    }

    /// For bind-mount wrapper roots (`SubtreeFs`), materialize and return the underlying concrete
    /// driver directory inode so `rename` always pairs two concrete inodes of the same driver.
    fn materialize_dir(&self, _mtime: u64) -> Result<Option<InodeRef>, VfsError> {
        Ok(None)
    }

    // ---- Regular-file byte I/O operations ----

    /// Read up to `buf.len()` bytes starting at `offset` (`0` on/past EOF).
    fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> Result<usize, VfsError> {
        Err(VfsError::IsADirectory)
    }

    /// Write `buf` at `offset` (zero-filling any sparse gap if `offset > size`),
    /// preserving any existing trailing bytes beyond `offset + buf.len()`.
    /// Use `truncate` explicitly when `O_TRUNC` whole-file replacement is desired.
    fn write_at(&self, _offset: u64, _buf: &[u8], _mtime: u64) -> Result<usize, VfsError> {
        Err(VfsError::IsADirectory)
    }

    /// Resize regular file to `size` bytes (truncating tail or zero-extending).
    fn truncate(&self, _size: u64, _mtime: u64) -> Result<(), VfsError> {
        Err(VfsError::IsADirectory)
    }

    /// Flush file data/metadata to backing store.
    fn fsync(&self) -> Result<(), VfsError> {
        Ok(())
    }
}
