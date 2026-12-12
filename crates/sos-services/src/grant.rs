//! `grant` —— 正交四元组身份主体（`Principal`）与作用域化 `GrantTable`（ADR-T5）。
//!
//! 核心不变量：
//! 1. **正交四元组主体**：`Principal = (UserId, WorkspaceId, PackageInstanceId, ProcessId)`，
//!    包实例上下文（`pkg_id != 0`）绝不自动获取用户的环境性全局权力；
//! 2. **作用域化与有界委托深度**：每条 [`ScopedGrant`] 同时绑定 `rights`、`scope`
//!    （[`GrantScope::Any`] / [`GrantScope::PathPrefix`] / [`GrantScope::ServiceTag`]）、
//!    单调时钟截止期 `deadline` 与最大可转授深度 `max_depth`（`0..=GRANT_MAX_DEPTH`）；
//! 3. **严格单调收窄（Monotonic Narrowing）**：子进程继承仅在父 `max_depth > 0` 时发生且深度自动减 1；
//!    进程间显式转授（`delegate_narrowed`）强制校验 `rights ⊆ parent`、`scope ⊆ parent`（按路径段边界）、
//!    `deadline <= parent` 且 `depth < parent`；
//! 4. **22 字节无损前缀采样定理**：由于 `GRANT_PREFIX_MAX == 20`，任意长规范化 VFS 路径经
//!    [`encode_clean_path_sample`] 编码为 `<= 21` 字节样本后，与全部 `<= 20` 字节路径前缀的段边界包含判定结果
//!    同原路径 **100% 数学等价**，单条 32B IPC 消息即可完成零共享内存竞态的 PEP 鉴权。

use crate::cap_policy::ALL_USER_CAP_MASK;
use shared::Error;

/// 作用域化授权表容量（96 槽 × ~36B ≈ 3.4 KiB 静态 `.bss`，零堆分配）。
pub const GRANT_TABLE_CAP: usize = 96;
/// 规范化路径前缀最大字节数（精确装入 32B IPC 消息 `[12..32]`）。
pub const GRANT_PREFIX_MAX: usize = 20;
/// 单条 32B `CMD_CAP_QUERY_SCOPED` 消息可携带的路径样本字节上限（`[10..32]`）。
pub const GRANT_SAMPLE_MAX: usize = 22;
/// 默认最大委托深度（支持顶层会话 + 3 层嵌套子 Shell + 叶子工具，或显式 `0..=4` 深度收窄）。
pub const GRANT_MAX_DEPTH: u8 = 4;

/// 16 位目标 PID 哨兵：解析为调用者所属父 `ShellSession` 的 PID。
pub const TARGET_CALLER_SHELL_U16: u16 = 0xFFFE;
/// 16 位目标 PID 哨兵：用户级默认掩码（同 `CAP_TARGET_USER`）。
pub const TARGET_USER_U16: u16 = 0xFFFF;

/// `CMD_CAP_GRANT_SCOPED` 标志：强制从授权方自身持有的有效授权按单调收窄规则转授（严禁越权扩权）。
pub const GRANT_FLAG_DELEGATE: u8 = 0x80;
/// `CMD_CAP_REVOKE_SCOPED` 标志：仅撤销作用域完全相等的条目（未置位时 `Any` 或父前缀一并撤销落入其内的子前缀授权）。
pub const REVOKE_FLAG_EXACT_SCOPE: u8 = 0x80;

/// `CMD_CAP_LIST_GRANTS` 子操作码。
pub const LIST_GRANTS_OP_PRINCIPAL: u8 = 0;
pub const LIST_GRANTS_OP_ENTRY: u8 = 1;

/// 正交四元组身份主体（ADR-T5）：`(UserId, WorkspaceId, PackageInstanceId, ProcessId)`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Principal {
    pub user_id: u32,
    pub ws_id: u16,
    pub pkg_id: u16,
    pub pid: u16,
}

impl Principal {
    pub const fn new(user_id: u32, ws_id: u16, pkg_id: u16, pid: u16) -> Self {
        Self {
            user_id,
            ws_id,
            pkg_id,
            pid,
        }
    }

    #[inline]
    pub const fn is_package_context(&self) -> bool {
        self.pkg_id != 0
    }
}

/// 授权作用域类别标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GrantScopeKind {
    Any = 0,
    PathPrefix = 1,
    ServiceTag = 2,
}

impl GrantScopeKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Any),
            1 => Some(Self::PathPrefix),
            2 => Some(Self::ServiceTag),
            _ => None,
        }
    }
}

/// 授权资源作用域（全局 / 规范化 VFS 路径段前缀 / 4 字节系统服务标签）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantScope {
    Any,
    PathPrefix {
        len: u8,
        bytes: [u8; GRANT_PREFIX_MAX],
    },
    ServiceTag([u8; 4]),
}

impl GrantScope {
    pub fn path_prefix(raw: &[u8]) -> Result<Self, Error> {
        let (bytes, len) = normalize_path_prefix(raw)?;
        Ok(Self::PathPrefix { len, bytes })
    }

    pub const fn kind(&self) -> GrantScopeKind {
        match self {
            Self::Any => GrantScopeKind::Any,
            Self::PathPrefix { .. } => GrantScopeKind::PathPrefix,
            Self::ServiceTag(_) => GrantScopeKind::ServiceTag,
        }
    }

    pub fn prefix_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::PathPrefix { len, bytes } => Some(&bytes[..(*len as usize).min(GRANT_PREFIX_MAX)]),
            _ => None,
        }
    }

    /// 判断本授权作用域是否覆盖（包含）目标子作用域 `child`（用于 PEP 匹配与单调收窄转授校验）。
    pub fn contains_scope(&self, child: &Self) -> bool {
        match (self, child) {
            (Self::Any, _) => true,
            (Self::PathPrefix { .. }, Self::PathPrefix { .. }) => {
                let p = self.prefix_bytes().unwrap_or(b"");
                let c = child.prefix_bytes().unwrap_or(b"");
                path_within_prefix(p, c)
            }
            (Self::ServiceTag(a), Self::ServiceTag(b)) => a == b,
            _ => false,
        }
    }

    /// 判断本授权作用域是否覆盖目标路径样本 `sample_path`（样本可长达 `GRANT_SAMPLE_MAX = 22` 字节）。
    pub fn allows_path(&self, sample_path: &[u8]) -> bool {
        match self {
            Self::Any => is_clean_norm_path(sample_path),
            Self::PathPrefix { len, bytes } => {
                path_within_prefix(&bytes[..(*len as usize).min(GRANT_PREFIX_MAX)], sample_path)
            }
            Self::ServiceTag(_) => false,
        }
    }

    /// 判断本授权作用域是否覆盖目标 4 字节服务标签。
    pub fn allows_service(&self, tag: [u8; 4]) -> bool {
        match self {
            Self::Any => true,
            Self::ServiceTag(t) => *t == tag,
            Self::PathPrefix { .. } => false,
        }
    }

    pub fn write_wire20(&self, out: &mut [u8; GRANT_PREFIX_MAX]) -> (u8, u8) {
        *out = [0u8; GRANT_PREFIX_MAX];
        match self {
            Self::Any => (GrantScopeKind::Any as u8, 0),
            Self::PathPrefix { len, bytes } => {
                let n = (*len as usize).min(GRANT_PREFIX_MAX);
                out[..n].copy_from_slice(&bytes[..n]);
                (GrantScopeKind::PathPrefix as u8, n as u8)
            }
            Self::ServiceTag(tag) => {
                out[..4].copy_from_slice(tag);
                (GrantScopeKind::ServiceTag as u8, 4)
            }
        }
    }

    pub fn from_wire(kind_u8: u8, raw: &[u8]) -> Result<Self, Error> {
        match GrantScopeKind::from_u8(kind_u8).ok_or(Error::InvalidArg)? {
            GrantScopeKind::Any => {
                if !raw.is_empty() {
                    return Err(Error::InvalidArg);
                }
                Ok(Self::Any)
            }
            GrantScopeKind::PathPrefix => Self::path_prefix(raw),
            GrantScopeKind::ServiceTag => {
                if raw.len() != 4 || raw.contains(&0) {
                    return Err(Error::InvalidArg);
                }
                Ok(Self::ServiceTag([raw[0], raw[1], raw[2], raw[3]]))
            }
        }
    }
}

/// 校验路径是否为无 `.`、`..`、`//`、NUL 或多余尾随 `/` 的规范化绝对路径。
pub fn is_clean_norm_path(path: &[u8]) -> bool {
    if path.is_empty() || path[0] != b'/' || path.contains(&0) {
        return false;
    }
    if path == b"/" {
        return true;
    }
    if path.ends_with(b"/") {
        return false;
    }
    for seg in path[1..].split(|&b| b == b'/') {
        if seg.is_empty() || seg == b"." || seg == b".." {
            return false;
        }
    }
    true
}

/// 规范化路径前缀（裁剪非根尾随 `/`，拒绝相对路径、`..`、`.`、`//` 及超长前缀）。
pub fn normalize_path_prefix(raw: &[u8]) -> Result<([u8; GRANT_PREFIX_MAX], u8), Error> {
    let trimmed = if raw.len() > 1 && raw.ends_with(b"/") {
        &raw[..raw.len() - 1]
    } else {
        raw
    };
    if trimmed.len() > GRANT_PREFIX_MAX || !is_clean_norm_path(trimmed) {
        return Err(Error::InvalidArg);
    }
    let mut out = [0u8; GRANT_PREFIX_MAX];
    out[..trimmed.len()].copy_from_slice(trimmed);
    Ok((out, trimmed.len() as u8))
}

/// 按路径段边界判定 `path` 是否位于规范化前缀 `prefix` 之内：
/// - `"/data/app"` 覆盖 `"/data/app"` 与 `"/data/app/log.txt"`；
/// - `"/data/app"` **绝不**覆盖 `"/data/app2"` 或 `"/data"`。
pub fn path_within_prefix(prefix: &[u8], path: &[u8]) -> bool {
    if !is_clean_norm_path(prefix) || !is_clean_norm_path(path) {
        return false;
    }
    if prefix == b"/" {
        return true;
    }
    if path.len() < prefix.len() || &path[..prefix.len()] != prefix {
        return false;
    }
    path.len() == prefix.len() || path[prefix.len()] == b'/'
}

/// 将任意长度的 VFS 路径编码为至多 `22` 字节的无损鉴权样本：
/// - 若输入路径不满足规范化条件（含 `..`、`.`、`//` 或非 `/` 开头），回退为 `b"/"`（仅全根授权可通过）；
/// - 若输入路径合法且长度 `> 20`，构造 `21..=22` 字节无截断伪影的规范化样本，与所有 `<= 20` 字节前缀的
///   [`path_within_prefix`] 判定结果严格等价。
pub fn encode_clean_path_sample(raw_path: &[u8], out: &mut [u8; GRANT_SAMPLE_MAX]) -> u8 {
    *out = [0u8; GRANT_SAMPLE_MAX];
    let trimmed = if raw_path.len() > 1 && raw_path.ends_with(b"/") {
        &raw_path[..raw_path.len() - 1]
    } else {
        raw_path
    };
    if !is_clean_norm_path(trimmed) {
        out[0] = b'/';
        return 1;
    }
    if trimmed.len() <= GRANT_PREFIX_MAX {
        out[..trimmed.len()].copy_from_slice(trimmed);
        return trimmed.len() as u8;
    }
    out[..GRANT_PREFIX_MAX].copy_from_slice(&trimmed[..GRANT_PREFIX_MAX]);
    if trimmed[GRANT_PREFIX_MAX] == b'/' {
        out[GRANT_PREFIX_MAX] = b'/';
        out[GRANT_PREFIX_MAX + 1] = b'_';
        (GRANT_PREFIX_MAX + 2) as u8
    } else {
        out[GRANT_PREFIX_MAX] = b'_';
        (GRANT_PREFIX_MAX + 1) as u8
    }
}

/// 单条作用域化运行时能力授权记录。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedGrant {
    pub pid: u16,
    pub max_depth: u8,
    pub rights: u32,
    pub deadline: u64,
    pub scope: GrantScope,
}

impl ScopedGrant {
    pub const EMPTY: Self = Self {
        pid: 0,
        max_depth: 0,
        rights: 0,
        deadline: 0,
        scope: GrantScope::Any,
    };

    #[inline]
    pub const fn is_active(&self) -> bool {
        self.rights != 0 && self.pid != 0
    }
}

/// 授权查询请求作用域（路径查询可携带最长 22 字节无损样本）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryScope {
    Any,
    PathSample {
        len: u8,
        bytes: [u8; GRANT_SAMPLE_MAX],
    },
    ServiceTag([u8; 4]),
}

impl QueryScope {
    pub fn path_from_raw(raw_path: &[u8]) -> Self {
        let mut bytes = [0u8; GRANT_SAMPLE_MAX];
        let len = encode_clean_path_sample(raw_path, &mut bytes);
        Self::PathSample { len, bytes }
    }

    pub fn matched_by(&self, grant_scope: &GrantScope) -> bool {
        match self {
            Self::Any => matches!(grant_scope, GrantScope::Any),
            Self::PathSample { len, bytes } => {
                grant_scope.allows_path(&bytes[..(*len as usize).min(GRANT_SAMPLE_MAX)])
            }
            Self::ServiceTag(tag) => grant_scope.allows_service(*tag),
        }
    }
}

/// 零堆分配固定槽作用域化 `GrantTable`（完全独立于 Lore 快照树，免疫文件快照回滚）。
pub struct GrantTable {
    slots: [ScopedGrant; GRANT_TABLE_CAP],
}

impl GrantTable {
    pub const fn new() -> Self {
        Self {
            slots: [ScopedGrant::EMPTY; GRANT_TABLE_CAP],
        }
    }

    pub fn free_slots(&self) -> usize {
        self.slots.iter().filter(|g| !g.is_active()).count()
    }

    /// 清理指定 `pid` 已过期的授权槽。
    pub fn sweep_expired_for(&mut self, pid: u16, now: u64) {
        for g in &mut self.slots {
            if g.is_active() && g.pid == pid && g.deadline <= now {
                *g = ScopedGrant::EMPTY;
            }
        }
    }

    /// 写入或合并同 `(pid, scope)` 的授权记录（自动限制 `max_depth <= GRANT_MAX_DEPTH`）。
    pub fn grant(&mut self, mut entry: ScopedGrant) -> bool {
        if entry.pid == 0 || entry.rights == 0 {
            return false;
        }
        entry.max_depth = entry.max_depth.min(GRANT_MAX_DEPTH);
        for g in &mut self.slots {
            if g.is_active()
                && g.pid == entry.pid
                && g.scope == entry.scope
                && (g.rights == entry.rights
                    || (g.deadline == entry.deadline && g.max_depth == entry.max_depth))
            {
                if g.rights == entry.rights {
                    g.deadline = entry.deadline;
                    g.max_depth = entry.max_depth;
                } else {
                    g.rights |= entry.rights;
                }
                return true;
            }
        }
        for g in &mut self.slots {
            if !g.is_active() {
                *g = entry;
                return true;
            }
        }
        false
    }

    /// 查询 `(pid, req_rights, req_scope)`：
    /// - `base_unscoped_caps` 代表进程快照中的永久基础权限（`deadline == 0`）；
    /// - 成功返回 `(Error::Success, deadline, max_depth)`；
    /// - 命中同作用域已过期槽且无其他有效覆盖槽时清理该槽并返回 `(Error::CapExpired, expired_at, 0)`；
    /// - 未授权返回 `(Error::CapDenied, 0, 0)`。
    pub fn query(
        &mut self,
        pid: u16,
        base_unscoped_caps: u32,
        req_rights: u32,
        req_scope: &QueryScope,
        now: u64,
    ) -> (Error, u64, u8) {
        if req_rights == 0 {
            return (Error::InvalidArg, 0, 0);
        }
        let mut remaining = req_rights & !base_unscoped_caps;
        if remaining == 0 {
            return (Error::Success, 0, GRANT_MAX_DEPTH);
        }
        let mut min_deadline = u64::MAX;
        let mut min_depth = GRANT_MAX_DEPTH;
        let mut saw_expired_at = 0u64;

        for g in &mut self.slots {
            if !g.is_active() || g.pid != pid || (g.rights & remaining) == 0 {
                continue;
            }
            if !req_scope.matched_by(&g.scope) {
                continue;
            }
            if g.deadline > now {
                remaining &= !g.rights;
                if g.deadline < min_deadline {
                    min_deadline = g.deadline;
                }
                if g.max_depth < min_depth {
                    min_depth = g.max_depth;
                }
                if remaining == 0 {
                    return (Error::Success, min_deadline, min_depth);
                }
            } else {
                saw_expired_at = g.deadline;
                *g = ScopedGrant::EMPTY;
            }
        }

        if saw_expired_at != 0 {
            (Error::CapExpired, saw_expired_at, 0)
        } else {
            (Error::CapDenied, 0, 0)
        }
    }

    /// 按显式路径前缀根（如 `ADR-T2` 外部卷 `/mnt`）查询授权：
    /// 不接受 `base_unscoped_caps` 与 `GrantScope::Any` 环境性通配授权，
    /// 仅匹配作用域本身位于 `required_root` 之内且覆盖目标路径样本的显式 `GrantScope::PathPrefix`。
    pub fn query_explicit_path(
        &mut self,
        pid: u16,
        req_rights: u32,
        req_scope: &QueryScope,
        required_root: &[u8],
        now: u64,
    ) -> (Error, u64, u8) {
        if req_rights == 0 {
            return (Error::InvalidArg, 0, 0);
        }
        let mut remaining = req_rights;
        let mut min_deadline = u64::MAX;
        let mut min_depth = GRANT_MAX_DEPTH;
        let mut saw_expired_at = 0u64;

        for g in &mut self.slots {
            if !g.is_active() || g.pid != pid || (g.rights & remaining) == 0 {
                continue;
            }
            let Some(pfx) = g.scope.prefix_bytes() else {
                continue;
            };
            if !path_within_prefix(required_root, pfx) || !req_scope.matched_by(&g.scope) {
                continue;
            }
            if g.deadline > now {
                remaining &= !g.rights;
                if g.deadline < min_deadline {
                    min_deadline = g.deadline;
                }
                if g.max_depth < min_depth {
                    min_depth = g.max_depth;
                }
                if remaining == 0 {
                    return (Error::Success, min_deadline, min_depth);
                }
            } else {
                saw_expired_at = g.deadline;
                *g = ScopedGrant::EMPTY;
            }
        }

        if saw_expired_at != 0 {
            (Error::CapExpired, saw_expired_at, 0)
        } else {
            (Error::CapDenied, 0, 0)
        }
    }

    /// 按权限掩码与作用域撤销 `pid` 的授权：
    /// - `exact_scope == true`：仅从 `g.scope == scope` 的条目剥离 `rights_mask`；
    /// - `exact_scope == false`：从所有被 `scope` 覆盖（`scope.contains_scope(&g.scope)`）的条目剥离 `rights_mask`。
    pub fn revoke(
        &mut self,
        pid: u16,
        rights_mask: u32,
        scope: &GrantScope,
        exact_scope: bool,
    ) -> usize {
        if pid == 0 || rights_mask == 0 {
            return 0;
        }
        let mut touched = 0usize;
        for g in &mut self.slots {
            if !g.is_active() || g.pid != pid || (g.rights & rights_mask) == 0 {
                continue;
            }
            let scope_match = if exact_scope {
                g.scope == *scope
            } else {
                scope.contains_scope(&g.scope)
            };
            if scope_match {
                g.rights &= !rights_mask;
                if g.rights == 0 {
                    *g = ScopedGrant::EMPTY;
                }
                touched += 1;
            }
        }
        touched
    }

    /// 进程退出/崩溃时彻底清空其名下全部授权槽。
    pub fn clear_pid(&mut self, pid: u16) -> usize {
        self.revoke(pid, u32::MAX, &GrantScope::Any, false)
    }

    /// 统计父进程可向子进程继承的活跃授权条数（`max_depth > 0` 且在 `allowed_mask` 内）。
    pub fn inheritable_count(&mut self, parent_pid: u16, allowed_mask: u32, now: u64) -> usize {
        self.sweep_expired_for(parent_pid, now);
        self.slots
            .iter()
            .filter(|g| {
                g.is_active()
                    && g.pid == parent_pid
                    && g.max_depth > 0
                    && (g.rights & allowed_mask) != 0
            })
            .count()
    }

    /// 将父进程所有 `max_depth > 0` 的活跃授权按 `child_depth = max_depth - 1` 复制给新派生子进程。
    pub fn inherit_to_child(
        &mut self,
        parent_pid: u16,
        child_pid: u16,
        allowed_mask: u32,
        now: u64,
    ) -> Result<usize, Error> {
        let needed = self.inheritable_count(parent_pid, allowed_mask, now);
        if needed == 0 {
            return Ok(0);
        }
        if self.free_slots() < needed {
            return Err(Error::NoFreeSlot);
        }
        let mut pending = [ScopedGrant::EMPTY; GRANT_TABLE_CAP];
        let mut n = 0usize;
        for g in &self.slots {
            if g.is_active()
                && g.pid == parent_pid
                && g.max_depth > 0
                && (g.rights & allowed_mask) != 0
            {
                pending[n] = ScopedGrant {
                    pid: child_pid,
                    max_depth: g.max_depth - 1,
                    rights: g.rights & allowed_mask,
                    deadline: g.deadline,
                    scope: g.scope,
                };
                n += 1;
            }
        }
        for item in &pending[..n] {
            if !self.grant(*item) {
                return Err(Error::NoFreeSlot);
            }
        }
        Ok(n)
    }

    /// 严格单调收窄转授（`ADR-T5`）：
    /// 授权方 `grantor_pid` 必须持有一条单源有效授权（基础快照 `grantor_base_caps` 或 `GrantTable` 活跃条目 `P`）同时满足：
    /// 1. `(req.rights & P.rights) == req.rights`；
    /// 2. `P.scope.contains_scope(&req.scope)`；
    /// 3. `req.deadline > now && req.deadline <= P.deadline`；
    /// 4. `P.max_depth > 0 && req.max_depth < P.max_depth`。
    pub fn delegate_narrowed(
        &mut self,
        grantor_pid: u16,
        grantor_base_caps: u32,
        mut req: ScopedGrant,
        now: u64,
    ) -> Result<(), Error> {
        if req.pid == 0
            || req.rights == 0
            || (req.rights & !ALL_USER_CAP_MASK) != 0
            || req.deadline <= now
        {
            return Err(Error::InvalidArg);
        }
        self.sweep_expired_for(grantor_pid, now);

        let covered_by_base = (grantor_base_caps & req.rights) == req.rights
            && req.max_depth < GRANT_MAX_DEPTH;

        let covered_by_grant = self.slots.iter().any(|p| {
            p.is_active()
                && p.pid == grantor_pid
                && p.deadline > now
                && p.max_depth > 0
                && req.max_depth < p.max_depth
                && (p.rights & req.rights) == req.rights
                && req.deadline <= p.deadline
                && p.scope.contains_scope(&req.scope)
        });

        if !covered_by_base && !covered_by_grant {
            return Err(Error::CapDenied);
        }
        req.max_depth = req.max_depth.min(GRANT_MAX_DEPTH - 1);
        if self.grant(req) {
            Ok(())
        } else {
            Err(Error::NoFreeSlot)
        }
    }

    /// 查询 `grantor_pid` 对目标 `(req_rights, req_deadline, req_scope)` 可单调派生出的最大子深度（`< parent.max_depth`）。
    /// 若不存在任何单源基础权限或活跃授权同时覆盖该权限位、作用域与截止时间（或持有深度已归零），返回 `None`。
    pub fn max_delegable_depth(
        &mut self,
        grantor_pid: u16,
        grantor_base_caps: u32,
        req_rights: u32,
        req_deadline: u64,
        req_scope: &GrantScope,
        now: u64,
    ) -> Option<u8> {
        if req_rights == 0 || (req_rights & !ALL_USER_CAP_MASK) != 0 || req_deadline <= now {
            return None;
        }
        self.sweep_expired_for(grantor_pid, now);
        if (grantor_base_caps & req_rights) == req_rights {
            return Some(GRANT_MAX_DEPTH - 1);
        }
        self.slots
            .iter()
            .filter(|p| {
                p.is_active()
                    && p.pid == grantor_pid
                    && p.deadline > now
                    && p.max_depth > 0
                    && (p.rights & req_rights) == req_rights
                    && req_deadline <= p.deadline
                    && p.scope.contains_scope(req_scope)
            })
            .map(|p| p.max_depth - 1)
            .max()
    }

    /// 统计指定 `pid` 当前未过期的活跃 `ScopedGrant` 条数。
    pub fn active_count_for(&mut self, pid: u16, now: u64) -> usize {
        self.sweep_expired_for(pid, now);
        self.slots
            .iter()
            .filter(|g| g.is_active() && g.pid == pid)
            .count()
    }

    /// 读取指定 `pid` 的第 `nth` 条活跃 `ScopedGrant`（供 `/bin/caps grants` 分页观测）。
    pub fn nth_active_for(&mut self, pid: u16, nth: usize, now: u64) -> Option<ScopedGrant> {
        self.sweep_expired_for(pid, now);
        self.slots
            .iter()
            .filter(|g| g.is_active() && g.pid == pid)
            .nth(nth)
            .copied()
    }
}

// ---------------------------------------------------------------------------
// 32B IPC 紧凑线协议编解码器（`CMD_CAP_*_SCOPED` / `CMD_CAP_LIST_GRANTS`）
// ---------------------------------------------------------------------------

use crate::cap_protocol::{
    CMD_CAP_GRANT_SCOPED, CMD_CAP_LIST_GRANTS, CMD_CAP_QUERY_SCOPED, CMD_CAP_REVOKE_SCOPED,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedQueryReply {
    pub principal: Principal,
    pub deadline: u64,
    pub max_depth: u8,
    /// 当前运行包实例在 `boot_catalog` 中的 `slot + 1`（`0` 表示非包普通进程）。
    pub pkg_slot_plus_1: u8,
    /// 当前运行包实例所属 `realm`（`1..=15`，非包进程为 `0`）。
    pub pkg_realm: u8,
}

pub fn encode_scoped_query_req(
    payload: &mut [u8; 32],
    target_pid: u16,
    rights: u32,
    scope: &QueryScope,
) {
    *payload = [0u8; 32];
    payload[0] = CMD_CAP_QUERY_SCOPED;
    match scope {
        QueryScope::Any => {
            payload[1] = GrantScopeKind::Any as u8;
            payload[2] = 0;
        }
        QueryScope::PathSample { len, bytes } => {
            let n = (*len as usize).min(GRANT_SAMPLE_MAX);
            payload[1] = GrantScopeKind::PathPrefix as u8;
            payload[2] = n as u8;
            payload[10..10 + n].copy_from_slice(&bytes[..n]);
        }
        QueryScope::ServiceTag(tag) => {
            payload[1] = GrantScopeKind::ServiceTag as u8;
            payload[2] = 4;
            payload[10..14].copy_from_slice(tag);
        }
    }
    payload[4..8].copy_from_slice(&rights.to_le_bytes());
    payload[8..10].copy_from_slice(&target_pid.to_le_bytes());
}

pub fn decode_scoped_query_req(payload: &[u8; 32]) -> Result<(u16, u32, QueryScope), Error> {
    if payload[0] != CMD_CAP_QUERY_SCOPED {
        return Err(Error::InvalidArg);
    }
    let kind = GrantScopeKind::from_u8(payload[1]).ok_or(Error::InvalidArg)?;
    let len = payload[2] as usize;
    let rights = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let target_pid = u16::from_le_bytes([payload[8], payload[9]]);
    let scope = match kind {
        GrantScopeKind::Any => {
            if len != 0 {
                return Err(Error::InvalidArg);
            }
            QueryScope::Any
        }
        GrantScopeKind::PathPrefix => {
            if len == 0 || len > GRANT_SAMPLE_MAX {
                return Err(Error::InvalidArg);
            }
            let mut bytes = [0u8; GRANT_SAMPLE_MAX];
            let norm_len = encode_clean_path_sample(&payload[10..10 + len], &mut bytes);
            QueryScope::PathSample {
                len: norm_len,
                bytes,
            }
        }
        GrantScopeKind::ServiceTag => {
            if len != 4 || payload[10..14].contains(&0) {
                return Err(Error::InvalidArg);
            }
            QueryScope::ServiceTag([payload[10], payload[11], payload[12], payload[13]])
        }
    };
    Ok((target_pid, rights, scope))
}

pub fn encode_scoped_query_reply(
    payload: &mut [u8; 32],
    err: Error,
    principal: Principal,
    deadline: u64,
    max_depth: u8,
) {
    encode_scoped_query_reply_pkg(payload, err, principal, deadline, max_depth, 0, 0);
}

pub fn encode_scoped_query_reply_pkg(
    payload: &mut [u8; 32],
    err: Error,
    principal: Principal,
    deadline: u64,
    max_depth: u8,
    pkg_slot_plus_1: u8,
    pkg_realm: u8,
) {
    *payload = [0u8; 32];
    payload[0] = CMD_CAP_QUERY_SCOPED;
    payload[1] = max_depth;
    payload[2..4].copy_from_slice(&principal.ws_id.to_le_bytes());
    payload[4..8].copy_from_slice(&(err as u32).to_le_bytes());
    payload[8..16].copy_from_slice(&deadline.to_le_bytes());
    payload[16..20].copy_from_slice(&u32::from(principal.pkg_id).to_le_bytes());
    payload[20..24].copy_from_slice(&principal.user_id.to_le_bytes());
    payload[24..26].copy_from_slice(&principal.pid.to_le_bytes());
    payload[26] = pkg_slot_plus_1;
    payload[27] = pkg_realm;
}

pub fn decode_scoped_query_reply(payload: &[u8; 32]) -> Result<ScopedQueryReply, Error> {
    if payload[0] != CMD_CAP_QUERY_SCOPED {
        return Err(Error::InvalidArg);
    }
    let code = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let err = shared::error_from_code(code);
    if err != Error::Success {
        return Err(err);
    }
    Ok(ScopedQueryReply {
        max_depth: payload[1],
        deadline: u64::from_le_bytes([
            payload[8],
            payload[9],
            payload[10],
            payload[11],
            payload[12],
            payload[13],
            payload[14],
            payload[15],
        ]),
        principal: Principal {
            ws_id: u16::from_le_bytes([payload[2], payload[3]]),
            pkg_id: u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]])
                .min(u16::MAX as u32) as u16,
            user_id: u32::from_le_bytes([payload[20], payload[21], payload[22], payload[23]]),
            pid: u16::from_le_bytes([payload[24], payload[25]]),
        },
        pkg_slot_plus_1: payload[26],
        pkg_realm: payload[27],
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedGrantReq {
    pub target_pid: u16,
    pub rights: u32,
    pub ttl_ms: u32,
    pub max_depth: u8,
    pub delegate: bool,
    pub scope: GrantScope,
}

pub fn encode_scoped_grant_req(payload: &mut [u8; 32], req: &ScopedGrantReq) {
    *payload = [0u8; 32];
    let mut scope_buf = [0u8; GRANT_PREFIX_MAX];
    let (kind_u8, scope_len) = req.scope.write_wire20(&mut scope_buf);
    payload[0] = CMD_CAP_GRANT_SCOPED;
    payload[1] = kind_u8;
    payload[2] = scope_len;
    payload[3] = (req.max_depth & 0x0F) | if req.delegate { GRANT_FLAG_DELEGATE } else { 0 };
    payload[4..6].copy_from_slice(&req.target_pid.to_le_bytes());
    payload[6..8].copy_from_slice(&(req.rights as u16).to_le_bytes());
    payload[8..12].copy_from_slice(&req.ttl_ms.to_le_bytes());
    payload[12..32].copy_from_slice(&scope_buf);
}

pub fn decode_scoped_grant_req(payload: &[u8; 32]) -> Result<ScopedGrantReq, Error> {
    if payload[0] != CMD_CAP_GRANT_SCOPED {
        return Err(Error::InvalidArg);
    }
    let scope_len = payload[2] as usize;
    if scope_len > GRANT_PREFIX_MAX {
        return Err(Error::InvalidArg);
    }
    let max_depth = payload[3] & 0x0F;
    if max_depth > GRANT_MAX_DEPTH {
        return Err(Error::InvalidArg);
    }
    let delegate = (payload[3] & GRANT_FLAG_DELEGATE) != 0;
    let target_pid = u16::from_le_bytes([payload[4], payload[5]]);
    let rights = u32::from(u16::from_le_bytes([payload[6], payload[7]]));
    let ttl_ms = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
    let scope = GrantScope::from_wire(payload[1], &payload[12..12 + scope_len])?;
    Ok(ScopedGrantReq {
        target_pid,
        rights,
        ttl_ms,
        max_depth,
        delegate,
        scope,
    })
}

pub fn encode_scoped_revoke_req(
    payload: &mut [u8; 32],
    target_pid: u16,
    rights: u32,
    scope: &GrantScope,
    exact_scope: bool,
) {
    *payload = [0u8; 32];
    let mut scope_buf = [0u8; GRANT_PREFIX_MAX];
    let (kind_u8, scope_len) = scope.write_wire20(&mut scope_buf);
    payload[0] = CMD_CAP_REVOKE_SCOPED;
    payload[1] = kind_u8;
    payload[2] = scope_len;
    payload[3] = if exact_scope { REVOKE_FLAG_EXACT_SCOPE } else { 0 };
    payload[4..6].copy_from_slice(&target_pid.to_le_bytes());
    payload[6..8].copy_from_slice(&(rights as u16).to_le_bytes());
    payload[12..32].copy_from_slice(&scope_buf);
}

pub fn decode_scoped_revoke_req(
    payload: &[u8; 32],
) -> Result<(u16, u32, GrantScope, bool), Error> {
    if payload[0] != CMD_CAP_REVOKE_SCOPED {
        return Err(Error::InvalidArg);
    }
    let scope_len = payload[2] as usize;
    if scope_len > GRANT_PREFIX_MAX {
        return Err(Error::InvalidArg);
    }
    let exact_scope = (payload[3] & REVOKE_FLAG_EXACT_SCOPE) != 0;
    let target_pid = u16::from_le_bytes([payload[4], payload[5]]);
    let rights = u32::from(u16::from_le_bytes([payload[6], payload[7]]));
    let scope = GrantScope::from_wire(payload[1], &payload[12..12 + scope_len])?;
    Ok((target_pid, rights, scope, exact_scope))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListedGrantInfo {
    pub rights: u32,
    pub max_depth: u8,
    pub rem_ttl_ms: u32,
    pub scope: GrantScope,
}

pub fn encode_list_principal_reply(
    payload: &mut [u8; 32],
    status: Error,
    principal: Principal,
    base_caps: u32,
    grant_count: u8,
) {
    *payload = [0u8; 32];
    payload[0] = CMD_CAP_LIST_GRANTS;
    payload[1] = LIST_GRANTS_OP_PRINCIPAL;
    payload[2] = grant_count;
    payload[3] = status as u8;
    if status == Error::Success {
        payload[4..8].copy_from_slice(&principal.user_id.to_le_bytes());
        payload[8..10].copy_from_slice(&principal.ws_id.to_le_bytes());
        payload[10..12].copy_from_slice(&principal.pkg_id.to_le_bytes());
        payload[12..14].copy_from_slice(&principal.pid.to_le_bytes());
        payload[16..20].copy_from_slice(&base_caps.to_le_bytes());
    }
}

pub fn decode_list_principal_reply(payload: &[u8; 32]) -> Result<(Principal, u32, u8), Error> {
    if payload[0] != CMD_CAP_LIST_GRANTS || payload[1] != LIST_GRANTS_OP_PRINCIPAL {
        return Err(Error::InvalidArg);
    }
    let code = payload[3] as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let status = shared::error_from_code(code);
    if status != Error::Success {
        return Err(status);
    }
    let principal = Principal {
        user_id: u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]),
        ws_id: u16::from_le_bytes([payload[8], payload[9]]),
        pkg_id: u16::from_le_bytes([payload[10], payload[11]]),
        pid: u16::from_le_bytes([payload[12], payload[13]]),
    };
    let base_caps = u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]);
    Ok((principal, base_caps, payload[2]))
}

pub fn encode_list_entry_reply(
    payload: &mut [u8; 32],
    status: Error,
    info: Option<&ListedGrantInfo>,
) {
    *payload = [0u8; 32];
    payload[0] = CMD_CAP_LIST_GRANTS;
    payload[1] = LIST_GRANTS_OP_ENTRY;
    payload[3] = status as u8;
    if let Some(g) = info {
        let mut scope_buf = [0u8; GRANT_PREFIX_MAX];
        let (kind_u8, scope_len) = g.scope.write_wire20(&mut scope_buf);
        payload[2] = kind_u8;
        payload[4] = scope_len;
        payload[5] = g.max_depth;
        payload[6..8].copy_from_slice(&(g.rights as u16).to_le_bytes());
        payload[8..12].copy_from_slice(&g.rem_ttl_ms.to_le_bytes());
        payload[12..32].copy_from_slice(&scope_buf);
    }
}

pub fn decode_list_entry_reply(payload: &[u8; 32]) -> Result<ListedGrantInfo, Error> {
    if payload[0] != CMD_CAP_LIST_GRANTS || payload[1] != LIST_GRANTS_OP_ENTRY {
        return Err(Error::InvalidArg);
    }
    let code = payload[3] as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let status = shared::error_from_code(code);
    if status != Error::Success {
        return Err(status);
    }
    let scope_len = payload[4] as usize;
    if scope_len > GRANT_PREFIX_MAX {
        return Err(Error::InvalidArg);
    }
    let scope = GrantScope::from_wire(payload[2], &payload[12..12 + scope_len])?;
    Ok(ListedGrantInfo {
        rights: u32::from(u16::from_le_bytes([payload[6], payload[7]])),
        max_depth: payload[5],
        rem_ttl_ms: u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]),
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cap_protocol::{
        CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ, USER_ID,
    };

    #[test]
    fn path_prefix_enforces_segment_boundaries_and_rejects_traversal() {
        assert!(path_within_prefix(b"/", b"/"));
        assert!(path_within_prefix(b"/", b"/data/app/a.txt"));
        assert!(path_within_prefix(b"/data/app", b"/data/app"));
        assert!(path_within_prefix(b"/data/app", b"/data/app/logs/1.txt"));
        assert!(!path_within_prefix(b"/data/app", b"/data/app2"));
        assert!(!path_within_prefix(b"/data/app", b"/data/app_extra/1.txt"));
        assert!(!path_within_prefix(b"/data/app", b"/data"));
        assert!(!path_within_prefix(b"/data/app", b"/data/app/../secret"));
        assert!(!path_within_prefix(b"/data/app", b"data/app/a"));
        assert_eq!(GrantScope::path_prefix(b"/data/../safe"), Err(Error::InvalidArg));
        assert_eq!(
            GrantScope::path_prefix(b"/data/app/"),
            GrantScope::path_prefix(b"/data/app")
        );
    }

    #[test]
    fn clean_22b_path_sample_is_mathematically_lossless_for_all_20b_prefixes() {
        let prefixes: &[&[u8]] = &[
            b"/",
            b"/data",
            b"/data/12345678901234", // exact 20B
            b"/123456789012345678",  // 19B
            b"/12345678901234567",   // 18B
        ];
        let paths: &[&[u8]] = &[
            b"/",
            b"/data/12345678901234",
            b"/data/12345678901234/sub/deep/file.txt",
            b"/data/123456789012345/sub/file.txt",
            b"/123456789012345678/.hidden_config_file",
            b"/12345678901234567/..double_dot_filename",
            b"/1234567890123456789/leaf",
        ];
        for &p in paths {
            assert!(is_clean_norm_path(p), "expected clean path: {:?}", core::str::from_utf8(p));
            let mut sample = [0u8; GRANT_SAMPLE_MAX];
            let slen = encode_clean_path_sample(p, &mut sample) as usize;
            assert!(is_clean_norm_path(&sample[..slen]));
            for &pfx in prefixes {
                assert_eq!(
                    path_within_prefix(pfx, &sample[..slen]),
                    path_within_prefix(pfx, p),
                    "mismatch for prefix={:?}, path={:?}, sample={:?}",
                    core::str::from_utf8(pfx),
                    core::str::from_utf8(p),
                    core::str::from_utf8(&sample[..slen]),
                );
            }
        }

        // Dirty traversal path collapses to "/" so narrow prefixes reject it with CapDenied!
        let mut dirty = [0u8; GRANT_SAMPLE_MAX];
        let dlen = encode_clean_path_sample(b"/data/app/../secret", &mut dirty) as usize;
        assert_eq!(&dirty[..dlen], b"/");
        assert!(!path_within_prefix(b"/data/app", &dirty[..dlen]));
    }

    #[test]
    fn grant_table_enforces_monotonic_narrowing_depth_inheritance_and_partial_revoke() {
        let mut table = GrantTable::new();
        let pfx_data = GrantScope::path_prefix(b"/data/proj").unwrap();
        let pfx_sub = GrantScope::path_prefix(b"/data/proj/logs").unwrap();
        let pfx_broader = GrantScope::path_prefix(b"/data").unwrap();
        let pfx_sibling = GrantScope::path_prefix(b"/data/proj2").unwrap();

        // Seed parent (pid 9) with /data/proj RW, deadline=1000, max_depth=2
        assert!(table.grant(ScopedGrant {
            pid: 9,
            max_depth: 2,
            rights: CAP_FS_READ | CAP_FS_WRITE,
            deadline: 1000,
            scope: pfx_data,
        }));

        // Allowed queries vs denied sibling/parent queries
        assert_eq!(
            table.query(
                9,
                0,
                CAP_FS_READ | CAP_FS_WRITE,
                &QueryScope::path_from_raw(b"/data/proj/logs/app.log"),
                500,
            ),
            (Error::Success, 1000, 2)
        );
        assert_eq!(
            table.query(
                9,
                0,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/data/proj2/a.txt"),
                500,
            ),
            (Error::CapDenied, 0, 0)
        );
        assert_eq!(
            table.query(9, 0, CAP_FS_READ, &QueryScope::Any, 500),
            (Error::CapDenied, 0, 0)
        );

        // Monotonic narrowing failures:
        // 1. Rights escalation (+SAFE_ACCESS)
        assert_eq!(
            table.delegate_narrowed(
                9,
                0,
                ScopedGrant {
                    pid: 10,
                    max_depth: 1,
                    rights: CAP_FS_READ | CAP_SAFE_ACCESS,
                    deadline: 800,
                    scope: pfx_sub,
                },
                500,
            ),
            Err(Error::CapDenied)
        );
        // 2. Scope broadening (/data or /data/proj2 or ServiceTag)
        for bad_scope in [pfx_broader, pfx_sibling, GrantScope::ServiceTag(*b"net ")] {
            assert_eq!(
                table.delegate_narrowed(
                    9,
                    0,
                    ScopedGrant {
                        pid: 10,
                        max_depth: 1,
                        rights: CAP_FS_READ,
                        deadline: 800,
                        scope: bad_scope,
                    },
                    500,
                ),
                Err(Error::CapDenied)
            );
        }
        // 3. TTL extension (1200 > 1000)
        assert_eq!(
            table.delegate_narrowed(
                9,
                0,
                ScopedGrant {
                    pid: 10,
                    max_depth: 1,
                    rights: CAP_FS_READ,
                    deadline: 1200,
                    scope: pfx_sub,
                },
                500,
            ),
            Err(Error::CapDenied)
        );
        // 4. Depth non-decrement (depth=2 >= parent depth=2)
        assert_eq!(
            table.delegate_narrowed(
                9,
                0,
                ScopedGrant {
                    pid: 10,
                    max_depth: 2,
                    rights: CAP_FS_READ,
                    deadline: 800,
                    scope: pfx_sub,
                },
                500,
            ),
            Err(Error::CapDenied)
        );

        // Valid narrowed sub-delegation to pid 10 (R-only, /data/proj/logs, deadline=800, depth=0)
        table
            .delegate_narrowed(
                9,
                0,
                ScopedGrant {
                    pid: 10,
                    max_depth: 0,
                    rights: CAP_FS_READ,
                    deadline: 800,
                    scope: pfx_sub,
                },
                500,
            )
            .unwrap();

        // pid 10 has depth=0: can read /data/proj/logs/1, cannot write, cannot sub-delegate, and child pid 11 inherits 0 grants!
        assert_eq!(
            table.query(
                10,
                0,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/data/proj/logs/1"),
                500,
            ),
            (Error::Success, 800, 0)
        );
        assert_eq!(
            table.query(
                10,
                0,
                CAP_FS_WRITE,
                &QueryScope::path_from_raw(b"/data/proj/logs/1"),
                500,
            ),
            (Error::CapDenied, 0, 0)
        );
        assert_eq!(
            table.delegate_narrowed(
                10,
                0,
                ScopedGrant {
                    pid: 11,
                    max_depth: 0,
                    rights: CAP_FS_READ,
                    deadline: 700,
                    scope: pfx_sub,
                },
                500,
            ),
            Err(Error::CapDenied)
        );
        assert_eq!(table.inherit_to_child(10, 11, ALL_USER_CAP_MASK, 500), Ok(0));

        // Child of pid 9 (depth=2) inherits with depth=1
        assert_eq!(table.inherit_to_child(9, 12, ALL_USER_CAP_MASK, 500), Ok(1));
        assert_eq!(
            table.query(
                12,
                0,
                CAP_FS_WRITE,
                &QueryScope::path_from_raw(b"/data/proj/x"),
                500,
            ),
            (Error::Success, 1000, 1)
        );

        // Partial bit revoke downgrades RW -> R in-place without dropping CAP_FS_READ!
        assert_eq!(table.revoke(9, CAP_FS_WRITE, &pfx_data, true), 1);
        assert_eq!(
            table.query(
                9,
                0,
                CAP_FS_WRITE,
                &QueryScope::path_from_raw(b"/data/proj/x"),
                500,
            ),
            (Error::CapDenied, 0, 0)
        );
        assert_eq!(
            table.query(
                9,
                0,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/data/proj/x"),
                500,
            ),
            (Error::Success, 1000, 2)
        );

        // Expiry cleans slot and reports CapExpired
        assert_eq!(
            table.query(
                10,
                0,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/data/proj/logs/1"),
                800,
            ),
            (Error::CapExpired, 800, 0)
        );
    }

    #[test]
    fn scoped_wire_codecs_roundtrip_principal_path_and_service_tags() {
        let p = Principal::new(USER_ID, 0, 4, 12);
        assert!(p.is_package_context());

        let mut buf = [0xAAu8; 32];
        let q = QueryScope::path_from_raw(b"/data/app/very_long_subpath/config.toml");
        encode_scoped_query_req(&mut buf, TARGET_CALLER_SHELL_U16, CAP_FS_READ, &q);
        let (tpid, rights, dec_q) = decode_scoped_query_req(&buf).unwrap();
        assert_eq!(tpid, TARGET_CALLER_SHELL_U16);
        assert_eq!(rights, CAP_FS_READ);
        assert_eq!(dec_q, q);

        encode_scoped_query_reply_pkg(&mut buf, Error::Success, p, 987_654_321, 2, 5, 3);
        assert_eq!(
            decode_scoped_query_reply(&buf),
            Ok(ScopedQueryReply {
                principal: p,
                deadline: 987_654_321,
                max_depth: 2,
                pkg_slot_plus_1: 5,
                pkg_realm: 3,
            })
        );

        // Verify query_explicit_path rejects GrantScope::Any and sibling prefixes for /mnt:
        let mut tbl = GrantTable::new();
        assert!(tbl.grant(ScopedGrant {
            pid: 12,
            max_depth: 2,
            rights: CAP_FS_READ | CAP_FS_WRITE,
            deadline: 5000,
            scope: GrantScope::Any,
        }));
        assert!(tbl.grant(ScopedGrant {
            pid: 12,
            max_depth: 2,
            rights: CAP_FS_READ,
            deadline: 5000,
            scope: GrantScope::path_prefix(b"/data").unwrap(),
        }));
        assert_eq!(
            tbl.query_explicit_path(
                12,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/mnt/disk/readme.txt"),
                b"/mnt",
                1000,
            ),
            (Error::CapDenied, 0, 0)
        );
        assert!(tbl.grant(ScopedGrant {
            pid: 12,
            max_depth: 1,
            rights: CAP_FS_READ,
            deadline: 4000,
            scope: GrantScope::path_prefix(b"/mnt/disk").unwrap(),
        }));
        assert_eq!(
            tbl.query_explicit_path(
                12,
                CAP_FS_READ,
                &QueryScope::path_from_raw(b"/mnt/disk/readme.txt"),
                b"/mnt",
                1000,
            ),
            (Error::Success, 4000, 1)
        );

        let greq = ScopedGrantReq {
            target_pid: 9,
            rights: CAP_IPC_USE,
            ttl_ms: 5000,
            max_depth: 1,
            delegate: true,
            scope: GrantScope::ServiceTag(*b"net "),
        };
        encode_scoped_grant_req(&mut buf, &greq);
        assert_eq!(decode_scoped_grant_req(&buf), Ok(greq));

        let pfx = GrantScope::path_prefix(b"/tmp/sandbox").unwrap();
        encode_scoped_revoke_req(&mut buf, 9, CAP_FS_WRITE, &pfx, true);
        assert_eq!(
            decode_scoped_revoke_req(&buf),
            Ok((9, CAP_FS_WRITE, pfx, true))
        );

        encode_list_principal_reply(&mut buf, Error::Success, p, CAP_STORE_READ | CAP_IPC_USE, 3);
        assert_eq!(
            decode_list_principal_reply(&buf),
            Ok((p, CAP_STORE_READ | CAP_IPC_USE, 3))
        );

        let info = ListedGrantInfo {
            rights: CAP_FS_READ | CAP_FS_WRITE,
            max_depth: 3,
            rem_ttl_ms: u32::MAX,
            scope: pfx,
        };
        encode_list_entry_reply(&mut buf, Error::Success, Some(&info));
        assert_eq!(decode_list_entry_reply(&buf), Ok(info));
    }

    #[test]
    fn max_delegable_depth_tracks_inherited_subshell_bounds() {
        let mut table = GrantTable::new();
        let data_pfx = GrantScope::path_prefix(b"/data").unwrap();
        let sub_pfx = GrantScope::path_prefix(b"/data/sub").unwrap();
        let root_pfx = GrantScope::path_prefix(b"/").unwrap();
        assert!(table.grant(ScopedGrant {
            pid: 10,
            max_depth: 2,
            rights: CAP_FS_READ,
            deadline: 500,
            scope: data_pfx,
        }));
        assert_eq!(
            table.max_delegable_depth(10, CAP_IPC_USE, CAP_FS_READ, 400, &sub_pfx, 100),
            Some(1)
        );
        assert_eq!(
            table.max_delegable_depth(10, CAP_IPC_USE, CAP_FS_READ | CAP_FS_WRITE, 400, &sub_pfx, 100),
            None
        );
        assert_eq!(
            table.max_delegable_depth(10, CAP_IPC_USE, CAP_FS_READ, 400, &root_pfx, 100),
            None
        );
        assert_eq!(
            table.max_delegable_depth(10, CAP_IPC_USE, CAP_FS_READ, 600, &sub_pfx, 100),
            None
        );
    }
}
