//! 仓库语义：提交 / 修订链 / 分支 / 检出。
//!
//! 不变量：
//! - 提交不可变且内容寻址：`Commit::address()` 只覆盖 parents + tree（seq 是分支
//!   指针上的链位置元数据，不进入提交身份）；后端 `put` 对已存在地址拒绝覆盖，
//!   因此提交一旦生成即不可变。
//! - 历史遍历只读：`history` 只 `get`，沿途校验每个对象的读回哈希。
//! - 检出全链路校验：commit → manifest → 每个 chunk 的读回哈希逐一验证，
//!   任一失配 → 结构化 [`Error::HashMismatch`]，无 panic、无空结果吞没。

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::backend::{BackendError, CompactSnapshot, StoreBackend};
use crate::blueprint_store::{decode_blueprint, encode_blueprint, NextBootBlueprint};
use crate::chunker;
use crate::dyn_pkg_store::{decode_dyn_packages, encode_dyn_packages, PersistedDynPackage};
use crate::gc::{GcMode, GcStats, VolumeUsage};
use crate::hash::Hash;
use crate::object::{self, chunk_address};
use crate::policy_store::{decode_policy, encode_policy, PersistedPolicy};
use crate::sync_meta::{normalize_marker_path, SyncClass, SyncMarkerMap};

/// 默认分支名。
pub const DEFAULT_BRANCH: &str = "main";
/// 回收站分支命名空间前缀（只读 `/trash/<name>` 底层载体）。
pub const TRASH_PREFIX: &str = "trash/";
/// 远端只读影子分支命名空间前缀（只读 `/shadow/<name>` 底层载体）。
pub const SHADOW_PREFIX: &str = "shadow/";
/// 活动分支名最大 UTF-8 字节长（兼容控制面内联载荷与 `trash/` / `shadow/` 前缀）。
pub const MAX_BRANCH_NAME: usize = 23;

/// 校验普通活动分支名：非空、≤ `MAX_BRANCH_NAME`、不含 `/` / NUL / 空白控制符、
/// 非 `.`/`..`、且不以 `trash/` 或 `shadow/` 开头。
pub fn is_valid_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_BRANCH_NAME
        && !name.starts_with(TRASH_PREFIX)
        && !name.starts_with(SHADOW_PREFIX)
        && name != "."
        && name != ".."
        && !name
            .bytes()
            .any(|b| b == b'/' || b == 0 || b.is_ascii_whitespace() || b.is_ascii_control())
}

/// 校验只读影子分支名（`shadow/<name>`，其中 `<name>` 为合法普通分支名）。
pub fn is_valid_shadow_branch(name: &str) -> bool {
    name.strip_prefix(SHADOW_PREFIX)
        .is_some_and(is_valid_branch_name)
}

/// 校验可作为归档/增量同步导入目标的分支名（普通活动分支名或 `shadow/<name>`，严禁 `trash/*`）。
pub fn is_valid_import_branch(name: &str) -> bool {
    is_valid_branch_name(name) || is_valid_shadow_branch(name)
}

/// 修订链上的一个提交。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// 父提交地址（根提交为空）。
    pub parents: Vec<Hash>,
    /// 提交内容的地址（manifest 对象；同内容同地址）。
    pub tree: Hash,
    /// 分支链上的顺序修订号（链位置元数据，不参与内容寻址）。
    pub seq: u64,
}

impl Commit {
    /// 提交地址 = 域分离 blake3(parents 规范化编码 + tree)；**不含 seq**。
    pub fn address(&self) -> Hash {
        object::commit_address(&self.parents, &self.tree)
    }
}

/// 分支指针：名字 → (revision, seq)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchTip {
    /// 分支最新提交地址（`Hash::ZERO` = 尚无提交）。
    pub revision: Hash,
    /// 最新提交的修订号（0 = 尚无提交）。
    pub seq: u64,
    /// Last FS tree revision explicitly published on this branch (ZERO = empty FS root).
    pub fs_root: Hash,
}

/// 一次提交的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitOutcome {
    pub commit: Commit,
    /// 本次提交内容的切块数。
    pub chunk_count: usize,
    /// 其中被存储去重（地址已存在、未新写）的块数。
    pub chunks_deduplicated: usize,
    /// manifest 是否为新写入（同内容二次提交 = `false`）。
    pub manifest_new: bool,
}

/// 结构化错误（无 panic、无空结果吞没）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// 检出/历史遇到未知修订地址。
    RevisionNotFound { revision: Hash },
    /// 分支不存在。
    BranchNotFound { branch: String },
    /// 分支名已存在（不静默覆盖）。
    BranchExists { branch: String },
    /// 分支尚无提交（lore 语义：不可在空 tip 上建分支）。
    BranchTipEmpty { branch: String },
    /// 对象缺失（链断裂）。
    ObjectNotFound { address: Hash },
    /// 读回字节的哈希与地址不符（损坏/伪造检测）。
    HashMismatch { address: Hash },
    /// 对象编码不合法（结构损坏）。
    MalformedObject { address: Hash },
    /// 参数非法（如非法分支名、禁止删除/切换受保护或回收站分支）。
    InvalidArg(&'static str),
    /// 后端错误。
    Backend(BackendError),
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::RevisionNotFound { revision } => {
                write!(f, "revision {revision} not found")
            }
            Error::BranchNotFound { branch } => write!(f, "branch '{branch}' not found"),
            Error::BranchExists { branch } => write!(f, "branch '{branch}' already exists"),
            Error::BranchTipEmpty { branch } => {
                write!(f, "branch '{branch}' has no commit yet")
            }
            Error::ObjectNotFound { address } => write!(f, "object {address} not found"),
            Error::HashMismatch { address } => {
                write!(f, "hash mismatch reading object {address}")
            }
            Error::MalformedObject { address } => write!(f, "malformed object {address}"),
            Error::InvalidArg(reason) => write!(f, "invalid argument: {reason}"),
            Error::Backend(err) => write!(f, "backend error: {err}"),
        }
    }
}

impl core::error::Error for Error {}

impl From<BackendError> for Error {
    fn from(err: BackendError) -> Self {
        Error::Backend(err)
    }
}

/// 仓库：对象存储 + 分支映射 + 当前分支 + 路径同步分类表 + 系统策略快照。
pub struct Repo<B: StoreBackend> {
    pub(crate) backend: B,
    branches: Vec<(String, BranchTip)>,
    current: String,
    sync_markers: SyncMarkerMap,
    policy: Option<PersistedPolicy>,
    blueprint: Option<NextBootBlueprint>,
    dyn_packages: Vec<PersistedDynPackage>,
    /// Uncommitted detached revisions staged via `put_detached` (kept alive across
    /// transparent auto-compaction until a branch FS root publishes or explicit GC runs).
    staged_roots: Vec<Hash>,
    /// Uncommitted raw `KIND_CHUNK` clusters staged via `put_raw_chunk` (kept alive across
    /// transparent auto-compaction until a referencing manifest is committed or explicit GC runs).
    staged_chunks: Vec<Hash>,
}

impl<B: StoreBackend> Repo<B> {
    /// 空仓库：`main` 分支，无提交。
    pub fn new(backend: B) -> Self {
        let policy = backend
            .persisted_policy()
            .and_then(|raw| decode_policy(raw).ok());
        let blueprint = backend
            .persisted_blueprint()
            .and_then(|raw| decode_blueprint(raw).ok());
        let dyn_packages = backend
            .persisted_dyn_packages()
            .and_then(|raw| decode_dyn_packages(raw).ok())
            .unwrap_or_default();
        Repo {
            backend,
            branches: vec![(
                String::from(DEFAULT_BRANCH),
                BranchTip {
                    revision: Hash::ZERO,
                    seq: 0,
                    fs_root: Hash::ZERO,
                },
            )],
            current: String::from(DEFAULT_BRANCH),
            sync_markers: SyncMarkerMap::new(),
            policy,
            blueprint,
            dyn_packages,
            staged_roots: Vec::new(),
            staged_chunks: Vec::new(),
        }
    }

    /// Run reachable root-set mark-and-sweep GC and crash-safe dual-arena compaction
    /// using the default [`GcMode::ReachableTips`] policy.
    ///
    /// Preserves all objects reachable from every live branch (`main`, user branches,
    /// `trash/*`, `shadow/*`, etc.), plus all live branches, latest packages, sync markers,
    /// and persisted policy. Sweeps dead/overwritten blobs and deleted/purged branches.
    pub fn gc_and_compact(&mut self) -> Result<GcStats, Error> {
        self.gc_and_compact_with_mode(GcMode::ReachableTips)
    }

    /// Run reachable root-set mark-and-sweep GC and compaction under an explicit [`GcMode`].
    pub fn gc_and_compact_with_mode(&mut self, mode: GcMode) -> Result<GcStats, Error> {
        let stats = self.compact_internal(mode, None, &[], &[], &[])?;
        self.staged_roots.clear();
        self.staged_chunks.clear();
        Ok(stats)
    }

    /// Report current volume/arena sector utilization and live vs total object counts.
    pub fn volume_usage(&self) -> VolumeUsage {
        let mut usage = self.backend.volume_usage();
        if let Ok(live) = crate::gc::collect_live_objects(self) {
            usage.live_objects = live.len();
        }
        usage
    }

    /// Re-query the underlying block volume's sector count and adopt any on-demand expansion.
    /// Returns the updated total sector count (`0` for in-memory backends).
    pub fn sync_volume_capacity(&mut self) -> u64 {
        self.backend.sync_capacity()
    }

    /// 校验、规范化编码并崩溃安全地持久化系统策略与自定义 CAP 模板。
    /// 先落盘（若与上次字节一致则在后端去重跳过），成功后更新内存缓存。
    pub fn save_policy(&mut self, policy: &PersistedPolicy) -> Result<(), Error> {
        let encoded = encode_policy(policy)?;
        let canonical = decode_policy(&encoded)?;
        match self.backend.put_policy(&encoded) {
            Ok(()) => {}
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put_policy(&encoded)?;
            }
            Err(err) => return Err(err.into()),
        }
        self.policy = Some(canonical);
        Ok(())
    }

    /// 返回当前已持久化的系统策略与自定义 CAP 模板（尚未保存过时返回 `None`）。
    pub fn policy(&self) -> Option<&PersistedPolicy> {
        self.policy.as_ref()
    }

    /// 校验、规范化编码并持久化下次启动生效蓝图（`ADR-T8`）。
    pub fn save_blueprint(&mut self, bp: &NextBootBlueprint) -> Result<(), Error> {
        let encoded = encode_blueprint(bp)?;
        let canonical = decode_blueprint(&encoded)?;
        match self.backend.put_blueprint(&encoded) {
            Ok(()) => {}
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put_blueprint(&encoded)?;
            }
            Err(err) => return Err(err.into()),
        }
        self.blueprint = Some(canonical);
        Ok(())
    }

    /// 清除已暂存的下次启动生效蓝图（写入空 `RecordKind::Blueprint` 墓碑记录）。
    pub fn clear_blueprint(&mut self) -> Result<(), Error> {
        match self.backend.put_blueprint(&[]) {
            Ok(()) => {}
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put_blueprint(&[])?;
            }
            Err(err) => return Err(err.into()),
        }
        self.blueprint = None;
        Ok(())
    }

    /// 返回当前已暂存的下次启动生效蓝图（未暂存或已在本次启动消费时返回 `None`）。
    pub fn blueprint(&self) -> Option<&NextBootBlueprint> {
        self.blueprint.as_ref()
    }

    /// 崩溃安全地保存或清空在线 Lore CAS 动态包注册表（`pkgs` 为空时写入空墓碑清空）。
    pub fn save_dyn_packages(&mut self, pkgs: &[PersistedDynPackage]) -> Result<(), Error> {
        let encoded = encode_dyn_packages(pkgs)?;
        let canonical = decode_dyn_packages(&encoded)?;
        match self.backend.put_dyn_packages(&encoded) {
            Ok(()) => {}
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put_dyn_packages(&encoded)?;
            }
            Err(err) => return Err(err.into()),
        }
        self.dyn_packages = canonical;
        self.staged_roots.clear();
        Ok(())
    }

    /// 返回当前已持久化的在线 Lore CAS 动态包切片（按 `slot_offset` 严格升序）。
    pub fn dyn_packages(&self) -> &[PersistedDynPackage] {
        &self.dyn_packages
    }

    /// 设置路径的同步分类标记（崩溃安全顺序：先落盘后端日志，成功后再更新内存表）。
    pub fn set_sync_class(&mut self, path: &str, class: SyncClass) -> Result<(), Error> {
        let norm = normalize_marker_path(path)?;
        if self.sync_markers.exact_class(&norm) == Some(class) {
            return Ok(());
        }
        match self.backend.put_sync_marker(&norm, class) {
            Ok(()) => {}
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put_sync_marker(&norm, class)?;
            }
            Err(err) => return Err(err.into()),
        }
        self.sync_markers.set_normalized(norm, class);
        Ok(())
    }

    /// 按最长前缀匹配查询路径生效的同步分类（未命中任何规则默认返回 `SyncClass::Sync`）。
    pub fn effective_sync_class(&self, path: &str) -> SyncClass {
        self.sync_markers.effective(path)
    }

    /// 判断路径是否应从离线归档与跨节点增量同步中严格排除（`/pkg*` 恒排除，或生效分类为 `LocalOnly`）。
    pub fn is_sync_excluded(&self, path: &str) -> bool {
        self.sync_markers.is_sync_excluded(path)
    }

    /// 确定性字典序列出所有显式同步标记。
    pub fn list_sync_markers(&self) -> &[(String, SyncClass)] {
        self.sync_markers.list()
    }

    /// 当前分支名。
    pub fn current_branch(&self) -> &str {
        &self.current
    }

    /// 后端统计（去重证据）。
    pub fn stats(&self) -> crate::backend::BackendStats {
        self.backend.stats()
    }

    /// 当前底层 CAS 对象总数。
    pub fn object_count(&self) -> u64 {
        self.backend.stats().objects
    }

    /// 只读访问后端（诊断/测试入口；写路径只能经本库语义方法）。
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// 提交 `content` 到当前分支：切块 → 块去重存储 → manifest → 提交对象 → 推进分支指针。
    pub fn commit(&mut self, content: &[u8]) -> Result<CommitOutcome, Error> {
        self.commit_on_branch(content, false)
    }

    /// Publish the content revision and the FS root in one branch record.
    pub fn commit_fs_root(&mut self, content: &[u8]) -> Result<CommitOutcome, Error> {
        self.commit_on_branch(content, true)
    }

    /// Store a parentless revision without advancing the user's current branch.
    pub fn put_detached(&mut self, content: &[u8]) -> Result<Hash, Error> {
        let rev = self.write_commit(content, Hash::ZERO, 1)?.commit.address();
        if !self.staged_roots.contains(&rev) {
            self.staged_roots.push(rev);
        }
        Ok(rev)
    }

    /// Store a raw `KIND_CHUNK` content-addressed cluster (used by OCI-EROFS 4 KiB / LZ4 cluster
    /// ingestion), returning `(chunk_hash, was_newly_written)`.
    pub fn put_raw_chunk(&mut self, bytes: &[u8]) -> Result<(Hash, bool), Error> {
        let addr = chunk_address(bytes);
        let is_new = match self.backend.put(&addr, bytes) {
            Ok(n) => n,
            Err(BackendError::NoSpace) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.put(&addr, bytes)?
            }
            Err(e) => return Err(e.into()),
        };
        if !self.staged_chunks.contains(&addr) {
            self.staged_chunks.push(addr);
        }
        Ok((addr, is_new))
    }

    /// Read and BLAKE3-verify a raw `KIND_CHUNK` content-addressed cluster.
    pub fn get_raw_chunk(&self, addr: &Hash) -> Result<Vec<u8>, Error> {
        let bytes = self
            .backend
            .get(addr)?
            .ok_or(Error::ObjectNotFound { address: *addr })?;
        if chunk_address(&bytes) != *addr {
            return Err(Error::HashMismatch { address: *addr });
        }
        Ok(bytes)
    }

    fn commit_on_branch(&mut self, content: &[u8], fs_root: bool) -> Result<CommitOutcome, Error> {
        let index = self
            .branch_index(&self.current)
            .expect("current branch exists");
        let tip = self.branches[index].1;
        let outcome = self.write_commit(content, tip.revision, tip.seq + 1)?;
        let revision = outcome.commit.address();
        let next = BranchTip {
            revision,
            seq: outcome.commit.seq,
            fs_root: if fs_root { revision } else { tip.fs_root },
        };
        let current_name = self.current.clone();
        self.publish_branch_with_retry(&current_name, next, true)?;
        self.branches[index].1 = next;
        if fs_root {
            self.staged_roots.clear();
            self.staged_chunks.clear();
        }
        Ok(outcome)
    }

    fn write_commit(
        &mut self,
        content: &[u8],
        parent: Hash,
        seq: u64,
    ) -> Result<CommitOutcome, Error> {
        match self.write_commit_once(content, parent, seq) {
            Ok(outcome) => Ok(outcome),
            Err(Error::Backend(BackendError::NoSpace)) => {
                if !self.auto_gc_and_compact(&[], &[])? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.write_commit_once(content, parent, seq)
            }
            Err(err) => Err(err),
        }
    }

    fn write_commit_once(
        &mut self,
        content: &[u8],
        parent: Hash,
        seq: u64,
    ) -> Result<CommitOutcome, Error> {
        // 1. 切块 + 块级去重存储（单遍）。
        let mut chunk_addrs: Vec<Hash> = Vec::new();
        let mut chunks_deduplicated = 0usize;
        for chunk in chunker::chunks(content) {
            let addr = chunk_address(chunk);
            chunk_addrs.push(addr);
            if !self.backend.put(&addr, chunk)? {
                chunks_deduplicated += 1;
            }
        }

        // 2. manifest（同内容 → 同清单 → 同地址）。
        let manifest = object::manifest_bytes(&chunk_addrs);
        let tree = object::hash_manifest(&manifest);
        let manifest_new = self.backend.put(&tree, &manifest)?;

        // 3. 提交对象（同 parents + tree → 同地址；跨分支同提交共享对象）。
        let parents: Vec<Hash> = if parent.is_zero() {
            Vec::new()
        } else {
            vec![parent]
        };
        let commit = Commit { parents, tree, seq };
        let revision = commit.address();
        let bytes = object::commit_bytes(&commit.parents, &commit.tree);
        self.backend.put(&revision, &bytes)?;

        Ok(CommitOutcome {
            commit,
            chunk_count: chunk_addrs.len(),
            chunks_deduplicated,
            manifest_new,
        })
    }

    pub fn fs_root(&self, branch: &str) -> Result<Hash, Error> {
        Ok(self.tip(branch)?.fs_root)
    }

    /// 读取指定分支的完整 tip 指针（包含 revision / seq / fs_root）。
    pub fn branch_tip(&self, branch: &str) -> Result<BranchTip, Error> {
        self.tip(branch)
    }

    /// 确定性字典序列出仓库中的全部分支名（含活动分支与 `trash/...` 归档分支）。
    pub fn list_branches(&self) -> Vec<String> {
        let mut names: Vec<String> = self.branches.iter().map(|(n, _)| n.clone()).collect();
        names.sort();
        names
    }

    /// Traverse from tip to root, verifying one commit at a time.
    pub fn history_iter(
        &self,
        branch: &str,
    ) -> Result<impl Iterator<Item = Result<Commit, Error>> + '_, Error> {
        let tip = self.tip(branch)?;
        let mut next = (!tip.revision.is_zero()).then_some((tip.revision, tip.seq));
        Ok(core::iter::from_fn(move || {
            let (address, seq) = next.take()?;
            Some((|| {
                let bytes = self.backend.get(&address)?.ok_or(Error::ObjectNotFound { address })?;
                if object::hash_commit_bytes(&bytes) != address {
                    return Err(Error::HashMismatch { address });
                }
                let (parents, tree) = object::parse_commit(&bytes)
                    .map_err(|_| Error::MalformedObject { address })?;
                match (parents.first(), seq) {
                    (Some(parent), 2..) => next = Some((*parent, seq - 1)),
                    (None, 1) => {}
                    _ => return Err(Error::MalformedObject { address }),
                }
                Ok(Commit { parents, tree, seq })
            })())
        }))
    }

    /// Collect a complete history for callers that need an owned list.
    pub fn history(&self, branch: &str) -> Result<Vec<Commit>, Error> {
        self.history_iter(branch)?.collect()
    }

    /// 在当前 tip 创建分支（空 tip 拒绝：lore「commit something first」语义）。
    pub fn create_branch(&mut self, name: &str) -> Result<(), Error> {
        if !is_valid_branch_name(name) {
            return Err(Error::InvalidArg("invalid branch name"));
        }
        if self.branch_index(name).is_some() {
            return Err(Error::BranchExists {
                branch: String::from(name),
            });
        }
        let current = self.current.clone();
        let tip = self.tip(&current)?;
        if tip.revision.is_zero() {
            return Err(Error::BranchTipEmpty { branch: current });
        }
        self.publish_branch_with_retry(name, tip, false)?;
        self.branches.push((String::from(name), tip));
        Ok(())
    }

    /// 以指定 `BranchTip` 直接创建新分支（零新 CAS 对象；不改变当前活动分支）。
    pub fn create_branch_with_tip(&mut self, name: &str, tip: BranchTip) -> Result<(), Error> {
        if !is_valid_branch_name(name) {
            return Err(Error::InvalidArg("invalid branch name"));
        }
        if self.branch_index(name).is_some() {
            return Err(Error::BranchExists {
                branch: String::from(name),
            });
        }
        if tip.revision.is_zero() {
            return Err(Error::BranchTipEmpty {
                branch: String::from(name),
            });
        }
        self.publish_branch_with_retry(name, tip, false)?;
        self.branches.push((String::from(name), tip));
        Ok(())
    }

    /// 以序列化 `FsTree` 创建新分支并发布其根提交，不改变 `self.current` 或父分支指针。
    /// `parent_branch = Some(p)` 时继承 `p` 的历史链；`None` 时生成独立 `seq = 1` 根提交。
    pub fn create_branch_from_tree(
        &mut self,
        name: &str,
        parent_branch: Option<&str>,
        tree_bytes: &[u8],
    ) -> Result<CommitOutcome, Error> {
        if !is_valid_branch_name(name) {
            return Err(Error::InvalidArg("invalid branch name"));
        }
        if self.branch_index(name).is_some() {
            return Err(Error::BranchExists {
                branch: String::from(name),
            });
        }
        let (parent_rev, next_seq) = match parent_branch {
            Some(pb) => {
                let ptip = self.tip(pb)?;
                (ptip.revision, ptip.seq + 1)
            }
            None => (Hash::ZERO, 1),
        };
        let outcome = self.write_commit(tree_bytes, parent_rev, next_seq)?;
        let revision = outcome.commit.address();
        let next = BranchTip {
            revision,
            seq: outcome.commit.seq,
            fs_root: revision,
        };
        self.publish_branch_with_retry(name, next, false)?;
        self.branches.push((String::from(name), next));
        self.staged_roots.clear();
        Ok(outcome)
    }

    /// 切换当前分支（拒绝直接切入只读回收站 `trash/...` 或只读影子 `shadow/...` 分支）。
    pub fn switch_branch(&mut self, name: &str) -> Result<(), Error> {
        if name.starts_with(TRASH_PREFIX) || name.starts_with(SHADOW_PREFIX) {
            return Err(Error::InvalidArg("cannot checkout read-only branch"));
        }
        if self.current != name {
            let tip = self.tip(name)?;
            self.publish_branch_with_retry(name, tip, true)?;
            self.current = String::from(name);
        }
        Ok(())
    }

    /// 永久删除指定分支（拒绝删除 `"main"` 或当前活动分支，并持久化至后端日志）。
    pub fn delete_branch(&mut self, name: &str) -> Result<(), Error> {
        if name.is_empty() || name == DEFAULT_BRANCH || name == self.current {
            return Err(Error::InvalidArg("cannot delete main or current branch"));
        }
        let index = self
            .branch_index(name)
            .ok_or_else(|| Error::BranchNotFound {
                branch: String::from(name),
            })?;
        self.delete_branch_with_retry(name)?;
        self.branches.remove(index);
        Ok(())
    }

    /// 将非活动、非 `"main"` 的分支归档至只读回收站 `trash/<name>`。
    /// 崩溃安全顺序：先持久化 `trash/<name>`，再删除原分支名。
    pub fn trash_branch(&mut self, name: &str) -> Result<String, Error> {
        if name == DEFAULT_BRANCH
            || name == self.current
            || name.starts_with(TRASH_PREFIX)
            || !is_valid_branch_name(name)
        {
            return Err(Error::InvalidArg("cannot trash main, current, or invalid branch"));
        }
        let tip = self.tip(name)?;
        let trash_name = alloc::format!("{TRASH_PREFIX}{name}");
        if self.branch_index(&trash_name).is_some() {
            return Err(Error::BranchExists { branch: trash_name });
        }
        self.publish_branch_with_retry(&trash_name, tip, false)?;
        self.branches.push((trash_name.clone(), tip));
        self.delete_branch_with_retry(name)?;
        if let Some(idx) = self.branch_index(name) {
            self.branches.remove(idx);
        }
        Ok(trash_name)
    }

    /// 将回收站分支 `trash/<name>` 恢复为活动分支 `<dst>`（先持久化 `<dst>`，再删除回收站条目）。
    pub fn restore_trash(&mut self, name: &str, dst: &str) -> Result<(), Error> {
        if !is_valid_branch_name(name) || !is_valid_branch_name(dst) {
            return Err(Error::InvalidArg("invalid trash or destination branch name"));
        }
        let trash_name = alloc::format!("{TRASH_PREFIX}{name}");
        let tip = self.tip(&trash_name)?;
        if self.branch_index(dst).is_some() {
            return Err(Error::BranchExists {
                branch: String::from(dst),
            });
        }
        self.publish_branch_with_retry(dst, tip, false)?;
        self.branches.push((String::from(dst), tip));
        self.delete_branch_with_retry(&trash_name)?;
        if let Some(idx) = self.branch_index(&trash_name) {
            self.branches.remove(idx);
        }
        Ok(())
    }

    /// 永久清除回收站分支 `trash/<name>`（写入 `BRANCH_DELETE` 记录，冷重启后仍保持删除）。
    pub fn purge_trash(&mut self, name: &str) -> Result<(), Error> {
        if !is_valid_branch_name(name) {
            return Err(Error::InvalidArg("invalid trash branch name"));
        }
        let trash_name = alloc::format!("{TRASH_PREFIX}{name}");
        let idx = self
            .branch_index(&trash_name)
            .ok_or_else(|| Error::BranchNotFound {
                branch: trash_name.clone(),
            })?;
        self.delete_branch_with_retry(&trash_name)?;
        self.branches.remove(idx);
        Ok(())
    }

    /// 检出任意历史修订：物化内容并逐对象校验读回哈希
    /// （commit → manifest → 每个 chunk；任一失配 → [`Error::HashMismatch`]）。
    pub fn checkout(&self, revision: &Hash) -> Result<Vec<u8>, Error> {
        // commit 对象 + 读回校验。
        let commit_bytes = self.backend.get(revision)?.ok_or(Error::RevisionNotFound {
            revision: *revision,
        })?;
        if object::hash_commit_bytes(&commit_bytes) != *revision {
            return Err(Error::HashMismatch { address: *revision });
        }
        let (_, tree) = object::parse_commit(&commit_bytes)
            .map_err(|_| Error::MalformedObject { address: *revision })?;

        // manifest 对象 + 读回校验。
        let manifest = self
            .backend
            .get(&tree)?
            .ok_or(Error::ObjectNotFound { address: tree })?;
        if object::hash_manifest(&manifest) != tree {
            return Err(Error::HashMismatch { address: tree });
        }
        let chunk_addrs = object::parse_manifest(&manifest)
            .map_err(|_| Error::MalformedObject { address: tree })?;

        // chunk 对象 + 逐块读回校验，物化内容。
        let mut content = Vec::new();
        for addr in &chunk_addrs {
            let chunk = self
                .backend
                .get(addr)?
                .ok_or(Error::ObjectNotFound { address: *addr })?;
            if chunk_address(&chunk) != *addr {
                return Err(Error::HashMismatch { address: *addr });
            }
            content.extend_from_slice(&chunk);
        }
        Ok(content)
    }

    fn tip(&self, branch: &str) -> Result<BranchTip, Error> {
        self.branches
            .iter()
            .find(|(name, _)| name == branch)
            .map(|(_, tip)| *tip)
            .ok_or_else(|| Error::BranchNotFound {
                branch: String::from(branch),
            })
    }

    pub(crate) fn recover_branch(&mut self, name: &str, tip: BranchTip, current: bool) {
        if let Some(index) = self.branch_index(name) {
            self.branches[index].1 = tip;
        } else {
            self.branches.push((String::from(name), tip));
        }
        if current {
            self.current = String::from(name);
        }
    }

    pub(crate) fn recover_delete_branch(&mut self, name: &str) -> bool {
        if name == DEFAULT_BRANCH || name == self.current {
            return false;
        }
        if let Some(index) = self.branch_index(name) {
            self.branches.remove(index);
        }
        true
    }

    pub(crate) fn recover_sync_marker(&mut self, path: &str, class: SyncClass) -> bool {
        match normalize_marker_path(path) {
            Ok(norm) => {
                self.sync_markers.set_normalized(norm, class);
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn recover_policy(&mut self, encoded: &[u8]) -> bool {
        match decode_policy(encoded) {
            Ok(parsed) => {
                self.policy = Some(parsed);
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn recover_blueprint(&mut self, encoded: &[u8]) -> bool {
        match decode_blueprint(encoded) {
            Ok(parsed) => {
                self.blueprint = Some(parsed);
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn recover_clear_blueprint(&mut self) {
        self.blueprint = None;
    }

    pub(crate) fn recover_dyn_packages(&mut self, encoded: &[u8]) -> bool {
        match decode_dyn_packages(encoded) {
            Ok(parsed) => {
                self.dyn_packages = parsed;
                true
            }
            Err(_) => false,
        }
    }

    pub(crate) fn recover_clear_dyn_packages(&mut self) {
        self.dyn_packages.clear();
    }

    /// 创建或更新导入目标分支（允许普通活动分支或只读 `shadow/<name>`，严禁 `trash/*`）。
    pub(crate) fn publish_imported_branch(
        &mut self,
        name: &str,
        tip: BranchTip,
    ) -> Result<(), Error> {
        if !is_valid_import_branch(name) {
            return Err(Error::InvalidArg("invalid import target branch name"));
        }
        if tip.revision.is_zero() {
            return Err(Error::InvalidArg("import branch tip cannot be empty"));
        }
        let is_current = self.current == name;
        self.publish_branch_with_retry(name, tip, is_current)?;
        if let Some(idx) = self.branch_index(name) {
            self.branches[idx].1 = tip;
        } else {
            self.branches.push((String::from(name), tip));
        }
        self.staged_roots.clear();
        self.staged_chunks.clear();
        Ok(())
    }

    /// 在已有可写分支 `dst` 上提交合并后的目录树（不改变当前活动分支）。
    pub(crate) fn commit_merged_tree(
        &mut self,
        dst: &str,
        tree_bytes: &[u8],
    ) -> Result<CommitOutcome, Error> {
        if !is_valid_branch_name(dst) {
            return Err(Error::InvalidArg("cannot merge into read-only or invalid branch"));
        }
        let index = self.branch_index(dst).ok_or_else(|| Error::BranchNotFound {
            branch: String::from(dst),
        })?;
        let tip = self.branches[index].1;
        let outcome = self.write_commit(tree_bytes, tip.revision, tip.seq + 1)?;
        let revision = outcome.commit.address();
        let next = BranchTip {
            revision,
            seq: outcome.commit.seq,
            fs_root: revision,
        };
        let is_current = self.current == dst;
        self.publish_branch_with_retry(dst, next, is_current)?;
        self.branches[index].1 = next;
        self.staged_roots.clear();
        self.staged_chunks.clear();
        Ok(outcome)
    }

    pub(crate) fn branch_index(&self, name: &str) -> Option<usize> {
        self.branches.iter().position(|(n, _)| n == name)
    }

    pub(crate) fn branches_slice(&self) -> &[(String, BranchTip)] {
        &self.branches
    }

    pub(crate) fn unstage_root(&mut self, rev: Hash) {
        self.staged_roots.retain(|h| *h != rev);
    }

    pub(crate) fn auto_gc_and_compact(
        &mut self,
        extra_revisions: &[Hash],
        extra_fs_roots: &[Hash],
    ) -> Result<bool, Error> {
        let mut pinned = self.staged_roots.clone();
        pinned.extend_from_slice(extra_revisions);
        let pinned_chunks = self.staged_chunks.clone();
        let stats = self.compact_internal(
            GcMode::ReachableTips,
            None,
            &pinned,
            extra_fs_roots,
            &pinned_chunks,
        )?;
        Ok(stats.compacted)
    }

    fn compact_internal(
        &mut self,
        mode: GcMode,
        exclude_branch: Option<&str>,
        extra_revisions: &[Hash],
        extra_fs_roots: &[Hash],
        extra_chunks: &[Hash],
    ) -> Result<GcStats, Error> {
        let live_objects = crate::gc::collect_live_objects_internal(
            self,
            mode,
            exclude_branch,
            extra_revisions,
            extra_fs_roots,
            extra_chunks,
        )?;

        let mut sorted_branches: Vec<(&str, BranchTip, bool)> = self
            .branches
            .iter()
            .filter(|(name, _)| exclude_branch != Some(name.as_str()))
            .map(|(name, tip)| (name.as_str(), *tip, name == &self.current))
            .collect();
        sorted_branches.sort_by(|a, b| a.0.cmp(b.0));

        let sync_markers: Vec<(&str, SyncClass)> = self
            .sync_markers
            .list()
            .iter()
            .map(|(path, class)| (path.as_str(), *class))
            .collect();

        let policy_owned: Option<Vec<u8>> = self.backend.persisted_policy().map(|raw| raw.to_vec());
        let blueprint_owned: Option<Vec<u8>> =
            self.backend.persisted_blueprint().map(|raw| raw.to_vec());
        let dyn_packages_owned: Option<Vec<u8>> = self
            .backend
            .persisted_dyn_packages()
            .map(|raw| raw.to_vec());

        let snapshot = CompactSnapshot {
            live_objects: &live_objects,
            branches: &sorted_branches,
            sync_markers: &sync_markers,
            policy: policy_owned.as_deref(),
            blueprint: blueprint_owned.as_deref(),
            dyn_packages: dyn_packages_owned.as_deref(),
        };
        Ok(self.backend.compact_snapshot(&snapshot)?)
    }

    fn publish_branch_with_retry(
        &mut self,
        name: &str,
        tip: BranchTip,
        current: bool,
    ) -> Result<(), Error> {
        match self.backend.publish_branch(name, tip, current) {
            Ok(()) => Ok(()),
            Err(BackendError::NoSpace) => {
                let extra_revs: &[Hash] = if tip.revision.is_zero() {
                    &[]
                } else {
                    core::slice::from_ref(&tip.revision)
                };
                let extra_fs: &[Hash] = if tip.fs_root.is_zero() {
                    &[]
                } else {
                    core::slice::from_ref(&tip.fs_root)
                };
                if !self.auto_gc_and_compact(extra_revs, extra_fs)? {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                self.backend.publish_branch(name, tip, current)?;
                Ok(())
            }
            Err(err) => Err(err.into()),
        }
    }

    fn delete_branch_with_retry(&mut self, name: &str) -> Result<(), Error> {
        match self.backend.delete_branch(name) {
            Ok(()) => Ok(()),
            Err(BackendError::NoSpace) => {
                let pinned = self.staged_roots.clone();
                let pinned_chunks = self.staged_chunks.clone();
                let stats = self.compact_internal(
                    GcMode::ReachableTips,
                    Some(name),
                    &pinned,
                    &[],
                    &pinned_chunks,
                )?;
                if !stats.compacted {
                    return Err(Error::Backend(BackendError::NoSpace));
                }
                Ok(())
            }
            Err(err) => Err(err.into()),
        }
    }
}
