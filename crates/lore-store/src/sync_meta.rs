//! 应用级同步分类标记（Phase 2.3 D2）：区分需跨设备同步的持久状态（`Sync`）与纯本地缓存/草稿（`LocalOnly`）。
//!
//! 规则：
//! - 所有路径规范化为以 `/` 开头的绝对路径（去尾 `/`）；
//! - 最长前缀匹配（`rule == path || path.starts_with(rule + "/")`），无规则时默认 [`SyncClass::Sync`]；
//! - 子路径可显式覆盖父目录规则（例如 `/data/cache` 为 `LocalOnly`，`/data/cache/keep.txt` 可显式标记回 `Sync`）；
//! - 私有包 `/pkg` 及 `/pkg/@src/...` 底层安全数据永远排除在归档与跨节点同步之外（[`SyncMarkerMap::is_sync_excluded`]）。

use alloc::string::String;
use alloc::vec::Vec;

use crate::fs::check_path;
use crate::store::Error;

/// 路径级同步分类。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SyncClass {
    /// 纳入离线归档与跨节点增量同步（默认值）。
    Sync = 0,
    /// 仅保留在当前节点本地，不进入离线归档与跨节点同步。
    LocalOnly = 1,
}

impl SyncClass {
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Sync),
            1 => Some(Self::LocalOnly),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::LocalOnly => "local-only",
        }
    }

    pub fn parse_str(text: &str) -> Option<Self> {
        match text {
            "sync" => Some(Self::Sync),
            "local-only" => Some(Self::LocalOnly),
            _ => None,
        }
    }
}

/// 去除非根路径末尾的单个 `/`（仅用于查询归一化）。
fn trim_trailing_slash(path: &str) -> &str {
    if path.len() > 1 {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    }
}

/// 规范化并校验同步标记路径：必须为合法绝对路径、不含 NUL、长度不超过 `PATH_MAX`。
pub fn normalize_marker_path(path: &str) -> Result<String, Error> {
    if path.is_empty() || path.bytes().any(|b| b == 0) {
        return Err(Error::InvalidArg("invalid sync marker path"));
    }
    let trimmed = trim_trailing_slash(path);
    check_path(trimmed, true).map_err(|_| Error::InvalidArg("invalid sync marker path"))?;
    Ok(String::from(trimmed))
}

/// 判断路径是否属于 `/pkg` 私有包安全数据底层子树（永不纳入同步或归档）。
pub fn is_private_pkg_path(path: &str) -> bool {
    let norm = trim_trailing_slash(path);
    norm == "/pkg" || norm.starts_with("/pkg/")
}

fn rule_matches(rule: &str, path: &str) -> bool {
    if rule == "/" {
        return path.starts_with('/');
    }
    path == rule
        || (path.len() > rule.len()
            && path.starts_with(rule)
            && path.as_bytes()[rule.len()] == b'/')
}

/// 确定性有序的同步标记表（按路径字典序排列）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncMarkerMap {
    entries: Vec<(String, SyncClass)>,
}

impl SyncMarkerMap {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// 检查是否已存在完全一致的显式标记（避免无谓落盘）。
    pub fn exact_class(&self, normalized_path: &str) -> Option<SyncClass> {
        self.entries
            .binary_search_by(|(p, _)| p.as_str().cmp(normalized_path))
            .ok()
            .map(|idx| self.entries[idx].1)
    }

    /// 插入或更新已规范化路径的显式标记（保持路径严格递增排序）。
    pub(crate) fn set_normalized(&mut self, path: String, class: SyncClass) {
        match self
            .entries
            .binary_search_by(|(p, _)| p.as_str().cmp(path.as_str()))
        {
            Ok(idx) => self.entries[idx].1 = class,
            Err(idx) => self.entries.insert(idx, (path, class)),
        }
    }

    /// 校验并更新/插入同步标记。
    pub fn set(&mut self, path: &str, class: SyncClass) -> Result<(), Error> {
        let norm = normalize_marker_path(path)?;
        self.set_normalized(norm, class);
        Ok(())
    }

    /// 最长前缀匹配计算路径的生效同步分类，未命中任何规则时默认为 [`SyncClass::Sync`]。
    pub fn effective(&self, path: &str) -> SyncClass {
        let norm = trim_trailing_slash(path);
        let mut best_len = 0usize;
        let mut best_class = SyncClass::Sync;
        for (rule, class) in &self.entries {
            if rule_matches(rule, norm) && rule.len() >= best_len {
                best_len = rule.len();
                best_class = *class;
            }
        }
        best_class
    }

    /// 是否应从离线归档与跨节点同步中严格排除。
    /// `/pkg` 与 `/pkg/@src/...` 私有包底层路径恒定排除，无法被标记覆盖。
    pub fn is_sync_excluded(&self, path: &str) -> bool {
        is_private_pkg_path(path) || self.effective(path) == SyncClass::LocalOnly
    }

    /// 确定性返回所有显式同步标记。
    pub fn list(&self) -> &[(String, SyncClass)] {
        &self.entries
    }
}
