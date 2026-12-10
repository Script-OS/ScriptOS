//! 对象存储后端 trait + 内存参考实现。
//!
//! `StoreBackend` 负责对象存取与分支指针发布，由内存仓库及磁盘段日志实现。
//! 去重是后端的真实语义：`put` 对已存在地址返回 `Ok(false)` 且不重复存储，
//! stats 的去重计数来自后端自身的 put 逻辑。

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
}

/// 内存后端（host 测试参考实现；线性扫描，POC 规模足够）。
#[derive(Debug, Default)]
pub struct MemBackend {
    objects: Vec<(Hash, Vec<u8>)>,
    policy: Option<Vec<u8>>,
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
}

impl MemBackend {
    pub fn new() -> Self {
        Self::default()
    }
}
