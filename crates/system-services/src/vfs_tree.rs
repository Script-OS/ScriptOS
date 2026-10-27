//! Immutable B+ tree edits over the existing RawStore object format.
//!
//! A returned root is a candidate until the VFS owner publishes its branch Head with Raw CAS.
//! Old roots are never changed or released here. Branch lineage is not part of a read path.

use alloc::{vec, vec::Vec};
use shared::vfs_revision::{self as wire, Entry, Extent, Inode, InodeKind, Node, Scope, TreeKind};

pub type ObjectId = [u8; 32];
pub const EMPTY: ObjectId = [0; 32];

/// The adapter uses the service's sealed Raw domain and finishes each original operation.
/// `put` returns only after the immutable object is durable; Head publication is separate.
pub trait Store {
    type Error;
    fn read(&mut self, id: ObjectId, output: &mut [u8]) -> Result<usize, Self::Error>;
    fn put(&mut self, bytes: &[u8]) -> Result<ObjectId, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Store(E),
    Format(wire::Error),
    Object,
    Tree,
    Height,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Name(Vec<u8>),
    Number(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Directory {
        name: Vec<u8>,
        file_id: u64,
    },
    Inode {
        file_id: u64,
        kind: InodeKind,
        size: u64,
        root: ObjectId,
        inline: Vec<u8>,
    },
    Extent(Extent),
}

impl Record {
    pub fn key(&self) -> Key {
        match self {
            Self::Directory { name, .. } => Key::Name(name.clone()),
            Self::Inode { file_id, .. } => Key::Number(*file_id),
            Self::Extent(e) => Key::Number(e.start),
        }
    }

    fn entry(&self) -> Entry<'_> {
        match self {
            Self::Directory { name, file_id } => Entry::Directory {
                name,
                file_id: *file_id,
            },
            Self::Inode {
                file_id,
                kind,
                size,
                root,
                inline,
            } => Entry::Inode(Inode {
                file_id: *file_id,
                kind: *kind,
                size: *size,
                root: *root,
                inline,
            }),
            Self::Extent(e) => Entry::Extent(*e),
        }
    }
}

#[derive(Clone)]
struct Child {
    id: ObjectId,
    minimum: Key,
    level: u8,
}

enum Contents {
    Leaf(Vec<Record>),
    Branch(Vec<Child>),
}

struct OwnedNode {
    level: u8,
    contents: Contents,
}

impl OwnedNode {
    fn minimum(&self) -> Option<Key> {
        match &self.contents {
            Contents::Leaf(records) => records.first().map(Record::key),
            Contents::Branch(children) => children.first().map(|child| child.minimum.clone()),
        }
    }

    fn len(&self) -> usize {
        match &self.contents {
            Contents::Leaf(records) => records.len(),
            Contents::Branch(children) => children.len(),
        }
    }

    fn thin(&self) -> bool {
        match &self.contents {
            Contents::Leaf(records) => records.is_empty(),
            Contents::Branch(children) => children.len() < 2,
        }
    }
}

/// The owner supplies authority-derived scope and stable extent FileId, never a request's
/// self-declared scope. The codec checks the same facts in every node read or written.
#[derive(Clone, Copy)]
pub struct Tree {
    pub scope: Scope,
    pub kind: TreeKind,
    pub file_id: u64,
}

impl Tree {
    fn key_valid(self, key: &Key) -> bool {
        matches!((self.kind, key), (TreeKind::Directory, Key::Name(_)))
            || matches!(
                (self.kind, key),
                (TreeKind::Inode | TreeKind::Extent, Key::Number(_))
            )
    }

    fn bytes(self, node: &OwnedNode) -> Result<Vec<u8>, wire::Error> {
        let keys: Vec<Vec<u8>> = match &node.contents {
            Contents::Branch(children) => children
                .iter()
                .skip(1)
                .map(|child| match &child.minimum {
                    Key::Name(name) => name.clone(),
                    Key::Number(number) => number.to_le_bytes().to_vec(),
                })
                .collect(),
            Contents::Leaf(_) => Vec::new(),
        };
        let entries: Vec<Entry<'_>> = match &node.contents {
            Contents::Leaf(records) => records.iter().map(Record::entry).collect(),
            Contents::Branch(children) => children
                .iter()
                .skip(1)
                .zip(&keys)
                .map(|(child, key)| Entry::Separator {
                    key,
                    right: child.id,
                })
                .collect(),
        };
        let first_child = match &node.contents {
            Contents::Leaf(_) => EMPTY,
            Contents::Branch(children) => children.first().map_or(EMPTY, |child| child.id),
        };
        let mut bytes = vec![0; wire::NODE_BYTES];
        wire::encode_node(
            Node {
                scope: self.scope,
                kind: self.kind,
                level: node.level,
                file_id: self.file_id,
                first_child,
                entries: &entries,
            },
            &mut bytes,
        )?;
        Ok(bytes)
    }

    fn checked_bytes<S: Store>(
        self,
        store: &mut S,
        id: ObjectId,
    ) -> Result<Vec<u8>, Error<S::Error>> {
        if id == EMPTY {
            return Err(Error::Tree);
        }
        let mut bytes = vec![0; wire::NODE_BYTES];
        if store.read(id, &mut bytes).map_err(Error::Store)? != wire::NODE_BYTES {
            return Err(Error::Object);
        }
        let mut hash = blake3::Hasher::new();
        hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&bytes);
        if *hash.finalize().as_bytes() != id {
            return Err(Error::Object);
        }
        let view = wire::decode_node(&bytes, self.scope).map_err(Error::Format)?;
        if view.kind() != self.kind || view.file_id() != self.file_id {
            return Err(Error::Tree);
        }
        Ok(bytes)
    }

    fn first<S: Store>(self, store: &mut S, mut id: ObjectId) -> Result<Child, Error<S::Error>> {
        let root = id;
        let mut root_level = None;
        let mut expected = None;
        loop {
            let bytes = self.checked_bytes(store, id)?;
            let view = wire::decode_node(&bytes, self.scope).map_err(Error::Format)?;
            if expected.is_some_and(|level| level != view.level()) {
                return Err(Error::Tree);
            }
            root_level.get_or_insert(view.level());
            if view.level() == 0 {
                let minimum = owned_record(view.entries().next().ok_or(Error::Tree)?)
                    .ok_or(Error::Tree)?
                    .key();
                return Ok(Child {
                    id: root,
                    minimum,
                    level: root_level.unwrap(),
                });
            }
            expected = Some(view.level() - 1);
            id = view.first_child();
        }
    }

    fn load<S: Store>(
        self,
        store: &mut S,
        child: &Child,
        upper: Option<&Key>,
    ) -> Result<OwnedNode, Error<S::Error>> {
        let bytes = self.checked_bytes(store, child.id)?;
        let view = wire::decode_node(&bytes, self.scope).map_err(Error::Format)?;
        if view.level() != child.level {
            return Err(Error::Tree);
        }
        let contents = if view.level() == 0 {
            let records: Vec<Record> = view
                .entries()
                .map(|entry| owned_record(entry).unwrap())
                .collect();
            if records.first().map(Record::key).as_ref() != Some(&child.minimum)
                || records
                    .last()
                    .is_some_and(|record| upper.is_some_and(|end| &record.key() >= end))
                || records.last().is_some_and(|record| match (record, upper) {
                    (Record::Extent(extent), Some(Key::Number(end))) => {
                        extent.start + extent.len as u64 > *end
                    }
                    _ => false,
                })
            {
                return Err(Error::Tree);
            }
            Contents::Leaf(records)
        } else {
            let mut children = vec![Child {
                id: view.first_child(),
                minimum: child.minimum.clone(),
                level: view.level() - 1,
            }];
            for entry in view.entries() {
                let Entry::Separator { key, right } = entry else {
                    return Err(Error::Tree);
                };
                let minimum = match self.kind {
                    TreeKind::Directory => Key::Name(key.to_vec()),
                    _ => Key::Number(u64::from_le_bytes(key.try_into().map_err(|_| Error::Tree)?)),
                };
                if minimum <= child.minimum || upper.is_some_and(|end| &minimum >= end) {
                    return Err(Error::Tree);
                }
                children.push(Child {
                    id: right,
                    minimum,
                    level: view.level() - 1,
                });
            }
            Contents::Branch(children)
        };
        Ok(OwnedNode {
            level: view.level(),
            contents,
        })
    }

    pub fn get<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        key: &Key,
    ) -> Result<Option<Record>, Error<S::Error>> {
        Ok(self
            .floor(store, root, key)?
            .filter(|record| &record.key() == key))
    }

    /// Greatest existing key no larger than `key`; extent readers use this to find a
    /// containing range without scanning earlier leaves.
    pub fn floor<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        key: &Key,
    ) -> Result<Option<Record>, Error<S::Error>> {
        if !self.key_valid(key) {
            return Err(Error::Tree);
        }
        if root == EMPTY {
            return Ok(None);
        }
        let mut child = self.first(store, root)?;
        let mut upper = None;
        loop {
            let node = self.load(store, &child, upper.as_ref())?;
            match node.contents {
                Contents::Leaf(mut records) => {
                    let at = records.partition_point(|record| &record.key() <= key);
                    return Ok(if at == 0 {
                        None
                    } else {
                        Some(records.remove(at - 1))
                    });
                }
                Contents::Branch(children) => {
                    let index = children
                        .partition_point(|candidate| &candidate.minimum <= key)
                        .saturating_sub(1);
                    if let Some(next) = children.get(index + 1) {
                        upper = Some(next.minimum.clone());
                    }
                    child = children[index].clone();
                }
            }
        }
    }

    /// Inserts/replaces one exact key. Only the selected leaf and its ancestors are copied;
    /// a split writes the two new siblings. Existing object IDs remain valid for old readers.
    pub fn set<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        record: Record,
    ) -> Result<ObjectId, Error<S::Error>> {
        let key = record.key();
        if !self.key_valid(&key) {
            return Err(Error::Tree);
        }
        // Validate an individual record before reading or writing a candidate path.
        self.bytes(&OwnedNode {
            level: 0,
            contents: Contents::Leaf(vec![record.clone()]),
        })
        .map_err(Error::Format)?;
        self.edit(store, root, key, Some(record))
    }

    /// Removes the key, retaining all other stable records. Thin children merge with one
    /// adjacent sibling; a one-child root collapses. Empty trees use the existing zero root.
    pub fn remove<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        key: &Key,
    ) -> Result<ObjectId, Error<S::Error>> {
        if !self.key_valid(key) {
            return Err(Error::Tree);
        }
        if root == EMPTY {
            return Ok(root);
        }
        if self.get(store, root, key)?.is_none() {
            return Ok(root);
        }
        self.edit(store, root, key.clone(), None)
    }

    fn edit<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        key: Key,
        record: Option<Record>,
    ) -> Result<ObjectId, Error<S::Error>> {
        let mut path = Vec::new();
        let mut leaf_upper = None;
        let mut node = if root == EMPTY {
            OwnedNode {
                level: 0,
                contents: Contents::Leaf(Vec::new()),
            }
        } else {
            let mut child = self.first(store, root)?;
            let mut upper = None;
            loop {
                let node = self.load(store, &child, upper.as_ref())?;
                if node.level == 0 {
                    leaf_upper = upper;
                    break node;
                }
                let Contents::Branch(children) = &node.contents else {
                    return Err(Error::Tree);
                };
                let index = children
                    .partition_point(|candidate| candidate.minimum <= key)
                    .saturating_sub(1);
                let next_upper = children
                    .get(index + 1)
                    .map(|next| next.minimum.clone())
                    .or_else(|| upper.clone());
                child = children[index].clone();
                path.push((node, index, upper));
                upper = next_upper;
            }
        };
        let Contents::Leaf(records) = &mut node.contents else {
            return Err(Error::Tree);
        };
        let index = records.partition_point(|candidate| candidate.key() < key);
        if records
            .get(index)
            .is_some_and(|candidate| candidate.key() == key)
        {
            records.remove(index);
        }
        if let Some(record) = record {
            records.insert(index, record);
        }
        if records
            .last()
            .is_some_and(|record| match (record, leaf_upper.as_ref()) {
                (Record::Extent(extent), Some(Key::Number(end))) => {
                    extent.start + extent.len as u64 > *end
                }
                _ => false,
            })
        {
            return Err(Error::Tree);
        }
        while let Some((mut parent, index, parent_upper)) = path.pop() {
            let Contents::Branch(children) = &mut parent.contents else {
                return Err(Error::Tree);
            };
            if node.thin() {
                let sibling_index = if index == 0 { 1 } else { index - 1 };
                let sibling_upper = children
                    .get(sibling_index + 1)
                    .map(|next| &next.minimum)
                    .or(parent_upper.as_ref());
                let sibling = self.load(store, &children[sibling_index], sibling_upper)?;
                let left = index.min(sibling_index);
                node = if index < sibling_index {
                    combine(node, sibling)
                } else {
                    combine(sibling, node)
                }
                .ok_or(Error::Tree)?;
                children.drain(left..left + 2);
                let replacement = self.write_split(store, node)?;
                children.splice(left..left, replacement);
            } else {
                children.remove(index);
                children.splice(index..index, self.write_split(store, node)?);
            }
            node = parent;
        }
        if node.len() == 0 {
            return Ok(EMPTY);
        }
        if let Contents::Branch(children) = &node.contents {
            if children.len() == 1 {
                return Ok(children[0].id);
            }
        }
        let mut roots = self.write_split(store, node)?;
        if roots.len() == 1 {
            return Ok(roots.remove(0).id);
        }
        let level = roots[0]
            .level
            .checked_add(1)
            .filter(|level| *level <= wire::MAX_LEVEL)
            .ok_or(Error::Height)?;
        let root = OwnedNode {
            level,
            contents: Contents::Branch(roots),
        };
        Ok(self.write(store, root)?.id)
    }

    fn write<S: Store>(self, store: &mut S, node: OwnedNode) -> Result<Child, Error<S::Error>> {
        let minimum = node.minimum().ok_or(Error::Tree)?;
        let bytes = self.bytes(&node).map_err(Error::Format)?;
        let id = store.put(&bytes).map_err(Error::Store)?;
        let mut hash = blake3::Hasher::new();
        hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&bytes);
        if *hash.finalize().as_bytes() != id {
            return Err(Error::Object);
        }
        Ok(Child {
            id,
            minimum,
            level: node.level,
        })
    }

    fn write_split<S: Store>(
        self,
        store: &mut S,
        mut node: OwnedNode,
    ) -> Result<Vec<Child>, Error<S::Error>> {
        match self.bytes(&node) {
            Ok(_) => return Ok(vec![self.write(store, node)?]),
            Err(wire::Error::Capacity) => {}
            Err(error) => return Err(Error::Format(error)),
        }
        // Each existing node fits 3964 bytes and one added entry is at most 308 bytes.
        // Choose a byte-balanced cut which leaves two encodable nodes, rather than a count
        // midpoint that can overflow when directory names or inline inode lengths differ.
        let mut choice = None;
        let mut difference = usize::MAX;
        for cut in 1..node.len() {
            if node.level > 0 && (cut < 2 || node.len() - cut < 2) {
                continue;
            }
            let (left, right) = slices(&node, cut);
            let (a, b) = (payload_bytes(&left), payload_bytes(&right));
            if a <= 3964 && b <= 3964 {
                let delta = a.abs_diff(b);
                if delta < difference {
                    choice = Some(cut);
                    difference = delta;
                }
            }
        }
        let cut = choice.ok_or(Error::Tree)?;
        let right = match &mut node.contents {
            Contents::Leaf(records) => OwnedNode {
                level: node.level,
                contents: Contents::Leaf(records.split_off(cut)),
            },
            Contents::Branch(children) => OwnedNode {
                level: node.level,
                contents: Contents::Branch(children.split_off(cut)),
            },
        };
        Ok(vec![self.write(store, node)?, self.write(store, right)?])
    }

    /// Traversal uses this root's child paths; it neither follows a leaf next pointer nor a
    /// parent branch. Returning false stops at the caller's enumeration/operation budget.
    pub fn visit<S: Store>(
        self,
        store: &mut S,
        root: ObjectId,
        mut visitor: impl FnMut(&Record) -> bool,
    ) -> Result<(), Error<S::Error>> {
        if root == EMPTY {
            return Ok(());
        }
        let first = self.first(store, root)?;
        let mut pending = vec![(first, None)];
        while let Some((child, upper)) = pending.pop() {
            match self.load(store, &child, upper.as_ref())?.contents {
                Contents::Leaf(records) => {
                    for record in &records {
                        if !visitor(record) {
                            return Ok(());
                        }
                    }
                }
                Contents::Branch(children) => {
                    for index in (0..children.len()).rev() {
                        let bound = children
                            .get(index + 1)
                            .map(|next| next.minimum.clone())
                            .or_else(|| upper.clone());
                        pending.push((children[index].clone(), bound));
                    }
                }
            }
        }
        Ok(())
    }
}

fn owned_record(entry: Entry<'_>) -> Option<Record> {
    Some(match entry {
        Entry::Directory { name, file_id } => Record::Directory {
            name: name.to_vec(),
            file_id,
        },
        Entry::Inode(i) => Record::Inode {
            file_id: i.file_id,
            kind: i.kind,
            size: i.size,
            root: i.root,
            inline: i.inline.to_vec(),
        },
        Entry::Extent(e) => Record::Extent(e),
        Entry::Separator { .. } => return None,
    })
}

fn combine(mut left: OwnedNode, right: OwnedNode) -> Option<OwnedNode> {
    if left.level != right.level {
        return None;
    }
    match (&mut left.contents, right.contents) {
        (Contents::Leaf(a), Contents::Leaf(b)) => a.extend(b),
        (Contents::Branch(a), Contents::Branch(b)) => a.extend(b),
        _ => return None,
    }
    Some(left)
}

fn slices(node: &OwnedNode, cut: usize) -> (OwnedNode, OwnedNode) {
    let (left, right) = match &node.contents {
        Contents::Leaf(records) => (
            Contents::Leaf(records[..cut].to_vec()),
            Contents::Leaf(records[cut..].to_vec()),
        ),
        Contents::Branch(children) => (
            Contents::Branch(children[..cut].to_vec()),
            Contents::Branch(children[cut..].to_vec()),
        ),
    };
    (
        OwnedNode {
            level: node.level,
            contents: left,
        },
        OwnedNode {
            level: node.level,
            contents: right,
        },
    )
}

fn payload_bytes(node: &OwnedNode) -> usize {
    match &node.contents {
        Contents::Leaf(records) => records
            .iter()
            .map(|record| match record {
                Record::Directory { name, .. } => 1 + name.len() + 8,
                Record::Inode { inline, .. } => 52 + inline.len(),
                Record::Extent(_) => 52,
            })
            .sum(),
        Contents::Branch(children) => children
            .iter()
            .skip(1)
            .map(|child| {
                33 + match &child.minimum {
                    Key::Name(name) => name.len(),
                    Key::Number(_) => 8,
                }
            })
            .sum(),
    }
}

#[cfg(test)]
#[path = "vfs_tree_tests.rs"]
mod tests;
