//! Per-principal `MountNamespace` & `VfsMount` — unified VFS routing and mountpoint synthesis.
//!
//! Modeled after Linux `struct mnt_namespace` + `struct vfsmount`:
//! - Longest-prefix mount resolution across arbitrary dynamic mount tables;
//! - Automatic child-mountpoint directory projection during `readdir` (eliminating hardcoded
//!   root `ls /` or `/mnt` special cases);
//! - Centralized `FsFlags::RDONLY` (`EROFS`) enforcement before invoking driver mutations;
//! - Centralized cross-mount `VfsError::CrossDevice` (`EXDEV`) enforcement on `rename`;
//! - Configurable `unmounted_error` (`VfsError::PermissionDenied` for confined ADR-T2 7-root
//!   package namespaces where `/` is intentionally unmounted).

use alloc::string::String;
use alloc::vec::Vec;

use super::dentry::{
    parent_and_name, strip_mount, validate_abs_path, walk_fs, Dentry, VFS_PATH_MAX,
};
use super::file::{OpenFile, OpenFlags};
use super::inode::{DirEntry, NodeKind, NodeMeta, VfsError};
use super::superblock::{FileSystem, FsFlags, FsRef, StatFs};

/// Single mount entry binding a canonical mountpoint prefix to a `FileSystem` superblock.
#[derive(Clone)]
pub struct VfsMount {
    pub mount_id: u16,
    pub mountpoint: String,
    pub fs: FsRef,
    pub mount_flags: FsFlags,
}

impl VfsMount {
    #[inline]
    pub fn effective_flags(&self) -> FsFlags {
        self.fs.flags().union(self.mount_flags)
    }

    #[inline]
    pub fn is_readonly(&self) -> bool {
        self.effective_flags().contains(FsFlags::RDONLY)
    }
}

/// Resolved mount match for a canonical absolute path.
pub struct ResolvedMount<'a> {
    pub mount: &'a VfsMount,
    pub rel: &'a str,
}

/// Per-principal VFS mount namespace and unified operation router.
pub struct MountNamespace {
    mounts: Vec<VfsMount>,
    next_id: u16,
    path_max: usize,
    unmounted_error: VfsError,
}

impl MountNamespace {
    /// Create an empty namespace. `unmounted_error` is returned whenever a path does not match
    /// any mountpoint (e.g. `VfsError::PermissionDenied` for confined 7-root packages).
    pub const fn new(unmounted_error: VfsError) -> Self {
        Self {
            mounts: Vec::new(),
            next_id: 1,
            path_max: VFS_PATH_MAX,
            unmounted_error,
        }
    }

    #[inline]
    pub fn with_path_max(mut self, path_max: usize) -> Self {
        self.path_max = path_max;
        self
    }

    /// Mount `fs` at canonical `mountpoint` (`"/"` or `"/mnt/disk"`).
    /// Replaces any existing mount at the exact same `mountpoint` and keeps mounts sorted by
    /// descending prefix length so longest-prefix resolution is O(M) without ambiguity.
    pub fn mount(
        &mut self,
        mountpoint: &str,
        fs: FsRef,
        mount_flags: FsFlags,
    ) -> Result<u16, VfsError> {
        validate_abs_path(mountpoint, self.path_max)?;
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        if let Some(existing) = self.mounts.iter_mut().find(|m| m.mountpoint == mountpoint) {
            existing.mount_id = id;
            existing.fs = fs;
            existing.mount_flags = mount_flags;
            return Ok(id);
        }
        self.mounts.push(VfsMount {
            mount_id: id,
            mountpoint: String::from(mountpoint),
            fs,
            mount_flags,
        });
        self.mounts
            .sort_by(|a, b| b.mountpoint.len().cmp(&a.mountpoint.len()));
        Ok(id)
    }

    #[inline]
    pub fn mounts(&self) -> &[VfsMount] {
        &self.mounts
    }

    /// Match a validated canonical path against the longest matching mountpoint.
    pub fn resolve_mount<'a>(&'a self, abs_path: &'a str) -> Result<ResolvedMount<'a>, VfsError> {
        validate_abs_path(abs_path, self.path_max)?;
        for m in &self.mounts {
            if let Some(rel) = strip_mount(abs_path, &m.mountpoint) {
                return Ok(ResolvedMount { mount: m, rel });
            }
        }
        Err(self.unmounted_error)
    }

    /// Resolve `abs_path` to a live `Dentry` (`mount_id`, `effective_flags`, `InodeRef`).
    ///
    /// Also synthesizes virtual intermediate mountpoint directories if a child mount exists
    /// deeper than `abs_path` on a mount whose backing filesystem doesn't store that stub dir.
    pub fn lookup_dentry(&self, abs_path: &str) -> Result<Dentry, VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        match walk_fs(resolved.mount.fs.as_ref(), resolved.rel) {
            Ok(inode) => Ok(Dentry {
                mount_id: resolved.mount.mount_id,
                mount_flags: resolved.mount.effective_flags(),
                abs_path: String::from(abs_path),
                rel_path: String::from(resolved.rel),
                inode,
            }),
            Err(VfsError::NotFound) if self.has_strict_child_mount(abs_path) => {
                // Virtual directory stub covering an active deeper mountpoint (e.g. `/mnt/sub/fs`).
                let stub = super::subtree::SyntheticRootFs::new("mnt-stub", 0xFFFF_0000);
                Ok(Dentry {
                    mount_id: resolved.mount.mount_id,
                    mount_flags: resolved.mount.effective_flags().union(FsFlags::RDONLY),
                    abs_path: String::from(abs_path),
                    rel_path: String::from(resolved.rel),
                    inode: stub.root_inode(),
                })
            }
            Err(e) => Err(e),
        }
    }

    fn has_strict_child_mount(&self, dir_abs: &str) -> bool {
        self.mounts.iter().any(|m| {
            m.mountpoint != dir_abs
                && strip_mount(&m.mountpoint, dir_abs)
                    .is_some_and(|rest| rest != "/" && rest.starts_with('/'))
        })
    }

    /// Query `NodeMeta` (`stat`) for `abs_path`.
    pub fn stat(&self, abs_path: &str) -> Result<NodeMeta, VfsError> {
        self.lookup_dentry(abs_path)?.inode.metadata()
    }

    /// Query `StatFs` for the superblock mounted at or covering `abs_path`.
    pub fn statfs(&self, abs_path: &str) -> Result<StatFs, VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        let mut st = resolved.mount.fs.statfs()?;
        st.flags = st.flags.union(resolved.mount.effective_flags());
        Ok(st)
    }

    /// List directory entries at `abs_path`, automatically projecting direct child mountpoints
    /// as `NodeKind::Dir` entries without duplicates.
    pub fn readdir(&self, abs_path: &str) -> Result<Vec<DirEntry>, VfsError> {
        let dentry = self.lookup_dentry(abs_path)?;
        if dentry.inode.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let mut entries = dentry.inode.readdir(0)?;
        for m in &self.mounts {
            if m.mountpoint == abs_path {
                continue;
            }
            if let Some(rest) = strip_mount(&m.mountpoint, abs_path) {
                let sub = rest.strip_prefix('/').unwrap_or(rest);
                if sub.is_empty() {
                    continue;
                }
                let first_comp = sub.split('/').next().unwrap_or("");
                if first_comp.is_empty() {
                    continue;
                }
                if let Some(existing) = entries.iter_mut().find(|e| e.name == first_comp) {
                    existing.kind = NodeKind::Dir;
                } else {
                    let ino = if !sub.contains('/') {
                        m.fs.root_inode().ino()
                    } else {
                        0xFFFF_0000
                    };
                    entries.push(DirEntry::new(ino, first_comp, NodeKind::Dir));
                }
            }
        }
        Ok(entries)
    }

    /// Open a stateful `OpenFile` handle according to `flags` (`CREAT`, `EXCL`, `TRUNC`,
    /// `APPEND`, `DIRECTORY`, `RDONLY`/`WRONLY`/`RDWR`).
    pub fn open(
        &self,
        abs_path: &str,
        flags: OpenFlags,
        safe_scoped: bool,
        mtime: u64,
    ) -> Result<OpenFile, VfsError> {
        if !flags.readable() && !flags.writable() {
            return Err(VfsError::BadPath);
        }
        let resolved = self.resolve_mount(abs_path)?;
        let eff_flags = resolved.mount.effective_flags();
        if flags.mutates_on_open() && eff_flags.contains(FsFlags::RDONLY) {
            return Err(VfsError::ReadOnly);
        }

        let inode = match walk_fs(resolved.mount.fs.as_ref(), resolved.rel) {
            Ok(existing) => {
                if flags.contains(OpenFlags::CREAT) && flags.contains(OpenFlags::EXCL) {
                    return Err(VfsError::AlreadyExists);
                }
                let kind = existing.kind();
                if flags.contains(OpenFlags::DIRECTORY) && kind != NodeKind::Dir {
                    return Err(VfsError::NotADirectory);
                }
                if kind == NodeKind::Dir && (flags.writable() || flags.contains(OpenFlags::TRUNC)) {
                    return Err(VfsError::IsADirectory);
                }
                if flags.contains(OpenFlags::TRUNC) {
                    existing.truncate(0, mtime)?;
                }
                existing
            }
            Err(VfsError::NotFound) if flags.contains(OpenFlags::CREAT) => {
                if flags.contains(OpenFlags::DIRECTORY) {
                    return Err(VfsError::NotFound);
                }
                if eff_flags.contains(FsFlags::RDONLY) {
                    return Err(VfsError::ReadOnly);
                }
                let Some((parent_rel, leaf)) = parent_and_name(resolved.rel) else {
                    return Err(VfsError::IsADirectory);
                };
                let parent = walk_fs(resolved.mount.fs.as_ref(), parent_rel)?;
                if parent.kind() != NodeKind::Dir {
                    return Err(VfsError::NotADirectory);
                }
                parent.create(leaf, NodeKind::File, mtime)?
            }
            Err(VfsError::NotFound) if self.has_strict_child_mount(abs_path) => {
                if flags.writable() || flags.contains(OpenFlags::TRUNC) {
                    return Err(VfsError::IsADirectory);
                }
                super::subtree::SyntheticRootFs::new("mnt-stub", 0xFFFF_0000).root_inode()
            }
            Err(e) => return Err(e),
        };

        let dentry = Dentry {
            mount_id: resolved.mount.mount_id,
            mount_flags: eff_flags,
            abs_path: String::from(abs_path),
            rel_path: String::from(resolved.rel),
            inode,
        };
        Ok(OpenFile::new(dentry, flags, safe_scoped))
    }

    /// Stateless path `pread` convenience wrapper over the VFS core.
    pub fn read_at(&self, abs_path: &str, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let dentry = self.lookup_dentry(abs_path)?;
        if dentry.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        dentry.inode.read_at(offset, buf)
    }

    /// Unified path `pwrite` / create-on-write operation across ALL writable filesystems:
    /// - Enforces `FsFlags::RDONLY` (`EROFS`) uniformly;
    /// - Creates leaf regular file if missing (`O_CREAT`);
    /// - Truncates when `truncate_first` is requested (e.g. `offset == 0` whole-file replace);
    /// - Appends at EOF when `append` is `true`, otherwise writes at `offset`.
    pub fn write_path(
        &self,
        abs_path: &str,
        offset: u64,
        append: bool,
        truncate_first: bool,
        data: &[u8],
        mtime: u64,
    ) -> Result<usize, VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        if resolved.mount.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        let inode = match walk_fs(resolved.mount.fs.as_ref(), resolved.rel) {
            Ok(existing) => {
                if existing.kind() == NodeKind::Dir {
                    return Err(VfsError::IsADirectory);
                }
                if truncate_first {
                    existing.truncate(0, mtime)?;
                }
                existing
            }
            Err(VfsError::NotFound) => {
                let Some((parent_rel, leaf)) = parent_and_name(resolved.rel) else {
                    return Err(VfsError::IsADirectory);
                };
                let parent = walk_fs(resolved.mount.fs.as_ref(), parent_rel)?;
                if parent.kind() != NodeKind::Dir {
                    return Err(VfsError::NotADirectory);
                }
                parent.create(leaf, NodeKind::File, mtime)?
            }
            Err(e) => return Err(e),
        };
        if data.is_empty() && truncate_first && !append && offset == 0 {
            return Ok(0);
        }
        let target_off = if append {
            inode.metadata()?.size
        } else {
            offset
        };
        inode.write_at(target_off, data, mtime)
    }

    /// Resize a regular file by path (`truncate(2)`).
    pub fn truncate(&self, abs_path: &str, size: u64, mtime: u64) -> Result<(), VfsError> {
        let dentry = self.lookup_dentry(abs_path)?;
        if dentry.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        if dentry.inode.kind() == NodeKind::Dir {
            return Err(VfsError::IsADirectory);
        }
        dentry.inode.truncate(size, mtime)
    }

    /// Create a directory at `abs_path`.
    pub fn mkdir(&self, abs_path: &str, mtime: u64) -> Result<(), VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        if resolved.mount.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        let Some((parent_rel, leaf)) = parent_and_name(resolved.rel) else {
            return Err(VfsError::AlreadyExists);
        };
        if self.has_strict_child_mount(abs_path) {
            return Err(VfsError::AlreadyExists);
        }
        let parent = walk_fs(resolved.mount.fs.as_ref(), parent_rel)?;
        if parent.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        parent.create(leaf, NodeKind::Dir, mtime)?;
        Ok(())
    }

    /// Remove a regular file (`unlink(2)`). Always returns `IsADirectory` on directories.
    pub fn unlink(&self, abs_path: &str, mtime: u64) -> Result<(), VfsError> {
        self.remove(abs_path, false, mtime)
    }

    /// Remove a regular file (`unlink`) or, if `allow_empty_dir` is `true`, an empty directory.
    /// Active mountpoints and mount roots cannot be removed.
    pub fn remove(
        &self,
        abs_path: &str,
        allow_empty_dir: bool,
        mtime: u64,
    ) -> Result<(), VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        if resolved.mount.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        let Some((parent_rel, leaf)) = parent_and_name(resolved.rel) else {
            return Err(VfsError::IsADirectory);
        };
        if self.has_strict_child_mount(abs_path) {
            return Err(VfsError::IsADirectory);
        }
        let parent = walk_fs(resolved.mount.fs.as_ref(), parent_rel)?;
        if parent.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let target = parent.lookup(leaf)?;
        if target.kind() == NodeKind::Dir {
            if !allow_empty_dir {
                return Err(VfsError::IsADirectory);
            }
            parent.rmdir(leaf, mtime)
        } else {
            parent.unlink(leaf, mtime)
        }
    }

    /// Remove an empty directory (`rmdir(2)`). Returns `NotADirectory` on regular files and
    /// `NotEmpty` on non-empty directories.
    pub fn rmdir(&self, abs_path: &str, mtime: u64) -> Result<(), VfsError> {
        let resolved = self.resolve_mount(abs_path)?;
        if resolved.mount.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        let Some((parent_rel, leaf)) = parent_and_name(resolved.rel) else {
            return Err(VfsError::NotEmpty);
        };
        if self.has_strict_child_mount(abs_path) {
            return Err(VfsError::NotEmpty);
        }
        let parent = walk_fs(resolved.mount.fs.as_ref(), parent_rel)?;
        if parent.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let target = parent.lookup(leaf)?;
        if target.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        parent.rmdir(leaf, mtime)
    }

    /// Atomically rename/move `src_abs` to `dst_abs` within the same mount (`EXDEV` across mounts).
    pub fn rename(&self, src_abs: &str, dst_abs: &str, mtime: u64) -> Result<(), VfsError> {
        let src_res = self.resolve_mount(src_abs)?;
        let dst_res = self.resolve_mount(dst_abs)?;
        if src_res.mount.is_readonly() || dst_res.mount.is_readonly() {
            return Err(VfsError::ReadOnly);
        }
        if src_res.mount.mount_id != dst_res.mount.mount_id {
            return Err(VfsError::CrossDevice);
        }
        if self.has_strict_child_mount(src_abs) || self.has_strict_child_mount(dst_abs) {
            return Err(VfsError::CrossDevice);
        }
        let Some((src_parent_rel, old_name)) = parent_and_name(src_res.rel) else {
            return Err(VfsError::CrossDevice);
        };
        let Some((dst_parent_rel, new_name)) = parent_and_name(dst_res.rel) else {
            return Err(VfsError::CrossDevice);
        };
        if src_abs == dst_abs {
            // Verify source exists; self-rename of an existing entry is a POSIX no-op.
            let _ = walk_fs(src_res.mount.fs.as_ref(), src_res.rel)?;
            return Ok(());
        }
        // Reject moving a directory into a subdirectory of itself (`/a/b` -> `/a/b/c`).
        if strip_mount(src_abs, dst_abs).is_some_and(|rest| rest != "/") {
            return Err(VfsError::BadPath);
        }
        let src_parent_raw = walk_fs(src_res.mount.fs.as_ref(), src_parent_rel)?;
        let dst_parent_raw = walk_fs(dst_res.mount.fs.as_ref(), dst_parent_rel)?;
        if src_parent_raw.kind() != NodeKind::Dir || dst_parent_raw.kind() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let src_parent = src_parent_raw
            .materialize_dir(mtime)?
            .unwrap_or(src_parent_raw);
        let dst_parent = dst_parent_raw
            .materialize_dir(mtime)?
            .unwrap_or(dst_parent_raw);
        src_parent.rename(old_name, dst_parent.as_ref(), new_name, mtime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_impls::ramfs::RamFs;
    use alloc::rc::Rc;

    #[test]
    fn rename_rejects_moving_dir_into_own_descendant_and_ro_cross_mount() {
        let mut ns = MountNamespace::new(VfsError::PermissionDenied);
        let data: FsRef = Rc::new(RamFs::new());
        let ro: FsRef = Rc::new(RamFs::new());
        ns.mount("/data", data, FsFlags::empty()).unwrap();
        ns.mount("/ro", ro, FsFlags::RDONLY).unwrap();

        ns.mkdir("/data/a", 1).unwrap();
        ns.mkdir("/data/a/b", 1).unwrap();
        assert_eq!(
            ns.rename("/data/a", "/data/a/b/sub", 2),
            Err(VfsError::BadPath)
        );
        assert_eq!(ns.rename("/data/a", "/ro/a", 2), Err(VfsError::ReadOnly));
        assert_eq!(ns.rename("/ro/x", "/data/x", 2), Err(VfsError::ReadOnly));
    }
}
