//! Authority-free M1 VFS revision format. Raw store authenticates the complete object bytes;
//! this codec only validates their local shape and stable sharing scope.

use crate::boot_control::crc32c;

pub const NODE_BYTES: usize = 4096;
pub const INLINE_BYTES: usize = 256;
pub const EXTENT_BYTES: u32 = 64 * 1024;
pub const UPDATE_BYTES: u32 = 4096;
pub const MAX_LEVEL: u8 = 16;
pub const HEAD_BYTES: usize = 256;
const HEADER_BYTES: usize = 128;
const CHECKSUM_AT: usize = NODE_BYTES - 4;
const NODE_MAGIC: [u8; 8] = *b"SOSVFN01";
const HEAD_MAGIC: [u8; 8] = *b"SOSVFH01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Length,
    Magic,
    Version,
    Scope,
    Shape,
    Order,
    Reserved,
    Checksum,
    Capacity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Workspace = 1,
    User = 2,
    UserPackage = 3,
    WorkspacePackage = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    pub workspace: u64,
    pub user: u64,
    pub package: [u8; 32],
}

impl Scope {
    pub fn valid(self) -> bool {
        self.workspace != 0
            && match self.kind {
                ScopeKind::Workspace => self.user == 0 && zero(&self.package),
                ScopeKind::User => self.user != 0 && zero(&self.package),
                ScopeKind::UserPackage => self.user != 0 && !zero(&self.package),
                ScopeKind::WorkspacePackage => self.user == 0 && !zero(&self.package),
            }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKind {
    Directory = 1,
    Inode = 2,
    Extent = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InodeKind {
    File = 1,
    Directory = 2,
    Symlink = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inode<'a> {
    pub file_id: u64,
    pub kind: InodeKind,
    pub size: u64,
    /// Directory root, or extent root for a non-inline File/Symlink. Zero means empty.
    pub root: [u8; 32],
    pub inline: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub start: u64,
    pub object: [u8; 32],
    pub object_offset: u32,
    pub len: u32,
    pub hole: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry<'a> {
    Directory {
        name: &'a [u8],
        file_id: u64,
    },
    Inode(Inode<'a>),
    Extent(Extent),
    /// A separator is the lowest key in its right child. The leftmost child is in the header.
    Separator {
        key: &'a [u8],
        right: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node<'a> {
    pub scope: Scope,
    pub kind: TreeKind,
    pub level: u8,
    /// Only extent trees bind a stable FileId. BranchId never enters a node.
    pub file_id: u64,
    pub first_child: [u8; 32],
    pub entries: &'a [Entry<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub scope: Scope,
    pub branch_id: u64,
    pub generation: u64,
    pub directory_root: [u8; 32],
    pub inode_root: [u8; 32],
}

fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}
fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn put16(b: &mut [u8], at: usize, value: u16) {
    b[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
fn put32(b: &mut [u8], at: usize, value: u32) {
    b[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn put64(b: &mut [u8], at: usize, value: u64) {
    b[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn write_scope(b: &mut [u8], scope: Scope) {
    b[16] = scope.kind as u8;
    put64(b, 24, scope.workspace);
    put64(b, 32, scope.user);
    b[40..72].copy_from_slice(&scope.package);
}
fn read_scope(b: &[u8]) -> Result<Scope, Error> {
    let kind = match b[16] {
        1 => ScopeKind::Workspace,
        2 => ScopeKind::User,
        3 => ScopeKind::UserPackage,
        4 => ScopeKind::WorkspacePackage,
        _ => return Err(Error::Scope),
    };
    let scope = Scope {
        kind,
        workspace: u64_at(b, 24),
        user: u64_at(b, 32),
        package: b[40..72].try_into().unwrap(),
    };
    if scope.valid() {
        Ok(scope)
    } else {
        Err(Error::Scope)
    }
}
fn name_valid(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != b"."
        && name != b".."
        && !name.iter().any(|&b| b == 0 || b == b'/')
}
fn inode_valid(i: Inode<'_>) -> bool {
    if i.file_id == 0 || i.inline.len() > INLINE_BYTES {
        return false;
    }
    if i.kind == InodeKind::Symlink && !(1..=4096).contains(&i.size) {
        return false;
    }
    match i.kind {
        InodeKind::Directory => i.size == 0 && i.inline.is_empty(),
        InodeKind::File | InodeKind::Symlink => {
            if i.size <= INLINE_BYTES as u64 {
                zero(&i.root) && i.inline.len() as u64 == i.size
            } else {
                !zero(&i.root) && i.inline.is_empty()
            }
        }
    }
}
fn extent_valid(e: Extent) -> bool {
    e.len != 0
        && e.len <= EXTENT_BYTES
        && e.len % UPDATE_BYTES == 0
        && e.start % UPDATE_BYTES as u64 == 0
        && e.start.checked_add(e.len as u64).is_some()
        && if e.hole {
            zero(&e.object) && e.object_offset == 0
        } else {
            !zero(&e.object)
                && e.object_offset % UPDATE_BYTES == 0
                && e.object_offset
                    .checked_add(e.len)
                    .is_some_and(|end| end <= EXTENT_BYTES)
        }
}
fn key<'a>(kind: TreeKind, entry: &'a Entry<'a>, level: u8) -> Result<&'a [u8], Error> {
    match (level, kind, entry) {
        (0, TreeKind::Directory, Entry::Directory { name, file_id })
            if name_valid(name) && *file_id != 0 =>
        {
            Ok(name)
        }
        (0, TreeKind::Inode, Entry::Inode(i)) if inode_valid(*i) => Ok(&[]),
        (0, TreeKind::Extent, Entry::Extent(e)) if extent_valid(*e) => Ok(&[]),
        (1.., TreeKind::Directory, Entry::Separator { key, right })
            if name_valid(key) && !zero(right) =>
        {
            Ok(key)
        }
        (1.., _, Entry::Separator { key, right })
            if key.len() == 8
                && !zero(right)
                && u64::from_le_bytes((*key).try_into().unwrap()) != 0 =>
        {
            Ok(key)
        }
        _ => Err(Error::Shape),
    }
}
fn entry_len(entry: &Entry<'_>) -> usize {
    match entry {
        Entry::Directory { name, .. } => 1 + name.len() + 8,
        Entry::Inode(i) => 52 + i.inline.len(),
        Entry::Extent(_) => 52,
        Entry::Separator { key, .. } => 1 + key.len() + 32,
    }
}
fn order_key<'a>(kind: TreeKind, entry: &'a Entry<'a>) -> &'a [u8] {
    match entry {
        Entry::Directory { name, .. } | Entry::Separator { key: name, .. } => name,
        _ => {
            let _ = kind;
            &[]
        }
    }
}
fn numeric_key(entry: &Entry<'_>) -> u64 {
    match entry {
        Entry::Inode(i) => i.file_id,
        Entry::Extent(e) => e.start,
        Entry::Separator { key, .. } => u64::from_le_bytes((*key).try_into().unwrap()),
        _ => 0,
    }
}

/// Checks every input before touching `out`; successful encoding preserves bytes after 4096.
pub fn encode_node(node: Node<'_>, out: &mut [u8]) -> Result<(), Error> {
    if out.len() < NODE_BYTES {
        return Err(Error::Length);
    }
    if !node.scope.valid() || (node.kind == TreeKind::Extent) != (node.file_id != 0) {
        return Err(Error::Scope);
    }
    if node.level > MAX_LEVEL {
        return Err(Error::Shape);
    }
    if node.entries.is_empty() || node.entries.len() > u16::MAX as usize {
        return Err(Error::Shape);
    }
    if (node.level == 0 && !zero(&node.first_child)) || (node.level != 0 && zero(&node.first_child))
    {
        return Err(Error::Shape);
    }
    let mut used = 0usize;
    let mut last_num = None;
    let mut last_name: Option<&[u8]> = None;
    let mut last_extent_end = 0u64;
    for entry in node.entries {
        key(node.kind, entry, node.level)?;
        used = used.checked_add(entry_len(entry)).ok_or(Error::Capacity)?;
        if used > CHECKSUM_AT - HEADER_BYTES {
            return Err(Error::Capacity);
        }
        if node.kind == TreeKind::Directory {
            let current = order_key(node.kind, entry);
            if last_name.is_some_and(|prev| prev >= current) {
                return Err(Error::Order);
            }
            last_name = Some(current);
        } else {
            let current = numeric_key(entry);
            if last_num.is_some_and(|prev| prev >= current) {
                return Err(Error::Order);
            }
            if let Entry::Extent(e) = entry {
                if last_num.is_some() && e.start < last_extent_end {
                    return Err(Error::Order);
                }
                last_extent_end = e.start + e.len as u64;
            }
            last_num = Some(current);
        }
    }
    let b = &mut out[..NODE_BYTES];
    b.fill(0);
    b[..8].copy_from_slice(&NODE_MAGIC);
    put16(b, 8, 1);
    b[10] = node.kind as u8;
    b[11] = node.level;
    put16(b, 12, node.entries.len() as u16);
    put16(b, 14, used as u16);
    write_scope(b, node.scope);
    put64(b, 72, node.file_id);
    b[80..112].copy_from_slice(&node.first_child);
    let mut at = HEADER_BYTES;
    for entry in node.entries {
        match entry {
            Entry::Directory { name, file_id } => {
                b[at] = name.len() as u8;
                at += 1;
                b[at..at + name.len()].copy_from_slice(name);
                at += name.len();
                put64(b, at, *file_id);
                at += 8;
            }
            Entry::Inode(i) => {
                put64(b, at, i.file_id);
                b[at + 8] = i.kind as u8;
                put16(b, at + 10, i.inline.len() as u16);
                put64(b, at + 12, i.size);
                b[at + 20..at + 52].copy_from_slice(&i.root);
                at += 52;
                b[at..at + i.inline.len()].copy_from_slice(i.inline);
                at += i.inline.len();
            }
            Entry::Extent(e) => {
                put64(b, at, e.start);
                b[at + 8] = u8::from(e.hole);
                put32(b, at + 12, e.object_offset);
                put32(b, at + 16, e.len);
                b[at + 20..at + 52].copy_from_slice(&e.object);
                at += 52;
            }
            Entry::Separator { key, right } => {
                b[at] = key.len() as u8;
                at += 1;
                b[at..at + key.len()].copy_from_slice(key);
                at += key.len();
                b[at..at + 32].copy_from_slice(right);
                at += 32;
            }
        }
    }
    put32(b, CHECKSUM_AT, crc32c(&b[..CHECKSUM_AT]));
    Ok(())
}

/// Fully validated immutable view. Callers cannot replace parsed facts before iteration.
///
/// ```compile_fail
/// use shared::vfs_revision::{decode_node, Scope, ScopeKind, TreeKind, NODE_BYTES};
/// let scope = Scope { kind: ScopeKind::Workspace, workspace: 1, user: 0, package: [0; 32] };
/// let bytes = [0; NODE_BYTES];
/// let mut view = decode_node(&bytes, scope).unwrap();
/// view.kind = TreeKind::Inode;
/// ```
///
/// ```
/// use shared::vfs_revision::{decode_node, Scope, ScopeKind, NODE_BYTES};
/// let scope = Scope { kind: ScopeKind::Workspace, workspace: 1, user: 0, package: [0; 32] };
/// let bytes = [0; NODE_BYTES];
/// assert!(decode_node(&bytes, scope).is_err());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeView<'a> {
    bytes: &'a [u8],
    scope: Scope,
    kind: TreeKind,
    level: u8,
    file_id: u64,
    first_child: [u8; 32],
    count: u16,
}

impl<'a> NodeView<'a> {
    pub const fn scope(&self) -> Scope {
        self.scope
    }
    pub const fn kind(&self) -> TreeKind {
        self.kind
    }
    pub const fn level(&self) -> u8 {
        self.level
    }
    pub const fn file_id(&self) -> u64 {
        self.file_id
    }
    pub const fn first_child(&self) -> [u8; 32] {
        self.first_child
    }
    pub const fn count(&self) -> u16 {
        self.count
    }

    pub fn entries(&self) -> Entries<'a> {
        Entries {
            bytes: self.bytes,
            at: HEADER_BYTES,
            remaining: self.count,
            kind: self.kind,
            level: self.level,
        }
    }
}

pub struct Entries<'a> {
    bytes: &'a [u8],
    at: usize,
    remaining: u16,
    kind: TreeKind,
    level: u8,
}
impl<'a> Iterator for Entries<'a> {
    type Item = Entry<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let b = self.bytes;
        let at = self.at;
        let entry = if self.level != 0 {
            let len = b[at] as usize;
            self.at += 1 + len + 32;
            Entry::Separator {
                key: &b[at + 1..at + 1 + len],
                right: b[at + 1 + len..at + 1 + len + 32].try_into().unwrap(),
            }
        } else {
            match self.kind {
                TreeKind::Directory => {
                    let len = b[at] as usize;
                    self.at += 1 + len + 8;
                    Entry::Directory {
                        name: &b[at + 1..at + 1 + len],
                        file_id: u64_at(b, at + 1 + len),
                    }
                }
                TreeKind::Inode => {
                    let len = u16_at(b, at + 10) as usize;
                    self.at += 52 + len;
                    Entry::Inode(Inode {
                        file_id: u64_at(b, at),
                        kind: match b[at + 8] {
                            1 => InodeKind::File,
                            2 => InodeKind::Directory,
                            _ => InodeKind::Symlink,
                        },
                        size: u64_at(b, at + 12),
                        root: b[at + 20..at + 52].try_into().unwrap(),
                        inline: &b[at + 52..at + 52 + len],
                    })
                }
                TreeKind::Extent => {
                    self.at += 52;
                    Entry::Extent(Extent {
                        start: u64_at(b, at),
                        hole: b[at + 8] == 1,
                        object_offset: u32_at(b, at + 12),
                        len: u32_at(b, at + 16),
                        object: b[at + 20..at + 52].try_into().unwrap(),
                    })
                }
            }
        };
        self.remaining -= 1;
        Some(entry)
    }
}

/// No allocation; complete pass validates every entry and unused byte before returning a view.
pub fn decode_node<'a>(bytes: &'a [u8], expected: Scope) -> Result<NodeView<'a>, Error> {
    if bytes.len() != NODE_BYTES {
        return Err(Error::Length);
    }
    if bytes[..8] != NODE_MAGIC {
        return Err(Error::Magic);
    }
    if u16_at(bytes, 8) != 1 {
        return Err(Error::Version);
    }
    let kind = match bytes[10] {
        1 => TreeKind::Directory,
        2 => TreeKind::Inode,
        3 => TreeKind::Extent,
        _ => return Err(Error::Shape),
    };
    let level = bytes[11];
    if level > MAX_LEVEL {
        return Err(Error::Shape);
    }
    let count = u16_at(bytes, 12);
    let used = u16_at(bytes, 14) as usize;
    if count == 0 || used > CHECKSUM_AT - HEADER_BYTES {
        return Err(Error::Shape);
    }
    if !zero(&bytes[17..24]) || !zero(&bytes[112..128]) {
        return Err(Error::Reserved);
    }
    let scope = read_scope(bytes)?;
    if scope != expected || !expected.valid() {
        return Err(Error::Scope);
    }
    let file_id = u64_at(bytes, 72);
    let first_child: [u8; 32] = bytes[80..112].try_into().unwrap();
    if (kind == TreeKind::Extent) != (file_id != 0)
        || (level == 0 && !zero(&first_child))
        || (level != 0 && zero(&first_child))
    {
        return Err(Error::Shape);
    }
    if !zero(&bytes[HEADER_BYTES + used..CHECKSUM_AT]) {
        return Err(Error::Reserved);
    }
    if u32_at(bytes, CHECKSUM_AT) != crc32c(&bytes[..CHECKSUM_AT]) {
        return Err(Error::Checksum);
    }
    let end = HEADER_BYTES + used;
    let mut at = HEADER_BYTES;
    let mut prev_name: Option<&[u8]> = None;
    let mut prev_num = None;
    let mut extent_end = 0u64;
    for _ in 0..count {
        if at >= end {
            return Err(Error::Length);
        }
        let (name, num, next, maybe_extent) = if level != 0 {
            let len = bytes[at] as usize;
            let next = at.checked_add(1 + len + 32).ok_or(Error::Length)?;
            if next > end {
                return Err(Error::Length);
            }
            let k = &bytes[at + 1..at + 1 + len];
            if zero(&bytes[at + 1 + len..next]) {
                return Err(Error::Shape);
            }
            if kind == TreeKind::Directory {
                if !name_valid(k) {
                    return Err(Error::Shape);
                }
                (Some(k), None, next, None)
            } else {
                if len != 8 {
                    return Err(Error::Shape);
                }
                let n = u64_at(bytes, at + 1);
                if n == 0 {
                    return Err(Error::Shape);
                }
                (None, Some(n), next, None)
            }
        } else {
            match kind {
                TreeKind::Directory => {
                    let len = bytes[at] as usize;
                    let next = at.checked_add(1 + len + 8).ok_or(Error::Length)?;
                    if next > end {
                        return Err(Error::Length);
                    }
                    let name = &bytes[at + 1..at + 1 + len];
                    if !name_valid(name) || u64_at(bytes, at + 1 + len) == 0 {
                        return Err(Error::Shape);
                    }
                    (Some(name), None, next, None)
                }
                TreeKind::Inode => {
                    let fixed = at.checked_add(52).ok_or(Error::Length)?;
                    if fixed > end {
                        return Err(Error::Length);
                    }
                    let len = u16_at(bytes, at + 10) as usize;
                    let next = fixed.checked_add(len).ok_or(Error::Length)?;
                    if next > end || bytes[at + 9] != 0 {
                        return Err(Error::Shape);
                    }
                    let inode_kind = match bytes[at + 8] {
                        1 => InodeKind::File,
                        2 => InodeKind::Directory,
                        3 => InodeKind::Symlink,
                        _ => return Err(Error::Shape),
                    };
                    let i = Inode {
                        file_id: u64_at(bytes, at),
                        kind: inode_kind,
                        size: u64_at(bytes, at + 12),
                        root: bytes[at + 20..fixed].try_into().unwrap(),
                        inline: &bytes[fixed..next],
                    };
                    if !inode_valid(i) {
                        return Err(Error::Shape);
                    }
                    (None, Some(i.file_id), next, None)
                }
                TreeKind::Extent => {
                    let next = at.checked_add(52).ok_or(Error::Length)?;
                    if next > end || !zero(&bytes[at + 9..at + 12]) {
                        return Err(Error::Shape);
                    }
                    let e = Extent {
                        start: u64_at(bytes, at),
                        hole: match bytes[at + 8] {
                            0 => false,
                            1 => true,
                            _ => return Err(Error::Shape),
                        },
                        object_offset: u32_at(bytes, at + 12),
                        len: u32_at(bytes, at + 16),
                        object: bytes[at + 20..next].try_into().unwrap(),
                    };
                    if !extent_valid(e) {
                        return Err(Error::Shape);
                    }
                    (None, Some(e.start), next, Some(e))
                }
            }
        };
        if let Some(name) = name {
            if prev_name.is_some_and(|p| p >= name) {
                return Err(Error::Order);
            }
            prev_name = Some(name);
        }
        if let Some(num) = num {
            if prev_num.is_some_and(|p| p >= num) {
                return Err(Error::Order);
            }
            if let Some(e) = maybe_extent {
                if prev_num.is_some() && e.start < extent_end {
                    return Err(Error::Order);
                }
                extent_end = e.start + e.len as u64;
            }
            prev_num = Some(num);
        }
        at = next;
    }
    if at != end {
        return Err(Error::Length);
    }
    Ok(NodeView {
        bytes,
        scope,
        kind,
        level,
        file_id,
        first_child,
        count,
    })
}

pub fn encode_head(head: Head, out: &mut [u8]) -> Result<(), Error> {
    if out.len() < HEAD_BYTES {
        return Err(Error::Length);
    }
    if !head.scope.valid() {
        return Err(Error::Scope);
    }
    if head.branch_id == 0 || head.generation == 0 {
        return Err(Error::Shape);
    }
    let b = &mut out[..HEAD_BYTES];
    b.fill(0);
    b[..8].copy_from_slice(&HEAD_MAGIC);
    put16(b, 8, 1);
    write_scope(b, head.scope);
    put64(b, 72, head.branch_id);
    put64(b, 80, head.generation);
    b[88..120].copy_from_slice(&head.directory_root);
    b[120..152].copy_from_slice(&head.inode_root);
    put32(b, 252, crc32c(&b[..252]));
    Ok(())
}

pub fn decode_head(bytes: &[u8], expected: Scope) -> Result<Head, Error> {
    if bytes.len() != HEAD_BYTES {
        return Err(Error::Length);
    }
    if bytes[..8] != HEAD_MAGIC {
        return Err(Error::Magic);
    }
    if u16_at(bytes, 8) != 1 {
        return Err(Error::Version);
    }
    if !zero(&bytes[10..16]) || !zero(&bytes[17..24]) || !zero(&bytes[152..252]) {
        return Err(Error::Reserved);
    }
    let scope = read_scope(bytes)?;
    if scope != expected || !expected.valid() {
        return Err(Error::Scope);
    }
    if u32_at(bytes, 252) != crc32c(&bytes[..252]) {
        return Err(Error::Checksum);
    }
    let head = Head {
        scope,
        branch_id: u64_at(bytes, 72),
        generation: u64_at(bytes, 80),
        directory_root: bytes[88..120].try_into().unwrap(),
        inode_root: bytes[120..152].try_into().unwrap(),
    };
    if head.branch_id == 0 || head.generation == 0 {
        return Err(Error::Shape);
    }
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    fn scope() -> Scope {
        Scope {
            kind: ScopeKind::UserPackage,
            workspace: 9,
            user: 17,
            package: [3; 32],
        }
    }
    fn seal_node(b: &mut [u8; NODE_BYTES]) {
        let crc = crc32c(&b[..CHECKSUM_AT]);
        put32(b, CHECKSUM_AT, crc);
    }
    fn seal_head(b: &mut [u8; HEAD_BYTES]) {
        let crc = crc32c(&b[..252]);
        put32(b, 252, crc);
    }
    fn encode(
        entries: &[Entry<'_>],
        kind: TreeKind,
        level: u8,
        file_id: u64,
        child: [u8; 32],
    ) -> [u8; NODE_BYTES] {
        let mut b = [0u8; NODE_BYTES];
        encode_node(
            Node {
                scope: scope(),
                kind,
                level,
                file_id,
                first_child: child,
                entries,
            },
            &mut b,
        )
        .unwrap();
        b
    }

    #[test]
    fn directory_and_internal_roundtrip_and_rejections() {
        let entries = [
            Entry::Directory {
                name: b"a",
                file_id: 5,
            },
            Entry::Directory {
                name: b"\xff",
                file_id: 6,
            },
        ];
        let mut b = encode(&entries, TreeKind::Directory, 0, 0, [0; 32]);
        assert_eq!(&b[..8], b"SOSVFN01");
        assert_eq!(u16_at(&b, 12), 2);
        assert_eq!(u16_at(&b, 14), 20);
        assert_eq!(b[128], 1);
        assert_eq!(&b[129..130], b"a");
        assert_eq!(u64_at(&b, 130), 5);
        let view = decode_node(&b, scope()).unwrap();
        assert_eq!(view.scope(), scope());
        assert_eq!(view.kind(), TreeKind::Directory);
        assert_eq!(view.level(), 0);
        assert_eq!(view.file_id(), 0);
        assert_eq!(view.first_child(), [0; 32]);
        assert_eq!(view.count(), 2);
        assert_eq!(view.entries().collect::<Vec<_>>(), entries);
        assert_eq!(decode_node(&b[..4095], scope()), Err(Error::Length));
        let mut wrong = scope();
        wrong.user += 1;
        assert_eq!(decode_node(&b, wrong), Err(Error::Scope));
        b[128] ^= 1;
        assert_eq!(decode_node(&b, scope()), Err(Error::Checksum));
        b[128] ^= 1;
        b[130] = 0; // first FileId becomes zero, even with a repaired checksum
        seal_node(&mut b);
        assert_eq!(decode_node(&b, scope()), Err(Error::Shape));

        let sep = [Entry::Separator {
            key: b"m",
            right: [2; 32],
        }];
        let b = encode(&sep, TreeKind::Directory, 1, 0, [1; 32]);
        assert_eq!(
            decode_node(&b, scope())
                .unwrap()
                .entries()
                .collect::<Vec<_>>(),
            sep
        );
        assert_eq!(
            encode_node(
                Node {
                    scope: scope(),
                    kind: TreeKind::Directory,
                    level: 1,
                    file_id: 0,
                    first_child: [0; 32],
                    entries: &sep
                },
                &mut [0x5a; NODE_BYTES]
            ),
            Err(Error::Shape)
        );
        let mut bad_level = b;
        bad_level[11] = MAX_LEVEL + 1;
        seal_node(&mut bad_level);
        assert_eq!(decode_node(&bad_level, scope()), Err(Error::Shape));
    }

    #[test]
    fn inode_inline_extent_and_head_roundtrip() {
        let inline = [0x5a; INLINE_BYTES];
        let entries = [Entry::Inode(Inode {
            file_id: 7,
            kind: InodeKind::File,
            size: INLINE_BYTES as u64,
            root: [0; 32],
            inline: &inline,
        })];
        let b = encode(&entries, TreeKind::Inode, 0, 0, [0; 32]);
        assert_eq!(
            decode_node(&b, scope())
                .unwrap()
                .entries()
                .collect::<Vec<_>>(),
            entries
        );
        let extent = [
            Entry::Extent(Extent {
                start: 0,
                object: [4; 32],
                object_offset: 4096,
                len: 4096,
                hole: false,
            }),
            Entry::Extent(Extent {
                start: 8192,
                object: [0; 32],
                object_offset: 0,
                len: 4096,
                hole: true,
            }),
        ];
        let b = encode(&extent, TreeKind::Extent, 0, 7, [0; 32]);
        assert_eq!(
            decode_node(&b, scope())
                .unwrap()
                .entries()
                .collect::<Vec<_>>(),
            extent
        );
        let head = Head {
            scope: scope(),
            branch_id: 10,
            generation: 2,
            directory_root: [1; 32],
            inode_root: [2; 32],
        };
        let mut out = [0x5a; HEAD_BYTES + 1];
        encode_head(head, &mut out).unwrap();
        assert_eq!(&out[..8], b"SOSVFH01");
        assert_eq!(u64_at(&out, 72), 10);
        assert_eq!(u64_at(&out, 80), 2);
        assert_eq!(out[HEAD_BYTES], 0x5a);
        assert_eq!(decode_head(&out[..HEAD_BYTES], scope()), Ok(head));
        assert_eq!(decode_head(&out, scope()), Err(Error::Length));
        out[152] = 1;
        seal_head((&mut out[..HEAD_BYTES]).try_into().unwrap());
        assert_eq!(
            decode_head(&out[..HEAD_BYTES], scope()),
            Err(Error::Reserved)
        );
    }

    #[test]
    fn malformed_ranges_order_reserved_and_zero_write() {
        let bad = [
            Entry::Directory {
                name: b"b",
                file_id: 1,
            },
            Entry::Directory {
                name: b"a",
                file_id: 2,
            },
        ];
        let mut out = [0x5a; NODE_BYTES + 1];
        assert_eq!(
            encode_node(
                Node {
                    scope: scope(),
                    kind: TreeKind::Directory,
                    level: 0,
                    file_id: 0,
                    first_child: [0; 32],
                    entries: &bad
                },
                &mut out
            ),
            Err(Error::Order)
        );
        assert!(out.iter().all(|&v| v == 0x5a));
        let bad_extent = [Entry::Extent(Extent {
            start: 0,
            object: [1; 32],
            object_offset: 65536,
            len: 4096,
            hole: false,
        })];
        assert_eq!(
            encode_node(
                Node {
                    scope: scope(),
                    kind: TreeKind::Extent,
                    level: 0,
                    file_id: 2,
                    first_child: [0; 32],
                    entries: &bad_extent
                },
                &mut out
            ),
            Err(Error::Shape)
        );
        assert!(out.iter().all(|&v| v == 0x5a));
        let oversized_link = [Entry::Inode(Inode {
            file_id: 2,
            kind: InodeKind::Symlink,
            size: 4097,
            root: [1; 32],
            inline: &[],
        })];
        assert_eq!(
            encode_node(
                Node {
                    scope: scope(),
                    kind: TreeKind::Inode,
                    level: 0,
                    file_id: 0,
                    first_child: [0; 32],
                    entries: &oversized_link,
                },
                &mut out
            ),
            Err(Error::Shape)
        );
        assert!(out.iter().all(|&v| v == 0x5a));
        let good = [Entry::Directory {
            name: b"a",
            file_id: 1,
        }];
        let mut b = encode(&good, TreeKind::Directory, 0, 0, [0; 32]);
        b[300] = 1;
        seal_node(&mut b);
        assert_eq!(decode_node(&b, scope()), Err(Error::Reserved));
        b[300] = 0;
        b[17] = 1;
        seal_node(&mut b);
        assert_eq!(decode_node(&b, scope()), Err(Error::Reserved));
        b[17] = 0;
        put16(&mut b, 14, 11);
        seal_node(&mut b);
        assert_eq!(decode_node(&b, scope()), Err(Error::Length));
        let overlap = [
            Entry::Extent(Extent {
                start: 0,
                object: [1; 32],
                object_offset: 0,
                len: 8192,
                hole: false,
            }),
            Entry::Extent(Extent {
                start: 4096,
                object: [2; 32],
                object_offset: 0,
                len: 4096,
                hole: false,
            }),
        ];
        assert_eq!(
            encode_node(
                Node {
                    scope: scope(),
                    kind: TreeKind::Extent,
                    level: 0,
                    file_id: 2,
                    first_child: [0; 32],
                    entries: &overlap
                },
                &mut out
            ),
            Err(Error::Order)
        );
    }
}
