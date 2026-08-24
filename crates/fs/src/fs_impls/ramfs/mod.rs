//! In-memory inode tree (Asterinas ramfs). Mount name is still `"tmpfs"`.
//!
//! 64 nodes + 8KiB `mem::Heap`. Not merged into the service 1MiB heap.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{RefCell, UnsafeCell};

use mem::Heap;

use crate::vfs::{FileOps, FileSystem, Inode, InodeRef, NodeKind, VfsError};

pub const NODES: usize = 64;
pub const ARENA: usize = 8 * 1024;
pub const NAME_MAX: usize = 31;

#[derive(Clone, Copy)]
struct Node {
    used: bool,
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

#[repr(align(16))]
struct Arena([u8; ARENA]);

struct Inner {
    nodes: [Node; NODES],
    arena: Arena,
    heap: Option<Heap>,
    clock: u64,
}

impl Inner {
    fn new() -> Self {
        let mut nodes = [Node::EMPTY; NODES];
        nodes[0] = Node {
            used: true,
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
            arena: Arena([0; ARENA]),
            heap: None,
            clock: 0,
        }
    }

    fn heap(&mut self) -> &mut Heap {
        if self.heap.is_none() {
            let base = self.arena.0.as_mut_ptr();
            // SAFETY: arena is pinned inside Rc<RefCell<Inner>> after RamFs::new.
            self.heap = Some(unsafe { Heap::new(base, ARENA) });
        }
        self.heap.as_mut().unwrap()
    }

    fn alloc(&mut self, size: u32) -> Option<u32> {
        if size == 0 {
            return Some(0);
        }
        let p = self.heap().alloc(size as usize)?;
        Some((p.as_ptr() as usize - self.arena.0.as_ptr() as usize) as u32)
    }

    fn free(&mut self, off: u32, len: u32) {
        if len == 0 {
            return;
        }
        let p = unsafe { self.arena.0.as_mut_ptr().add(off as usize) };
        if let Some(nn) = core::ptr::NonNull::new(p) {
            unsafe { self.heap().dealloc(nn) };
        }
    }
}

/// One ramfs instance. Service holds a process-global copy.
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

    /// Arena-full vs node-full, for service ENOSPC 文案。
    pub fn write_bytes(
        &self,
        idx: usize,
        offset: u32,
        data: &[u8],
        cap: usize,
    ) -> Result<usize, RamWriteErr> {
        let mut g = self.inner.borrow_mut();
        if g.nodes[idx].is_dir {
            return Err(RamWriteErr::IsDir);
        }
        if data.len() > ARENA {
            return Err(RamWriteErr::ArenaFull);
        }
        let old = {
            let n = g.nodes[idx];
            let mut v = alloc::vec![0u8; n.len as usize];
            if n.len > 0 {
                v.copy_from_slice(&g.arena.0[n.off as usize..(n.off + n.len) as usize]);
            }
            v
        };
        let mut out = alloc::vec![0u8; cap];
        let new_len = apply_write(&old, offset, data, &mut out).ok_or(RamWriteErr::InvalidArg)?;
        let new_off = g.alloc(new_len as u32).ok_or(RamWriteErr::ArenaFull)?;
        let old_off = g.nodes[idx].off;
        let old_len = g.nodes[idx].len;
        g.arena.0[new_off as usize..new_off as usize + new_len].copy_from_slice(&out[..new_len]);
        g.nodes[idx].off = new_off;
        g.nodes[idx].len = new_len as u32;
        g.nodes[idx].mtime = g.clock;
        g.free(old_off, old_len);
        Ok(data.len())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RamWriteErr {
    ArenaFull,
    NodeFull,
    IsDir,
    InvalidArg,
}

fn apply_write(existing: &[u8], offset: u32, data: &[u8], out: &mut [u8]) -> Option<usize> {
    if data.len() > out.len() {
        return None;
    }
    if offset == 0 {
        out[..data.len()].copy_from_slice(data);
        return Some(data.len());
    }
    if offset == u32::MAX {
        let n = existing.len() + data.len();
        if n > out.len() {
            return None;
        }
        out[..existing.len()].copy_from_slice(existing);
        out[existing.len()..n].copy_from_slice(data);
        return Some(n);
    }
    let start = offset as usize;
    let end = start.saturating_add(data.len());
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
        buf[..k].copy_from_slice(&g.arena.0[n.off as usize + start..n.off as usize + start + k]);
        Ok(k)
    }

    fn write_at(&self, offset: u64, buf: &[u8]) -> Result<usize, VfsError> {
        let fs = RamFs {
            inner: self.inner.clone(),
        };
        match fs.write_bytes(self.idx, offset as u32, buf, ARENA) {
            Ok(n) => Ok(n),
            Err(RamWriteErr::IsDir) => Err(VfsError::IsADirectory),
            Err(RamWriteErr::InvalidArg) => Err(VfsError::BadPath),
            Err(RamWriteErr::ArenaFull) | Err(RamWriteErr::NodeFull) => Err(VfsError::NoSpace),
        }
    }

    fn readdir_at(&self, offset: u64) -> Result<Vec<(String, NodeKind)>, VfsError> {
        let g = self.inner.borrow();
        if !g.nodes[self.idx].is_dir {
            return Err(VfsError::NotADirectory);
        }
        let mut out = Vec::new();
        for n in g.nodes.iter() {
            if n.used && n.parent as usize == self.idx && n.name_len > 0 {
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
        if self.type_() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        let g = self.inner.borrow();
        for (idx, n) in g.nodes.iter().enumerate() {
            if n.used && n.parent as usize == self.idx && n.name_str() == name {
                return Ok(Rc::new(RamInode {
                    inner: self.inner.clone(),
                    idx,
                }));
            }
        }
        Err(VfsError::NotFound)
    }

    fn create(&self, name: &str, kind: NodeKind) -> Result<InodeRef, VfsError> {
        if self.type_() != NodeKind::Dir {
            return Err(VfsError::NotADirectory);
        }
        if name.len() > NAME_MAX {
            return Err(VfsError::NameTooLong);
        }
        if self.lookup(name).is_ok() {
            return Err(VfsError::AlreadyExists);
        }
        let mut g = self.inner.borrow_mut();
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
        let child = self.lookup(name)?;
        let idx = child.ino() as usize - 1;
        let mut g = self.inner.borrow_mut();
        if g.nodes[idx].is_dir {
            let has_child = g
                .nodes
                .iter()
                .enumerate()
                .any(|(i, n)| n.used && n.parent as usize == idx && i != idx);
            if has_child {
                return Err(VfsError::IsADirectory);
            }
            g.nodes[idx] = Node::EMPTY;
            return Ok(());
        }
        let off = g.nodes[idx].off;
        let len = g.nodes[idx].len;
        g.free(off, len);
        g.nodes[idx] = Node::EMPTY;
        Ok(())
    }
}

/// Process-global instance (lives in service-vfs .bss when linked).
struct Global(UnsafeCell<Option<RamFs>>);
unsafe impl Sync for Global {}
static GLOBAL: Global = Global(UnsafeCell::new(None));

pub fn global() -> &'static RamFs {
    // SAFETY: single-hart; init once.
    unsafe {
        let slot = &mut *GLOBAL.0.get();
        if slot.is_none() {
            *slot = Some(RamFs::new());
        }
        slot.as_ref().unwrap()
    }
}

pub fn init() {
    let _ = global();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::walk;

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
        let blob = alloc::vec![0u8; 12_000];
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
}
