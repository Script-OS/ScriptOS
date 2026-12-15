//! 离线工作区归档（Phase 2.3 D2）：`workspace-archive`（`SOSARC\0\x01`）BLAKE3 端到端校验导出与导入。
//!
//! 安全与隐私不变量：
//! - 导出严格过滤所有 `repo.is_sync_excluded(path)` 条目（含 `LocalOnly` 路径与 `/pkg*` 私有包底层数据）；
//! - 归档体携带尾随域分离摘要 `BLAKE3("sos-archive-v1\0" || body)`，且导入前对每个内嵌对象
//!   逐一校验域分离内容哈希 `object::hash_for_kind(kind, data) == hash`；
//! - 校验对象图完整性（`filtered_fs_root` 及所有可达文件对象均在 `local ∪ incoming` 内闭环）后
//!   才写入后端并发布 `target_branch`——任意单字节篡改、截断或缺失对象均零污染拒绝。

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::backend::{BackendError, StoreBackend};
use crate::fs::{
    parse_tree, serialize_tree, validate_tree_namespace, EntryKind, FsEntry, MAX_TREE_BYTES,
};
use crate::hash::Hash;
use crate::object::{self, KIND_CHUNK, KIND_COMMIT, KIND_MANIFEST};
use crate::store::{is_valid_import_branch, BranchTip, Error, Repo};

/// `workspace-archive` 便携二进制格式魔数。
pub const ARCHIVE_MAGIC: &[u8; 8] = b"SOSARC\0\x01";
const ARCHIVE_DIGEST_DOMAIN: &[u8] = b"sos-archive-v1\0";

/// 离线归档导出统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveStats {
    pub files_included: usize,
    pub files_excluded: usize,
    pub objects_exported: usize,
    pub total_bytes: usize,
}

/// 离线归档导入统计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportStats {
    pub imported_new: usize,
    pub skipped_existing: usize,
    pub total_objects: usize,
    pub fs_root: Hash,
}

/// 过滤后的分支同步视图（供 `archive` 与 `sync_proto` 共用）。
pub(crate) struct FilteredSnapshot {
    pub tip: BranchTip,
    pub filtered_fs_root: Hash,
    pub files_included: usize,
    pub files_excluded: usize,
    pub objects: BTreeMap<Hash, u8>,
}

/// 递归收集单个内容修订（commit → manifest → chunks）的全部可达 CAS 对象，并校验读回哈希。
pub(crate) fn collect_revision_objects<B: StoreBackend>(
    repo: &Repo<B>,
    rev: Hash,
    out: &mut BTreeMap<Hash, u8>,
) -> Result<(), Error> {
    if rev.is_zero() || out.contains_key(&rev) {
        return Ok(());
    }
    let commit_bytes = repo
        .backend
        .get(&rev)?
        .ok_or(Error::ObjectNotFound { address: rev })?;
    if object::hash_commit_bytes(&commit_bytes) != rev {
        return Err(Error::HashMismatch { address: rev });
    }
    let (_, manifest_addr) =
        object::parse_commit(&commit_bytes).map_err(|_| Error::MalformedObject { address: rev })?;
    out.insert(rev, KIND_COMMIT);

    if !out.contains_key(&manifest_addr) {
        let manifest_bytes = repo
            .backend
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
        out.insert(manifest_addr, KIND_MANIFEST);

        let mut maybe_oci = false;
        let mut full_oci = Vec::new();
        for (idx, chunk_addr) in chunk_addrs.into_iter().enumerate() {
            if idx == 0 {
                let first_bytes = repo
                    .backend
                    .get(&chunk_addr)?
                    .ok_or(Error::ObjectNotFound {
                        address: chunk_addr,
                    })?;
                if object::chunk_address(&first_bytes) != chunk_addr {
                    return Err(Error::HashMismatch {
                        address: chunk_addr,
                    });
                }
                out.insert(chunk_addr, KIND_CHUNK);
                if crate::oci_meta::has_oci_manifest_magic(&first_bytes) {
                    maybe_oci = true;
                    full_oci.extend_from_slice(&first_bytes);
                }
                continue;
            }
            if maybe_oci || !out.contains_key(&chunk_addr) {
                let chunk_bytes = repo
                    .backend
                    .get(&chunk_addr)?
                    .ok_or(Error::ObjectNotFound {
                        address: chunk_addr,
                    })?;
                if object::chunk_address(&chunk_bytes) != chunk_addr {
                    return Err(Error::HashMismatch {
                        address: chunk_addr,
                    });
                }
                out.insert(chunk_addr, KIND_CHUNK);
                if maybe_oci {
                    full_oci.extend_from_slice(&chunk_bytes);
                }
            }
        }
        if maybe_oci {
            if let Some(ext_hashes) = crate::oci_meta::parse_oci_manifest_chunk_hashes(&full_oci) {
                for ext_hash in ext_hashes {
                    if !out.contains_key(&ext_hash) {
                        let ext_bytes = repo
                            .backend
                            .get(&ext_hash)?
                            .ok_or(Error::ObjectNotFound { address: ext_hash })?;
                        if object::chunk_address(&ext_bytes) != ext_hash {
                            return Err(Error::HashMismatch { address: ext_hash });
                        }
                        out.insert(ext_hash, KIND_CHUNK);
                    }
                }
            }
        }
    }
    Ok(())
}

/// 收集指定分支当前 `fs_root` 及其下全部文件可达的 CAS 对象哈希集合（用于计算分支间增量差集）。
pub(crate) fn collect_branch_reachable_hashes<B: StoreBackend>(
    repo: &Repo<B>,
    branch: &str,
) -> Result<BTreeSet<Hash>, Error> {
    let tip = repo.branch_tip(branch)?;
    if tip.fs_root.is_zero() {
        return Ok(BTreeSet::new());
    }
    let raw = repo.checkout(&tip.fs_root)?;
    let entries = parse_tree(&raw).ok_or(Error::MalformedObject {
        address: tip.fs_root,
    })?;
    validate_tree_namespace(&entries).map_err(|_| Error::MalformedObject {
        address: tip.fs_root,
    })?;
    let mut objects = BTreeMap::new();
    collect_revision_objects(repo, tip.fs_root, &mut objects)?;
    for entry in &entries {
        if entry.kind == EntryKind::File {
            collect_revision_objects(repo, entry.object, &mut objects)?;
        }
    }
    Ok(objects.into_keys().collect())
}

fn insert_ancestor_dirs(
    kept: &mut BTreeMap<String, FsEntry>,
    source_entries: &[FsEntry],
    path: &str,
) {
    let mut cur = path;
    while let Some(slash) = cur.rfind('/') {
        if slash == 0 {
            break;
        }
        cur = &cur[..slash];
        if !kept.contains_key(cur) {
            let mtime = source_entries
                .binary_search_by(|cand| cand.path.as_str().cmp(cur))
                .ok()
                .map(|idx| source_entries[idx].mtime)
                .unwrap_or(0);
            kept.insert(
                cur.to_string(),
                FsEntry {
                    path: cur.to_string(),
                    kind: EntryKind::Dir,
                    object: Hash::ZERO,
                    size: 0,
                    mtime,
                },
            );
        }
    }
}

/// 构建分支过滤后的同步 `FsTree` 并收集最小去重可达对象集（按 `Hash` 字典序确定性排列）。
pub(crate) fn prepare_filtered_branch<B: StoreBackend>(
    repo: &mut Repo<B>,
    branch: &str,
) -> Result<FilteredSnapshot, Error> {
    let tip = repo.branch_tip(branch)?;
    let entries = if tip.fs_root.is_zero() {
        Vec::new()
    } else {
        let raw = repo.checkout(&tip.fs_root)?;
        let parsed = parse_tree(&raw).ok_or(Error::MalformedObject {
            address: tip.fs_root,
        })?;
        validate_tree_namespace(&parsed).map_err(|_| Error::MalformedObject {
            address: tip.fs_root,
        })?;
        parsed
    };

    let mut kept: BTreeMap<String, FsEntry> = BTreeMap::new();
    let mut files_included = 0usize;
    let mut files_excluded = 0usize;

    for entry in &entries {
        match entry.kind {
            EntryKind::File => {
                if repo.is_sync_excluded(&entry.path) {
                    files_excluded += 1;
                    continue;
                }
                files_included += 1;
                kept.insert(entry.path.clone(), entry.clone());
                insert_ancestor_dirs(&mut kept, &entries, &entry.path);
            }
            EntryKind::Dir => {
                if !repo.is_sync_excluded(&entry.path) {
                    kept.insert(entry.path.clone(), entry.clone());
                    insert_ancestor_dirs(&mut kept, &entries, &entry.path);
                }
            }
        }
    }

    let filtered_entries: Vec<FsEntry> = kept.into_values().collect();
    validate_tree_namespace(&filtered_entries)
        .map_err(|_| Error::InvalidArg("filtered sync tree namespace invalid"))?;
    let filtered_bytes = serialize_tree(&filtered_entries);
    if filtered_bytes.len() > MAX_TREE_BYTES {
        return Err(Error::Backend(BackendError::NoSpace));
    }
    let filtered_fs_root = repo.put_detached(&filtered_bytes)?;

    let mut objects: BTreeMap<Hash, u8> = BTreeMap::new();
    collect_revision_objects(repo, filtered_fs_root, &mut objects)?;
    for entry in &filtered_entries {
        if entry.kind == EntryKind::File {
            collect_revision_objects(repo, entry.object, &mut objects)?;
        }
    }

    Ok(FilteredSnapshot {
        tip,
        filtered_fs_root,
        files_included,
        files_excluded,
        objects,
    })
}

pub(crate) fn compute_envelope_digest(domain: &[u8], body: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(domain);
    hasher.update(body);
    *hasher.finalize().as_bytes()
}

pub(crate) fn verify_envelope<'a>(
    bytes: &'a [u8],
    magic: &[u8; 8],
    domain: &[u8],
) -> Result<&'a [u8], Error> {
    if bytes.len() < 8 + 32 || &bytes[..8] != magic {
        return Err(Error::MalformedObject {
            address: Hash::ZERO,
        });
    }
    let split = bytes.len() - 32;
    let body = &bytes[..split];
    let expected = compute_envelope_digest(domain, body);
    if bytes[split..] != expected {
        return Err(Error::HashMismatch {
            address: Hash::from(expected),
        });
    }
    Ok(&body[8..])
}

pub(crate) fn encode_objects<B: StoreBackend>(
    repo: &Repo<B>,
    sorted_objects: &BTreeMap<Hash, u8>,
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let count = u32::try_from(sorted_objects.len()).map_err(|_| Error::Backend(BackendError::NoSpace))?;
    out.extend_from_slice(&count.to_le_bytes());
    for (hash, &kind) in sorted_objects {
        let data = repo
            .backend
            .get(hash)?
            .ok_or(Error::ObjectNotFound { address: *hash })?;
        if object::hash_for_kind(kind, &data) != Some(*hash) {
            return Err(Error::HashMismatch { address: *hash });
        }
        let dlen = u32::try_from(data.len()).map_err(|_| Error::Backend(BackendError::NoSpace))?;
        out.push(kind);
        out.extend_from_slice(hash.as_bytes());
        out.extend_from_slice(&dlen.to_le_bytes());
        out.extend_from_slice(&data);
    }
    Ok(())
}

pub(crate) fn read_u16_le(buf: &[u8], pos: &mut usize) -> Result<u16, Error> {
    let end = pos.checked_add(2).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let slice = buf.get(*pos..end).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    *pos = end;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(crate) fn read_u32_le(buf: &[u8], pos: &mut usize) -> Result<u32, Error> {
    let end = pos.checked_add(4).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let slice = buf.get(*pos..end).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    *pos = end;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(crate) fn read_u64_le(buf: &[u8], pos: &mut usize) -> Result<u64, Error> {
    let end = pos.checked_add(8).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let slice = buf.get(*pos..end).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    *pos = end;
    Ok(u64::from_le_bytes(slice.try_into().unwrap()))
}

pub(crate) fn read_hash(buf: &[u8], pos: &mut usize) -> Result<Hash, Error> {
    let end = pos.checked_add(32).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let slice = buf.get(*pos..end).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    *pos = end;
    Ok(Hash::from(<[u8; 32]>::try_from(slice).unwrap()))
}

pub(crate) fn parse_and_verify_objects<'a>(
    payload: &'a [u8],
    pos: &mut usize,
) -> Result<(Vec<(u8, Hash, &'a [u8])>, BTreeMap<Hash, (u8, &'a [u8])>), Error> {
    let obj_count = read_u32_le(payload, pos)? as usize;
    let remaining = payload.len().saturating_sub(*pos);
    let mut list = Vec::with_capacity(obj_count.min(remaining / 37));
    let mut index: BTreeMap<Hash, (u8, &'a [u8])> = BTreeMap::new();

    for _ in 0..obj_count {
        let &kind = payload.get(*pos).ok_or(Error::MalformedObject {
            address: Hash::ZERO,
        })?;
        *pos += 1;
        let hash = read_hash(payload, pos)?;
        let dlen = read_u32_le(payload, pos)? as usize;
        let end = pos
            .checked_add(dlen)
            .ok_or(Error::MalformedObject { address: hash })?;
        let data = payload
            .get(*pos..end)
            .ok_or(Error::MalformedObject { address: hash })?;
        *pos = end;

        let computed = object::hash_for_kind(kind, data)
            .ok_or(Error::MalformedObject { address: hash })?;
        if computed != hash {
            return Err(Error::HashMismatch { address: hash });
        }
        if index.insert(hash, (kind, data)).is_some() {
            return Err(Error::MalformedObject { address: hash });
        }
        list.push((kind, hash, data));
    }

    if *pos != payload.len() {
        return Err(Error::MalformedObject {
            address: Hash::ZERO,
        });
    }
    Ok((list, index))
}

fn load_verified_object<B: StoreBackend>(
    local: &Repo<B>,
    incoming: &BTreeMap<Hash, (u8, &[u8])>,
    expected_kind: u8,
    address: Hash,
) -> Result<Vec<u8>, Error> {
    if let Some(&(kind, data)) = incoming.get(&address) {
        if kind != expected_kind {
            return Err(Error::MalformedObject { address });
        }
        return Ok(data.to_vec());
    }
    let data = local
        .backend
        .get(&address)?
        .ok_or(Error::ObjectNotFound { address })?;
    if object::hash_for_kind(expected_kind, &data) != Some(address) {
        return Err(Error::HashMismatch { address });
    }
    Ok(data)
}

fn verify_revision_graph<B: StoreBackend>(
    local: &Repo<B>,
    incoming: &BTreeMap<Hash, (u8, &[u8])>,
    rev: Hash,
    require_parentless: bool,
    materialize: bool,
    verified_revs: &mut BTreeSet<Hash>,
) -> Result<Vec<u8>, Error> {
    if !materialize && verified_revs.contains(&rev) {
        return Ok(Vec::new());
    }
    let commit_bytes = load_verified_object(local, incoming, KIND_COMMIT, rev)?;
    let (parents, manifest_addr) =
        object::parse_commit(&commit_bytes).map_err(|_| Error::MalformedObject { address: rev })?;
    if require_parentless && !parents.is_empty() {
        return Err(Error::MalformedObject { address: rev });
    }
    let manifest_bytes = load_verified_object(local, incoming, KIND_MANIFEST, manifest_addr)?;
    let chunk_addrs = object::parse_manifest(&manifest_bytes).map_err(|_| {
        Error::MalformedObject {
            address: manifest_addr,
        }
    })?;
    let mut out = Vec::new();
    for chunk_addr in chunk_addrs {
        let chunk = load_verified_object(local, incoming, KIND_CHUNK, chunk_addr)?;
        if materialize {
            if out.len().saturating_add(chunk.len()) > MAX_TREE_BYTES {
                return Err(Error::MalformedObject { address: rev });
            }
            out.extend_from_slice(&chunk);
        }
    }
    verified_revs.insert(rev);
    Ok(out)
}

/// 在不写入任何字节到 `local` 的前提下，验证 `fs_root` 及其所有文件引用在 `local ∪ incoming` 中完整且自洽。
pub(crate) fn verify_tree_completeness<B: StoreBackend>(
    local: &Repo<B>,
    incoming: &BTreeMap<Hash, (u8, &[u8])>,
    fs_root: Hash,
) -> Result<Vec<FsEntry>, Error> {
    if fs_root.is_zero() {
        return Err(Error::MalformedObject {
            address: Hash::ZERO,
        });
    }
    let mut verified_revs = BTreeSet::new();
    let tree_bytes = verify_revision_graph(local, incoming, fs_root, true, true, &mut verified_revs)?;
    let entries = parse_tree(&tree_bytes).ok_or(Error::MalformedObject { address: fs_root })?;
    validate_tree_namespace(&entries).map_err(|_| Error::MalformedObject { address: fs_root })?;
    for entry in &entries {
        if entry.kind == EntryKind::File {
            let _ = verify_revision_graph(
                local,
                incoming,
                entry.object,
                false,
                false,
                &mut verified_revs,
            )?;
        }
    }
    Ok(entries)
}

pub(crate) fn insert_verified_objects<B: StoreBackend>(
    local: &mut Repo<B>,
    objects: &[(u8, Hash, &[u8])],
) -> Result<(usize, usize), Error> {
    let mut retried = false;
    loop {
        let mut imported_new = 0usize;
        let mut skipped_existing = 0usize;
        let mut hit_no_space = false;
        for &(_, hash, data) in objects {
            match local.backend.put(&hash, data) {
                Ok(true) => imported_new += 1,
                Ok(false) => skipped_existing += 1,
                Err(BackendError::NoSpace) if !retried => {
                    hit_no_space = true;
                    break;
                }
                Err(err) => return Err(err.into()),
            }
        }
        if !hit_no_space {
            return Ok((imported_new, skipped_existing));
        }
        retried = true;
        if !local.auto_gc_and_compact(&[], &[])? {
            return Err(Error::Backend(BackendError::NoSpace));
        }
    }
}

/// 将分支导出为便携、BLAKE3 校验的 `workspace-archive`（`SOSARC\0\x01`），严格排除 `LocalOnly` 与 `/pkg*`。
pub fn export_archive<B: StoreBackend>(
    repo: &mut Repo<B>,
    branch: &str,
) -> Result<(Vec<u8>, ArchiveStats), Error> {
    let bbytes = branch.as_bytes();
    let blen = u16::try_from(bbytes.len()).map_err(|_| Error::InvalidArg("branch name too long"))?;
    let snap = prepare_filtered_branch(repo, branch)?;

    let mut out = Vec::new();
    out.extend_from_slice(ARCHIVE_MAGIC);
    out.extend_from_slice(&blen.to_le_bytes());
    out.extend_from_slice(bbytes);
    out.extend_from_slice(&snap.tip.seq.to_le_bytes());
    let rev = if snap.tip.revision.is_zero() {
        snap.filtered_fs_root
    } else {
        snap.tip.revision
    };
    out.extend_from_slice(rev.as_bytes());
    out.extend_from_slice(snap.filtered_fs_root.as_bytes());
    let encode_res = encode_objects(repo, &snap.objects, &mut out);
    repo.unstage_root(snap.filtered_fs_root);
    encode_res?;
    let digest = compute_envelope_digest(ARCHIVE_DIGEST_DOMAIN, &out);
    out.extend_from_slice(&digest);

    let stats = ArchiveStats {
        files_included: snap.files_included,
        files_excluded: snap.files_excluded,
        objects_exported: snap.objects.len(),
        total_bytes: out.len(),
    };
    Ok((out, stats))
}

/// 校验并导入 `workspace-archive`（`SOSARC\0\x01`）至目标分支（支持去重，任何校验失败均零污染拒绝）。
pub fn import_archive<B: StoreBackend>(
    repo: &mut Repo<B>,
    bytes: &[u8],
    target_branch: &str,
) -> Result<ImportStats, Error> {
    if !is_valid_import_branch(target_branch) {
        return Err(Error::InvalidArg("invalid import target branch name"));
    }
    let payload = verify_envelope(bytes, ARCHIVE_MAGIC, ARCHIVE_DIGEST_DOMAIN)?;
    let mut pos = 0usize;
    let blen = read_u16_le(payload, &mut pos)? as usize;
    let bend = pos.checked_add(blen).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let bslice = payload.get(pos..bend).ok_or(Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    let _src_branch = core::str::from_utf8(bslice).map_err(|_| Error::MalformedObject {
        address: Hash::ZERO,
    })?;
    pos = bend;
    let _src_seq = read_u64_le(payload, &mut pos)?;
    let _src_rev = read_hash(payload, &mut pos)?;
    let filtered_fs_root = read_hash(payload, &mut pos)?;

    let (objects, incoming) = parse_and_verify_objects(payload, &mut pos)?;
    let _entries = verify_tree_completeness(repo, &incoming, filtered_fs_root)?;

    let (imported_new, skipped_existing) = insert_verified_objects(repo, &objects)?;
    let tip = BranchTip {
        revision: filtered_fs_root,
        seq: 1,
        fs_root: filtered_fs_root,
    };
    repo.publish_imported_branch(target_branch, tip)?;

    Ok(ImportStats {
        imported_new,
        skipped_existing,
        total_objects: objects.len(),
        fs_root: filtered_fs_root,
    })
}
