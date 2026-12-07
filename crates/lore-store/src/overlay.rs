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

use crate::fs::{
    check_path, parse_tree, serialize_tree, validate_tree_namespace, EntryKind, FsEntry, FsError,
    FsStore, MAX_TREE_BYTES,
};
use crate::hash::Hash;
use crate::store::Error;

/// 单路径在 Workspace Overlay 内的本地变更态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayDelta {
    /// 新增或覆写的文件（尚未刷入底层共享 CAS Store）。
    File { data: Vec<u8>, mtime: u64 },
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
        })
    }

    /// 自定义序列化目录树字节上限（用于受限 IPC 共享窗口）。
    pub fn with_tree_cap(mut self, tree_cap: usize) -> Self {
        self.tree_cap = tree_cap;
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

    /// 在当前 Workspace Overlay 内写入文件（纯内存增量，不立即写底层 Store）。
    pub fn write(&mut self, path: &str, data: &[u8], mtime: u64) -> Result<(), FsError> {
        check_path(path, false)?;
        self.require_parent_dir(path)?;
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
        if self.find_base(path).is_some() {
            self.deltas
                .insert(path.to_string(), OverlayDelta::Whiteout { mtime });
        } else {
            self.deltas.remove(path);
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
                    OverlayDelta::File { .. } => {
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
                    let data = store.checkout_content(&entry.object)?;
                    incoming.deltas.insert(
                        entry.path.clone(),
                        OverlayDelta::File {
                            data,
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

fn delta_mtime(d: &OverlayDelta) -> u64 {
    match d {
        OverlayDelta::File { mtime, .. }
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
}
