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

use crate::backend::{BackendError, StoreBackend};
use crate::chunker;
use crate::hash::Hash;
use crate::object::{self, chunk_address};

/// 默认分支名。
pub const DEFAULT_BRANCH: &str = "main";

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

/// 仓库：对象存储 + 分支映射 + 当前分支。
pub struct Repo<B: StoreBackend> {
    pub(crate) backend: B,
    branches: Vec<(String, BranchTip)>,
    current: String,
}

impl<B: StoreBackend> Repo<B> {
    /// 空仓库：`main` 分支，无提交。
    pub fn new(backend: B) -> Self {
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
        }
    }

    /// 当前分支名。
    pub fn current_branch(&self) -> &str {
        &self.current
    }

    /// 后端统计（去重证据）。
    pub fn stats(&self) -> crate::backend::BackendStats {
        self.backend.stats()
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
        Ok(self.write_commit(content, Hash::ZERO, 1)?.commit.address())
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
        self.backend.publish_branch(&self.current, next, true)?;
        self.branches[index].1 = next;
        Ok(outcome)
    }

    fn write_commit(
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
        self.backend.publish_branch(name, tip, false)?;
        self.branches.push((String::from(name), tip));
        Ok(())
    }

    /// 切换当前分支。
    pub fn switch_branch(&mut self, name: &str) -> Result<(), Error> {
        if self.current != name {
            let tip = self.tip(name)?;
            self.backend.publish_branch(name, tip, true)?;
            self.current = String::from(name);
        }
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

    fn branch_index(&self, name: &str) -> Option<usize> {
        self.branches.iter().position(|(n, _)| n == name)
    }
}
