//! 增量 BLAKE3 CAS 同步协议（Phase 2.3 D3）：按缺失哈希拉取增量、信道指标自适应批大小、
//! Git 式远端分支同步与 `.lww` 确定性合并收敛。
//!
//! 协议流程：
//! 1. 远端调用 [`build_advertisement`] 生成同步通告 [`SyncAdvertisement`]（严格排除 `LocalOnly` 与 `/pkg*`）；
//! 2. 本地调用 [`compute_want_list`] 仅筛选本机 CAS 尚不存在的 `(kind, hash)` 缺失列表；
//! 3. 远端调用 [`encode_delta`] 仅序列化缺失对象为 BLAKE3 校验增量包（`SOSDLT\0\x01`）；
//! 4. 本地调用 [`apply_delta`] 原子校验全部对象哈希与树闭环完整性，写入 CAS、发布 `target_branch`
//!    （支持只读 `shadow/<peer>`），并可选按 3-way + `.lww` 规则合并至目标工作分支。

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::archive::{
    collect_branch_reachable_hashes, compute_envelope_digest, encode_objects,
    insert_verified_objects, parse_and_verify_objects, prepare_filtered_branch, read_hash,
    read_u16_le, read_u64_le, verify_envelope, verify_tree_completeness,
};
use crate::backend::{BackendError, StoreBackend};
use crate::fs::{
    parse_tree, serialize_tree, validate_tree_namespace, EntryKind, FsEntry, MAX_TREE_BYTES,
};
use crate::hash::Hash;
use crate::overlay::MergeConflict;
use crate::store::{is_valid_branch_name, is_valid_import_branch, BranchTip, Error, Repo};

/// 增量同步载荷魔数。
pub const DELTA_MAGIC: &[u8; 8] = b"SOSDLT\0\x01";
const DELTA_DIGEST_DOMAIN: &[u8] = b"sos-delta-v1\0";

/// 低速信道批大小下限（2 KiB）。
pub const BATCH_LOW_BYTES: usize = 2 * 1024;
/// 中速信道批大小（8 KiB）。
pub const BATCH_MID_BYTES: usize = 8 * 1024;
/// 高速信道批大小上限（32 KiB）。
pub const BATCH_HIGH_BYTES: usize = 32 * 1024;

/// 依据 `ChannelMetrics::throughput_bps()` 确定性计算自适应批传输上限（字节）。
pub const fn adaptive_batch_bytes(throughput_bps: u64) -> usize {
    if throughput_bps < 100_000 {
        BATCH_LOW_BYTES
    } else if throughput_bps < 1_000_000 {
        BATCH_MID_BYTES
    } else {
        BATCH_HIGH_BYTES
    }
}

/// 增量同步进度与去重效率统计。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncProgress {
    pub advertised_objects: usize,
    pub missing_objects: usize,
    pub transferred_bytes: usize,
    pub skipped_existing: usize,
    pub batch_limit_bytes: usize,
}

/// 远端分支同步通告（不含任何 `LocalOnly` 或 `/pkg*` 私有对象）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAdvertisement {
    pub branch: String,
    pub seq: u64,
    pub filtered_fs_root: Hash,
    pub object_hashes: Vec<(u8, Hash)>,
}

/// 增量同步应用结果统计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncApplyStats {
    pub imported_new: usize,
    pub skipped_existing: usize,
    pub total_objects: usize,
    pub fs_root: Hash,
    pub conflicts: Vec<MergeConflict>,
}

/// 为指定分支构建过滤后的同步通告，返回 `(SyncAdvertisement, excluded_files)`。
pub fn build_advertisement<B: StoreBackend>(
    repo: &mut Repo<B>,
    branch: &str,
) -> Result<(SyncAdvertisement, usize), Error> {
    let snap = prepare_filtered_branch(repo, branch)?;
    let object_hashes = snap
        .objects
        .iter()
        .map(|(hash, &kind)| (kind, *hash))
        .collect();
    let ad = SyncAdvertisement {
        branch: String::from(branch),
        seq: snap.tip.seq,
        filtered_fs_root: snap.filtered_fs_root,
        object_hashes,
    };
    Ok((ad, snap.files_excluded))
}

/// 对比远端通告与本机 CAS，仅返回本机缺失的 `(kind, hash)` 列表。
pub fn compute_want_list<B: StoreBackend>(
    local: &Repo<B>,
    ad: &SyncAdvertisement,
) -> Vec<(u8, Hash)> {
    let mut want = Vec::new();
    for &(kind, hash) in &ad.object_hashes {
        if !local.backend().has(&hash).unwrap_or(false) {
            want.push((kind, hash));
        }
    }
    want
}

/// 对比通告与本地已有基线分支 `base_branch` 的可达对象集，仅返回增量缺失对象列表（供单机离线导出增量包使用）。
pub fn compute_want_list_against_branch<B: StoreBackend>(
    repo: &Repo<B>,
    ad: &SyncAdvertisement,
    base_branch: Option<&str>,
) -> Result<Vec<(u8, Hash)>, Error> {
    let Some(base) = base_branch.filter(|s| !s.is_empty()) else {
        return Ok(ad.object_hashes.clone());
    };
    let base_hashes = collect_branch_reachable_hashes(repo, base)?;
    let want = ad
        .object_hashes
        .iter()
        .copied()
        .filter(|(_, hash)| !base_hashes.contains(hash))
        .collect();
    Ok(want)
}

/// 仅将 `want` 请求的缺失 CAS 对象编码为 BLAKE3 校验的增量包（`SOSDLT\0\x01`），零冗余序列化。
pub fn encode_delta<B: StoreBackend>(
    remote: &Repo<B>,
    ad: &SyncAdvertisement,
    want: &[(u8, Hash)],
) -> Result<Vec<u8>, Error> {
    let bbytes = ad.branch.as_bytes();
    let blen = u16::try_from(bbytes.len()).map_err(|_| Error::InvalidArg("branch name too long"))?;
    let mut sorted_want: BTreeMap<Hash, u8> = BTreeMap::new();
    for &(kind, hash) in want {
        sorted_want.insert(hash, kind);
    }

    let mut out = Vec::new();
    out.extend_from_slice(DELTA_MAGIC);
    out.extend_from_slice(&blen.to_le_bytes());
    out.extend_from_slice(bbytes);
    out.extend_from_slice(&ad.seq.to_le_bytes());
    out.extend_from_slice(ad.filtered_fs_root.as_bytes());
    encode_objects(remote, &sorted_want, &mut out)?;
    let digest = compute_envelope_digest(DELTA_DIGEST_DOMAIN, &out);
    out.extend_from_slice(&digest);
    Ok(out)
}

fn load_branch_tree<B: StoreBackend>(repo: &Repo<B>, branch: &str) -> Result<Vec<FsEntry>, Error> {
    let root = repo.fs_root(branch)?;
    if root.is_zero() {
        return Ok(Vec::new());
    }
    let raw = repo.checkout(&root)?;
    let parsed = parse_tree(&raw).ok_or(Error::MalformedObject { address: root })?;
    validate_tree_namespace(&parsed).map_err(|_| Error::MalformedObject { address: root })?;
    Ok(parsed)
}

fn same_entry_content(a: &FsEntry, b: &FsEntry) -> bool {
    a.kind == b.kind && a.object == b.object
}

/// 确定性、对称的 LWW 比较：优先比较 `mtime`，相同则按内容 BLAKE3 地址字典序裁决，保证任意节点合并次序收敛至同一结果。
fn lww_prefers_remote(local: &FsEntry, remote: &FsEntry) -> bool {
    (remote.mtime, remote.object) > (local.mtime, local.object)
}

fn ensure_ancestors(
    out: &mut BTreeMap<String, FsEntry>,
    local_map: &BTreeMap<&str, &FsEntry>,
    remote_map: &BTreeMap<&str, &FsEntry>,
    path: &str,
) {
    let mut cur = path;
    while let Some(slash) = cur.rfind('/') {
        if slash == 0 {
            break;
        }
        cur = &cur[..slash];
        let needs_dir = out.get(cur).is_none_or(|e| e.kind != EntryKind::Dir);
        if needs_dir {
            let mtime = local_map
                .get(cur)
                .map(|e| e.mtime)
                .into_iter()
                .chain(remote_map.get(cur).map(|e| e.mtime))
                .max()
                .unwrap_or(0);
            out.insert(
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

/// 3-way（存在上次远端基线时）或 2-way 合并已提交目录树：
/// - 仅单侧修改或新增 → 无冲突快进；
/// - 并发修改 `.lww` 文件 → 按 `(mtime, object)` 确定性 LWW 收敛；
/// - 并发修改非 `.lww` 文件 → 保留本侧内容并返回结构化 [`MergeConflict`]。
fn merge_committed_trees(
    base: Option<&[FsEntry]>,
    local: &[FsEntry],
    remote: &[FsEntry],
) -> (Vec<FsEntry>, Vec<MergeConflict>) {
    let base_map: BTreeMap<&str, &FsEntry> = base
        .unwrap_or(&[])
        .iter()
        .map(|e| (e.path.as_str(), e))
        .collect();
    let local_map: BTreeMap<&str, &FsEntry> = local.iter().map(|e| (e.path.as_str(), e)).collect();
    let remote_map: BTreeMap<&str, &FsEntry> =
        remote.iter().map(|e| (e.path.as_str(), e)).collect();

    let mut all_paths: BTreeSet<&str> = BTreeSet::new();
    for p in local_map.keys().chain(remote_map.keys()) {
        all_paths.insert(*p);
    }

    let mut out: BTreeMap<String, FsEntry> = BTreeMap::new();
    let mut conflicts: Vec<MergeConflict> = Vec::new();

    for path in all_paths {
        let base_e = base.and_then(|_| base_map.get(path).copied());
        match (local_map.get(path).copied(), remote_map.get(path).copied()) {
            (Some(loc), Some(rem)) => {
                if same_entry_content(loc, rem) {
                    let chosen = if rem.mtime > loc.mtime { rem } else { loc };
                    out.insert(path.to_string(), chosen.clone());
                } else if let Some(b) = base_e {
                    if same_entry_content(loc, b) {
                        out.insert(path.to_string(), rem.clone());
                    } else if same_entry_content(rem, b) {
                        out.insert(path.to_string(), loc.clone());
                    } else if path.ends_with(".lww")
                        && loc.kind == EntryKind::File
                        && rem.kind == EntryKind::File
                    {
                        let chosen = if lww_prefers_remote(loc, rem) { rem } else { loc };
                        out.insert(path.to_string(), chosen.clone());
                    } else {
                        out.insert(path.to_string(), loc.clone());
                        conflicts.push(MergeConflict {
                            path: path.to_string(),
                            local_mtime: loc.mtime,
                            incoming_mtime: rem.mtime,
                        });
                    }
                } else if path.ends_with(".lww")
                    && loc.kind == EntryKind::File
                    && rem.kind == EntryKind::File
                {
                    let chosen = if lww_prefers_remote(loc, rem) { rem } else { loc };
                    out.insert(path.to_string(), chosen.clone());
                } else {
                    out.insert(path.to_string(), loc.clone());
                    conflicts.push(MergeConflict {
                        path: path.to_string(),
                        local_mtime: loc.mtime,
                        incoming_mtime: rem.mtime,
                    });
                }
            }
            (Some(loc), None) => {
                if let Some(b) = base_e {
                    if same_entry_content(loc, b) {
                        // 本地未改、远端已删除 → 传播删除。
                    } else {
                        out.insert(path.to_string(), loc.clone());
                        if !path.ends_with(".lww") {
                            conflicts.push(MergeConflict {
                                path: path.to_string(),
                                local_mtime: loc.mtime,
                                incoming_mtime: b.mtime.saturating_add(1),
                            });
                        }
                    }
                } else {
                    out.insert(path.to_string(), loc.clone());
                }
            }
            (None, Some(rem)) => {
                if let Some(b) = base_e {
                    if same_entry_content(rem, b) {
                        // 远端未改、本地已删除 → 保持本地删除。
                    } else if path.ends_with(".lww") {
                        out.insert(path.to_string(), rem.clone());
                    } else {
                        conflicts.push(MergeConflict {
                            path: path.to_string(),
                            local_mtime: b.mtime.saturating_add(1),
                            incoming_mtime: rem.mtime,
                        });
                    }
                } else {
                    out.insert(path.to_string(), rem.clone());
                }
            }
            (None, None) => {}
        }
    }

    let retained_paths: Vec<String> = out.keys().cloned().collect();
    for path in &retained_paths {
        ensure_ancestors(&mut out, &local_map, &remote_map, path);
    }

    (out.into_values().collect(), conflicts)
}

/// 原子校验并应用增量同步包（`SOSDLT\0\x01`），发布 `target_branch`（支持 `shadow/<peer>`），
/// 并在 `merge_into = Some(dst)` 时将远端快照按 3-way + `.lww` 规则合并提交至 `dst`。
pub fn apply_delta<B: StoreBackend>(
    local: &mut Repo<B>,
    delta_bytes: &[u8],
    target_branch: &str,
    merge_into: Option<&str>,
) -> Result<SyncApplyStats, Error> {
    if !is_valid_import_branch(target_branch) {
        return Err(Error::InvalidArg("invalid delta target branch name"));
    }
    if let Some(dst) = merge_into {
        if !is_valid_branch_name(dst) {
            return Err(Error::InvalidArg("invalid merge destination branch"));
        }
        let _ = local.branch_tip(dst)?;
    }

    let payload = verify_envelope(delta_bytes, DELTA_MAGIC, DELTA_DIGEST_DOMAIN)?;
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
    let filtered_fs_root = read_hash(payload, &mut pos)?;

    let (objects, incoming) = parse_and_verify_objects(payload, &mut pos)?;
    let remote_entries = verify_tree_completeness(local, &incoming, filtered_fs_root)?;

    let prev_target_entries = if merge_into.is_some() && local.branch_tip(target_branch).is_ok() {
        Some(load_branch_tree(local, target_branch)?)
    } else {
        None
    };

    let (imported_new, skipped_existing) = insert_verified_objects(local, &objects)?;
    let tip = BranchTip {
        revision: filtered_fs_root,
        seq: 1,
        fs_root: filtered_fs_root,
    };
    local.publish_imported_branch(target_branch, tip)?;

    let mut conflicts = Vec::new();
    if let Some(dst) = merge_into {
        let local_entries = load_branch_tree(local, dst)?;
        let (merged_entries, merge_conflicts) =
            merge_committed_trees(prev_target_entries.as_deref(), &local_entries, &remote_entries);
        conflicts = merge_conflicts;
        validate_tree_namespace(&merged_entries)
            .map_err(|_| Error::InvalidArg("merged sync tree namespace invalid"))?;
        let dst_empty = local.fs_root(dst)?.is_zero();
        if merged_entries != local_entries || dst_empty {
            let merged_bytes = serialize_tree(&merged_entries);
            if merged_bytes.len() > MAX_TREE_BYTES {
                return Err(Error::Backend(BackendError::NoSpace));
            }
            local.commit_merged_tree(dst, &merged_bytes)?;
        }
    }

    Ok(SyncApplyStats {
        imported_new,
        skipped_existing,
        total_objects: objects.len(),
        fs_root: filtered_fs_root,
        conflicts,
    })
}
