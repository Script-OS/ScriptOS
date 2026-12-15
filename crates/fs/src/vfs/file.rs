//! Stateful VFS `OpenFile` descriptions & per-process file descriptor table (`FdTable`).
//!
//! Modeled after Linux `struct file` + `struct files_struct`:
//! - `Inode` is stateless and shared across callers;
//! - `OpenFile` owns per-open access flags (`O_RDONLY`/`O_WRONLY`/`O_RDWR`/`O_APPEND`/`O_DIRECTORY`),
//!   mount flags (`RDONLY`), canonical path metadata (for timeboxed `/safe` lease re-verification),
//!   and the mutable byte/entry cursor `offset`;
//! - `FdTable` binds integer file descriptors (`>= FIRST_USER_FD = 3`) per process (`pid`) and
//!   deterministically reclaims all open descriptors when a process exits (`close_pid`).

use alloc::string::String;
use alloc::vec::Vec;

use super::dentry::Dentry;
use super::inode::{DirEntry, InodeRef, NodeKind, NodeMeta, VfsError};
use super::superblock::FsFlags;

/// Lowest VFS file descriptor value handed out to user processes (`0..=2` reserved for stdio).
pub const FIRST_USER_FD: u32 = 3;
/// Maximum simultaneously open VFS file descriptors per process.
pub const MAX_FDS_PER_PROC: usize = 16;
/// Maximum process table slots per workspace (`0..32`).
pub const MAX_VFS_PROCS: usize = 32;

/// POSIX-shaped open mode and creation flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OpenFlags(u32);

impl OpenFlags {
    pub const RDONLY: Self = Self(1 << 0);
    pub const WRONLY: Self = Self(1 << 1);
    pub const RDWR: Self = Self(Self::RDONLY.0 | Self::WRONLY.0);
    pub const CREAT: Self = Self(1 << 2);
    pub const EXCL: Self = Self(1 << 3);
    pub const TRUNC: Self = Self(1 << 4);
    pub const APPEND: Self = Self(1 << 5);
    pub const DIRECTORY: Self = Self(1 << 6);

    #[inline]
    pub const fn empty() -> Self {
        Self(0)
    }

    #[inline]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    #[inline]
    pub const fn bits(self) -> u32 {
        self.0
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
    pub const fn readable(self) -> bool {
        self.contains(Self::RDONLY)
    }

    #[inline]
    pub const fn writable(self) -> bool {
        self.contains(Self::WRONLY)
    }

    #[inline]
    pub const fn mutates_on_open(self) -> bool {
        self.writable()
            || self.contains(Self::CREAT)
            || self.contains(Self::TRUNC)
            || self.contains(Self::EXCL)
    }
}

/// Cursor positioning mode for `OpenFile::seek`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SeekWhence {
    Set = 0,
    Cur = 1,
    End = 2,
}

impl SeekWhence {
    pub const fn from_u32(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Set),
            1 => Some(Self::Cur),
            2 => Some(Self::End),
            _ => None,
        }
    }
}

/// Stateful open file description (Linux `struct file`).
pub struct OpenFile {
    inode: InodeRef,
    mount_flags: FsFlags,
    flags: OpenFlags,
    offset: u64,
    abs_path: String,
    safe_scoped: bool,
}

impl OpenFile {
    pub fn new(dentry: Dentry, flags: OpenFlags, safe_scoped: bool) -> Self {
        Self {
            inode: dentry.inode,
            mount_flags: dentry.mount_flags,
            flags,
            offset: 0,
            abs_path: dentry.abs_path,
            safe_scoped,
        }
    }

    #[inline]
    pub fn inode(&self) -> &InodeRef {
        &self.inode
    }

    #[inline]
    pub fn flags(&self) -> OpenFlags {
        self.flags
    }

    #[inline]
    pub fn offset(&self) -> u64 {
        self.offset
    }

    #[inline]
    pub fn abs_path(&self) -> &str {
        &self.abs_path
    }

    #[inline]
    pub fn is_safe_scoped(&self) -> bool {
        self.safe_scoped
    }

    pub fn stat(&self) -> Result<NodeMeta, VfsError> {
        self.inode.metadata()
    }

    /// Read from the current cursor and advance `self.offset` by the number of bytes read.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, VfsError> {
        if !self.flags.readable() {
            return Err(VfsError::BadFd);
        }
        if self.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        let n = self.inode.read_at(self.offset, buf)?;
        self.offset = self.offset.saturating_add(n as u64);
        Ok(n)
    }

    /// Write at the current cursor (or at EOF when `OpenFlags::APPEND` is set) and advance cursor.
    pub fn write(&mut self, buf: &[u8], mtime: u64) -> Result<usize, VfsError> {
        if !self.flags.writable() {
            return Err(VfsError::BadFd);
        }
        if self.mount_flags.contains(FsFlags::RDONLY) {
            return Err(VfsError::ReadOnly);
        }
        if self.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        let target_off = if self.flags.contains(OpenFlags::APPEND) {
            self.inode.metadata()?.size
        } else {
            self.offset
        };
        let n = self.inode.write_at(target_off, buf, mtime)?;
        self.offset = target_off.saturating_add(n as u64);
        Ok(n)
    }

    /// Reposition the open file cursor (`lseek`).
    pub fn seek(&mut self, delta: i64, whence: SeekWhence) -> Result<u64, VfsError> {
        if self.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        let base: i128 = match whence {
            SeekWhence::Set => 0,
            SeekWhence::Cur => i128::from(self.offset),
            SeekWhence::End => i128::from(self.inode.metadata()?.size),
        };
        let next = base
            .checked_add(i128::from(delta))
            .ok_or(VfsError::BadPath)?;
        if next < 0 || next > i128::from(u64::MAX) {
            return Err(VfsError::BadPath);
        }
        self.offset = next as u64;
        Ok(self.offset)
    }

    /// Resize the underlying regular file (`ftruncate`).
    pub fn truncate(&mut self, size: u64, mtime: u64) -> Result<(), VfsError> {
        if !self.flags.writable() {
            return Err(VfsError::BadFd);
        }
        if self.mount_flags.contains(FsFlags::RDONLY) {
            return Err(VfsError::ReadOnly);
        }
        if self.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        self.inode.truncate(size, mtime)
    }

    /// Read directory entries and advance the entry cursor (when opened with `DIRECTORY`/`RDONLY`).
    pub fn readdir(&mut self) -> Result<Vec<DirEntry>, VfsError> {
        if !self.flags.readable() {
            return Err(VfsError::BadFd);
        }
        if self.inode.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let entries = self.inode.readdir(self.offset as usize)?;
        self.offset = self.offset.saturating_add(entries.len() as u64);
        Ok(entries)
    }

    pub fn sync(&self) -> Result<(), VfsError> {
        self.inode.fsync()
    }
}

/// Per-process table of active `OpenFile` handles (`0 <= pid < MAX_VFS_PROCS`).
pub struct FdTable {
    procs: [[Option<OpenFile>; MAX_FDS_PER_PROC]; MAX_VFS_PROCS],
}

impl FdTable {
    pub const fn new() -> Self {
        Self {
            procs: [const { [const { None }; MAX_FDS_PER_PROC] }; MAX_VFS_PROCS],
        }
    }

    /// Allocate the lowest free descriptor (`FIRST_USER_FD..FIRST_USER_FD + MAX_FDS_PER_PROC`)
    /// for `pid` and install `file`.
    pub fn insert(&mut self, pid: usize, file: OpenFile) -> Result<u32, VfsError> {
        let slots = self.procs.get_mut(pid).ok_or(VfsError::BadFd)?;
        for (idx, slot) in slots.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(file);
                return Ok(FIRST_USER_FD + idx as u32);
            }
        }
        Err(VfsError::TooManyOpenFiles)
    }

    #[inline]
    fn slot_index(fd: u32) -> Result<usize, VfsError> {
        let idx = fd.checked_sub(FIRST_USER_FD).ok_or(VfsError::BadFd)? as usize;
        if idx >= MAX_FDS_PER_PROC {
            return Err(VfsError::BadFd);
        }
        Ok(idx)
    }

    pub fn get(&self, pid: usize, fd: u32) -> Result<&OpenFile, VfsError> {
        let idx = Self::slot_index(fd)?;
        self.procs
            .get(pid)
            .and_then(|s| s[idx].as_ref())
            .ok_or(VfsError::BadFd)
    }

    pub fn get_mut(&mut self, pid: usize, fd: u32) -> Result<&mut OpenFile, VfsError> {
        let idx = Self::slot_index(fd)?;
        self.procs
            .get_mut(pid)
            .and_then(|s| s[idx].as_mut())
            .ok_or(VfsError::BadFd)
    }

    pub fn close(&mut self, pid: usize, fd: u32) -> Result<(), VfsError> {
        let idx = Self::slot_index(fd)?;
        let slot = self
            .procs
            .get_mut(pid)
            .and_then(|s| s.get_mut(idx))
            .ok_or(VfsError::BadFd)?;
        if slot.is_none() {
            return Err(VfsError::BadFd);
        }
        *slot = None;
        Ok(())
    }

    /// Deterministically close all open files owned by `pid` on process exit or fault.
    /// Returns the number of descriptors reclaimed.
    pub fn close_pid(&mut self, pid: usize) -> usize {
        let Some(slots) = self.procs.get_mut(pid) else {
            return 0;
        };
        let mut closed = 0;
        for slot in slots.iter_mut() {
            if slot.take().is_some() {
                closed += 1;
            }
        }
        closed
    }

    /// Count active open file descriptors for `pid`.
    pub fn open_count(&self, pid: usize) -> usize {
        self.procs
            .get(pid)
            .map_or(0, |s| s.iter().filter(|x| x.is_some()).count())
    }

    /// Gracefully sync and close all remaining open descriptors across all PIDs during VFS shutdown.
    pub fn close_all(&mut self) -> usize {
        let mut closed = 0;
        for slots in self.procs.iter_mut() {
            for slot in slots.iter_mut() {
                if let Some(f) = slot.take() {
                    let _ = f.sync();
                    closed += 1;
                }
            }
        }
        closed
    }

    /// Check whether any process holds an active `OpenFile` under `prefix` (for `umount` busy guard).
    pub fn has_open_under(&self, prefix: &str) -> bool {
        self.any_open_matching(prefix, |_| true)
    }

    /// Check whether any process holds an active writable `OpenFile` under `prefix` (for `ro` remount guard).
    pub fn has_open_writable_under(&self, prefix: &str) -> bool {
        self.any_open_matching(prefix, |of| of.flags().writable())
    }

    fn any_open_matching(&self, prefix: &str, pred: impl Fn(&OpenFile) -> bool) -> bool {
        for slots in &self.procs {
            for slot in slots {
                if let Some(of) = slot {
                    if !pred(of) {
                        continue;
                    }
                    let p = of.abs_path();
                    if prefix == "/" {
                        if p.starts_with('/') {
                            return true;
                        }
                    } else if p == prefix
                        || (p.len() > prefix.len()
                            && p.starts_with(prefix)
                            && p.as_bytes()[prefix.len()] == b'/')
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

impl Default for FdTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_impls::ramfs::RamFs;
    use crate::vfs::{FileSystem, FsFlags};

    #[test]
    fn has_open_under_matches_exact_segment_boundaries_and_clears_on_close() {
        let ram = RamFs::new();
        let root = ram.root_inode();
        let f = root.create("a.txt", NodeKind::File, 1).unwrap();
        let mut table = FdTable::new();
        let fd = table
            .insert(
                4,
                OpenFile::new(
                    Dentry {
                        mount_id: 1,
                        mount_flags: FsFlags::empty(),
                        abs_path: String::from("/mnt/work/a.txt"),
                        rel_path: String::from("/a.txt"),
                        inode: f,
                    },
                    OpenFlags::RDWR,
                    false,
                ),
            )
            .unwrap();
        assert!(table.has_open_under("/mnt/work"));
        assert!(table.has_open_under("/mnt/work/a.txt"));
        assert!(table.has_open_writable_under("/mnt/work"));
        assert!(!table.has_open_under("/mnt/worker"));
        assert!(!table.has_open_under("/mnt/disk"));
        table.close(4, fd).unwrap();
        assert!(!table.has_open_under("/mnt/work"));
    }
}
