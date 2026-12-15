//! LayerFS 风格极简存储原语：**共享不可变 CAS/CDC Store + 每 Workspace 独立轻量可写 Overlay**。
//!
//! 设计思想（参考 LayerFS *"Ephemeral Workspaces. Durable Shared History."*）：
//! 1. **零拷贝瞬时挂载（Zero-Copy Mount）**：绑定任意不可变快照根 `base_root: Hash`，不复制底层文件块；
//! 2. **轻量独立可写层（Ephemeral Overlay）**：所有未提交的 `write` / `mkdir` / `rm` 仅记录在当前 Workspace
//!    的本地增量表（`DirtyFile` / `DirtyDir` / `Whiteout` 墓碑）中，日常草稿写入零 CAS 提交开销、互不污染；
//! 3. **显式提交（Explicit Commit）**：调用 [`WorkspaceOverlay::commit`] 时才把脏文件经 FastCDC + BLAKE3
//!    切块去重写回共享 `FsStore` 并生成新的不可变根哈希，随后清空本地脏表；
//! 4. **任意深度递归派生（Recursive Fork）**：[`WorkspaceOverlay::fork`] 以 `O(delta)` 克隆当前视图（或从已提交根 `O(1)` 派生），
//!    子 Workspace 的修改完全隔离于父 Workspace；
//! 5. **受控合并与 `.lww` 冲突规则**：[`WorkspaceOverlay::merge_overlay`] 合并另一 Workspace 的增量层；
//!    对 `.lww` 后缀路径按 `(mtime, workspace_id)` 执行确定性 Last-Write-Wins 收敛，其余冲突显式返回结构化列表。

use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::backend::{BackendError, StoreBackend};
use crate::fs::{
    check_path, parse_tree, serialize_tree, validate_tree_namespace, EntryKind, FsEntry, FsError,
    FsStore, MAX_FILE_BYTES, MAX_TREE_BYTES,
};
use crate::hash::Hash;
use crate::store::{is_valid_branch_name, Error, Repo};

/// 默认种子目录前缀（`InitMode::SeedCopy` 未显式指定前缀时使用）。
pub const DEFAULT_SEED_PREFIX: &str = "/seed";

/// W2：从模板分支初始化新工作区分支的三种镜像模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum InitMode {
    /// 完整物化所有文件与目录，在目标分支建立独立根树与独立提交链（`seq = 1`）。
    FullCopy = 0,
    /// 零拷贝共享模板不可变基线快照根与全部 CAS 对象（0 新增 CAS 对象）。
    SharedBase = 1,
    /// 仅拷贝匹配 `seed_prefix`（默认 `/seed`）的种子文件及其必要父目录，其余文件省略。
    SeedCopy = 2,
}

impl InitMode {
    pub fn from_u32(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::FullCopy),
            1 => Some(Self::SharedBase),
            2 => Some(Self::SeedCopy),
            _ => None,
        }
    }
}

/// W2：模板初始化结果摘要。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitSummary {
    pub mode: InitMode,
    pub copied_files: usize,
    pub new_blobs: u64,
    pub fs_root: Hash,
}

/// 单路径在 Workspace Overlay 内的本地变更态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayDelta {
    /// 新增或覆写的文件（尚未刷入底层共享 CAS Store）。
    File { data: Vec<u8>, mtime: u64 },
    /// 零拷贝 CAS 引用：直接指向共享 Store 中已存在的无父内容修订对象，不复制负载字节。
    PutRef { object: Hash, size: u64, mtime: u64 },
    /// 新增目录。
    Dir { mtime: u64 },
    /// 删除遮罩（Whiteout 墓碑）：屏蔽底层 `base_tree` 中的同名路径。
    Whiteout { mtime: u64 },
}

/// 跨 Workspace 合并时非 `.lww` 路径的显式写冲突描述。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeConflict {
    pub path: String,
    pub local_mtime: u64,
    pub incoming_mtime: u64,
}

/// 每 Workspace 独立持有的轻量可写 Overlay 视图（底层共享只读 CAS 快照树）。
#[derive(Debug, Clone)]
pub struct WorkspaceOverlay {
    workspace_id: u32,
    base_root: Hash,
    base_tree: Vec<FsEntry>,
    deltas: BTreeMap<String, OverlayDelta>,
    tree_cap: usize,
    file_cap: usize,
}

impl WorkspaceOverlay {
    /// 在空快照根之上创建初始 Workspace Overlay。
    pub fn empty(workspace_id: u32) -> Self {
        Self {
            workspace_id,
            base_root: Hash::ZERO,
            base_tree: Vec::new(),
            deltas: BTreeMap::new(),
            tree_cap: MAX_TREE_BYTES,
            file_cap: MAX_FILE_BYTES,
        }
    }

    /// 零拷贝挂载已发布的快照根（仅加载轻量目录树索引，文件内容按需延迟检出）。
    pub fn mount<S: FsStore>(
        workspace_id: u32,
        store: &S,
        base_root: Hash,
    ) -> Result<Self, FsError> {
        let base_tree = if base_root.is_zero() {
            Vec::new()
        } else {
            let raw = store.checkout_content(&base_root)?;
            let parsed = parse_tree(&raw).ok_or(Error::MalformedObject { address: base_root })?;
            validate_tree_namespace(&parsed)?;
            parsed
        };
        Ok(Self {
            workspace_id,
            base_root,
            base_tree,
            deltas: BTreeMap::new(),
            tree_cap: MAX_TREE_BYTES,
            file_cap: MAX_FILE_BYTES,
        })
    }

    /// 自定义序列化目录树字节上限（用于受限 IPC 共享窗口）。
    pub fn with_tree_cap(mut self, tree_cap: usize) -> Self {
        self.tree_cap = tree_cap;
        self
    }

    /// 自定义单文件字节上限。
    pub fn with_file_cap(mut self, file_cap: usize) -> Self {
        self.file_cap = file_cap;
        self
    }

    /// 递归派生子 Workspace Overlay（不触碰底层 Store，父子后续写入互不影响）。
    pub fn fork(&self, child_workspace_id: u32) -> Self {
        Self {
            workspace_id: child_workspace_id,
            base_root: self.base_root,
            base_tree: self.base_tree.clone(),
            deltas: self.deltas.clone(),
            tree_cap: self.tree_cap,
            file_cap: self.file_cap,
        }
    }

    pub fn workspace_id(&self) -> u32 {
        self.workspace_id
    }

    pub fn base_root(&self) -> Hash {
        self.base_root
    }

    pub fn dirty_count(&self) -> usize {
        self.deltas.len()
    }

    /// 获取路径对应的内容摘要（用于构造稳定虚拟 inode 号，不触发底层 Store 检出）。
    pub fn stat_ino_hash(&self, path: &str) -> Result<(EntryKind, Hash), FsError> {
        check_path(path, true)?;
        if path == "/" {
            return Ok((EntryKind::Dir, Hash::ZERO));
        }
        if let Some(delta) = self.deltas.get(path) {
            return match delta {
                OverlayDelta::File { data, .. } => {
                    Ok((EntryKind::File, Hash::from(*blake3::hash(data).as_bytes())))
                }
                OverlayDelta::PutRef { object, .. } => Ok((EntryKind::File, *object)),
                OverlayDelta::Dir { .. } => Ok((EntryKind::Dir, Hash::ZERO)),
                OverlayDelta::Whiteout { .. } => Err(FsError::NotFound {
                    path: path.to_string(),
                }),
            };
        }
        match self.find_base(path) {
            Some(e) => Ok((e.kind, e.object)),
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// 查询合并视图下的条目类型、字节长度与修改时间（无需检出底层文件块）。
    pub fn stat_meta(&self, path: &str) -> Result<(EntryKind, u64, u64), FsError> {
        check_path(path, true)?;
        if path == "/" {
            return Ok((EntryKind::Dir, 0, 0));
        }
        if let Some(delta) = self.deltas.get(path) {
            return match delta {
                OverlayDelta::File { data, mtime } => {
                    Ok((EntryKind::File, data.len() as u64, *mtime))
                }
                OverlayDelta::PutRef { size, mtime, .. } => Ok((EntryKind::File, *size, *mtime)),
                OverlayDelta::Dir { mtime } => Ok((EntryKind::Dir, 0, *mtime)),
                OverlayDelta::Whiteout { .. } => Err(FsError::NotFound {
                    path: path.to_string(),
                }),
            };
        }
        match self.find_base(path) {
            Some(e) => Ok((e.kind, e.size, e.mtime)),
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// 读取文件内容：优先命中本地 Overlay，未修改文件延迟从共享 CAS `store` 检出。
    pub fn read<S: FsStore>(&self, store: &S, path: &str) -> Result<Vec<u8>, FsError> {
        check_path(path, false)?;
        if let Some(delta) = self.deltas.get(path) {
            return match delta {
                OverlayDelta::File { data, .. } => Ok(data.clone()),
                OverlayDelta::PutRef { object, .. } => Ok(store.checkout_content(object)?),
                OverlayDelta::Dir { .. } => Err(FsError::IsADirectory {
                    path: path.to_string(),
                }),
                OverlayDelta::Whiteout { .. } => Err(FsError::NotFound {
                    path: path.to_string(),
                }),
            };
        }
        match self.find_base(path) {
            Some(e) if e.kind == EntryKind::File => Ok(store.checkout_content(&e.object)?),
            Some(_) => Err(FsError::IsADirectory {
                path: path.to_string(),
            }),
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// 按偏移零拷贝切片读取文件内容（命中本地 `OverlayDelta::File` 时免整文件 `Vec` 克隆）。
    pub fn read_at<S: FsStore>(
        &self,
        store: &S,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, FsError> {
        check_path(path, false)?;
        let mut copy_slice = |bytes: &[u8]| -> usize {
            let Ok(start) = usize::try_from(offset) else {
                return 0;
            };
            if start >= bytes.len() || out.is_empty() {
                return 0;
            }
            let n = (bytes.len() - start).min(out.len());
            out[..n].copy_from_slice(&bytes[start..start + n]);
            n
        };
        if let Some(delta) = self.deltas.get(path) {
            return match delta {
                OverlayDelta::File { data, .. } => Ok(copy_slice(data)),
                OverlayDelta::PutRef { object, .. } => {
                    let data = store.checkout_content(object)?;
                    Ok(copy_slice(&data))
                }
                OverlayDelta::Dir { .. } => Err(FsError::IsADirectory {
                    path: path.to_string(),
                }),
                OverlayDelta::Whiteout { .. } => Err(FsError::NotFound {
                    path: path.to_string(),
                }),
            };
        }
        match self.find_base(path) {
            Some(e) if e.kind == EntryKind::File => {
                let data = store.checkout_content(&e.object)?;
                Ok(copy_slice(&data))
            }
            Some(_) => Err(FsError::IsADirectory {
                path: path.to_string(),
            }),
            None => Err(FsError::NotFound {
                path: path.to_string(),
            }),
        }
    }

    /// 在当前 Workspace Overlay 内写入整文件（纯内存增量，不立即写底层 Store）。
    pub fn write(&mut self, path: &str, data: &[u8], mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
        if data.len() > self.file_cap {
            return Err(FsError::NoSpace);
        }
        if matches!(self.stat_meta(path), Ok((EntryKind::Dir, _, _))) {
            return Err(FsError::IsADirectory {
                path: path.to_string(),
            });
        }
        self.deltas.insert(
            path.to_string(),
            OverlayDelta::File {
                data: data.to_vec(),
                mtime,
            },
        );
        Ok(())
    }

    /// 按偏移原地更新或扩展文件内容（已物化在 Overlay 中时 O(data.len()) 原地改写，零整文件重拷贝；
    /// 未物化基线/`PutRef` 文件仅在首次局部修改时 COW 检出一次）。
    pub fn write_at<S: FsStore>(
        &mut self,
        store: &S,
        path: &str,
        offset: u64,
        data: &[u8],
        mtime: u64,
    ) -> Result<usize, FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
        let start = usize::try_from(offset).map_err(|_| FsError::BadPath {
            path: path.to_string(),
        })?;
        let end = start.checked_add(data.len()).ok_or_else(|| FsError::BadPath {
            path: path.to_string(),
        })?;
        if end > self.file_cap {
            return Err(FsError::NoSpace);
        }
        if let Some(OverlayDelta::File {
            data: existing,
            mtime: ts,
        }) = self.deltas.get_mut(path)
        {
            if end > existing.len() {
                existing.resize(end, 0);
            }
            if !data.is_empty() {
                existing[start..end].copy_from_slice(data);
            }
            *ts = mtime;
            return Ok(data.len());
        }
        let mut materialized = match self.read(store, path) {
            Ok(bytes) => bytes,
            Err(FsError::NotFound { .. }) => Vec::new(),
            Err(e) => return Err(e),
        };
        if end > materialized.len() {
            materialized.resize(end, 0);
        }
        if !data.is_empty() {
            materialized[start..end].copy_from_slice(data);
        }
        self.deltas.insert(
            path.to_string(),
            OverlayDelta::File {
                data: materialized,
                mtime,
            },
        );
        Ok(data.len())
    }

    /// 截断或零扩展普通文件长度（`new_size == 0` 时无需检出底层 CAS 块，O(1) 置空）。
    pub fn truncate<S: FsStore>(
        &mut self,
        store: &S,
        path: &str,
        new_size: u64,
        mtime: u64,
    ) -> Result<(), FsError> {
        check_path(path, false)?;
        let target_len = usize::try_from(new_size).map_err(|_| FsError::BadPath {
            path: path.to_string(),
        })?;
        if target_len > self.file_cap {
            return Err(FsError::NoSpace);
        }
        match self.stat_meta(path)? {
            (EntryKind::Dir, _, _) => {
                return Err(FsError::IsADirectory {
                    path: path.to_string(),
                });
            }
            (EntryKind::File, _, _) => {}
        }
        if target_len == 0 {
            self.deltas.insert(
                path.to_string(),
                OverlayDelta::File {
                    data: Vec::new(),
                    mtime,
                },
            );
            return Ok(());
        }
        if let Some(OverlayDelta::File { data, mtime: ts }) = self.deltas.get_mut(path) {
            data.resize(target_len, 0);
            *ts = mtime;
            return Ok(());
        }
        let mut bytes = self.read(store, path)?;
        bytes.resize(target_len, 0);
        self.deltas.insert(
            path.to_string(),
            OverlayDelta::File {
                data: bytes,
                mtime,
            },
        );
        Ok(())
    }

    /// 在当前 Workspace Overlay 内创建目录。
    pub fn mkdir(&mut self, path: &str, mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
        if self.stat_meta(path).is_ok() {
            return Err(FsError::AlreadyExists {
                path: path.to_string(),
            });
        }
        self.deltas
            .insert(path.to_string(), OverlayDelta::Dir { mtime });
        Ok(())
    }

    fn delete_checked(&mut self, path: &str, mtime: u64) {
        if self.find_base(path).is_some() {
            self.deltas
                .insert(path.to_string(), OverlayDelta::Whiteout { mtime });
        } else {
            self.deltas.remove(path);
        }
    }

    /// 严格删除非目录文件（POSIX `unlink`：若目标为目录则返回 `IsADirectory`）。
    pub fn unlink(&mut self, path: &str, mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        match self.stat_meta(path)? {
            (EntryKind::File, _, _) => {
                self.delete_checked(path, mtime);
                Ok(())
            }
            (EntryKind::Dir, _, _) => Err(FsError::IsADirectory {
                path: path.to_string(),
            }),
        }
    }

    /// 严格删除空目录（POSIX `rmdir`：文件返回 `NotADirectory`，非空目录返回 `NotEmpty`）。
    pub fn rmdir(&mut self, path: &str, mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        match self.stat_meta(path)? {
            (EntryKind::File, _, _) => Err(FsError::NotADirectory {
                path: path.to_string(),
            }),
            (EntryKind::Dir, _, _) => {
                if !self.ls(path)?.is_empty() {
                    return Err(FsError::NotEmpty {
                        path: path.to_string(),
                    });
                }
                self.delete_checked(path, mtime);
                Ok(())
            }
        }
    }

    /// 在当前 Workspace Overlay 内删除文件或空目录（若底层存在则写入 Whiteout 墓碑，否则直接移除本地脏项）。
    pub fn rm(&mut self, path: &str, mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        match self.stat_meta(path)? {
            (EntryKind::File, _, _) => {}
            (EntryKind::Dir, _, _) => {
                if !self.ls(path)?.is_empty() {
                    return Err(FsError::IsADirectory {
                        path: path.to_string(),
                    });
                }
            }
        }
        self.delete_checked(path, mtime);
        Ok(())
    }

    /// 原子重命名/移动文件或整个目录子树（基线 CAS 文件自动升级为零拷贝 `PutRef`，0 磁盘读取、0 新增块）。
    pub fn rename(&mut self, src: &str, dst: &str, mtime: u64) -> Result<(), FsError> {
        check_path(src, false)?;
        check_path(dst, false)?;
        self.require_parent_dir(dst)?;
        let (src_kind, _, _) = self.stat_meta(src)?;
        if src == dst {
            return Ok(());
        }
        if path_matches_prefix(dst, src) {
            return Err(FsError::BadPath {
                path: dst.to_string(),
            });
        }
        if let Ok((dst_kind, _, _)) = self.stat_meta(dst) {
            match (src_kind, dst_kind) {
                (EntryKind::Dir, EntryKind::File) => {
                    return Err(FsError::NotADirectory {
                        path: dst.to_string(),
                    });
                }
                (EntryKind::File, EntryKind::Dir) => {
                    return Err(FsError::IsADirectory {
                        path: dst.to_string(),
                    });
                }
                (EntryKind::Dir, EntryKind::Dir) => {
                    if !self.ls(dst)?.is_empty() {
                        return Err(FsError::NotEmpty {
                            path: dst.to_string(),
                        });
                    }
                    self.delete_checked(dst, mtime);
                }
                (EntryKind::File, EntryKind::File) => {
                    self.delete_checked(dst, mtime);
                }
            }
        }

        // Collect all live nodes in `src` (single file or full directory subtree).
        let mut effective: Vec<(String, OverlayDelta)> = Vec::new();
        for e in &self.base_tree {
            if path_matches_prefix(&e.path, src) {
                if matches!(self.deltas.get(&e.path), Some(OverlayDelta::Whiteout { .. })) {
                    continue;
                }
                if self.deltas.contains_key(&e.path) {
                    continue;
                }
                let synthesized = match e.kind {
                    EntryKind::Dir => OverlayDelta::Dir { mtime },
                    EntryKind::File => OverlayDelta::PutRef {
                        object: e.object,
                        size: e.size,
                        mtime,
                    },
                };
                effective.push((e.path.clone(), synthesized));
            }
        }
        for (dpath, delta) in &self.deltas {
            if path_matches_prefix(dpath, src) {
                if let Some(cloned) = match delta {
                    OverlayDelta::Whiteout { .. } => None,
                    OverlayDelta::Dir { .. } => Some(OverlayDelta::Dir { mtime }),
                    OverlayDelta::File { data, .. } => Some(OverlayDelta::File {
                        data: data.clone(),
                        mtime,
                    }),
                    OverlayDelta::PutRef { object, size, .. } => Some(OverlayDelta::PutRef {
                        object: *object,
                        size: *size,
                        mtime,
                    }),
                } {
                    effective.push((dpath.clone(), cloned));
                }
            }
        }

        // Delete all source paths (marking base entries with Whiteout).
        let src_paths: Vec<String> = effective.iter().map(|(p, _)| p.clone()).collect();
        for p in src_paths {
            self.delete_checked(&p, mtime);
        }

        // Re-insert relocated entries under `dst`.
        for (old_path, new_delta) in effective {
            let tail = &old_path[src.len()..];
            let mut new_path = String::with_capacity(dst.len() + tail.len());
            new_path.push_str(dst);
            new_path.push_str(tail);
            if new_path.len() > crate::fs::PATH_MAX {
                return Err(FsError::BadPath { path: new_path });
            }
            self.deltas.insert(new_path, new_delta);
        }
        Ok(())
    }

    /// 列举目录直接子项（自动合并 `base_tree` 与 `deltas` 并过滤 `Whiteout`）。
    pub fn ls(&self, path: &str) -> Result<Vec<(String, EntryKind)>, FsError> {
        check_path(path, true)?;
        if path != "/" {
            match self.stat_meta(path)? {
                (EntryKind::Dir, _, _) => {}
                (EntryKind::File, _, _) => {
                    return Err(FsError::NotADirectory {
                        path: path.to_string(),
                    })
                }
            }
        }
        let mut merged: BTreeMap<String, EntryKind> = BTreeMap::new();
        for e in &self.base_tree {
            if let Some(name) = direct_child(path, &e.path) {
                merged.insert(name.to_string(), e.kind);
            }
        }
        for (dpath, delta) in &self.deltas {
            if let Some(name) = direct_child(path, dpath) {
                match delta {
                    OverlayDelta::File { .. } | OverlayDelta::PutRef { .. } => {
                        merged.insert(name.to_string(), EntryKind::File);
                    }
                    OverlayDelta::Dir { .. } => {
                        merged.insert(name.to_string(), EntryKind::Dir);
                    }
                    OverlayDelta::Whiteout { .. } => {
                        merged.remove(name);
                    }
                }
            }
        }
        Ok(merged.into_iter().collect())
    }

    /// 丢弃当前 Workspace 未提交的全部临时变更，瞬时回到 `base_root`。
    pub fn discard(&mut self) {
        self.deltas.clear();
    }

    /// 显式将当前 Workspace Overlay 刷入共享 CAS `store`，返回新的不可变快照根 `Hash`。
    pub fn commit<S: FsStore>(&mut self, store: &mut S) -> Result<Hash, FsError> {
        if self.deltas.is_empty() && !self.base_root.is_zero() {
            return Ok(self.base_root);
        }
        let mut next: BTreeMap<String, FsEntry> = self
            .base_tree
            .iter()
            .cloned()
            .map(|e| (e.path.clone(), e))
            .collect();

        for (path, delta) in &self.deltas {
            match delta {
                OverlayDelta::Whiteout { .. } => {
                    next.remove(path);
                }
                OverlayDelta::Dir { mtime } => {
                    next.insert(
                        path.clone(),
                        FsEntry {
                            path: path.clone(),
                            kind: EntryKind::Dir,
                            object: Hash::ZERO,
                            size: 0,
                            mtime: *mtime,
                        },
                    );
                }
                OverlayDelta::File { data, mtime } => {
                    let obj = store.commit_content(data)?;
                    next.insert(
                        path.clone(),
                        FsEntry {
                            path: path.clone(),
                            kind: EntryKind::File,
                            object: obj,
                            size: data.len() as u64,
                            mtime: *mtime,
                        },
                    );
                }
                OverlayDelta::PutRef {
                    object,
                    size,
                    mtime,
                } => {
                    next.insert(
                        path.clone(),
                        FsEntry {
                            path: path.clone(),
                            kind: EntryKind::File,
                            object: *object,
                            size: *size,
                            mtime: *mtime,
                        },
                    );
                }
            }
        }

        let entries: Vec<FsEntry> = next.into_values().collect();
        validate_tree_namespace(&entries)?;
        let raw = serialize_tree(&entries);
        if raw.len() > self.tree_cap {
            return Err(FsError::NoSpace);
        }
        let new_root = store.commit_root(&raw)?;
        self.base_root = new_root;
        self.base_tree = entries;
        self.deltas.clear();
        Ok(new_root)
    }

    /// 合并另一同源 Workspace 的增量层：
    /// - 无交集路径直接并入；
    /// - `.lww` 后缀路径按 `(mtime, workspace_id)` 执行确定性 Last-Write-Wins；
    /// - 普通路径若两侧修改不一致，保持本侧状态不变并记录 [`MergeConflict`]。
    pub fn merge_overlay(&mut self, other: &WorkspaceOverlay) -> Vec<MergeConflict> {
        let mut conflicts = Vec::new();
        for (path, inc) in &other.deltas {
            match self.deltas.get(path) {
                None => {
                    self.deltas.insert(path.clone(), inc.clone());
                }
                Some(loc) if loc == inc => {}
                Some(loc) => {
                    let loc_t = delta_mtime(loc);
                    let inc_t = delta_mtime(inc);
                    if path.ends_with(".lww") {
                        if (inc_t, other.workspace_id) > (loc_t, self.workspace_id) {
                            self.deltas.insert(path.clone(), inc.clone());
                        }
                    } else {
                        conflicts.push(MergeConflict {
                            path: path.clone(),
                            local_mtime: loc_t,
                            incoming_mtime: inc_t,
                        });
                    }
                }
            }
        }
        conflicts
    }

    /// 将另一分支已发布的不可变快照根 `other_root` 相对本视图 `base_tree` 的变更并入当前 Overlay，
    /// 复用同一套 `.lww`（Last-Write-Wins）与显式冲突检测规则。
    pub fn merge_snapshot<S: FsStore>(
        &mut self,
        store: &S,
        other_workspace_id: u32,
        other_root: Hash,
    ) -> Result<Vec<MergeConflict>, FsError> {
        let other_tree = if other_root.is_zero() {
            Vec::new()
        } else {
            let raw = store.checkout_content(&other_root)?;
            let parsed =
                parse_tree(&raw).ok_or(Error::MalformedObject { address: other_root })?;
            validate_tree_namespace(&parsed)?;
            parsed
        };

        let mut incoming = WorkspaceOverlay {
            workspace_id: other_workspace_id,
            base_root: self.base_root,
            base_tree: self.base_tree.clone(),
            deltas: BTreeMap::new(),
            tree_cap: self.tree_cap,
            file_cap: self.file_cap,
        };

        for entry in &other_tree {
            let unchanged = self.find_base(&entry.path).is_some_and(|b| {
                b.kind == entry.kind && b.object == entry.object && b.mtime == entry.mtime
            });
            if unchanged {
                continue;
            }
            match entry.kind {
                EntryKind::Dir => {
                    incoming
                        .deltas
                        .insert(entry.path.clone(), OverlayDelta::Dir { mtime: entry.mtime });
                }
                EntryKind::File => {
                    let identical_local = match self.deltas.get(&entry.path) {
                        Some(OverlayDelta::File { data, mtime })
                            if *mtime == entry.mtime && data.len() as u64 == entry.size =>
                        {
                            store
                                .checkout_content(&entry.object)
                                .is_ok_and(|bytes| bytes == *data)
                        }
                        _ => false,
                    };
                    if identical_local {
                        continue;
                    }
                    incoming.deltas.insert(
                        entry.path.clone(),
                        OverlayDelta::PutRef {
                            object: entry.object,
                            size: entry.size,
                            mtime: entry.mtime,
                        },
                    );
                }
            }
        }

        for base_entry in &self.base_tree {
            let exists_in_other = other_tree
                .binary_search_by(|e| e.path.as_str().cmp(base_entry.path.as_str()))
                .is_ok();
            if !exists_in_other {
                incoming.deltas.insert(
                    base_entry.path.clone(),
                    OverlayDelta::Whiteout {
                        mtime: base_entry.mtime.saturating_add(1),
                    },
                );
            }
        }

        Ok(self.merge_overlay(&incoming))
    }

    /// 在目标 Overlay 中以零拷贝 CAS 引用形式暂存文件（必要时原子补建缺失的父目录）。
    pub fn stage_ref(
        &mut self,
        path: &str,
        object: Hash,
        size: u64,
        mtime: u64,
    ) -> Result<(), FsError> {
        check_path(path, false)?;
        if matches!(self.stat_meta(path), Ok((EntryKind::Dir, _, _))) {
            return Err(FsError::IsADirectory {
                path: path.to_string(),
            });
        }
        // 第一遍只读校验所有祖先目录，失败时保持 Overlay 零变更。
        let mut missing_parents: Vec<&str> = Vec::new();
        for (idx, b) in path.bytes().enumerate() {
            if idx > 0 && b == b'/' {
                let anc = &path[..idx];
                match self.stat_meta(anc) {
                    Ok((EntryKind::Dir, _, _)) => {}
                    Ok((EntryKind::File, _, _)) => {
                        return Err(FsError::NotADirectory {
                            path: anc.to_string(),
                        });
                    }
                    Err(FsError::NotFound { .. }) => missing_parents.push(anc),
                    Err(e) => return Err(e),
                }
            }
        }
        for anc in missing_parents {
            self.deltas
                .insert(anc.to_string(), OverlayDelta::Dir { mtime });
        }
        self.deltas.insert(
            path.to_string(),
            OverlayDelta::PutRef {
                object,
                size,
                mtime,
            },
        );
        Ok(())
    }

    /// W3：跨 Workspace 零拷贝 CAS 文件移交（从已提交的不可变快照根 `src_fs_root`
    /// 查找 `src_path` 并以 `OverlayDelta::PutRef` 暂存到 `dst` 的 `dst_path`）。
    /// 返回 `(file_size, reused_cas)`；成功时 `reused_cas == true` 且 0 新增 CAS 数据块。
    pub fn handoff_file<S: FsStore>(
        store: &S,
        src_fs_root: Hash,
        src_path: &str,
        dst: &mut WorkspaceOverlay,
        dst_path: &str,
        mtime: u64,
    ) -> Result<(usize, bool), FsError> {
        check_path(src_path, false)?;
        check_path(dst_path, false)?;
        if src_fs_root.is_zero() {
            return Err(FsError::NotFound {
                path: src_path.to_string(),
            });
        }
        let raw = store.checkout_content(&src_fs_root)?;
        let tree = parse_tree(&raw).ok_or(Error::MalformedObject {
            address: src_fs_root,
        })?;
        validate_tree_namespace(&tree)?;
        let entry = tree
            .binary_search_by(|e| e.path.as_str().cmp(src_path))
            .ok()
            .map(|idx| &tree[idx])
            .ok_or_else(|| FsError::NotFound {
                path: src_path.to_string(),
            })?;
        if entry.kind != EntryKind::File {
            return Err(FsError::IsADirectory {
                path: src_path.to_string(),
            });
        }
        dst.stage_ref(dst_path, entry.object, entry.size, mtime)?;
        Ok((entry.size as usize, true))
    }

    /// W3：从活动 `WorkspaceOverlay` 移交文件至 `dst`（支持未提交脏文件：写入 CAS 一次并
    /// 将源侧升级为 `PutRef` 共享同一内容地址，后续双侧提交均不再重复切块）。
    /// 返回 `(file_size, reused_cas)`（源侧已在 CAS 中为 `true`，刚物化为 `false`）。
    pub fn handoff_from_overlay<S: FsStore>(
        store: &mut S,
        src: &mut WorkspaceOverlay,
        src_path: &str,
        dst: &mut WorkspaceOverlay,
        dst_path: &str,
        mtime: u64,
    ) -> Result<(usize, bool), FsError> {
        check_path(src_path, false)?;
        check_path(dst_path, false)?;
        // 预先检查目标路径与祖先目录合法性，避免失败时污染底层 Store。
        if matches!(dst.stat_meta(dst_path), Ok((EntryKind::Dir, _, _))) {
            return Err(FsError::IsADirectory {
                path: dst_path.to_string(),
            });
        }
        for (idx, b) in dst_path.bytes().enumerate() {
            if idx > 0 && b == b'/' {
                let anc = &dst_path[..idx];
                if matches!(dst.stat_meta(anc), Ok((EntryKind::File, _, _))) {
                    return Err(FsError::NotADirectory {
                        path: anc.to_string(),
                    });
                }
            }
        }

        let (object, size, reused_cas) = if let Some(delta) = src.deltas.get(src_path).cloned() {
            match delta {
                OverlayDelta::Whiteout { .. } => {
                    return Err(FsError::NotFound {
                        path: src_path.to_string(),
                    });
                }
                OverlayDelta::Dir { .. } => {
                    return Err(FsError::IsADirectory {
                        path: src_path.to_string(),
                    });
                }
                OverlayDelta::PutRef { object, size, .. } => (object, size, true),
                OverlayDelta::File {
                    data,
                    mtime: src_mtime,
                } => {
                    let object = store.commit_content(&data)?;
                    let size = data.len() as u64;
                    src.deltas.insert(
                        src_path.to_string(),
                        OverlayDelta::PutRef {
                            object,
                            size,
                            mtime: src_mtime,
                        },
                    );
                    (object, size, false)
                }
            }
        } else {
            match src.find_base(src_path) {
                Some(e) if e.kind == EntryKind::File => (e.object, e.size, true),
                Some(_) => {
                    return Err(FsError::IsADirectory {
                        path: src_path.to_string(),
                    });
                }
                None => {
                    return Err(FsError::NotFound {
                        path: src_path.to_string(),
                    });
                }
            }
        };

        dst.stage_ref(dst_path, object, size, mtime)?;
        Ok((size as usize, reused_cas))
    }

    fn find_base(&self, path: &str) -> Option<&FsEntry> {
        self.base_tree
            .binary_search_by(|e| e.path.as_str().cmp(path))
            .ok()
            .map(|idx| &self.base_tree[idx])
    }

    fn require_parent_dir(&self, path: &str) -> Result<(), FsError> {
        match path.rfind('/') {
            Some(0) => Ok(()),
            Some(i) => {
                let parent = &path[..i];
                match self.stat_meta(parent)? {
                    (EntryKind::Dir, _, _) => Ok(()),
                    (EntryKind::File, _, _) => Err(FsError::NotADirectory {
                        path: parent.to_string(),
                    }),
                }
            }
            None => Err(FsError::BadPath {
                path: path.to_string(),
            }),
        }
    }
}

fn path_matches_prefix(path: &str, prefix: &str) -> bool {
    path == prefix
        || (path.len() > prefix.len()
            && path.starts_with(prefix)
            && path.as_bytes()[prefix.len()] == b'/')
}

/// W2：以 `FullCopy` / `SharedBase` / `SeedCopy` 三种模式从 `template_branch` 初始化 `target_branch`。
///
/// - `SharedBase`：直接发布指向模板 `BranchTip` 的分支指针（0 新增 CAS 对象，`fs_root` 与模板相同）；
/// - `FullCopy`：遍历模板文件树逐文件读回校验并物化独立根树提交（`seq = 1`，无父历史，与模板解耦）；
/// - `SeedCopy`：仅保留匹配 `seed_prefix`（默认 `/seed`）的条目及其必要父目录并生成独立根树提交。
///
/// 本操作不切换 `repo.current_branch()`。
pub fn init_branch_from_template<B: StoreBackend>(
    repo: &mut Repo<B>,
    template_branch: &str,
    target_branch: &str,
    mode: InitMode,
    seed_prefix: Option<&str>,
) -> Result<InitSummary, Error> {
    if !is_valid_branch_name(target_branch) {
        return Err(Error::InvalidArg("invalid target branch name"));
    }
    if repo.branch_index(target_branch).is_some() {
        return Err(Error::BranchExists {
            branch: target_branch.to_string(),
        });
    }
    if template_branch.is_empty() {
        return Err(Error::InvalidArg("empty template branch name"));
    }
    let template_tip = repo.branch_tip(template_branch)?;
    if template_tip.revision.is_zero() {
        return Err(Error::BranchTipEmpty {
            branch: template_branch.to_string(),
        });
    }

    let seed_filter = if mode == InitMode::SeedCopy {
        let p = match seed_prefix {
            Some(s) if !s.is_empty() => s,
            _ => DEFAULT_SEED_PREFIX,
        };
        check_path(p, false).map_err(|_| Error::InvalidArg("invalid seed prefix"))?;
        Some(p)
    } else {
        None
    };

    let template_entries = if template_tip.fs_root.is_zero() {
        Vec::new()
    } else {
        let raw = repo.checkout(&template_tip.fs_root)?;
        let parsed = parse_tree(&raw).ok_or(Error::MalformedObject {
            address: template_tip.fs_root,
        })?;
        validate_tree_namespace(&parsed).map_err(|_| Error::MalformedObject {
            address: template_tip.fs_root,
        })?;
        parsed
    };

    let objects_before = repo.object_count();
    match mode {
        InitMode::SharedBase => {
            let copied_files = template_entries
                .iter()
                .filter(|e| e.kind == EntryKind::File)
                .count();
            repo.create_branch_with_tip(target_branch, template_tip)?;
            Ok(InitSummary {
                mode,
                copied_files,
                new_blobs: repo.object_count().saturating_sub(objects_before),
                fs_root: template_tip.fs_root,
            })
        }
        InitMode::FullCopy => {
            let mut copied = Vec::with_capacity(template_entries.len());
            let mut copied_files = 0usize;
            for entry in &template_entries {
                match entry.kind {
                    EntryKind::Dir => copied.push(entry.clone()),
                    EntryKind::File => {
                        let bytes = repo.checkout(&entry.object)?;
                        let object = repo.put_detached(&bytes)?;
                        copied.push(FsEntry {
                            path: entry.path.clone(),
                            kind: EntryKind::File,
                            object,
                            size: bytes.len() as u64,
                            mtime: entry.mtime,
                        });
                        copied_files += 1;
                    }
                }
            }
            let raw = serialize_tree(&copied);
            if raw.len() > MAX_TREE_BYTES {
                return Err(Error::Backend(BackendError::NoSpace));
            }
            let outcome = repo.create_branch_from_tree(target_branch, None, &raw)?;
            Ok(InitSummary {
                mode,
                copied_files,
                new_blobs: repo.object_count().saturating_sub(objects_before),
                fs_root: outcome.commit.address(),
            })
        }
        InitMode::SeedCopy => {
            let prefix = seed_filter.unwrap_or(DEFAULT_SEED_PREFIX);
            let mut kept: BTreeMap<String, FsEntry> = BTreeMap::new();
            for entry in &template_entries {
                if !path_matches_prefix(&entry.path, prefix) {
                    continue;
                }
                if entry.kind == EntryKind::File && !repo.backend().has(&entry.object)? {
                    return Err(Error::ObjectNotFound {
                        address: entry.object,
                    });
                }
                kept.insert(entry.path.clone(), entry.clone());
                let mut cur = entry.path.as_str();
                while let Some(slash) = cur.rfind('/') {
                    if slash == 0 {
                        break;
                    }
                    cur = &cur[..slash];
                    if !kept.contains_key(cur) {
                        let mtime = template_entries
                            .binary_search_by(|cand| cand.path.as_str().cmp(cur))
                            .ok()
                            .map(|idx| template_entries[idx].mtime)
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
            let entries: Vec<FsEntry> = kept.into_values().collect();
            validate_tree_namespace(&entries)
                .map_err(|_| Error::InvalidArg("filtered seed tree namespace invalid"))?;
            let copied_files = entries.iter().filter(|e| e.kind == EntryKind::File).count();
            let raw = serialize_tree(&entries);
            if raw.len() > MAX_TREE_BYTES {
                return Err(Error::Backend(BackendError::NoSpace));
            }
            let outcome = repo.create_branch_from_tree(target_branch, None, &raw)?;
            Ok(InitSummary {
                mode,
                copied_files,
                new_blobs: repo.object_count().saturating_sub(objects_before),
                fs_root: outcome.commit.address(),
            })
        }
    }
}

fn delta_mtime(d: &OverlayDelta) -> u64 {
    match d {
        OverlayDelta::File { mtime, .. }
        | OverlayDelta::PutRef { mtime, .. }
        | OverlayDelta::Dir { mtime }
        | OverlayDelta::Whiteout { mtime } => *mtime,
    }
}

fn direct_child<'a>(dir: &str, candidate: &'a str) -> Option<&'a str> {
    let rest = if dir == "/" {
        candidate.strip_prefix('/')?
    } else {
        let after = candidate.strip_prefix(dir)?;
        after.strip_prefix('/')?
    };
    if rest.is_empty() || rest.contains('/') {
        None
    } else {
        Some(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::MemBackend;
    use crate::store::Repo;

    #[test]
    fn zero_copy_mount_ephemeral_edits_whiteout_and_explicit_commit() {
        let mut repo = Repo::new(MemBackend::new());
        let mut ws0 = WorkspaceOverlay::empty(0);
        ws0.mkdir("/etc", 10).unwrap();
        ws0.write("/etc/config", b"v1", 11).unwrap();
        ws0.write("/etc/drop_me", b"bye", 12).unwrap();
        // Before commit, shared store still has 0 objects!
        assert_eq!(repo.stats().objects, 0);

        let snap1 = ws0.commit(&mut repo).unwrap();
        assert_eq!(ws0.dirty_count(), 0);
        let objects_after_snap1 = repo.stats().objects;
        assert!(objects_after_snap1 > 0);

        // Mount snap1 in Workspace 1 with zero object duplication
        let mut ws1 = WorkspaceOverlay::mount(1, &repo, snap1).unwrap();
        assert_eq!(ws1.read(&repo, "/etc/config").unwrap(), b"v1");
        ws1.write("/etc/config", b"v2-ephemeral", 20).unwrap();
        ws1.rm("/etc/drop_me", 21).unwrap();

        // Ephemeral writes & whiteouts do NOT touch shared store or ws0!
        assert_eq!(repo.stats().objects, objects_after_snap1);
        assert_eq!(ws0.read(&repo, "/etc/config").unwrap(), b"v1");
        assert_eq!(ws0.read(&repo, "/etc/drop_me").unwrap(), b"bye");
        assert_eq!(ws1.read(&repo, "/etc/config").unwrap(), b"v2-ephemeral");
        assert!(matches!(
            ws1.read(&repo, "/etc/drop_me"),
            Err(FsError::NotFound { .. })
        ));
    }

    #[test]
    fn recursive_fork_and_lww_merge_rules() {
        let mut repo = Repo::new(MemBackend::new());
        let mut root_ws = WorkspaceOverlay::empty(0);
        root_ws.write("/state.lww", b"init", 1).unwrap();
        root_ws.write("/doc.txt", b"base", 1).unwrap();
        let _ = root_ws.commit(&mut repo).unwrap();

        let mut ws_a = root_ws.fork(1);
        let mut ws_b = ws_a.fork(2);

        ws_a.write("/state.lww", b"from-a", 100).unwrap();
        ws_b.write("/state.lww", b"from-b-newer", 200).unwrap();

        ws_a.write("/doc.txt", b"edit-a", 100).unwrap();
        ws_b.write("/doc.txt", b"edit-b", 200).unwrap();
        ws_b.write("/only-b.txt", b"hello-b", 201).unwrap();

        let conflicts = ws_a.merge_overlay(&ws_b);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].path, "/doc.txt");

        // `.lww` resolved deterministically to newer write; disjoint file merged; conflict preserved local
        assert_eq!(ws_a.read(&repo, "/state.lww").unwrap(), b"from-b-newer");
        assert_eq!(ws_a.read(&repo, "/only-b.txt").unwrap(), b"hello-b");
        assert_eq!(ws_a.read(&repo, "/doc.txt").unwrap(), b"edit-a");
    }

    #[test]
    fn merge_committed_snapshot_and_remove_empty_dir() {
        let mut repo = Repo::new(MemBackend::new());
        let mut main_ov = WorkspaceOverlay::empty(1);
        main_ov.mkdir("/data", 1).unwrap();
        main_ov.write("/data/counter.lww", b"1", 10).unwrap();
        main_ov.write("/data/old.txt", b"legacy", 10).unwrap();
        let base_snap = main_ov.commit(&mut repo).unwrap();

        // Branch worker mounts base_snap, edits .lww + deletes old.txt + adds new.txt, then commits
        let mut branch_ov = WorkspaceOverlay::mount(2, &repo, base_snap).unwrap();
        branch_ov.write("/data/counter.lww", b"2-branch", 50).unwrap();
        branch_ov.rm("/data/old.txt", 51).unwrap();
        branch_ov.mkdir("/data/sub", 52).unwrap();
        // Non-empty directory cannot be removed directly, empty directory can
        branch_ov.write("/data/sub/tmp", b"x", 53).unwrap();
        assert!(matches!(
            branch_ov.rm("/data/sub", 54),
            Err(FsError::IsADirectory { .. })
        ));
        branch_ov.rm("/data/sub/tmp", 55).unwrap();
        branch_ov.rm("/data/sub", 56).unwrap();
        branch_ov.write("/data/new.txt", b"added", 57).unwrap();
        let branch_snap = branch_ov.commit(&mut repo).unwrap();

        // Main has an older .lww edit in memory; merging branch_snap resolves .lww to 2-branch
        main_ov.write("/data/counter.lww", b"1-local", 30).unwrap();
        let conflicts = main_ov.merge_snapshot(&repo, 2, branch_snap).unwrap();
        assert!(conflicts.is_empty());
        assert_eq!(
            main_ov.read(&repo, "/data/counter.lww").unwrap(),
            b"2-branch"
        );
        assert_eq!(main_ov.read(&repo, "/data/new.txt").unwrap(), b"added");
        assert!(matches!(
            main_ov.read(&repo, "/data/old.txt"),
            Err(FsError::NotFound { .. })
        ));
    }

    #[test]
    fn template_init_modes_shared_full_and_seed_copy() {
        let mut repo = Repo::new(MemBackend::new());
        let mut base = WorkspaceOverlay::empty(0);
        base.mkdir("/data", 1).unwrap();
        base.mkdir("/data/seed", 2).unwrap();
        base.write("/data/seed/cfg.txt", b"seed-v1", 3).unwrap();
        base.write("/data/extra.txt", b"extra-data", 4).unwrap();
        base.mkdir("/seed", 5).unwrap();
        base.write("/seed/default.ini", b"k=v", 6).unwrap();
        let _ = base.commit(&mut repo).unwrap();

        // Create template branch `tpl` and advance one more commit so seq > 1
        repo.create_branch("tpl").unwrap();
        repo.switch_branch("tpl").unwrap();
        let mut tpl_ov = WorkspaceOverlay::mount(0, &repo, repo.fs_root("tpl").unwrap()).unwrap();
        tpl_ov.write("/data/extra.txt", b"extra-v2", 10).unwrap();
        let _ = tpl_ov.commit(&mut repo).unwrap();
        repo.switch_branch("main").unwrap();

        // 1. SharedBase: exact same fs_root AND 0 new CAS objects!
        let objs_before_shared = repo.object_count();
        let shared =
            init_branch_from_template(&mut repo, "tpl", "ws-shared", InitMode::SharedBase, None)
                .unwrap();
        assert_eq!(repo.object_count(), objs_before_shared);
        assert_eq!(shared.new_blobs, 0);
        assert_eq!(shared.copied_files, 3);
        assert_eq!(shared.fs_root, repo.fs_root("tpl").unwrap());
        assert_eq!(repo.current_branch(), "main");
        let shared_ov =
            WorkspaceOverlay::mount(1, &repo, repo.fs_root("ws-shared").unwrap()).unwrap();
        assert_eq!(shared_ov.read(&repo, "/data/seed/cfg.txt").unwrap(), b"seed-v1");
        assert_eq!(shared_ov.read(&repo, "/data/extra.txt").unwrap(), b"extra-v2");

        // 2. FullCopy: independent seq=1 root, mutations isolated, survives trashing/deleting template
        let full =
            init_branch_from_template(&mut repo, "tpl", "ws-full", InitMode::FullCopy, None)
                .unwrap();
        assert_eq!(full.copied_files, 3);
        assert_eq!(repo.branch_tip("ws-full").unwrap().seq, 1);
        assert_eq!(repo.history("ws-full").unwrap().len(), 1);
        repo.switch_branch("ws-full").unwrap();
        let mut full_ov =
            WorkspaceOverlay::mount(2, &repo, repo.fs_root("ws-full").unwrap()).unwrap();
        assert_eq!(full_ov.read(&repo, "/data/extra.txt").unwrap(), b"extra-v2");
        full_ov.write("/data/extra.txt", b"full-mutated", 20).unwrap();
        let _ = full_ov.commit(&mut repo).unwrap();
        repo.switch_branch("main").unwrap();
        // Template untouched by ws-full edit
        let tpl_check = WorkspaceOverlay::mount(0, &repo, repo.fs_root("tpl").unwrap()).unwrap();
        assert_eq!(tpl_check.read(&repo, "/data/extra.txt").unwrap(), b"extra-v2");

        // 3. SeedCopy with custom prefix `/data/seed`: ONLY `/data/seed/*` exists; non-seed omitted
        let seed = init_branch_from_template(
            &mut repo,
            "tpl",
            "ws-seed",
            InitMode::SeedCopy,
            Some("/data/seed"),
        )
        .unwrap();
        assert_eq!(seed.copied_files, 1);
        let seed_ov = WorkspaceOverlay::mount(3, &repo, repo.fs_root("ws-seed").unwrap()).unwrap();
        assert_eq!(seed_ov.read(&repo, "/data/seed/cfg.txt").unwrap(), b"seed-v1");
        assert!(matches!(
            seed_ov.read(&repo, "/data/extra.txt"),
            Err(FsError::NotFound { .. })
        ));
        assert!(matches!(
            seed_ov.read(&repo, "/seed/default.ini"),
            Err(FsError::NotFound { .. })
        ));

        // 4. SeedCopy with default prefix (`None` => `/seed`)
        let seed_def =
            init_branch_from_template(&mut repo, "tpl", "ws-defseed", InitMode::SeedCopy, None)
                .unwrap();
        assert_eq!(seed_def.copied_files, 1);
        let def_ov =
            WorkspaceOverlay::mount(4, &repo, repo.fs_root("ws-defseed").unwrap()).unwrap();
        assert_eq!(def_ov.read(&repo, "/seed/default.ini").unwrap(), b"k=v");
        assert!(matches!(
            def_ov.read(&repo, "/data/seed/cfg.txt"),
            Err(FsError::NotFound { .. })
        ));

        // 5. FullCopy survives trashing and purging template branch intact
        repo.trash_branch("tpl").unwrap();
        repo.purge_trash("tpl").unwrap();
        let full_after =
            WorkspaceOverlay::mount(2, &repo, repo.fs_root("ws-full").unwrap()).unwrap();
        assert_eq!(
            full_after.read(&repo, "/data/seed/cfg.txt").unwrap(),
            b"seed-v1"
        );
        assert_eq!(
            full_after.read(&repo, "/data/extra.txt").unwrap(),
            b"full-mutated"
        );

        // 6. Negative validation checks
        assert!(matches!(
            init_branch_from_template(&mut repo, "missing", "ws-x", InitMode::SharedBase, None),
            Err(Error::BranchNotFound { .. })
        ));
        assert!(matches!(
            init_branch_from_template(&mut repo, "ws-full", "ws-full", InitMode::SharedBase, None),
            Err(Error::BranchExists { .. })
        ));
        assert!(matches!(
            init_branch_from_template(
                &mut repo,
                "ws-full",
                "trash/bad",
                InitMode::SharedBase,
                None
            ),
            Err(Error::InvalidArg(_))
        ));
        assert!(matches!(
            init_branch_from_template(&mut repo, "ws-full", "", InitMode::SharedBase, None),
            Err(Error::InvalidArg(_))
        ));
    }

    #[test]
    fn zero_copy_put_ref_fork_and_handoff_file() {
        let mut repo = Repo::new(MemBackend::new());
        let mut src = WorkspaceOverlay::empty(1);
        src.mkdir("/data", 1).unwrap();
        src.write("/data/big.bin", b"zero-copy-cas-payload-1234567890", 2)
            .unwrap();
        let src_root = src.commit(&mut repo).unwrap();

        // Handoff committed file into a fresh overlay: 0 new CAS objects during handoff!
        let mut dst = WorkspaceOverlay::empty(2);
        let objs_before_handoff = repo.object_count();
        let (sz, reused) = WorkspaceOverlay::handoff_file(
            &repo,
            src_root,
            "/data/big.bin",
            &mut dst,
            "/inbox/received.bin",
            10,
        )
        .unwrap();
        assert_eq!(sz, b"zero-copy-cas-payload-1234567890".len());
        assert!(reused);
        assert_eq!(repo.object_count(), objs_before_handoff);
        assert_eq!(
            dst.read(&repo, "/inbox/received.bin").unwrap(),
            b"zero-copy-cas-payload-1234567890"
        );
        assert_eq!(
            dst.stat_meta("/inbox/received.bin").unwrap(),
            (EntryKind::File, sz as u64, 10)
        );

        // Forking dst copies the PutRef cheaply and commits with 0 new file blobs (only tree commit)
        let mut child = dst.fork(3);
        assert_eq!(
            child.read(&repo, "/inbox/received.bin").unwrap(),
            b"zero-copy-cas-payload-1234567890"
        );
        let puts_before_commit = repo.stats().puts;
        let child_root = child.commit(&mut repo).unwrap();
        // Only the tree commit itself (chunk + manifest + commit = 3 puts); zero file blob puts!
        assert_eq!(repo.stats().puts - puts_before_commit, 3);
        let child_check = WorkspaceOverlay::mount(3, &repo, child_root).unwrap();
        assert_eq!(
            child_check.read(&repo, "/inbox/received.bin").unwrap(),
            b"zero-copy-cas-payload-1234567890"
        );

        // Handoff of a directory or missing file returns structured errors without mutating dst
        assert!(matches!(
            WorkspaceOverlay::handoff_file(&repo, src_root, "/data", &mut dst, "/bad", 11),
            Err(FsError::IsADirectory { .. })
        ));
        assert!(matches!(
            WorkspaceOverlay::handoff_file(&repo, src_root, "/missing", &mut dst, "/bad", 11),
            Err(FsError::NotFound { .. })
        ));

        // Dirty file handoff from active overlay materializes once into CAS and shares PutRef
        let mut live_src = WorkspaceOverlay::mount(4, &repo, src_root).unwrap();
        live_src
            .write("/data/dirty.txt", b"ephemeral-handoff-body", 30)
            .unwrap();
        let mut live_dst = WorkspaceOverlay::empty(5);
        let (dsz, dreused) = WorkspaceOverlay::handoff_from_overlay(
            &mut repo,
            &mut live_src,
            "/data/dirty.txt",
            &mut live_dst,
            "/out/dirty.txt",
            31,
        )
        .unwrap();
        assert_eq!(dsz, b"ephemeral-handoff-body".len());
        assert!(!dreused);
        assert_eq!(
            live_dst.read(&repo, "/out/dirty.txt").unwrap(),
            b"ephemeral-handoff-body"
        );
        // Second handoff of the same src file reuses the upgraded PutRef with 0 puts!
        let puts_before_second = repo.stats().puts;
        let (dsz2, dreused2) = WorkspaceOverlay::handoff_from_overlay(
            &mut repo,
            &mut live_src,
            "/data/dirty.txt",
            &mut live_dst,
            "/out/dirty2.txt",
            32,
        )
        .unwrap();
        assert_eq!(dsz2, dsz);
        assert!(dreused2);
        assert_eq!(repo.stats().puts, puts_before_second);

        // Fork + isolated edits + .lww merge back to parent
        let mut parent = WorkspaceOverlay::mount(10, &repo, src_root).unwrap();
        parent.write("/data/state.lww", b"parent-v1", 50).unwrap();
        let mut forked = parent.fork(11);
        forked.write("/data/state.lww", b"child-v2", 80).unwrap();
        forked.write("/data/child-only.txt", b"from-child", 81).unwrap();
        // Parent remains isolated before merge
        assert_eq!(parent.read(&repo, "/data/state.lww").unwrap(), b"parent-v1");
        assert!(matches!(
            parent.read(&repo, "/data/child-only.txt"),
            Err(FsError::NotFound { .. })
        ));
        let conflicts = parent.merge_overlay(&forked);
        assert!(conflicts.is_empty());
        assert_eq!(parent.read(&repo, "/data/state.lww").unwrap(), b"child-v2");
        assert_eq!(
            parent.read(&repo, "/data/child-only.txt").unwrap(),
            b"from-child"
        );
    }

    #[test]
    fn multi_chunk_large_file_write_at_truncate_and_zero_copy_cas_rename() {
        let mut repo = Repo::new(MemBackend::new());
        let mut ov = WorkspaceOverlay::empty(0);
        ov.mkdir("/data", 1).unwrap();

        // Stream a 160 KiB file (> 3x legacy 48,640 B cap!) via 32 KiB write_at chunks.
        let chunk = [0x3Cu8; 32 * 1024];
        for i in 0..5 {
            ov.write_at(&repo, "/data/large.bin", (i * 32 * 1024) as u64, &chunk, 2 + i)
                .unwrap();
        }
        assert_eq!(ov.stat_meta("/data/large.bin").unwrap().1, 160 * 1024);
        let root1 = ov.commit(&mut repo).unwrap();

        // Remount and zero-copy rename the entire `/data` subtree to `/archive` -> 0 new file chunk puts!
        let mut ov2 = WorkspaceOverlay::mount(0, &repo, root1).unwrap();
        let puts_before = repo.stats().puts;
        ov2.rename("/data", "/archive", 20).unwrap();
        assert!(matches!(
            ov2.stat_meta("/data/large.bin"),
            Err(FsError::NotFound { .. })
        ));
        assert_eq!(ov2.stat_meta("/archive/large.bin").unwrap().1, 160 * 1024);
        let mut slice = [0u8; 64];
        assert_eq!(
            ov2.read_at(&repo, "/archive/large.bin", 128 * 1024, &mut slice)
                .unwrap(),
            64
        );
        assert_eq!(slice, [0x3Cu8; 64]);
        let _root2 = ov2.commit(&mut repo).unwrap();
        // Only the new serialized tree + root commit were written; 160 KiB file chunks were 100% reused!
        assert!(repo.stats().puts - puts_before <= 3);

        // Truncate down to 100 bytes and back to 0 without spurious errors.
        ov2.truncate(&repo, "/archive/large.bin", 100, 25).unwrap();
        assert_eq!(ov2.stat_meta("/archive/large.bin").unwrap().1, 100);
        ov2.truncate(&repo, "/archive/large.bin", 0, 26).unwrap();
        assert_eq!(ov2.stat_meta("/archive/large.bin").unwrap().1, 0);
    }
}
