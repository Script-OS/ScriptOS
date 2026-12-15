//! Reachable root-set mark-and-sweep CAS garbage collector (`no_std + alloc`).
//!
//! Traverses every live branch root (`main`, active user branches, `trash/*`,
//! `shadow/*`, etc.), plus any persisted package revision objects present in CAS,
//! and collects the exact canonical `(kind, hash)` live object set so dead blobs
//! (deleted/purged branches and overwritten file versions) can be reclaimed and
//! compacted cleanly.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::archive::collect_revision_objects;
use crate::backend::StoreBackend;
use crate::fs::{parse_tree, validate_tree_namespace, EntryKind, MAX_TREE_BYTES, TREE_MAGIC};
use crate::hash::Hash;
use crate::object::{self, KIND_CHUNK, KIND_COMMIT, KIND_MANIFEST};
use crate::store::{Error, Repo};

/// Garbage collection retention policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GcMode {
    /// Default policy: keep all objects reachable from every live branch's tip
    /// `revision` and `fs_root` (including every file entry's commit, manifest,
    /// and chunks). Reclaims deleted/purged branches and overwritten older versions.
    #[default]
    ReachableTips,
    /// Retain every live branch's full parent commit chain in addition to tips.
    ReachableWithHistory,
}

/// Statistics returned by [`Repo::gc_and_compact`] and [`Repo::gc_and_compact_with_mode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcStats {
    pub live_objects: usize,
    pub reclaimed_objects: usize,
    pub live_bytes: u64,
    pub reclaimed_bytes: u64,
    pub sectors_before: u64,
    pub sectors_after: u64,
    pub compacted: bool,
}

/// Current storage volume utilization and dual-arena state returned by [`Repo::volume_usage`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VolumeUsage {
    pub total_sectors: u64,
    pub arena_sectors: u64,
    pub used_sectors: u64,
    pub active_arena: u8,
    pub generation: u64,
    pub live_objects: usize,
    pub total_objects: usize,
}

/// Traverse every live branch root in `repo` using [`GcMode::ReachableTips`] and
/// return all reachable CAS objects sorted canonically by `(kind, hash)`.
pub fn collect_live_objects<B: StoreBackend>(repo: &Repo<B>) -> Result<Vec<(u8, Hash)>, Error> {
    collect_live_objects_with_mode(repo, GcMode::ReachableTips)
}

/// Traverse every live branch root in `repo` under `mode` and return all reachable
/// CAS objects sorted canonically by `(kind, hash)`.
pub fn collect_live_objects_with_mode<B: StoreBackend>(
    repo: &Repo<B>,
    mode: GcMode,
) -> Result<Vec<(u8, Hash)>, Error> {
    collect_live_objects_internal(repo, mode, None, &[], &[], &[])
}

/// Internal root-set collector supporting optional branch exclusion (for full-arena
/// atomic delete compaction) and in-flight pinned roots (for transparent auto-compaction).
pub(crate) fn collect_live_objects_internal<B: StoreBackend>(
    repo: &Repo<B>,
    mode: GcMode,
    exclude_branch: Option<&str>,
    extra_revisions: &[Hash],
    extra_fs_roots: &[Hash],
    extra_chunks: &[Hash],
) -> Result<Vec<(u8, Hash)>, Error> {
    let mut visited: BTreeMap<Hash, u8> = BTreeMap::new();
    let walk_parents = mode == GcMode::ReachableWithHistory;

    // 1. Walk every live branch (`main`, user branches, `trash/*`, `shadow/*`, etc.).
    for (name, tip) in repo.branches_slice() {
        if exclude_branch == Some(name.as_str()) {
            continue;
        }
        if !tip.revision.is_zero() {
            mark_revision_with_mode(repo, tip.revision, walk_parents, &mut visited)?;
        }
        if !tip.fs_root.is_zero() {
            mark_revision_with_mode(repo, tip.fs_root, walk_parents, &mut visited)?;
            try_mark_fs_tree_files(repo, tip.fs_root, &mut visited, true)?;
        }
    }

    // 2. Preserve any persisted package revisions that happen to exist as CAS objects.
    if let Some(pkgs) = repo.backend().persisted_package_revisions() {
        for &hash in pkgs {
            mark_optional_cas_object(repo, hash, &mut visited)?;
        }
    }

    // 2b. Preserve all online Lore CAS dynamic package executable payloads.
    for pkg in repo.dyn_packages() {
        if !pkg.payload_rev.is_zero() {
            collect_revision_objects(repo, pkg.payload_rev, &mut visited)?;
        }
    }

    // 3. Preserve in-flight staged detached revisions & raw chunks (auto-compaction only).
    for &chunk_addr in extra_chunks {
        if !chunk_addr.is_zero() && !visited.contains_key(&chunk_addr) {
            if let Some(bytes) = repo.backend().get(&chunk_addr)? {
                if object::chunk_address(&bytes) == chunk_addr {
                    visited.insert(chunk_addr, KIND_CHUNK);
                }
            }
        }
    }
    for &rev in extra_revisions {
        if rev.is_zero() {
            continue;
        }
        if repo.backend().has(&rev)? {
            collect_revision_objects(repo, rev, &mut visited)?;
            try_mark_fs_tree_files(repo, rev, &mut visited, false)?;
        }
    }

    // 4. Preserve in-flight FS roots about to be published (auto-compaction only).
    for &root in extra_fs_roots {
        if root.is_zero() {
            continue;
        }
        collect_revision_objects(repo, root, &mut visited)?;
        try_mark_fs_tree_files(repo, root, &mut visited, true)?;
    }

    // Canonical `(kind, hash)` ordering for deterministic segment compaction.
    let mut live: Vec<(u8, Hash)> = visited
        .into_iter()
        .map(|(hash, kind)| (kind, hash))
        .collect();
    live.sort_unstable();
    Ok(live)
}

/// Iteratively mark a commit revision (and optionally its ancestor parent chain)
/// without unbounded call-stack recursion.
fn mark_revision_with_mode<B: StoreBackend>(
    repo: &Repo<B>,
    start_rev: Hash,
    walk_parents: bool,
    visited: &mut BTreeMap<Hash, u8>,
) -> Result<(), Error> {
    if !walk_parents {
        return collect_revision_objects(repo, start_rev, visited);
    }
    let mut stack: Vec<Hash> = Vec::new();
    stack.push(start_rev);
    while let Some(rev) = stack.pop() {
        if rev.is_zero() || visited.contains_key(&rev) {
            continue;
        }
        let commit_bytes = repo
            .backend()
            .get(&rev)?
            .ok_or(Error::ObjectNotFound { address: rev })?;
        if object::hash_commit_bytes(&commit_bytes) != rev {
            return Err(Error::HashMismatch { address: rev });
        }
        let (parents, manifest_addr) = object::parse_commit(&commit_bytes)
            .map_err(|_| Error::MalformedObject { address: rev })?;
        visited.insert(rev, KIND_COMMIT);
        mark_manifest_and_chunks(repo, manifest_addr, visited)?;
        if rev != start_rev {
            try_mark_fs_tree_files(repo, rev, visited, false)?;
        }
        for parent in parents {
            if !parent.is_zero() && !visited.contains_key(&parent) {
                stack.push(parent);
            }
        }
    }
    Ok(())
}

/// Mark a manifest and all its referenced chunks, verifying every read-back hash.
fn mark_manifest_and_chunks<B: StoreBackend>(
    repo: &Repo<B>,
    manifest_addr: Hash,
    visited: &mut BTreeMap<Hash, u8>,
) -> Result<(), Error> {
    if visited.contains_key(&manifest_addr) {
        return Ok(());
    }
    let manifest_bytes = repo
        .backend()
        .get(&manifest_addr)?
        .ok_or(Error::ObjectNotFound {
            address: manifest_addr,
        })?;
    if object::hash_manifest(&manifest_bytes) != manifest_addr {
        return Err(Error::HashMismatch {
            address: manifest_addr,
        });
    }
    let chunk_addrs = object::parse_manifest(&manifest_bytes).map_err(|_| {
        Error::MalformedObject {
            address: manifest_addr,
        }
    })?;
    visited.insert(manifest_addr, KIND_MANIFEST);
    for chunk_addr in chunk_addrs {
        if !visited.contains_key(&chunk_addr) {
            let chunk_bytes = repo
                .backend()
                .get(&chunk_addr)?
                .ok_or(Error::ObjectNotFound {
                    address: chunk_addr,
                })?;
            if object::chunk_address(&chunk_bytes) != chunk_addr {
                return Err(Error::HashMismatch {
                    address: chunk_addr,
                });
            }
            visited.insert(chunk_addr, KIND_CHUNK);
        }
    }
    Ok(())
}

/// Inspect a commit revision to see whether its payload is a canonical `FsTree`
/// (`TREE_MAGIC`). If so, mark every referenced file entry's commit/manifest/chunks.
///
/// Non-tree blobs (e.g. raw `commit_fs_root(b"plain bytes")` in unit tests) are
/// skipped cleanly in O(1) without allocating large buffers.
fn try_mark_fs_tree_files<B: StoreBackend>(
    repo: &Repo<B>,
    fs_root: Hash,
    visited: &mut BTreeMap<Hash, u8>,
    strict_missing_files: bool,
) -> Result<(), Error> {
    let commit_bytes = repo
        .backend()
        .get(&fs_root)?
        .ok_or(Error::ObjectNotFound { address: fs_root })?;
    let (_, manifest_addr) = object::parse_commit(&commit_bytes)
        .map_err(|_| Error::MalformedObject { address: fs_root })?;
    let manifest_bytes = repo
        .backend()
        .get(&manifest_addr)?
        .ok_or(Error::ObjectNotFound {
            address: manifest_addr,
        })?;
    let chunk_addrs = object::parse_manifest(&manifest_bytes).map_err(|_| {
        Error::MalformedObject {
            address: manifest_addr,
        }
    })?;
    if chunk_addrs.is_empty() {
        return Ok(());
    }

    let magic = TREE_MAGIC.to_le_bytes();
    let mut raw = Vec::new();
    for (idx, addr) in chunk_addrs.iter().enumerate() {
        let chunk = repo
            .backend()
            .get(addr)?
            .ok_or(Error::ObjectNotFound { address: *addr })?;
        if idx == 0 && (chunk.len() < 4 || chunk[..4] != magic) {
            return Ok(());
        }
        if raw.len().saturating_add(chunk.len()) > MAX_TREE_BYTES {
            return Ok(());
        }
        raw.extend_from_slice(&chunk);
    }

    let Some(entries) = parse_tree(&raw) else {
        return Ok(());
    };
    if validate_tree_namespace(&entries).is_err() {
        return Ok(());
    }

    for entry in &entries {
        if entry.kind == EntryKind::File && !entry.object.is_zero() {
            if strict_missing_files || repo.backend().has(&entry.object)? {
                collect_revision_objects(repo, entry.object, visited)?;
            }
        }
    }
    Ok(())
}

/// Best-effort mark for an optional external revision hash (such as catalog package
/// selection digests) if it happens to correspond to a stored CAS object.
fn mark_optional_cas_object<B: StoreBackend>(
    repo: &Repo<B>,
    hash: Hash,
    visited: &mut BTreeMap<Hash, u8>,
) -> Result<(), Error> {
    if hash.is_zero() || visited.contains_key(&hash) {
        return Ok(());
    }
    let Some(bytes) = repo.backend().get(&hash)? else {
        return Ok(());
    };
    if object::hash_commit_bytes(&bytes) == hash {
        collect_revision_objects(repo, hash, visited)?;
    } else if object::hash_manifest(&bytes) == hash {
        mark_manifest_and_chunks(repo, hash, visited)?;
    } else if object::chunk_address(&bytes) == hash {
        visited.insert(hash, KIND_CHUNK);
    }
    Ok(())
}
