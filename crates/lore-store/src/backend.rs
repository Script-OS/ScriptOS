//! 对象存储后端 trait + 内存参考实现。
//!
//! `StoreBackend` 负责对象存取与分支指针发布，由内存仓库及磁盘段日志实现。
//! 去重是后端的真实语义：`put` 对已存在地址返回 `Ok(false)` 且不重复存储，
//! stats 的去重计数来自后端自身的 put 逻辑。

use alloc::collections::BTreeSet;
use alloc::vec::Vec;
use core::cell::Cell;

use crate::hash::Hash;

/// 后端错误（描述性 `&'static str`；E2b 的服务后端映射到自己的错误分类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendError {
    NoSpace,
    Failure(&'static str),
}

impl BackendError {
    /// 构造后端错误（E2b 的外部后端实现入口；字段保持私有，构造经此唯一出口）。
    pub const fn new(reason: &'static str) -> Self {
        Self::Failure(reason)
    }
}

impl core::fmt::Display for BackendError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NoSpace => f.write_str("store capacity exceeded"),
            Self::Failure(reason) => f.write_str(reason),
        }
    }
}

impl core::error::Error for BackendError {}

/// 后端统计（去重证据来源：计数由后端的真实 put/get 逻辑维护）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackendStats {
    /// 当前存储的对象数。
    pub objects: u64,
    /// 当前存储的字节数。
    pub bytes: u64,
    /// `put` 尝试次数。
    pub puts: u64,
    /// 其中因地址已存在而**未**重复存储的次数（去重命中）。
    pub put_deduplicated: u64,
    /// `get` 调用次数。
    pub gets: u64,
}

/// Borrowed canonical snapshot of all live repository state passed to
/// [`StoreBackend::compact_snapshot`].
#[derive(Debug)]
pub struct CompactSnapshot<'a> {
    /// Reachable CAS objects `(kind, hash)`, sorted canonically by `(kind, hash)` and deduplicated.
    pub live_objects: &'a [(u8, Hash)],
    /// Live branches `(name, tip, is_current)`, sorted lexicographically by `name`.
    pub branches: &'a [(&'a str, crate::BranchTip, bool)],
    /// Current explicit path sync classification markers `(path, class)`, sorted by `path`.
    pub sync_markers: &'a [(&'a str, crate::SyncClass)],
    /// Latest canonical encoded policy bytes, if any policy has been persisted.
    pub policy: Option<&'a [u8]>,
    /// Latest canonical encoded staged Next-Boot Blueprint bytes (`ADR-T8`), if staged.
    pub blueprint: Option<&'a [u8]>,
    /// Latest canonical encoded online Lore CAS dynamic package table bytes, if any.
    pub dyn_packages: Option<&'a [u8]>,
}

/// 对象存储后端语义接口。
pub trait StoreBackend {
    /// 读取对象；不存在 → `Ok(None)`。
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError>;
    /// 存储对象：地址已存在 → `Ok(false)`（去重，不重复存储）；新写入 → `Ok(true)`。
    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError>;
    /// 地址是否存在。
    fn has(&self, address: &Hash) -> Result<bool, BackendError> {
        self.get(address).map(|object| object.is_some())
    }
    /// 存储统计。
    fn stats(&self) -> BackendStats;

    /// Publish one branch pointer after all objects it names are available.
    /// Volatile backends keep this index solely in Repo.
    fn publish_branch(
        &mut self,
        _name: &str,
        _tip: crate::BranchTip,
        _current: bool,
    ) -> Result<(), BackendError> {
        Ok(())
    }

    /// Persist deletion of a branch pointer.
    /// Volatile backends keep this index solely in Repo.
    fn delete_branch(&mut self, _name: &str) -> Result<(), BackendError> {
        Ok(())
    }

    /// Persist a path sync classification marker (`Sync` / `LocalOnly`).
    /// Volatile backends keep this map solely in Repo.
    fn put_sync_marker(&mut self, _path: &str, _class: crate::SyncClass) -> Result<(), BackendError> {
        Ok(())
    }

    /// Persist canonical encoded system policy & custom CAP templates.
    /// Volatile backends may keep the latest bytes in memory or ignore.
    fn put_policy(&mut self, _encoded: &[u8]) -> Result<(), BackendError> {
        Ok(())
    }

    /// Return the latest persisted canonical policy bytes replayed from storage, if any.
    fn persisted_policy(&self) -> Option<&[u8]> {
        None
    }

    /// Persist (non-empty `encoded`) or clear (empty `encoded`) the staged Next-Boot Blueprint (`ADR-T8`).
    fn put_blueprint(&mut self, _encoded: &[u8]) -> Result<(), BackendError> {
        Ok(())
    }

    /// Return the latest staged canonical Next-Boot Blueprint bytes replayed from storage, if any.
    fn persisted_blueprint(&self) -> Option<&[u8]> {
        None
    }

    /// Persist (non-empty `encoded`) or clear (empty `encoded`) the online dynamic package table.
    fn put_dyn_packages(&mut self, _encoded: &[u8]) -> Result<(), BackendError> {
        Ok(())
    }

    /// Return the latest persisted dynamic package table bytes replayed from storage, if any.
    fn persisted_dyn_packages(&self) -> Option<&[u8]> {
        None
    }

    /// Return the latest persisted package selection revision hashes, if tracked by the backend.
    fn persisted_package_revisions(&self) -> Option<&[Hash]> {
        None
    }

    /// Report current volume / arena usage statistics.
    fn volume_usage(&self) -> crate::VolumeUsage {
        let count = self.stats().objects as usize;
        crate::VolumeUsage {
            total_sectors: 0,
            arena_sectors: 0,
            used_sectors: 0,
            active_arena: 0,
            generation: 0,
            live_objects: count,
            total_objects: count,
        }
    }

    /// Re-query the backing storage medium's sector count and adopt any online expansion.
    /// Returns the current total sector count (`0` for non-sector backends).
    fn sync_capacity(&mut self) -> u64 {
        0
    }

    /// Sweep dead objects not in `snapshot.live_objects` and, on segment-backed
    /// volumes, atomically compact all live state into the alternate arena.
    ///
    /// Minimal wrapper backends inherit a no-op default returning `compacted = false`.
    fn compact_snapshot(
        &mut self,
        snapshot: &CompactSnapshot<'_>,
    ) -> Result<crate::GcStats, BackendError> {
        let stats = self.stats();
        Ok(crate::GcStats {
            live_objects: snapshot.live_objects.len(),
            reclaimed_objects: 0,
            live_bytes: stats.bytes,
            reclaimed_bytes: 0,
            sectors_before: 0,
            sectors_after: 0,
            compacted: false,
        })
    }
}

/// 内存后端（host 测试参考实现；线性扫描，POC 规模足够）。
#[derive(Debug, Default)]
pub struct MemBackend {
    objects: Vec<(Hash, Vec<u8>)>,
    policy: Option<Vec<u8>>,
    blueprint: Option<Vec<u8>>,
    dyn_packages: Option<Vec<u8>>,
    objects_count: u64,
    bytes: u64,
    puts: u64,
    put_deduplicated: u64,
    gets: Cell<u64>,
}

impl StoreBackend for MemBackend {
    fn get(&self, address: &Hash) -> Result<Option<Vec<u8>>, BackendError> {
        self.gets.set(self.gets.get() + 1);
        for (addr, data) in &self.objects {
            if addr == address {
                return Ok(Some(data.clone()));
            }
        }
        Ok(None)
    }

    fn put(&mut self, address: &Hash, data: &[u8]) -> Result<bool, BackendError> {
        self.puts += 1;
        for (addr, _) in &self.objects {
            if addr == address {
                // 去重：同地址只存一份，不重复写入。
                self.put_deduplicated += 1;
                return Ok(false);
            }
        }
        self.objects.push((*address, data.to_vec()));
        self.objects_count += 1;
        self.bytes += data.len() as u64;
        Ok(true)
    }

    fn stats(&self) -> BackendStats {
        BackendStats {
            objects: self.objects_count,
            bytes: self.bytes,
            puts: self.puts,
            put_deduplicated: self.put_deduplicated,
            gets: self.gets.get(),
        }
    }

    fn put_policy(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if self.policy.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.policy = Some(encoded.to_vec());
        Ok(())
    }

    fn persisted_policy(&self) -> Option<&[u8]> {
        self.policy.as_deref()
    }

    fn put_blueprint(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if encoded.is_empty() {
            self.blueprint = None;
            return Ok(());
        }
        if self.blueprint.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.blueprint = Some(encoded.to_vec());
        Ok(())
    }

    fn persisted_blueprint(&self) -> Option<&[u8]> {
        self.blueprint.as_deref()
    }

    fn put_dyn_packages(&mut self, encoded: &[u8]) -> Result<(), BackendError> {
        if encoded.is_empty() {
            self.dyn_packages = None;
            return Ok(());
        }
        if self.dyn_packages.as_deref() == Some(encoded) {
            return Ok(());
        }
        self.dyn_packages = Some(encoded.to_vec());
        Ok(())
    }

    fn persisted_dyn_packages(&self) -> Option<&[u8]> {
        self.dyn_packages.as_deref()
    }

    fn volume_usage(&self) -> crate::VolumeUsage {
        let count = self.objects.len();
        crate::VolumeUsage {
            total_sectors: 0,
            arena_sectors: 0,
            used_sectors: 0,
            active_arena: 0,
            generation: 0,
            live_objects: count,
            total_objects: count,
        }
    }

    fn compact_snapshot(
        &mut self,
        snapshot: &CompactSnapshot<'_>,
    ) -> Result<crate::GcStats, BackendError> {
        let mut live_set: BTreeSet<Hash> = BTreeSet::new();
        for &(_, hash) in snapshot.live_objects {
            live_set.insert(hash);
        }
        let before_count = self.objects.len();
        let before_bytes = self.bytes;
        self.objects.retain(|(addr, _)| live_set.contains(addr));
        let after_count = self.objects.len();
        let after_bytes: u64 = self.objects.iter().map(|(_, data)| data.len() as u64).sum();
        self.objects_count = after_count as u64;
        self.bytes = after_bytes;
        Ok(crate::GcStats {
            live_objects: after_count,
            reclaimed_objects: before_count.saturating_sub(after_count),
            live_bytes: after_bytes,
            reclaimed_bytes: before_bytes.saturating_sub(after_bytes),
            sectors_before: 0,
            sectors_after: 0,
            compacted: true,
        })
    }
}

impl MemBackend {
    pub fn new() -> Self {
        Self::default()
    }
}
