//! Bind-mount (`SubtreeFs`, Linux `MS_BIND` equivalent) and `SyntheticRootFs` container mounts.
//!
//! Enables per-principal 7-root namespaces (e.g. mounting `/data` onto `LoreFs:/data` and
//! `/safe/<pkg>` onto `LoreFs:/pkg/<pkg>`) and synthetic mountpoint containers (`/mnt`)
//! without leaking special cases into the VFS router or concrete filesystem drivers.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

use super::dentry::{join_path, validate_component, walk_fs};
use super::inode::{DirEntry, Inode, InodeRef, NodeKind, NodeMeta, VfsError};
use super::superblock::{FileSystem, FsFlags, FsRef, StatFs};

/// Projects a subtree (`sub_root`, e.g. `"/data"` or `"/pkg/vault"`) of `base` as a standalone
/// `FileSystem` root (`"/"`).
///
/// When `lazy_create_root` is `true`, read/stat/readdir before `sub_root` exists in `base`
/// transparently behave as an empty directory (returning `NotFound` for children without
/// polluting `base` with empty directories), while the first mutation (`create`) automatically
/// materializes the `sub_root` directory chain in `base`.
pub struct SubtreeFs {
    base: FsRef,
    sub_root: String,
    flags: FsFlags,
    lazy_create_root: bool,
}

impl SubtreeFs {
    pub fn new(
        base: FsRef,
        sub_root: impl Into<String>,
        flags: FsFlags,
        lazy_create_root: bool,
    ) -> Self {
        let mut s = sub_root.into();
        if s.len() > 1 && s.ends_with('/') {
            s.pop();
        }
        Self {
            flags: base.flags().union(flags),
            base,
            sub_root: s,
            lazy_create_root,
        }
    }

    fn ensure_chain(&self, mtime: u64) -> Result<InodeRef, VfsError> {
        let mut cur = self.base.root_inode();
        if self.sub_root == "/" {
            return Ok(cur);
        }
        for comp in self.sub_root[1..].split('/') {
            match cur.lookup(comp) {
                Ok(next) => {
                    if next.kind() != NodeKind::Dir {
                        return Err(VfsError::NotADirectory);
                    }
                    cur = next;
                }
                Err(VfsError::NotFound) if self.lazy_create_root => {
                    cur = cur.create(comp, NodeKind::Dir, mtime)?;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(cur)
    }
}

impl FileSystem for SubtreeFs {
    fn fs_type(&self) -> &'static str {
        self.base.fs_type()
    }

    fn flags(&self) -> FsFlags {
        self.flags
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(SubtreeRootInode {
            base: self.base.clone(),
            sub_root: self.sub_root.clone(),
            lazy_create_root: self.lazy_create_root,
        })
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        let mut st = self.base.statfs()?;
        st.flags = st.flags.union(self.flags);
        Ok(st)
    }

    fn sync_fs(&self) -> Result<(), VfsError> {
        self.base.sync_fs()
    }
}

struct SubtreeRootInode {
    base: FsRef,
    sub_root: String,
    lazy_create_root: bool,
}

impl SubtreeRootInode {
    fn resolve_existing(&self) -> Result<Option<InodeRef>, VfsError> {
        match walk_fs(self.base.as_ref(), &self.sub_root) {
            Ok(inode) => {
                if inode.kind() != NodeKind::Dir {
                    Err(VfsError::NotADirectory)
                } else {
                    Ok(Some(inode))
                }
            }
            Err(VfsError::NotFound) if self.lazy_create_root => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn ensure_materialized(&self, mtime: u64) -> Result<InodeRef, VfsError> {
        let fs = SubtreeFs {
            base: self.base.clone(),
            sub_root: self.sub_root.clone(),
            flags: FsFlags::empty(),
            lazy_create_root: self.lazy_create_root,
        };
        fs.ensure_chain(mtime)
    }

    fn unwrap_target<'a>(&self, dir: &'a dyn Inode) -> Option<&'a dyn Inode> {
        if let Some(sub) = dir.as_any().downcast_ref::<SubtreeRootInode>() {
            let _ = sub;
            None
        } else {
            Some(dir)
        }
    }
}

impl Inode for SubtreeRootInode {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        match self.resolve_existing()? {
            Some(inode) => inode.metadata(),
            None => Ok(NodeMeta {
                kind: NodeKind::Dir,
                size: 0,
                mtime: 0,
                ino: 1,
            }),
        }
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        match self.resolve_existing()? {
            Some(inode) => inode.lookup(name),
            None => Err(VfsError::NotFound),
        }
    }

    fn create(&self, name: &str, kind: NodeKind, mtime: u64) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        let dir = self.ensure_materialized(mtime)?;
        dir.create(name, kind, mtime)
    }

    fn unlink(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        validate_component(name)?;
        match self.resolve_existing()? {
            Some(inode) => inode.unlink(name, mtime),
            None => Err(VfsError::NotFound),
        }
    }

    fn rmdir(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        validate_component(name)?;
        match self.resolve_existing()? {
            Some(inode) => inode.rmdir(name, mtime),
            None => Err(VfsError::NotFound),
        }
    }

    fn rename(
        &self,
        old_name: &str,
        new_dir: &dyn Inode,
        new_name: &str,
        mtime: u64,
    ) -> Result<(), VfsError> {
        validate_component(old_name)?;
        validate_component(new_name)?;
        let src_dir = match self.resolve_existing()? {
            Some(inode) => inode,
            None => return Err(VfsError::NotFound),
        };
        if let Some(other_sub) = new_dir.as_any().downcast_ref::<SubtreeRootInode>() {
            let dst_dir = other_sub.ensure_materialized(mtime)?;
            src_dir.rename(old_name, dst_dir.as_ref(), new_name, mtime)
        } else if let Some(raw_dst) = self.unwrap_target(new_dir) {
            src_dir.rename(old_name, raw_dst, new_name, mtime)
        } else {
            Err(VfsError::CrossDevice)
        }
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        match self.resolve_existing()? {
            Some(inode) => inode.readdir(offset),
            None => Ok(Vec::new()),
        }
    }

    fn materialize_dir(&self, mtime: u64) -> Result<Option<InodeRef>, VfsError> {
        self.ensure_materialized(mtime).map(Some)
    }
}

/// Read-only empty container filesystem (e.g. `/mnt`) whose child directories are dynamically
/// synthesized by `MountNamespace` from active sub-mounts (such as `/mnt/disk`).
#[derive(Clone, Copy)]
pub struct SyntheticRootFs {
    fs_type: &'static str,
    root_ino: u64,
}

impl SyntheticRootFs {
    pub const fn new(fs_type: &'static str, root_ino: u64) -> Self {
        Self { fs_type, root_ino }
    }
}

impl FileSystem for SyntheticRootFs {
    fn fs_type(&self) -> &'static str {
        self.fs_type
    }

    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY.union(FsFlags::SYNTHETIC)
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        Ok(StatFs::synthetic(self.fs_type, self.flags(), 1, 0))
    }
}

impl Inode for SyntheticRootFs {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        Ok(NodeMeta {
            kind: NodeKind::Dir,
            size: 0,
            mtime: 0,
            ino: self.root_ino,
        })
    }

    fn lookup(&self, _name: &str) -> Result<InodeRef, VfsError> {
        let _ = join_path;
        Err(VfsError::NotFound)
    }

    fn readdir(&self, _offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        Ok(Vec::new())
    }
}
