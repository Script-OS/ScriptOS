//! Read-only Lore branch tree filesystem (`LoreBranchViewFs`) mounted at `/trash` and `/shadow`.
//!
//! Replaces the legacy 180-line `dispatch_ro_branch_space` special-case string router with a
//! first-class `FileSystem` + `Inode` driver:
//! - Root directory dynamically enumerates branches matching `prefix` (`"trash/"` or `"shadow/"`);
//! - Entering `<branch>` mounts an immutable `Rc<WorkspaceOverlay>` once per lookup chain;
//! - Internal `/pkg` backing metadata inside archived/shadow trees is concealed (`readdir` filters
//!   `"pkg"` and `lookup("pkg")` returns `VfsError::PermissionDenied`);
//! - All write/mkdir/unlink/rename attempts are rejected automatically by `MountNamespace` via
//!   `FsFlags::RDONLY` (`EROFS`).

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;

use fs::vfs::{
    join_path, validate_component, DirEntry, FileSystem, FsFlags, Inode, InodeRef, NodeKind,
    NodeMeta, StatFs, VfsError,
};
use lore_store::fs::EntryKind;
use lore_store::{is_valid_branch_name, virtual_ino, FsStore, WorkspaceOverlay};

use super::ipc::fs_to_vfs;
use super::store_ipc::{store_list_branches, StoreIpc};

#[derive(Clone, Copy)]
pub struct LoreBranchViewFs {
    pub prefix: &'static str,
    pub root_ino: u64,
}

impl LoreBranchViewFs {
    pub const fn new(prefix: &'static str, root_ino: u64) -> Self {
        Self { prefix, root_ino }
    }
}

fn branch_dir_ino(base: u64, name: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in name.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    base ^ (h & 0xFFFF_FFFF)
}

#[inline]
fn kind_from_entry(k: EntryKind) -> NodeKind {
    match k {
        EntryKind::File => NodeKind::File,
        EntryKind::Dir => NodeKind::Dir,
    }
}

impl FileSystem for LoreBranchViewFs {
    fn fs_type(&self) -> &'static str {
        "lore-ro"
    }

    fn flags(&self) -> FsFlags {
        FsFlags::RDONLY.union(FsFlags::VERSIONED)
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(*self)
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        let count = store_list_branches()
            .map(|list| {
                list.iter()
                    .filter(|b| b.starts_with(self.prefix))
                    .count() as u64
            })
            .unwrap_or(0);
        Ok(StatFs::synthetic("lore-ro", self.flags(), count, 0))
    }
}

impl Inode for LoreBranchViewFs {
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

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        if !is_valid_branch_name(name) {
            return Err(VfsError::NotFound);
        }
        let full_branch = alloc::format!("{}{name}", self.prefix);
        let store = StoreIpc::new();
        let root = store
            .branch_root(&full_branch)
            .map_err(|e| fs_to_vfs(lore_store::FsError::Store(e)))?;
        let ov = WorkspaceOverlay::mount(0, &store, root).map_err(fs_to_vfs)?;
        Ok(Rc::new(BranchNode {
            overlay: Rc::new(ov),
            subpath: String::from("/"),
        }))
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let branches = store_list_branches().map_err(|_| VfsError::Backend)?;
        let mut out = Vec::new();
        for b in &branches {
            if let Some(short) = b.strip_prefix(self.prefix) {
                out.push(DirEntry::new(
                    branch_dir_ino(self.root_ino, short),
                    short,
                    NodeKind::Dir,
                ));
            }
        }
        Ok(out.into_iter().skip(offset).collect())
    }
}

struct BranchNode {
    overlay: Rc<WorkspaceOverlay>,
    subpath: String,
}

impl Inode for BranchNode {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        let (kind, size, mtime) = self.overlay.stat_meta(&self.subpath).map_err(fs_to_vfs)?;
        let (_, obj) = self
            .overlay
            .stat_ino_hash(&self.subpath)
            .map_err(fs_to_vfs)?;
        Ok(NodeMeta {
            kind: kind_from_entry(kind),
            size: if kind == EntryKind::Dir { 0 } else { size },
            mtime,
            ino: virtual_ino(&self.subpath, kind, &obj),
        })
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        if self.subpath == "/" && name == "pkg" {
            return Err(VfsError::PermissionDenied);
        }
        let (my_kind, _, _) = self.overlay.stat_meta(&self.subpath).map_err(fs_to_vfs)?;
        if my_kind != EntryKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let child = join_path(&self.subpath, name);
        self.overlay.stat_meta(&child).map_err(fs_to_vfs)?;
        Ok(Rc::new(BranchNode {
            overlay: self.overlay.clone(),
            subpath: child,
        }))
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let entries = self.overlay.ls(&self.subpath).map_err(fs_to_vfs)?;
        let mut out = Vec::new();
        for (name, kind) in entries {
            if self.subpath == "/" && name == "pkg" {
                continue;
            }
            let child = join_path(&self.subpath, &name);
            let ino = self
                .overlay
                .stat_ino_hash(&child)
                .map(|(ek, h)| virtual_ino(&child, ek, &h))
                .unwrap_or(0);
            out.push(DirEntry::new(ino, name, kind_from_entry(kind)));
        }
        Ok(out.into_iter().skip(offset).collect())
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let store = StoreIpc::new();
        self.overlay
            .read_at(&store, &self.subpath, offset, buf)
            .map_err(fs_to_vfs)
    }
}
