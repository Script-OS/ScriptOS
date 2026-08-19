//! [`Inode`] + [`FileOps`] — Asterinas `vfs/fs_apis/inode.rs` subset.
//!
//! ScriptOS metadata this wave: kind / size / mtime / virtual `ino`.
//! No uid/gid/mode/xattr/VMO.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// Shared inode handle. Single-hart: `Rc`. Kernel seam later: `Arc` + Sync.
pub type InodeRef = Rc<dyn Inode>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    File = 1,
    Dir = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeMeta {
    pub kind: NodeKind,
    pub size: u64,
    pub mtime: u64,
    pub ino: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfsError {
    NotFound,
    NotADirectory,
    IsADirectory,
    AlreadyExists,
    NoSpace,
    BadPath,
    NameTooLong,
    ReadOnly,
    Backend,
}

/// Byte I/O. Directory defaults are `NotADirectory`.
pub trait FileOps {
    fn read_at(&self, _offset: u64, _buf: &mut [u8]) -> Result<usize, VfsError> {
        Err(VfsError::IsADirectory)
    }

    fn write_at(&self, _offset: u64, _buf: &[u8]) -> Result<usize, VfsError> {
        Err(VfsError::IsADirectory)
    }

    /// `offset == 0` = full listing. Nonzero = skip N entries (this wave).
    fn readdir_at(&self, _offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        Err(VfsError::NotADirectory)
    }
}

/// Virtual inode. lorefs synthesizes these; ramfs/FAT own real ones.
pub trait Inode: FileOps {
    fn ino(&self) -> u64;
    fn type_(&self) -> NodeKind;
    fn size(&self) -> u64;
    fn mtime(&self) -> u64;

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: self.type_(),
            size: self.size(),
            mtime: self.mtime(),
            ino: self.ino(),
        })
    }

    fn lookup(&self, _name: &str) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotADirectory)
    }

    fn create(&self, _name: &str, _kind: NodeKind) -> Result<InodeRef, VfsError> {
        Err(VfsError::NotADirectory)
    }

    fn unlink(&self, _name: &str) -> Result<(), VfsError> {
        Err(VfsError::NotADirectory)
    }

    fn rmdir(&self, _name: &str) -> Result<(), VfsError> {
        Err(VfsError::NotADirectory)
    }

    fn resize(&self, _new_size: u64) -> Result<(), VfsError> {
        Err(VfsError::IsADirectory)
    }
}
