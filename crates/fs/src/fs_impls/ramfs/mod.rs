//! Fragmentation-free in-memory filesystem (`RamFs`, mounted at `/tmp` and `/tmp/<pkg>`).
//!
//! Architectural improvements over the legacy flat 64 KiB bump/first-fit arena:
//! - Each regular file inode owns its own `Vec<u8>` buffer while `Inner` enforces an exact
//!   filesystem-wide byte quota (`max_bytes`) and inode table cap (`max_nodes`) — zero external
//!   fragmentation under arbitrary create/write/unlink/truncate churn!
//! - Supports large multi-chunk files up to `max_bytes` (default `256 KiB`, configurable),
//!   in-place random-offset `write_at`, sparse zero-extension, `truncate`, `unlink` vs `rmdir`,
//!   atomic within-FS `rename` (including directory move with cycle detection and POSIX target
//!   replacement), and accurate `StatFs` reporting.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::any::Any;
use core::cell::RefCell;

use crate::vfs::{
    validate_component, DirEntry, FileSystem, FsFlags, Inode, InodeRef, NodeKind, NodeMeta, StatFs,
    VfsError,
};

pub const DEFAULT_MAX_NODES: usize = 128;
pub const DEFAULT_MAX_BYTES: usize = 256 * 1024;
pub const NAME_MAX: usize = 63;

struct Node {
    ino: u64,
    used: bool,
    linked: bool,
    live_refs: usize,
    is_dir: bool,
    name: String,
    parent: usize,
    data: Vec<u8>,
    mtime: u64,
}

impl Node {
    const fn empty() -> Self {
        Self {
            ino: 0,
            used: false,
            linked: false,
            live_refs: 0,
            is_dir: false,
            name: String::new(),
            parent: 0,
            data: Vec::new(),
            mtime: 0,
        }
    }
}

struct Inner {
    nodes: Vec<Node>,
    max_nodes: usize,
    max_bytes: usize,
    used_bytes: usize,
    next_ino: u64,
    clock: u64,
}

impl Inner {
    fn with_limits(max_nodes: usize, max_bytes: usize) -> Self {
        let cap = max_nodes.max(2);
        let mut nodes = Vec::with_capacity(cap);
        for _ in 0..cap {
            nodes.push(Node::empty());
        }
        nodes[0] = Node {
            ino: 1,
            used: true,
            linked: true,
            live_refs: 0,
            is_dir: true,
            name: String::new(),
            parent: 0,
            data: Vec::new(),
            mtime: 0,
        };
        Self {
            nodes,
            max_nodes: cap,
            max_bytes,
            used_bytes: 0,
            next_ino: 2,
            clock: 0,
        }
    }

    #[inline]
    fn effective_mtime(&self, mtime: u64) -> u64 {
        if mtime != 0 {
            mtime
        } else {
            self.clock
        }
    }

    fn live_node_count(&self) -> usize {
        self.nodes.iter().filter(|n| n.used && n.linked).count()
    }

    fn find_child(&self, dir_idx: usize, name: &str) -> Option<usize> {
        (1..self.nodes.len()).find(|&i| {
            let n = &self.nodes[i];
            n.used && n.linked && n.parent == dir_idx && n.name == name
        })
    }

    fn dir_is_empty(&self, dir_idx: usize) -> bool {
        !(1..self.nodes.len()).any(|i| {
            let n = &self.nodes[i];
            n.used && n.linked && n.parent == dir_idx
        })
    }

    fn is_ancestor(&self, ancestor: usize, mut candidate: usize) -> bool {
        let mut guard = 0usize;
        while guard <= self.nodes.len() {
            if candidate == ancestor {
                return true;
            }
            if candidate == 0 {
                return false;
            }
            candidate = self.nodes[candidate].parent;
            guard += 1;
        }
        true
    }

    fn alloc_slot(&mut self) -> Option<usize> {
        (1..self.max_nodes).find(|&i| !self.nodes[i].used)
    }

    fn maybe_reclaim(&mut self, idx: usize) {
        if idx == 0 {
            return;
        }
        let should_free = {
            let n = &self.nodes[idx];
            n.used && !n.linked && n.live_refs == 0
        };
        if should_free {
            let freed = self.nodes[idx].data.len();
            self.used_bytes = self.used_bytes.saturating_sub(freed);
            self.nodes[idx] = Node::empty();
        }
    }

    fn unlink_entry(&mut self, idx: usize) {
        // Reclaim byte quota immediately if no open handles hold this unlinked inode,
        // or defer byte reclamation to `Drop of RamInode` if still open (POSIX unlinked-open-file!).
        self.nodes[idx].linked = false;
        self.nodes[idx].name.clear();
        self.maybe_reclaim(idx);
    }
}

/// Cloneable handle to an in-memory `RamFs` superblock.
#[derive(Clone)]
pub struct RamFs {
    inner: Rc<RefCell<Inner>>,
}

impl RamFs {
    pub fn new() -> Self {
        Self::with_limits(DEFAULT_MAX_NODES, DEFAULT_MAX_BYTES)
    }

    pub fn with_limits(max_nodes: usize, max_bytes: usize) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner::with_limits(max_nodes, max_bytes))),
        }
    }

    /// Set fallback timestamp clock for callers that pass `mtime == 0`.
    pub fn set_clock(&self, ticks: u64) {
        self.inner.borrow_mut().clock = ticks;
    }

    /// Live byte consumption across all allocated regular files in this `RamFs`.
    pub fn used_bytes(&self) -> usize {
        self.inner.borrow().used_bytes
    }

    /// Maximum byte quota of this `RamFs`.
    pub fn max_bytes(&self) -> usize {
        self.inner.borrow().max_bytes
    }
}

impl Default for RamFs {
    fn default() -> Self {
        Self::new()
    }
}

impl FileSystem for RamFs {
    fn fs_type(&self) -> &'static str {
        "tmpfs"
    }

    fn flags(&self) -> FsFlags {
        FsFlags::VOLATILE
    }

    fn root_inode(&self) -> InodeRef {
        RamInode::new(self.inner.clone(), 0)
    }

    fn statfs(&self) -> Result<StatFs, VfsError> {
        let g = self.inner.borrow();
        let total_blocks = (g.max_bytes / 1024) as u64;
        let used_blocks = g.used_bytes.div_ceil(1024) as u64;
        let free_blocks = total_blocks.saturating_sub(used_blocks);
        let live_files = g.live_node_count() as u64;
        let free_files = (g.max_nodes as u64).saturating_sub(live_files);
        Ok(StatFs {
            fs_type: "tmpfs",
            bsize: 1024,
            blocks: total_blocks,
            bfree: free_blocks,
            bavail: free_blocks,
            files: live_files,
            ffree: free_files,
            flags: FsFlags::VOLATILE,
            namelen: NAME_MAX as u32,
        })
    }
}

struct RamInode {
    fs: Rc<RefCell<Inner>>,
    idx: usize,
}

impl RamInode {
    fn new(fs: Rc<RefCell<Inner>>, idx: usize) -> InodeRef {
        {
            let mut g = fs.borrow_mut();
            g.nodes[idx].live_refs = g.nodes[idx].live_refs.saturating_add(1);
        }
        Rc::new(Self { fs, idx })
    }
}

impl Drop for RamInode {
    fn drop(&mut self) {
        let mut g = self.fs.borrow_mut();
        let node = &mut g.nodes[self.idx];
        node.live_refs = node.live_refs.saturating_sub(1);
        g.maybe_reclaim(self.idx);
    }
}

fn check_ram_name(name: &str) -> Result<(), VfsError> {
    validate_component(name)?;
    if name.len() > NAME_MAX {
        return Err(VfsError::NameTooLong);
    }
    Ok(())
}

impl Inode for RamInode {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn metadata(&self) -> Result<NodeMeta, VfsError> {
        let g = self.fs.borrow();
        let n = &g.nodes[self.idx];
        if !n.used {
            return Err(VfsError::NotFound);
        }
        Ok(NodeMeta {
            kind: if n.is_dir {
                NodeKind::Dir
            } else {
                NodeKind::File
            },
            size: if n.is_dir { 0 } else { n.data.len() as u64 },
            mtime: n.mtime,
            ino: n.ino,
        })
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        check_ram_name(name)?;
        let child_idx = {
            let g = self.fs.borrow();
            let dir = &g.nodes[self.idx];
            if !dir.used || !dir.linked {
                return Err(VfsError::NotFound);
            }
            if !dir.is_dir {
                return Err(VfsError::NotADirectory);
            }
            g.find_child(self.idx, name).ok_or(VfsError::NotFound)?
        };
        Ok(RamInode::new(self.fs.clone(), child_idx))
    }

    fn create(&self, name: &str, kind: NodeKind, mtime: u64) -> Result<InodeRef, VfsError> {
        check_ram_name(name)?;
        let slot = {
            let mut g = self.fs.borrow_mut();
            let ts = g.effective_mtime(mtime);
            let dir = &g.nodes[self.idx];
            if !dir.used || !dir.linked {
                return Err(VfsError::NotFound);
            }
            if !dir.is_dir {
                return Err(VfsError::NotADirectory);
            }
            if g.find_child(self.idx, name).is_some() {
                return Err(VfsError::AlreadyExists);
            }
            let slot = g.alloc_slot().ok_or(VfsError::NoSpace)?;
            let ino = g.next_ino;
            g.next_ino = g.next_ino.saturating_add(1);
            g.nodes[slot] = Node {
                ino,
                used: true,
                linked: true,
                live_refs: 0,
                is_dir: kind == NodeKind::Dir,
                name: String::from(name),
                parent: self.idx,
                data: Vec::new(),
                mtime: ts,
            };
            g.nodes[self.idx].mtime = ts;
            slot
        };
        Ok(RamInode::new(self.fs.clone(), slot))
    }

    fn unlink(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        check_ram_name(name)?;
        let mut g = self.fs.borrow_mut();
        let ts = g.effective_mtime(mtime);
        if !g.nodes[self.idx].used || !g.nodes[self.idx].linked {
            return Err(VfsError::NotFound);
        }
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        let child = g.find_child(self.idx, name).ok_or(VfsError::NotFound)?;
        if g.nodes[child].is_dir {
            return Err(VfsError::IsADirectory);
        }
        g.unlink_entry(child);
        g.nodes[self.idx].mtime = ts;
        Ok(())
    }

    fn rmdir(&self, name: &str, mtime: u64) -> Result<(), VfsError> {
        check_ram_name(name)?;
        let mut g = self.fs.borrow_mut();
        let ts = g.effective_mtime(mtime);
        if !g.nodes[self.idx].used || !g.nodes[self.idx].linked {
            return Err(VfsError::NotFound);
        }
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        let child = g.find_child(self.idx, name).ok_or(VfsError::NotFound)?;
        if !g.nodes[child].is_dir {
            return Err(VfsError::NotADirectory);
        }
        if !g.dir_is_empty(child) {
            return Err(VfsError::NotEmpty);
        }
        g.unlink_entry(child);
        g.nodes[self.idx].mtime = ts;
        Ok(())
    }

    fn rename(
        &self,
        old_name: &str,
        new_dir: &dyn Inode,
        new_name: &str,
        mtime: u64,
    ) -> Result<(), VfsError> {
        check_ram_name(old_name)?;
        check_ram_name(new_name)?;
        let dst = new_dir
            .as_any()
            .downcast_ref::<RamInode>()
            .ok_or(VfsError::CrossDevice)?;
        if !Rc::ptr_eq(&self.fs, &dst.fs) {
            return Err(VfsError::CrossDevice);
        }

        let mut g = self.fs.borrow_mut();
        let ts = g.effective_mtime(mtime);
        if !g.nodes[self.idx].used
            || !g.nodes[self.idx].linked
            || !g.nodes[dst.idx].used
            || !g.nodes[dst.idx].linked
        {
            return Err(VfsError::NotFound);
        }
        if !g.nodes[self.idx].is_dir || !g.nodes[dst.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }

        let src_child = g.find_child(self.idx, old_name).ok_or(VfsError::NotFound)?;
        if self.idx == dst.idx && old_name == new_name {
            return Ok(());
        }
        let src_is_dir = g.nodes[src_child].is_dir;
        if src_is_dir && g.is_ancestor(src_child, dst.idx) {
            return Err(VfsError::BadPath);
        }

        if let Some(dst_existing) = g.find_child(dst.idx, new_name) {
            let dst_is_dir = g.nodes[dst_existing].is_dir;
            match (src_is_dir, dst_is_dir) {
                (true, false) => return Err(VfsError::NotADirectory),
                (false, true) => return Err(VfsError::IsADirectory),
                (true, true) => {
                    if !g.dir_is_empty(dst_existing) {
                        return Err(VfsError::NotEmpty);
                    }
                    g.unlink_entry(dst_existing);
                }
                (false, false) => {
                    g.unlink_entry(dst_existing);
                }
            }
        }

        g.nodes[src_child].parent = dst.idx;
        g.nodes[src_child].name = String::from(new_name);
        g.nodes[src_child].mtime = ts;
        g.nodes[self.idx].mtime = ts;
        g.nodes[dst.idx].mtime = ts;
        Ok(())
    }

    fn readdir(&self, offset: usize) -> Result<Vec<DirEntry>, VfsError> {
        let g = self.fs.borrow();
        let dir = &g.nodes[self.idx];
        if !dir.used || !dir.linked {
            return Err(VfsError::NotFound);
        }
        if !dir.is_dir {
            return Err(VfsError::NotADirectory);
        }
        let mut out = Vec::new();
        for i in 1..g.nodes.len() {
            let n = &g.nodes[i];
            if n.used && n.linked && n.parent == self.idx {
                out.push(DirEntry::new(
                    n.ino,
                    n.name.clone(),
                    if n.is_dir {
                        NodeKind::Dir
                    } else {
                        NodeKind::File
                    },
                ));
            }
        }
        if offset >= out.len() {
            Ok(Vec::new())
        } else {
            Ok(out.into_iter().skip(offset).collect())
        }
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let g = self.fs.borrow();
        let n = &g.nodes[self.idx];
        if !n.used {
            return Err(VfsError::NotFound);
        }
        if n.is_dir {
            return Err(VfsError::IsADirectory);
        }
        let Ok(start) = usize::try_from(offset) else {
            return Ok(0);
        };
        if start >= n.data.len() || buf.is_empty() {
            return Ok(0);
        }
        let take = (n.data.len() - start).min(buf.len());
        buf[..take].copy_from_slice(&n.data[start..start + take]);
        Ok(take)
    }

    fn write_at(&self, offset: u64, buf: &[u8], mtime: u64) -> Result<usize, VfsError> {
        let mut g = self.fs.borrow_mut();
        let ts = g.effective_mtime(mtime);
        let max_bytes = g.max_bytes;
        if !g.nodes[self.idx].used {
            return Err(VfsError::NotFound);
        }
        if g.nodes[self.idx].is_dir {
            return Err(VfsError::IsADirectory);
        }
        let start = usize::try_from(offset).map_err(|_| VfsError::BadPath)?;
        let end = start.checked_add(buf.len()).ok_or(VfsError::BadPath)?;
        let old_len = g.nodes[self.idx].data.len();
        if end > old_len {
            let added = end - old_len;
            let new_used = g.used_bytes.checked_add(added).ok_or(VfsError::NoSpace)?;
            if new_used > max_bytes {
                return Err(VfsError::NoSpace);
            }
            g.nodes[self.idx].data.resize(end, 0);
            g.used_bytes = new_used;
        }
        if !buf.is_empty() {
            g.nodes[self.idx].data[start..end].copy_from_slice(buf);
        }
        g.nodes[self.idx].mtime = ts;
        Ok(buf.len())
    }

    fn truncate(&self, size: u64, mtime: u64) -> Result<(), VfsError> {
        let mut g = self.fs.borrow_mut();
        let ts = g.effective_mtime(mtime);
        let max_bytes = g.max_bytes;
        if !g.nodes[self.idx].used {
            return Err(VfsError::NotFound);
        }
        if g.nodes[self.idx].is_dir {
            return Err(VfsError::IsADirectory);
        }
        let new_len = usize::try_from(size).map_err(|_| VfsError::BadPath)?;
        let old_len = g.nodes[self.idx].data.len();
        if new_len > old_len {
            let added = new_len - old_len;
            let new_used = g.used_bytes.checked_add(added).ok_or(VfsError::NoSpace)?;
            if new_used > max_bytes {
                return Err(VfsError::NoSpace);
            }
            g.nodes[self.idx].data.resize(new_len, 0);
            g.used_bytes = new_used;
        } else if new_len < old_len {
            let freed = old_len - new_len;
            g.nodes[self.idx].data.truncate(new_len);
            g.nodes[self.idx].data.shrink_to_fit();
            g.used_bytes = g.used_bytes.saturating_sub(freed);
        }
        g.nodes[self.idx].mtime = ts;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::walk_fs;

    #[test]
    fn large_multi_chunk_file_and_fragmentation_free_churn() {
        let fs = RamFs::with_limits(32, 128 * 1024);
        let root = fs.root_inode();

        // Write a 96 KiB file (> legacy 48,640 B and 64 KiB limits!) in 16 KiB chunks.
        let big = root.create("big.bin", NodeKind::File, 1).unwrap();
        let chunk = [0x5Au8; 16 * 1024];
        for i in 0..6 {
            assert_eq!(
                big.write_at((i * 16 * 1024) as u64, &chunk, 2 + i as u64)
                    .unwrap(),
                chunk.len()
            );
        }
        assert_eq!(big.size(), 96 * 1024);
        assert_eq!(fs.used_bytes(), 96 * 1024);

        // Overwriting in-place neither fragments nor consumes extra quota.
        big.write_at(1024, b"PATCH", 10).unwrap();
        assert_eq!(big.size(), 96 * 1024);
        assert_eq!(fs.used_bytes(), 96 * 1024);
        let mut head = [0u8; 5];
        assert_eq!(big.read_at(1024, &mut head).unwrap(), 5);
        assert_eq!(&head, b"PATCH");

        // Exceeding quota returns structured NoSpace and preserves prior contents.
        assert_eq!(
            big.write_at(96 * 1024, &[0xAA; 40 * 1024], 11),
            Err(VfsError::NoSpace)
        );
        assert_eq!(big.size(), 96 * 1024);

        // Unlinking while handle is still open keeps data readable until handle drops (POSIX!).
        root.unlink("big.bin", 12).unwrap();
        assert_eq!(walk_fs(&fs, "/big.bin").err(), Some(VfsError::NotFound));
        assert_eq!(big.read_at(1024, &mut head).unwrap(), 5);
        drop(big);
        assert_eq!(fs.used_bytes(), 0);
    }

    #[test]
    fn rename_atomic_replace_and_cycle_guard() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let dir_a = root.create("a", NodeKind::Dir, 1).unwrap();
        let sub = dir_a.create("sub", NodeKind::Dir, 2).unwrap();
        let f1 = dir_a.create("x.txt", NodeKind::File, 3).unwrap();
        f1.write_at(0, b"first", 3).unwrap();
        let f2 = sub.create("y.txt", NodeKind::File, 4).unwrap();
        f2.write_at(0, b"second-longer", 4).unwrap();

        // Moving `/a` into its own descendant `/a/sub/nested` is rejected with BadPath.
        assert_eq!(
            root.rename("a", sub.as_ref(), "nested", 5),
            Err(VfsError::BadPath)
        );

        // Atomic file replacement reclaims replaced file's quota once its handle drops.
        drop(f2);
        dir_a.rename("x.txt", sub.as_ref(), "y.txt", 6).unwrap();
        let mut out = [0u8; 16];
        let moved = walk_fs(&fs, "/a/sub/y.txt").unwrap();
        let n = moved.read_at(0, &mut out).unwrap();
        assert_eq!(&out[..n], b"first");
        assert_eq!(fs.used_bytes(), 5);
    }
}
