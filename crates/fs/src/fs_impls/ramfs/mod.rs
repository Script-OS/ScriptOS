//! In-memory inode tree (Asterinas ramfs). Mount name is still `"tmpfs"`.
//!
//! 64 nodes + 64KiB file-content arena (accommodates multiple 16KiB shell pipe buffers).

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use crate::vfs::{FileOps, FileSystem, Inode, InodeRef, NodeKind, VfsError};

pub const NODES: usize = 64;
pub const ARENA: usize = 64 * 1024;
pub const NAME_MAX: usize = 31;

#[derive(Clone, Copy)]
struct Node {
    used: bool,
    linked: bool,
    live_refs: usize,
    is_dir: bool,
    name_len: u8,
    name: [u8; NAME_MAX],
    parent: u16,
    off: u32,
    len: u32,
    mtime: u64,
}

impl Node {
    const EMPTY: Node = Node {
        used: false,
        linked: false,
        live_refs: 0,
        is_dir: false,
        name_len: 0,
        name: [0; NAME_MAX],
        parent: 0,
        off: 0,
        len: 0,
        mtime: 0,
    };

    fn name_str(&self) -> &str {
        core::str::from_utf8(&self.name[..self.name_len as usize]).unwrap_or("")
    }
}

struct Inner {
    nodes: [Node; NODES],
    arena: Vec<u8>,
    clock: u64,
}

impl Inner {
    fn new() -> Self {
        let mut nodes = [Node::EMPTY; NODES];
        nodes[0] = Node {
            used: true,
            linked: true,
            live_refs: 0,
            is_dir: true,
            name_len: 0,
            name: [0; NAME_MAX],
            parent: 0,
            off: 0,
            len: 0,
            mtime: 0,
        };
        Self {
            nodes,
            arena: alloc::vec![0u8; ARENA],
            clock: 0,
        }
    }

    fn alloc(&mut self, size: u32) -> Option<u32> {
        if size == 0 {
            return Some(0);
        }
        let mut candidate = 0u32;
        for _ in 0..=NODES {
            let end = candidate.checked_add(size)?;
            if end > ARENA as u32 {
                return None;
            }
            let mut advanced = false;
            for node in self.nodes.iter() {
                if node.used && node.len > 0 {
                    let node_end = node.off.checked_add(node.len)?;
                    if node.off < end && candidate < node_end {
                        candidate = candidate.max(node_end);
                        advanced = true;
                    }
                }
            }
            if !advanced {
                return Some(candidate);
            }
        }
        None
    }
}

/// One in-memory filesystem instance, owned by its consumer.
#[derive(Clone)]
pub struct RamFs {
    inner: Rc<RefCell<Inner>>,
}

pub struct RamInode {
    inner: Rc<RefCell<Inner>>,
    idx: usize,
}

impl RamFs {
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(Inner::new())),
        }
    }

    pub fn set_clock(&self, t: u64) {
        self.inner.borrow_mut().clock = t;
    }
}

fn apply_write(existing: &[u8], offset: u32, data: &[u8], out: &mut [u8]) -> Option<usize> {
    if data.len() > out.len() {
        return None;
    }
    if offset == 0 {
        out[..data.len()].copy_from_slice(data);
        return Some(data.len());
    }
    let start = offset as usize;
    let end = start.checked_add(data.len())?;
    if end > out.len() {
        return None;
    }
    let keep = existing.len().min(out.len());
    out[..keep].copy_from_slice(&existing[..keep]);
    if start > keep {
        out[keep..start].fill(0);
    }
    out[start..end].copy_from_slice(data);
    Some(end.max(keep))
}

impl FileSystem for RamFs {
    fn name(&self) -> &'static str {
        "tmpfs"
    }

    fn root_inode(&self) -> InodeRef {
        Rc::new(RamInode {
            inner: self.inner.clone(),
            idx: 0,
        })
    }
}

impl Drop for RamInode {
    fn drop(&mut self) {
        if self.idx == 0 {
            return;
        }
        let mut g = self.inner.borrow_mut();
        let node = &mut g.nodes[self.idx];
        debug_assert!(node.used && node.live_refs > 0);
        node.live_refs -= 1;
        if !node.linked && node.live_refs == 0 {
            *node = Node::EMPTY;
        }
    }
}

impl FileOps for RamInode {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, VfsError> {
        let g = self.inner.borrow();
        let n = g.nodes[self.idx];
        if n.is_dir {
            return Err(VfsError::IsADirectory);
        }
        let start = offset as usize;
        let fl = n.len as usize;
        if start >= fl {
            return Ok(0);
        }
        let k = (fl - start).min(buf.len());
        buf[..k].copy_from_slice(&g.arena[n.off as usize + start..n.off as usize + start + k]);
        Ok(k)
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize, VfsError> {
        if self.inner.borrow().nodes[self.idx].is_dir {
            return Err(VfsError::IsADirectory);
        }
        let length = u64::try_from(buf.len()).map_err(|_| VfsError::BadPath)?;
        let end = offset.checked_add(length).ok_or(VfsError::BadPath)?;
        if offset != 0 && (offset > ARENA as u64 || end > ARENA as u64) {
            return Err(VfsError::BadPath);
        }
        let offset = u32::try_from(offset).map_err(|_| VfsError::BadPath)?;
        if buf.len() > ARENA {
            return Err(VfsError::NoSpace);
        }
        let mut g = self.inner.borrow_mut();
        let node = g.nodes[self.idx];
        let mut old = alloc::vec![0u8; node.len as usize];
        if node.len > 0 {
            old.copy_from_slice(&g.arena[node.off as usize..(node.off + node.len) as usize]);
        }
        let needed = if offset == 0 {
            buf.len()
        } else {
            (offset as usize + buf.len()).max(node.len as usize)
        };
        let mut out = alloc::vec![0u8; needed];
        let new_len = apply_write(&old, offset, buf, &mut out).ok_or(VfsError::BadPath)?;
        let new_off = g.alloc(new_len as u32).ok_or(VfsError::NoSpace)?;
        g.arena[new_off as usize..new_off as usize + new_len].copy_from_slice(&out[..new_len]);
        g.nodes[self.idx].off = new_off;
        g.nodes[self.idx].len = new_len as u32;
        g.nodes[self.idx].mtime = g.clock;
        Ok(buf.len())
    }

    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let g = self.inner.borrow();
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        let mut out = Vec::new();
        for n in g.nodes.iter() {
            if n.used && n.linked && n.parent as usize == self.idx && n.name_len > 0 {
                out.push((
                    String::from(n.name_str()),
                    if n.is_dir {
                        NodeKind::Dir
                    } else {
                        NodeKind::File
                    },
                ));
            }
        }
        let skip = offset as usize;
        if skip >= out.len() {
            Ok(Vec::new())
        } else {
            Ok(out[skip..].to_vec())
        }
    }
}

impl Inode for RamInode {
    fn ino(&self) -> u64 {
        self.idx as u64 + 1
    }

    fn type_(&self) -> NodeKind {
        if self.inner.borrow().nodes[self.idx].is_dir {
            NodeKind::Dir
        } else {
            NodeKind::File
        }
    }

    fn size(&self) -> u64 {
        self.inner.borrow().nodes[self.idx].len as u64
    }

    fn mtime(&self) -> u64 {
        self.inner.borrow().nodes[self.idx].mtime
    }

    fn lookup(&self, name: &str) -> Result<InodeRef, VfsError> {
        let idx = {
            let mut g = self.inner.borrow_mut();
            if !g.nodes[self.idx].is_dir {
                return Err(VfsError::NotADirectory);
            }
            let idx = g
                .nodes
                .iter()
                .position(|n| {
                    n.used && n.linked && n.parent as usize == self.idx && n.name_str() == name
                })
                .ok_or(VfsError::NotFound)?;
            g.nodes[idx].live_refs = g.nodes[idx]
                .live_refs
                .checked_add(1)
                .ok_or(VfsError::NoSpace)?;
            idx
        };
        Ok(Rc::new(RamInode {
            inner: self.inner.clone(),
            idx,
        }))
    }

    fn create(&self, name: &str, kind: NodeKind) -> Result<InodeRef, VfsError> {
        if name.len() > NAME_MAX {
            return Err(VfsError::NameTooLong);
        }
        let mut g = self.inner.borrow_mut();
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        if !g.nodes[self.idx].linked && self.idx != 0 {
            return Err(VfsError::NotFound);
        }
        if g.nodes
            .iter()
            .any(|n| n.used && n.linked && n.parent as usize == self.idx && n.name_str() == name)
        {
            return Err(VfsError::AlreadyExists);
        }
        let i = g
            .nodes
            .iter()
            .position(|n| !n.used)
            .ok_or(VfsError::NoSpace)?;
        let mut nm = [0u8; NAME_MAX];
        nm[..name.len()].copy_from_slice(name.as_bytes());
        let clock = g.clock;
        g.nodes[i] = Node {
            used: true,
            linked: true,
            live_refs: 1,
            is_dir: kind == NodeKind::Dir,
            name_len: name.len() as u8,
            name: nm,
            parent: self.idx as u16,
            off: 0,
            len: 0,
            mtime: clock,
        };
        Ok(Rc::new(RamInode {
            inner: self.inner.clone(),
            idx: i,
        }))
    }

    fn unlink(&self, name: &str) -> Result<(), VfsError> {
        let mut g = self.inner.borrow_mut();
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        let idx = g
            .nodes
            .iter()
            .position(|n| {
                n.used && n.linked && n.parent as usize == self.idx && n.name_str() == name
            })
            .ok_or(VfsError::NotFound)?;
        if idx == 0 {
            return Err(VfsError::IsADirectory);
        }
        if g.nodes[idx].is_dir {
            let has_child = g
                .nodes
                .iter()
                .enumerate()
                .any(|(i, n)| n.used && n.linked && n.parent as usize == idx && i != idx);
            if has_child {
                return Err(VfsError::IsADirectory);
            }
        }
        g.nodes[idx].linked = false;
        g.nodes[idx].name_len = 0;
        g.nodes[idx].name = [0; NAME_MAX];
        g.nodes[idx].parent = 0;
        if g.nodes[idx].live_refs == 0 {
            g.nodes[idx] = Node::EMPTY;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::walk;

    #[test]
    fn instances_are_independent_and_keep_state_across_root_accesses() {
        let first = RamFs::new();
        let second = RamFs::new();

        let file = first.root_inode().create("kept", NodeKind::File).unwrap();
        file.write_at(0, b"state").unwrap();

        let first_file = walk(&first, "/kept").unwrap();
        let mut bytes = [0; 5];
        assert_eq!(first_file.read_at(0, &mut bytes), Ok(5));
        assert_eq!(&bytes, b"state");
        assert!(matches!(walk(&second, "/kept"), Err(VfsError::NotFound)));
    }

    #[test]
    fn ino_stable_and_root_is_one() {
        let fs = RamFs::new();
        assert_eq!(fs.root_inode().ino(), 1);
        fs.set_clock(9);
        let r = fs.root_inode();
        r.create("a", NodeKind::File).unwrap();
        let a = r.lookup("a").unwrap();
        let ino = a.ino();
        assert_eq!(ino, r.lookup("a").unwrap().ino());
        assert_ne!(ino, 1);
    }

    #[test]
    fn node_table_full() {
        let fs = RamFs::new();
        let r = fs.root_inode();
        for i in 0..(NODES - 1) {
            let name = alloc::format!("n{i}");
            r.create(&name, NodeKind::File).unwrap();
        }
        assert!(matches!(
            r.create("overflow", NodeKind::File),
            Err(VfsError::NoSpace)
        ));
    }

    #[test]
    fn arena_full_on_large_write() {
        let fs = RamFs::new();
        let r = fs.root_inode();
        let f = r.create("big", NodeKind::File).unwrap();
        let blob = alloc::vec![0u8; ARENA + 1];
        assert!(matches!(f.write_at(0, &blob), Err(VfsError::NoSpace)));
        assert_eq!(walk(&fs, "/big").unwrap().size(), 0);
    }

    #[test]
    fn small_write_roundtrip() {
        let fs = RamFs::new();
        fs.set_clock(42);
        let r = fs.root_inode();
        let f = r.create("note.txt", NodeKind::File).unwrap();
        f.write_at(0, b"hello").unwrap();
        let mut buf = [0u8; 8];
        let n = walk(&fs, "/note.txt")
            .unwrap()
            .read_at(0, &mut buf)
            .unwrap();
        assert_eq!(&buf[..n], b"hello");
        assert_eq!(walk(&fs, "/note.txt").unwrap().mtime(), 42);
    }

    #[test]
    fn unlink_reuses_hole_without_changing_neighbors() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let left = root.create("left", NodeKind::File).unwrap();
        let middle = root.create("middle", NodeKind::File).unwrap();
        let right = root.create("right", NodeKind::File).unwrap();
        left.write_at(0, b"left").unwrap();
        middle.write_at(0, &[0x2a; 200]).unwrap();
        right.write_at(0, b"right").unwrap();
        root.unlink("middle").unwrap();
        let replacement = root.create("replacement", NodeKind::File).unwrap();
        replacement.write_at(0, &[0x3b; 100]).unwrap();
        let mut deleted_bytes = [0; 200];
        assert_eq!(middle.read_at(0, &mut deleted_bytes).unwrap(), 200);
        assert_eq!(deleted_bytes, [0x2a; 200]);
        let mut bytes = [0; 8];
        let n = left.read_at(0, &mut bytes).unwrap();
        assert_eq!(&bytes[..n], b"left");
        let n = right.read_at(0, &mut bytes).unwrap();
        assert_eq!(&bytes[..n], b"right");
    }

    #[test]
    fn unlinked_file_keeps_its_identity_until_last_reference_closes() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let old = root.create("name", NodeKind::File).unwrap();
        let old_clone = old.clone();
        old.write_at(0, b"original").unwrap();
        let old_ino = old.ino();
        let old_mtime = old.mtime();

        root.unlink("name").unwrap();
        assert!(matches!(root.lookup("name"), Err(VfsError::NotFound)));
        assert_eq!(old.type_(), NodeKind::File);
        assert_eq!(old.size(), 8);
        assert_eq!(old.mtime(), old_mtime);
        let mut old_bytes = [0; 8];
        assert_eq!(old.read_at(0, &mut old_bytes).unwrap(), 8);
        assert_eq!(&old_bytes, b"original");

        let replacement = root.create("name", NodeKind::File).unwrap();
        assert_ne!(replacement.ino(), old_ino);
        replacement.write_at(0, b"replacement").unwrap();
        assert_eq!(old.write_at(0, b"old").unwrap(), 3);
        let mut old_after_write = [0; 3];
        assert_eq!(old.read_at(0, &mut old_after_write).unwrap(), 3);
        assert_eq!(&old_after_write, b"old");
        let mut replacement_bytes = [0; 11];
        assert_eq!(replacement.read_at(0, &mut replacement_bytes).unwrap(), 11);
        assert_eq!(&replacement_bytes, b"replacement");

        drop(old);
        let while_cloned = root.create("while-cloned", NodeKind::File).unwrap();
        assert_ne!(while_cloned.ino(), old_ino);
        drop(old_clone);
        let after_close = root.create("after-close", NodeKind::File).unwrap();
        assert_eq!(after_close.ino(), old_ino);
    }

    #[test]
    fn unlinked_directory_keeps_its_type_until_last_reference_closes() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let old_dir = root.create("entry", NodeKind::Dir).unwrap();
        let old_ino = old_dir.ino();

        root.unlink("entry").unwrap();
        assert!(matches!(root.lookup("entry"), Err(VfsError::NotFound)));
        assert_eq!(old_dir.type_(), NodeKind::Dir);
        assert_eq!(old_dir.readdir_at(0).unwrap(), Vec::new());
        assert!(matches!(
            old_dir.create("hidden", NodeKind::File),
            Err(VfsError::NotFound)
        ));

        let replacement = root.create("entry", NodeKind::File).unwrap();
        assert_ne!(replacement.ino(), old_ino);
        assert_eq!(old_dir.type_(), NodeKind::Dir);
        assert_eq!(old_dir.write_at(0, b"file"), Err(VfsError::IsADirectory));

        drop(old_dir);
        let after_close = root.create("after-close", NodeKind::File).unwrap();
        assert_eq!(after_close.ino(), old_ino);
    }

    #[test]
    fn unlinked_live_nodes_retain_arena_and_node_capacity_until_close() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let full = root.create("full", NodeKind::File).unwrap();
        assert_eq!(full.write_at(0, &vec![0x5a; ARENA]), Ok(ARENA));
        root.unlink("full").unwrap();
        let next = root.create("next", NodeKind::File).unwrap();
        assert_eq!(next.write_at(0, b"x"), Err(VfsError::NoSpace));
        assert_eq!(full.size(), ARENA as u64);
        let mut full_contents = vec![0; ARENA];
        assert_eq!(full.read_at(0, &mut full_contents).unwrap(), ARENA);
        assert!(full_contents.iter().all(|&byte| byte == 0x5a));
        drop(full);
        assert_eq!(next.write_at(0, b"x"), Ok(1));
        let mut byte = [0];
        assert_eq!(next.read_at(0, &mut byte).unwrap(), 1);
        assert_eq!(byte, [b'x']);

        let slot_fs = RamFs::new();
        let slot_root = slot_fs.root_inode();
        let mut live = Vec::with_capacity(NODES - 1);
        for index in 0..(NODES - 1) {
            let name = alloc::format!("n{index}");
            let file = slot_root.create(&name, NodeKind::File).unwrap();
            live.push((name, file));
        }
        for (name, _) in &live {
            slot_root.unlink(name).unwrap();
        }
        assert_eq!(
            slot_root.create("blocked", NodeKind::File).err(),
            Some(VfsError::NoSpace)
        );
        let first_ino = live[0].1.ino();
        drop(live);
        assert_eq!(
            slot_root.create("reused", NodeKind::File).unwrap().ino(),
            first_ino
        );
    }

    #[test]
    fn unlinked_node_without_live_handles_reclaims_its_slot_immediately() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("old", NodeKind::File).unwrap();
        let old_ino = file.ino();
        drop(file);

        root.unlink("old").unwrap();
        let replacement = root.create("new", NodeKind::File).unwrap();
        assert_eq!(replacement.ino(), old_ino);
    }

    #[test]
    fn failed_rewrite_keeps_old_bytes_len_and_mtime() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("file", NodeKind::File).unwrap();
        let other = root.create("other", NodeKind::File).unwrap();
        let half = ARENA / 2 - 64;
        fs.set_clock(7);
        file.write_at(0, &vec![0x11; half]).unwrap();
        other.write_at(0, &vec![0x22; half]).unwrap();
        let before_mtime = file.mtime();
        assert_eq!(file.size(), half as u64);
        fs.set_clock(8);
        assert_eq!(file.write_at(0, &vec![0x33; half + 256]), Err(VfsError::NoSpace));
        assert_eq!(file.size(), half as u64);
        assert_eq!(file.mtime(), before_mtime);
        let mut bytes = vec![0; half];
        assert_eq!(file.read_at(0, &mut bytes).unwrap(), half);
        assert!(bytes.iter().all(|&byte| byte == 0x11));
    }

    #[test]
    fn arena_full_boundary_allows_exact_capacity_and_rejects_one_more() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("full", NodeKind::File).unwrap();
        assert_eq!(file.write_at(0, &vec![0x44; ARENA]), Ok(ARENA));
        assert_eq!(file.size(), ARENA as u64);
        assert_eq!(file.write_at(0, &[0x55]), Err(VfsError::NoSpace));
        assert_eq!(file.size(), ARENA as u64);
    }

    #[test]
    fn fileops_write_preserves_u64_offset_and_rejects_invalid_ranges_atomically() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("offsets", NodeKind::File).unwrap();
        fs.set_clock(7);
        file.write_at(0, b"original").unwrap();
        let original_mtime = file.mtime();

        fs.set_clock(8);
        for offset in [
            (ARENA + 1) as u64,
            u32::MAX as u64,
            1_u64 << 32,
            (1_u64 << 32) + 1,
            u64::MAX,
        ] {
            assert_eq!(
                file.write_at(offset, b"X"),
                Err(VfsError::BadPath),
                "offset={offset}"
            );
            assert_eq!(file.size(), 8, "offset={offset}");
            assert_eq!(file.mtime(), original_mtime, "offset={offset}");
            let mut bytes = [0; 8];
            assert_eq!(file.read_at(0, &mut bytes).unwrap(), 8, "offset={offset}");
            assert_eq!(&bytes, b"original", "offset={offset}");
        }

        assert_eq!(file.write_at(u64::MAX - 1, b"xyz"), Err(VfsError::BadPath));
        assert_eq!(file.size(), 8);
        assert_eq!(file.mtime(), original_mtime);
        let mut bytes = [0; 8];
        assert_eq!(file.read_at(0, &mut bytes).unwrap(), 8);
        assert_eq!(&bytes, b"original");
    }

    #[test]
    fn fileops_write_accepts_ordinary_and_arena_boundary_offsets() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let ordinary = root.create("ordinary", NodeKind::File).unwrap();
        ordinary.write_at(0, b"original").unwrap();
        assert_eq!(ordinary.write_at(1, b"X"), Ok(1));
        let mut bytes = [0; 8];
        assert_eq!(ordinary.read_at(0, &mut bytes).unwrap(), 8);
        assert_eq!(&bytes, b"oXiginal");

        let boundary_fs = RamFs::new();
        let boundary_root = boundary_fs.root_inode();
        let boundary = boundary_root.create("boundary", NodeKind::File).unwrap();
        assert_eq!(boundary.write_at((ARENA - 1) as u64, b"X"), Ok(1));
        assert_eq!(boundary.size(), ARENA as u64);
        let mut last_byte = [0];
        assert_eq!(boundary.read_at((ARENA - 1) as u64, &mut last_byte), Ok(1));
        assert_eq!(last_byte, [b'X']);
        let boundary_mtime = boundary.mtime();
        boundary_fs.set_clock(boundary_mtime + 1);
        assert_eq!(
            boundary.write_at(ARENA as u64, b"X"),
            Err(VfsError::BadPath)
        );
        assert_eq!(boundary.size(), ARENA as u64);
        assert_eq!(boundary.mtime(), boundary_mtime);
        assert_eq!(boundary.read_at((ARENA - 1) as u64, &mut last_byte), Ok(1));
        assert_eq!(last_byte, [b'X']);
    }

    #[test]
    fn fileops_empty_writes_keep_existing_offset_semantics() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("empty", NodeKind::File).unwrap();
        fs.set_clock(7);
        file.write_at(0, b"contents").unwrap();
        fs.set_clock(8);

        assert_eq!(file.write_at(0, &[]), Ok(0));
        assert_eq!(file.size(), 0);
        assert_eq!(file.mtime(), 8);

        fs.set_clock(9);
        file.write_at(0, b"contents").unwrap();
        fs.set_clock(10);
        assert_eq!(file.write_at(10, &[]), Ok(0));
        assert_eq!(file.size(), 10);
        assert_eq!(file.mtime(), 10);
        let mut bytes = [0; 10];
        assert_eq!(file.read_at(0, &mut bytes).unwrap(), 10);
        assert_eq!(&bytes, b"contents\0\0");
    }

    #[test]
    fn fileops_uses_explicit_end_offset_for_append_and_rejects_sentinel() {
        let fs = RamFs::new();
        let root = fs.root_inode();
        let file = root.create("append", NodeKind::File).unwrap();
        file.write_at(0, b"original").unwrap();

        assert_eq!(file.write_at(u32::MAX as u64, b"X"), Err(VfsError::BadPath));
        assert_eq!(file.write_at(file.size(), b"X"), Ok(1));
        let mut bytes = [0; 9];
        assert_eq!(file.read_at(0, &mut bytes).unwrap(), 9);
        assert_eq!(&bytes, b"originalX");
    }
}
