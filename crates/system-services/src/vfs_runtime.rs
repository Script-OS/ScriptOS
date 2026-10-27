//! VFS branch owner: immutable candidates followed by the original Raw Ref CAS.
//! This module handles storage, not caller authorization or capability publication.

use crate::vfs_tree::{self as tree, Key, ObjectId, Record, Store, Tree, EMPTY};
use alloc::{vec, vec::Vec};
use shared::vfs_revision::{self as wire, Extent, Head, InodeKind, Scope, TreeKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reference {
    pub object: ObjectId,
    pub sequence: u64,
}

pub trait BranchStore: Store {
    fn read_ref(&mut self, key: ObjectId) -> Result<Option<Reference>, Self::Error>;
    /// Success means the original CAS is durable and its returned exact Ref sequence is
    /// verified. Conflict is known no-commit; an error can have unknown effects.
    fn publish(
        &mut self,
        key: ObjectId,
        expected: Option<Reference>,
        desired: ObjectId,
    ) -> Result<Option<Reference>, Self::Error>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    Store(E),
    Tree(tree::Error<E>),
    Format(wire::Error),
    Object,
    NotFound,
    Exists,
    NotDirectory,
    NotFile,
    NotEmpty,
    InvalidName,
    InvalidRange,
    Capacity,
    Conflict,
    /// A previous source/commit error requires recovery of the original Head before another
    /// mutation. It does not mean that the previous candidate had no effect.
    RecoveryRequired,
}

/// One selected branch. Handles bind this branch plus stable FileId, rather than a name.
/// Directory selector zero denotes the branch's root; it is never a public capability.
pub struct Branch {
    head: Head,
    reference: Option<Reference>,
    key: ObjectId,
    recovered: bool,
}

impl Branch {
    pub fn head(&self) -> Head {
        self.head
    }

    pub fn ref_key(scope: Scope, branch: u64) -> ObjectId {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS VFS Branch Ref v1\0");
        hash.update(&[scope.kind as u8]);
        hash.update(&scope.workspace.to_le_bytes());
        hash.update(&scope.user.to_le_bytes());
        hash.update(&scope.package);
        hash.update(&branch.to_le_bytes());
        *hash.finalize().as_bytes()
    }

    pub fn recover<S: BranchStore>(
        store: &mut S,
        scope: Scope,
        branch: u64,
    ) -> Result<Self, Error<S::Error>> {
        let key = Self::ref_key(scope, branch);
        let reference = store.read_ref(key).map_err(Error::Store)?;
        let head = match reference {
            None => {
                let head = Head {
                    scope,
                    branch_id: branch,
                    generation: 1,
                    directory_root: EMPTY,
                    inode_root: EMPTY,
                };
                wire::encode_head(head, &mut [0; wire::HEAD_BYTES]).map_err(Error::Format)?;
                head
            }
            Some(reference) => {
                let mut bytes = [0; wire::HEAD_BYTES];
                let length = store
                    .read(reference.object, &mut bytes)
                    .map_err(Error::Store)?;
                if length != bytes.len() || object_id(&bytes) != reference.object {
                    return Err(Error::Object);
                }
                let head = wire::decode_head(&bytes, scope).map_err(Error::Format)?;
                if head.branch_id != branch || reference.sequence == 0 {
                    return Err(Error::Object);
                }
                head
            }
        };
        Ok(Self {
            head,
            reference,
            key,
            recovered: true,
        })
    }

    fn tree(&self, kind: TreeKind, file: u64) -> Tree {
        Tree {
            scope: self.head.scope,
            kind,
            file_id: file,
        }
    }

    fn require_recovered<E>(&self) -> Result<(), Error<E>> {
        if self.recovered {
            Ok(())
        } else {
            Err(Error::RecoveryRequired)
        }
    }

    pub fn inode<S: Store>(&self, store: &mut S, file: u64) -> Result<Record, Error<S::Error>> {
        self.require_recovered()?;
        self.tree(TreeKind::Inode, 0)
            .get(store, self.head.inode_root, &Key::Number(file))
            .map_err(Error::Tree)?
            .ok_or(Error::NotFound)
    }

    fn directory_root<S: Store>(
        &self,
        store: &mut S,
        directory: u64,
    ) -> Result<ObjectId, Error<S::Error>> {
        if directory == 0 {
            return Ok(self.head.directory_root);
        }
        match self.inode(store, directory)? {
            Record::Inode {
                kind: InodeKind::Directory,
                root,
                ..
            } => Ok(root),
            _ => Err(Error::NotDirectory),
        }
    }

    pub fn lookup<S: Store>(
        &self,
        store: &mut S,
        directory: u64,
        name: &[u8],
    ) -> Result<u64, Error<S::Error>> {
        self.require_recovered()?;
        valid_name(name)?;
        let root = self.directory_root(store, directory)?;
        match self
            .tree(TreeKind::Directory, 0)
            .get(store, root, &Key::Name(name.to_vec()))
            .map_err(Error::Tree)?
        {
            Some(Record::Directory { file_id, .. }) => Ok(file_id),
            _ => Err(Error::NotFound),
        }
    }

    pub fn list<S: Store>(
        &self,
        store: &mut S,
        directory: u64,
        visitor: impl FnMut(&Record) -> bool,
    ) -> Result<(), Error<S::Error>> {
        self.require_recovered()?;
        let root = self.directory_root(store, directory)?;
        self.tree(TreeKind::Directory, 0)
            .visit(store, root, visitor)
            .map_err(Error::Tree)
    }

    fn replace_directory<S: Store>(
        &self,
        store: &mut S,
        head: &mut Head,
        directory: u64,
        root: ObjectId,
    ) -> Result<(), Error<S::Error>> {
        if directory == 0 {
            head.directory_root = root;
        } else {
            head.inode_root = self
                .tree(TreeKind::Inode, 0)
                .set(
                    store,
                    head.inode_root,
                    Record::Inode {
                        file_id: directory,
                        kind: InodeKind::Directory,
                        size: 0,
                        root,
                        inline: Vec::new(),
                    },
                )
                .map_err(Error::Tree)?;
        }
        Ok(())
    }

    fn commit<S: BranchStore>(
        &mut self,
        store: &mut S,
        mut head: Head,
    ) -> Result<(), Error<S::Error>> {
        head.generation = self.head.generation.checked_add(1).ok_or(Error::Capacity)?;
        let mut bytes = [0; wire::HEAD_BYTES];
        wire::encode_head(head, &mut bytes).map_err(Error::Format)?;
        let id = store.put(&bytes).map_err(|error| {
            self.recovered = false;
            Error::Store(error)
        })?;
        if id != object_id(&bytes) {
            self.recovered = false;
            return Err(Error::Object);
        }
        let reference = store
            .publish(self.key, self.reference, id)
            .map_err(|error| {
                self.recovered = false;
                Error::Store(error)
            })?;
        match reference {
            Some(reference)
                if reference.object == id
                    && reference.sequence != 0
                    && self
                        .reference
                        .is_none_or(|old| reference.sequence > old.sequence) =>
            {
                self.reference = Some(reference);
                self.head = head;
                Ok(())
            }
            None => {
                self.recovered = false;
                Err(Error::Conflict)
            }
            _ => {
                self.recovered = false;
                Err(Error::Object)
            }
        }
    }

    /// Native adapters must stop/recover after a storage error at any immutable put, not
    /// merely after Head CAS: the underlying Raw operation/custody can still be outstanding.
    fn finish<T, E>(&mut self, result: Result<T, Error<E>>) -> Result<T, Error<E>> {
        if matches!(
            result,
            Err(Error::Store(_)
                | Error::Tree(tree::Error::Store(_))
                | Error::Object
                | Error::Tree(tree::Error::Object))
        ) {
            self.recovered = false;
        }
        result
    }

    pub fn create<S: BranchStore>(
        &mut self,
        store: &mut S,
        directory: u64,
        name: &[u8],
        kind: InodeKind,
        body: &[u8],
    ) -> Result<u64, Error<S::Error>> {
        let result = self.create_inner(store, directory, name, kind, body);
        self.finish(result)
    }

    fn create_inner<S: BranchStore>(
        &mut self,
        store: &mut S,
        directory: u64,
        name: &[u8],
        kind: InodeKind,
        body: &[u8],
    ) -> Result<u64, Error<S::Error>> {
        self.require_recovered()?;
        valid_name(name)?;
        if kind == InodeKind::Directory && !body.is_empty() {
            return Err(Error::InvalidRange);
        }
        if kind == InodeKind::Symlink
            && (body.is_empty()
                || body.len() > 4096
                || body.contains(&0)
                || core::str::from_utf8(body).is_err())
        {
            return Err(Error::InvalidRange);
        }
        if body.len() > wire::INLINE_BYTES && kind != InodeKind::Symlink {
            return Err(Error::InvalidRange);
        }
        let directory_root = self.directory_root(store, directory)?;
        let directories = self.tree(TreeKind::Directory, 0);
        if directories
            .get(store, directory_root, &Key::Name(name.to_vec()))
            .map_err(Error::Tree)?
            .is_some()
        {
            return Err(Error::Exists);
        }
        let inodes = self.tree(TreeKind::Inode, 0);
        let greatest = inodes
            .floor(store, self.head.inode_root, &Key::Number(u64::MAX))
            .map_err(Error::Tree)?;
        let file_id = match greatest {
            Some(record) => match record.key() {
                Key::Number(id) => id.checked_add(1),
                _ => None,
            },
            None => Some(1),
        }
        .filter(|id| *id != 0)
        .ok_or(Error::Capacity)?;
        let (root, inline) = if body.len() <= wire::INLINE_BYTES {
            (EMPTY, body.to_vec())
        } else {
            let mut page = vec![0; wire::UPDATE_BYTES as usize];
            page[..body.len()].copy_from_slice(body);
            let object = checked_put(store, &page)?;
            let root = self
                .tree(TreeKind::Extent, file_id)
                .set(
                    store,
                    EMPTY,
                    Record::Extent(Extent {
                        start: 0,
                        object,
                        object_offset: 0,
                        len: wire::UPDATE_BYTES,
                        hole: false,
                    }),
                )
                .map_err(Error::Tree)?;
            (root, Vec::new())
        };
        let mut head = self.head;
        head.inode_root = inodes
            .set(
                store,
                head.inode_root,
                Record::Inode {
                    file_id,
                    kind,
                    size: body.len() as u64,
                    root,
                    inline,
                },
            )
            .map_err(Error::Tree)?;
        let directory_root = directories
            .set(
                store,
                directory_root,
                Record::Directory {
                    name: name.to_vec(),
                    file_id,
                },
            )
            .map_err(Error::Tree)?;
        self.replace_directory(store, &mut head, directory, directory_root)?;
        self.commit(store, head)?;
        Ok(file_id)
    }

    /// Removing a name retains its inode for already opened handles; this neither exposes
    /// an inode-number open API nor claims physical storage reclamation.
    pub fn unlink<S: BranchStore>(
        &mut self,
        store: &mut S,
        directory: u64,
        name: &[u8],
    ) -> Result<(), Error<S::Error>> {
        let result = (|| {
            let file = self.lookup(store, directory, name)?;
            if let Record::Inode {
                kind: InodeKind::Directory,
                root,
                ..
            } = self.inode(store, file)?
            {
                if root != EMPTY {
                    return Err(Error::NotEmpty);
                }
            }
            let root = self.directory_root(store, directory)?;
            let root = self
                .tree(TreeKind::Directory, 0)
                .remove(store, root, &Key::Name(name.to_vec()))
                .map_err(Error::Tree)?;
            let mut head = self.head;
            self.replace_directory(store, &mut head, directory, root)?;
            self.commit(store, head)
        })();
        self.finish(result)
    }

    /// Both directory edits and the unchanged FileId publish together under one Head CAS.
    /// `destination_ancestors` is the resolver's root-bounded directory chain; moving a
    /// directory into itself/its descendants is rejected before any candidate is written.
    pub fn rename<S: BranchStore>(
        &mut self,
        store: &mut S,
        from: u64,
        old: &[u8],
        to: u64,
        new: &[u8],
        destination_ancestors: &[u64],
    ) -> Result<(), Error<S::Error>> {
        let result = (|| {
            self.require_recovered()?;
            valid_name(new)?;
            let file = self.lookup(store, from, old)?;
            if from == to && old == new {
                return Ok(());
            }
            if let Record::Inode {
                kind: InodeKind::Directory,
                ..
            } = self.inode(store, file)?
            {
                if to == file || destination_ancestors.contains(&file) {
                    return Err(Error::InvalidRange);
                }
            }
            let directories = self.tree(TreeKind::Directory, 0);
            let source = self.directory_root(store, from)?;
            let destination = self.directory_root(store, to)?;
            if directories
                .get(store, destination, &Key::Name(new.to_vec()))
                .map_err(Error::Tree)?
                .is_some()
            {
                return Err(Error::Exists);
            }
            let source = directories
                .remove(store, source, &Key::Name(old.to_vec()))
                .map_err(Error::Tree)?;
            let destination = directories
                .set(
                    store,
                    if from == to { source } else { destination },
                    Record::Directory {
                        name: new.to_vec(),
                        file_id: file,
                    },
                )
                .map_err(Error::Tree)?;
            let mut head = self.head;
            if from != to {
                self.replace_directory(store, &mut head, from, source)?;
            }
            self.replace_directory(store, &mut head, to, destination)?;
            self.commit(store, head)
        })();
        self.finish(result)
    }

    pub fn read<S: Store>(
        &self,
        store: &mut S,
        file: u64,
        offset: u64,
        output: &mut [u8],
    ) -> Result<usize, Error<S::Error>> {
        let Record::Inode {
            kind,
            size,
            root,
            inline,
            ..
        } = self.inode(store, file)?
        else {
            return Err(Error::NotFile);
        };
        if kind == InodeKind::Directory {
            return Err(Error::NotFile);
        }
        let length = output
            .len()
            .min(size.saturating_sub(offset).min(usize::MAX as u64) as usize);
        if length == 0 {
            return Ok(0);
        }
        if size <= wire::INLINE_BYTES as u64 {
            output[..length].copy_from_slice(&inline[offset as usize..offset as usize + length]);
            return Ok(length);
        }
        output[..length].fill(0);
        let tree = self.tree(TreeKind::Extent, file);
        let mut done = 0;
        while done < length {
            let position = offset + done as u64;
            let step = (wire::UPDATE_BYTES as usize
                - position as usize % wire::UPDATE_BYTES as usize)
                .min(length - done);
            if let Some(Record::Extent(extent)) = tree
                .floor(store, root, &Key::Number(position))
                .map_err(Error::Tree)?
            {
                if !extent.hole && position < extent.start + extent.len as u64 {
                    let bytes = read_extent(store, extent.object)?;
                    let start = (extent.object_offset as u64 + position - extent.start) as usize;
                    if start.checked_add(step).is_none_or(|end| end > bytes.len()) {
                        return Err(Error::Object);
                    }
                    output[done..done + step].copy_from_slice(&bytes[start..start + step]);
                }
            }
            done += step;
        }
        Ok(length)
    }

    /// Commits at most the remainder of one 4KiB update unit. A large-write adapter repeats
    /// this and reports only completed units; a failing/unknown unit is never counted.
    pub fn write_unit<S: BranchStore>(
        &mut self,
        store: &mut S,
        file: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<usize, Error<S::Error>> {
        let result = self.write_inner(store, file, Some(offset), bytes);
        self.finish(result)
    }

    pub fn append_unit<S: BranchStore>(&mut self, store: &mut S, file: u64,
        bytes: &[u8]) -> Result<usize, Error<S::Error>> {
        let result = self.write_inner(store, file, None, bytes);
        self.finish(result)
    }

    fn write_inner<S: BranchStore>(
        &mut self,
        store: &mut S,
        file: u64,
        offset: Option<u64>,
        bytes: &[u8],
    ) -> Result<usize, Error<S::Error>> {
        self.require_recovered()?;
        let Record::Inode {
            kind: InodeKind::File,
            size,
            mut root,
            inline,
            ..
        } = self.inode(store, file)?
        else {
            return Err(Error::NotFile);
        };
        let offset = offset.unwrap_or(size);
        let unit = wire::UPDATE_BYTES as usize;
        let length = bytes.len().min(unit - offset as usize % unit);
        if length == 0 {
            return Ok(0);
        }
        let end = offset
            .checked_add(length as u64)
            .ok_or(Error::InvalidRange)?;
        let size_after = size.max(end);
        let inline_after = if size_after <= wire::INLINE_BYTES as u64 {
            let mut data = inline;
            data.resize(size_after as usize, 0);
            data[offset as usize..end as usize].copy_from_slice(&bytes[..length]);
            data
        } else {
            if size <= wire::INLINE_BYTES as u64 && size != 0 && offset >= unit as u64 {
                let mut page = vec![0; unit];
                page[..inline.len()].copy_from_slice(&inline);
                root = self.replace_unit(store, file, root, 0, &page)?;
            }
            let start = offset / unit as u64 * unit as u64;
            let mut page = vec![0; unit];
            self.read(store, file, start, &mut page)?;
            let at = (offset - start) as usize;
            page[at..at + length].copy_from_slice(&bytes[..length]);
            root = self.replace_unit(store, file, root, start, &page)?;
            Vec::new()
        };
        let mut head = self.head;
        head.inode_root = self
            .tree(TreeKind::Inode, 0)
            .set(
                store,
                head.inode_root,
                Record::Inode {
                    file_id: file,
                    kind: InodeKind::File,
                    size: size_after,
                    root,
                    inline: inline_after,
                },
            )
            .map_err(Error::Tree)?;
        self.commit(store, head)?;
        Ok(length)
    }

    fn replace_unit<S: Store>(
        &self,
        store: &mut S,
        file: u64,
        mut root: ObjectId,
        start: u64,
        page: &[u8],
    ) -> Result<ObjectId, Error<S::Error>> {
        let tree = self.tree(TreeKind::Extent, file);
        let end = start
            .checked_add(wire::UPDATE_BYTES as u64)
            .ok_or(Error::InvalidRange)?;
        if let Some(Record::Extent(old)) = tree
            .floor(store, root, &Key::Number(start))
            .map_err(Error::Tree)?
        {
            let old_end = old.start + old.len as u64;
            if start < old_end {
                root = tree
                    .remove(store, root, &Key::Number(old.start))
                    .map_err(Error::Tree)?;
                if old.start < start {
                    root = tree
                        .set(
                            store,
                            root,
                            Record::Extent(Extent {
                                len: (start - old.start) as u32,
                                ..old
                            }),
                        )
                        .map_err(Error::Tree)?;
                }
                if end < old_end {
                    root = tree
                        .set(
                            store,
                            root,
                            Record::Extent(Extent {
                                start: end,
                                len: (old_end - end) as u32,
                                object_offset: if old.hole {
                                    0
                                } else {
                                    old.object_offset + (end - old.start) as u32
                                },
                                ..old
                            }),
                        )
                        .map_err(Error::Tree)?;
                }
            }
        }
        let object = checked_put(store, page)?;
        tree.set(
            store,
            root,
            Record::Extent(Extent {
                start,
                object,
                object_offset: 0,
                len: wire::UPDATE_BYTES,
                hole: false,
            }),
        )
        .map_err(Error::Tree)
    }

    pub fn truncate<S: BranchStore>(
        &mut self,
        store: &mut S,
        file: u64,
        size_after: u64,
    ) -> Result<(), Error<S::Error>> {
        let result = (|| {
            self.require_recovered()?;
            let Record::Inode {
                kind: InodeKind::File,
                size,
                mut root,
                inline,
                ..
            } = self.inode(store, file)?
            else {
                return Err(Error::NotFile);
            };
            if size == size_after {
                return Ok(());
            }
            let unit = wire::UPDATE_BYTES as u64;
            let inline_after = if size_after <= wire::INLINE_BYTES as u64 {
                let mut data = vec![0; size_after as usize];
                self.read(store, file, 0, &mut data)?;
                root = EMPTY;
                data
            } else {
                if size <= wire::INLINE_BYTES as u64 {
                    let mut page = vec![0; unit as usize];
                    page[..inline.len()].copy_from_slice(&inline);
                    root = self.replace_unit(store, file, root, 0, &page)?;
                }
                if size_after < size {
                    let start = size_after / unit * unit;
                    let tree = self.tree(TreeKind::Extent, file);
                    let mut remove = Vec::new();
                    tree.visit(store, root, |record| {
                        if let Record::Extent(e) = record {
                            if e.start >= start {
                                remove.push(e.start);
                            }
                        }
                        true
                    })
                    .map_err(Error::Tree)?;
                    for key in remove {
                        root = tree
                            .remove(store, root, &Key::Number(key))
                            .map_err(Error::Tree)?;
                    }
                    if start % unit == 0 {
                        if let Some(Record::Extent(old)) = tree
                            .floor(store, root, &Key::Number(start))
                            .map_err(Error::Tree)?
                        {
                            if old.start < start && old.start + old.len as u64 > start {
                                root = tree
                                    .set(
                                        store,
                                        root,
                                        Record::Extent(Extent {
                                            len: (start - old.start) as u32,
                                            ..old
                                        }),
                                    )
                                    .map_err(Error::Tree)?;
                            }
                        }
                    }
                    if size_after % unit != 0 {
                        let mut page = vec![0; unit as usize];
                        self.read(
                            store,
                            file,
                            start,
                            &mut page[..(size_after - start) as usize],
                        )?;
                        root = self.replace_unit(store, file, root, start, &page)?;
                    }
                }
                Vec::new()
            };
            let mut head = self.head;
            head.inode_root = self
                .tree(TreeKind::Inode, 0)
                .set(
                    store,
                    head.inode_root,
                    Record::Inode {
                        file_id: file,
                        kind: InodeKind::File,
                        size: size_after,
                        root,
                        inline: inline_after,
                    },
                )
                .map_err(Error::Tree)?;
            self.commit(store, head)
        })();
        self.finish(result)
    }
}

fn valid_name<E>(name: &[u8]) -> Result<(), Error<E>> {
    if name.is_empty()
        || name.len() > 255
        || name == b"."
        || name == b".."
        || name.iter().any(|b| *b == 0 || *b == b'/')
    {
        Err(Error::InvalidName)
    } else {
        Ok(())
    }
}

fn object_id(bytes: &[u8]) -> ObjectId {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

fn checked_put<S: Store>(store: &mut S, bytes: &[u8]) -> Result<ObjectId, Error<S::Error>> {
    let id = store.put(bytes).map_err(Error::Store)?;
    if id == object_id(bytes) {
        Ok(id)
    } else {
        Err(Error::Object)
    }
}

fn read_extent<S: Store>(store: &mut S, id: ObjectId) -> Result<Vec<u8>, Error<S::Error>> {
    let mut bytes = vec![0; wire::EXTENT_BYTES as usize];
    let length = store.read(id, &mut bytes).map_err(Error::Store)?;
    if length == 0 || length > bytes.len() {
        return Err(Error::Object);
    }
    bytes.truncate(length);
    if object_id(&bytes) != id {
        return Err(Error::Object);
    }
    Ok(bytes)
}

#[cfg(test)]
#[path = "vfs_runtime_tests.rs"]
mod tests;
