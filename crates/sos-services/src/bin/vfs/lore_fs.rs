//! Concrete `LoreFs` driver (`FileSystem` + `Inode`) backed by `WorkspaceOverlay` and `StoreIpc`.
//!
//! Unifies Lore CAS CoW trees and in-memory `WorkspaceOverlay` deltas under the exact same
//! VFS `FileSystem` (`SuperBlock` + `StatFs`) and `Inode` (`read_at`, `write_at`, `truncate`,
//! `unlink`, `rmdir`, `rename`, `create`, `readdir`) contract as `RamFs` and `FatFs`.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;
use core::cell::UnsafeCell;

use fs::vfs::{
    join_path, validate_component, DirEntry, FileSystem, FsFlags, Inode, InodeRef, NodeKind,
    NodeMeta, StatFs, VfsError,
};
use lore_store::fs::EntryKind;
use lore_store::{virtual_ino, FsError, FsStore, WorkspaceOverlay};
use sos_services::syscall;
use sos_services::vfs_protocol::{VFS_LORE_FILE_MAX, VFS_LORE_TREE_MAX};

use super::ipc::fs_to_vfs;
use super::store_ipc::{store_volume_usage, StoreIpc};

pub struct VfsOverlayState {
    pub ws_id: u32,
    pub branch: String,
    pub overlay: WorkspaceOverlay,
}

struct LoreSlot(UnsafeCell<Option<VfsOverlayState>>);
unsafe impl Sync for LoreSlot {}
static LORE_STATE: LoreSlot = LoreSlot(UnsafeCell::new(None));

#[inline]
fn kind_from_entry(k: EntryKind) -> NodeKind {
    match k {
        EntryKind::File => NodeKind::File,
        EntryKind::Dir => NodeKind::Dir,
    }
}

/// Mount (or return the active) `VfsOverlayState` for this workspace's current Lore branch.
pub fn ensure_overlay() -> Result<&'static mut VfsOverlayState, FsError> {
    if unsafe { (*LORE_STATE.0.get()).is_none() } {
        let store = StoreIpc::new();
        let branch = store.current_branch()?;
        let root = store.branch_root(&branch)?;
        let ws_id = syscall::my_ws_id();
        let overlay = WorkspaceOverlay::mount(ws_id, &store, root)?
            .with_tree_cap(VFS_LORE_TREE_MAX)
            .with_file_cap(VFS_LORE_FILE_MAX);
        unsafe {
            *LORE_STATE.0.get() = Some(VfsOverlayState {
                ws_id,
                branch,
                overlay,
            });
        }
    }
    Ok(unsafe { (*LORE_STATE.0.get()).as_mut().unwrap() })
}

#[inline]
pub fn try_overlay_state() -> Option<&'static mut VfsOverlayState> {
    unsafe { (*LORE_STATE.0.get()).as_mut() }
}

/// Mounted `LoreFs` superblock handle.
#[derive(Clone, Copy)]
pub struct LoreFs;

impl FileSystem for LoreFs {
    fn fs_type(&self) -> &'static str {
        "lorefs"
    }

    fn flags(&self) -> FsFlags {
        FsFlags::VERSIONED
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(LoreInode {
            path: String::from("/"),
        })
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        let _ = ensure_overlay().map_err(fs_to_vfs)?;
        if let Some(v) = store_volume_usage() {
            let blocks = u64::from(v.arena_sectors);
            let used = u64::from(v.used_sectors).min(blocks);
            let free = blocks - used;
            Ok(StatFs {
                fs_type: "lorefs",
                bsize: 512,
                blocks,
                bfree: free,
                bavail: free,
                files: u64::from(v.live_objects),
                ffree: 0,
                flags: FsFlags::VERSIONED,
                namelen: 127,
            })
        } else {
            Ok(StatFs::synthetic("lorefs", FsFlags::VERSIONED, 0, 0))
        }
    }
}

pub struct LoreInode {
    path: String,
}

impl Inode for LoreInode {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let (kind, size, mtime) = st.overlay.stat_meta(&self.path).map_err(fs_to_vfs)?;
        let (_, obj) = st.overlay.stat_ino_hash(&self.path).map_err(fs_to_vfs)?;
        Ok(NodeMeta {
            kind: kind_from_entry(kind),
            size: if kind == EntryKind::Dir { 0 } else { size },
            mtime,
            ino: virtual_ino(&self.path, kind, &obj),
        })
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let (my_kind, _, _) = st.overlay.stat_meta(&self.path).map_err(fs_to_vfs)?;
        if my_kind != EntryKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let child = join_path(&self.path, name);
        st.overlay.stat_meta(&child).map_err(fs_to_vfs)?;
        Ok(Rc::new(LoreInode { path: child }))
    }

    fn create(&self, name: &str, kind: NodeKind, mtime: u64) -> Result<InodeRef, VfsError> {
        validate_component(name)?;
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let child = join_path(&self.path, name);
        match kind {
            NodeKind::Dir => st.overlay.mkdir(&child, ts).map_err(fs_to_vfs)?,
            NodeKind::File => {
                if st.overlay.stat_meta(&child).is_ok() {
                    return Err(VfsError::AlreadyExists);
                }
                st.overlay.write(&child, &[], ts).map_err(fs_to_vfs)?;
            }
        }
        Ok(Rc::new(LoreInode { path: child }))
    }

    fn unlink(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        validate_component(name)?;
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let child = join_path(&self.path, name);
        st.overlay.unlink(&child, ts).map_err(fs_to_vfs)
    }

    fn rmdir(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        validate_component(name)?;
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let child = join_path(&self.path, name);
        st.overlay.rmdir(&child, ts).map_err(fs_to_vfs)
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
        let dst_dir = new_dir
            .as_any()
            .downcast_ref::<LoreInode>()
            .ok_or(VfsError::CrossDevice)?;
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let src_child = join_path(&self.path, old_name);
        let dst_child = join_path(&dst_dir.path, new_name);
        st.overlay
            .rename(&src_child, &dst_child, ts)
            .map_err(fs_to_vfs)
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let entries = st.overlay.ls(&self.path).map_err(fs_to_vfs)?;
        Ok(entries
            .into_iter()
            .skip(offset)
            .map(|(n, k)| {
                let child = join_path(&self.path, &n);
                let ino = st
                    .overlay
                    .stat_ino_hash(&child)
                    .map(|(ek, h)| virtual_ino(&child, ek, &h))
                    .unwrap_or(0);
                DirEntry::new(ino, n, kind_from_entry(k))
            })
            .collect())
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let store = StoreIpc::new();
        st.overlay
            .read_at(&store, &self.path, offset, buf)
            .map_err(fs_to_vfs)
    }

    fn write_at(&self, offset: u64, buf: &[u8], mtime: u64) -> Result<usize, VfsError> {
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let store = StoreIpc::new();
        st.overlay
            .write_at(&store, &self.path, offset, buf, ts)
            .map_err(fs_to_vfs)
    }

    fn truncate(&self, size: u64, mtime: u64) -> Result<(), VfsError> {
        let st = ensure_overlay().map_err(fs_to_vfs)?;
        let ts = if mtime != 0 { mtime } else { syscall::time() };
        let store = StoreIpc::new();
        st.overlay
            .truncate(&store, &self.path, size, ts)
            .map_err(fs_to_vfs)
    }
}
