//! 声明式 `CAP` 权限集模板与受控 `SYSTEM` 配置变更凭证引擎（纯 `no_std`）。
//!
//! 负责两项无内核扩张、无密码学仪式的用户态权限治理能力：
//! 1. **CAP 权限集模板（Built-in + VFS `.cap` 文件导入）**：支持 `minimal` / `readonly` /
//!    `standard` 三项不可变内建模板与最多 9 项自定义模板；强制校验 `CAP_SAFE_ACCESS` 必须携带
//!    `[MIN_SAFE_TTL_MS, max_safe_ttl_ms]` 时限（杜绝永久 `safe_access`）。
//! 2. **受控 `SYSTEM` 配置凭证（`SystemTicket` / `SystemGate`）**：仅面向显式白名单配置变更
//!    操作签发单次使用、短时限、绑定调用者与操作码的临时凭证，维持运行期零 `sudo`/`su`/
//!    `setuid`、零 `kernel_caps` 提权不变量。

use crate::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ, CMD_CAP_TEMPLATE,
    SYS_OP_SET_EXPERIMENTAL, SYS_OP_SET_MAX_SAFE_TTL, SYS_OP_SET_USER_CAPS, SYS_OP_SET_WS_QUOTA,
    TMPL_OP_APPLY, TMPL_OP_GET, TMPL_OP_REGISTER,
};
use shared::Error;

/// 模板名称最大字节数（ASCII `[a-zA-Z0-9_-]`）。
pub const MAX_TEMPLATE_NAME: usize = 24;
/// 模板表容量（3 项不可变内建模板 + 最多 9 项运行期注册模板）。
pub const MAX_TEMPLATES: usize = 12;

/// 默认 `/safe` 时限授权上限（60 秒）。
pub const DEFAULT_MAX_SAFE_TTL_MS: u32 = 60_000;
/// `/safe` 时限授权下限（1 秒；0 永久授权恒拒绝）。
pub const MIN_SAFE_TTL_MS: u32 = 1_000;
/// 允许通过 `SYSTEM` 策略上调的 `max_safe_ttl_ms` 绝对硬上限（5 分钟）。
pub const MAX_SAFE_TTL_CEILING_MS: u32 = 300_000;

/// QEMU virt CLINT `rdtime` 频率：10 MHz => 1 ms = 10_000 ticks。
pub const TICKS_PER_MS: u64 = 10_000;
/// 受控 `SystemTicket` 有效期（5 秒）。
pub const SYSTEM_TICKET_TTL_MS: u32 = 5_000;
/// 受控 `SystemTicket` 有效期（`rdtime` ticks：5 s @ 10 MHz = 50_000_000 ticks）。
pub const SYSTEM_TICKET_TTL_TICKS: u64 = (SYSTEM_TICKET_TTL_MS as u64) * TICKS_PER_MS;

/// Workspace 槽位总数（`ws 0..=7`）。
pub const MAX_WORKSPACES: usize = 8;

/// 普通进程基准能力位掩码。
pub const BASE_CAP_MASK: u32 = CAP_STORE_READ | CAP_IPC_USE;
/// 全部合法用户态能力位掩码。
pub const ALL_USER_CAP_MASK: u32 =
    CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS;
/// 允许写入永久用户基准 `user_caps` 的能力掩码（显式排除 `CAP_SAFE_ACCESS`）。
pub const PERMANENT_USER_CAP_MASK: u32 =
    CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE;

/// 将毫秒时限换算为 `rdtime` ticks（10 MHz）。
#[inline]
pub const fn ms_to_ticks(ms: u32) -> u64 {
    (ms as u64) * TICKS_PER_MS
}

/// 模板解析、校验或注册错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateError {
    InvalidSyntax,
    InvalidName,
    UnknownKey,
    DuplicateKey,
    MissingField,
    UnknownCap,
    InvalidNumber,
    UnknownCapBit,
    SafeRequiresTtl,
    TtlExceedsPolicy,
    BuiltinImmutable,
    TableFull,
}

impl TemplateError {
    /// 转换为公共 IPC 错误码。
    pub const fn to_error(self) -> Error {
        match self {
            Self::BuiltinImmutable => Error::CapDenied,
            Self::TableFull => Error::NoFreeSlot,
            Self::InvalidSyntax
            | Self::InvalidName
            | Self::UnknownKey
            | Self::DuplicateKey
            | Self::MissingField
            | Self::UnknownCap
            | Self::InvalidNumber
            | Self::UnknownCapBit
            | Self::SafeRequiresTtl
            | Self::TtlExceedsPolicy => Error::InvalidArg,
        }
    }

    /// 供 CLI 打印的稳定 ASCII 错误标签。
    pub const fn label(self) -> &'static str {
        match self {
            Self::InvalidSyntax => "InvalidSyntax",
            Self::InvalidName => "InvalidName",
            Self::UnknownKey => "UnknownKey",
            Self::DuplicateKey => "DuplicateKey",
            Self::MissingField => "MissingField",
            Self::UnknownCap => "UnknownCap",
            Self::InvalidNumber => "InvalidNumber",
            Self::UnknownCapBit => "UnknownCapBit",
            Self::SafeRequiresTtl => "SafeRequiresTtl",
            Self::TtlExceedsPolicy => "TtlExceedsPolicy",
            Self::BuiltinImmutable => "BuiltinImmutable",
            Self::TableFull => "TableFull",
        }
    }
}

/// 单条声明式 `CAP` 权限集模板。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapTemplate {
    pub name: [u8; MAX_TEMPLATE_NAME],
    pub name_len: u8,
    pub caps: u32,
    pub ttl_ms: u32,
    pub builtin: bool,
}

impl CapTemplate {
    pub const EMPTY: Self = Self {
        name: [0; MAX_TEMPLATE_NAME],
        name_len: 0,
        caps: 0,
        ttl_ms: 0,
        builtin: false,
    };

    /// 构造不可变内建模板（编译期常量初始化）。
    pub const fn builtin(name_bytes: &[u8], caps: u32, ttl_ms: u32) -> Self {
        let mut name = [0u8; MAX_TEMPLATE_NAME];
        let mut i = 0;
        let len = if name_bytes.len() > MAX_TEMPLATE_NAME {
            MAX_TEMPLATE_NAME
        } else {
            name_bytes.len()
        };
        while i < len {
            name[i] = name_bytes[i];
            i += 1;
        }
        Self {
            name,
            name_len: len as u8,
            caps,
            ttl_ms,
            builtin: true,
        }
    }

    #[inline]
    pub fn name_bytes(&self) -> &[u8] {
        let len = (self.name_len as usize).min(MAX_TEMPLATE_NAME);
        &self.name[..len]
    }

    /// 针对当前 Workspace `max_safe_ttl_ms` 策略校验模板合法性。
    pub fn validate(&self, max_safe_ttl_ms: u32) -> Result<(), TemplateError> {
        let len = self.name_len as usize;
        if len == 0 || len > MAX_TEMPLATE_NAME || !is_valid_template_name(&self.name[..len]) {
            return Err(TemplateError::InvalidName);
        }
        if (self.caps & !ALL_USER_CAP_MASK) != 0 {
            return Err(TemplateError::UnknownCapBit);
        }
        if (self.caps & CAP_SAFE_ACCESS) != 0 {
            if self.ttl_ms < MIN_SAFE_TTL_MS {
                return Err(TemplateError::SafeRequiresTtl);
            }
            if self.ttl_ms > max_safe_ttl_ms {
                return Err(TemplateError::TtlExceedsPolicy);
            }
        } else if self.ttl_ms > max_safe_ttl_ms {
            return Err(TemplateError::TtlExceedsPolicy);
        }
        Ok(())
    }
}

fn is_valid_template_name(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= MAX_TEMPLATE_NAME
        && bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn trim_ascii_ws(mut s: &[u8]) -> &[u8] {
    while let Some(&first) = s.first() {
        if matches!(first, b' ' | b'\t' | b'\r') {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = s.last() {
        if matches!(last, b' ' | b'\t' | b'\r') {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn parse_dec_u32(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let mut acc = 0u32;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add((b - b'0') as u32)?;
    }
    Some(acc)
}

/// 解析十进制或 `0x`/`0X` 十六进制无符号 `u32` 掩码（供 CLI 与单测共用）。
pub fn parse_u32_mask(s: &str) -> Option<u32> {
    let bytes = s.as_bytes();
    if let Some(hex) = bytes
        .strip_prefix(b"0x")
        .or_else(|| bytes.strip_prefix(b"0X"))
    {
        if hex.is_empty() || hex.len() > 8 {
            return None;
        }
        let mut acc = 0u32;
        for &b in hex {
            let d = match b {
                b'0'..=b'9' => (b - b'0') as u32,
                b'a'..=b'f' => (b - b'a' + 10) as u32,
                b'A'..=b'F' => (b - b'A' + 10) as u32,
                _ => return None,
            };
            acc = acc.checked_mul(16)?.checked_add(d)?;
        }
        Some(acc)
    } else {
        parse_dec_u32(bytes)
    }
}

/// 解析声明式 `.cap` 模板文本（`key = value`，支持空行与 `#` 注释）。
pub fn parse_template(input: &[u8]) -> Result<CapTemplate, TemplateError> {
    let mut name = [0u8; MAX_TEMPLATE_NAME];
    let mut name_len = 0u8;
    let mut has_name = false;
    let mut caps = 0u32;
    let mut has_caps = false;
    let mut ttl_ms = 0u32;
    let mut has_ttl = false;

    for raw_line in input.split(|&b| b == b'\n') {
        let line = trim_ascii_ws(raw_line);
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let Some(eq) = line.iter().position(|&b| b == b'=') else {
            return Err(TemplateError::InvalidSyntax);
        };
        let key = trim_ascii_ws(&line[..eq]);
        let val = trim_ascii_ws(&line[eq + 1..]);
        match key {
            b"name" => {
                if has_name {
                    return Err(TemplateError::DuplicateKey);
                }
                if !is_valid_template_name(val) {
                    return Err(TemplateError::InvalidName);
                }
                name[..val.len()].copy_from_slice(val);
                name_len = val.len() as u8;
                has_name = true;
            }
            b"caps" => {
                if has_caps {
                    return Err(TemplateError::DuplicateKey);
                }
                if !val.is_empty() {
                    let mut saw_none = false;
                    let mut saw_cap = false;
                    for raw_tok in val.split(|&b| b == b',') {
                        let tok = trim_ascii_ws(raw_tok);
                        match tok {
                            b"none" => saw_none = true,
                            b"store_read" => {
                                caps |= CAP_STORE_READ;
                                saw_cap = true;
                            }
                            b"ipc_use" => {
                                caps |= CAP_IPC_USE;
                                saw_cap = true;
                            }
                            b"fs_read" => {
                                caps |= CAP_FS_READ;
                                saw_cap = true;
                            }
                            b"fs_write" => {
                                caps |= CAP_FS_WRITE;
                                saw_cap = true;
                            }
                            b"safe_access" => {
                                caps |= CAP_SAFE_ACCESS;
                                saw_cap = true;
                            }
                            _ => return Err(TemplateError::UnknownCap),
                        }
                    }
                    if saw_none && saw_cap {
                        return Err(TemplateError::UnknownCap);
                    }
                }
                has_caps = true;
            }
            b"ttl_ms" => {
                if has_ttl {
                    return Err(TemplateError::DuplicateKey);
                }
                ttl_ms = parse_dec_u32(val).ok_or(TemplateError::InvalidNumber)?;
                has_ttl = true;
            }
            _ => return Err(TemplateError::UnknownKey),
        }
    }

    if !has_name || !has_caps {
        return Err(TemplateError::MissingField);
    }

    let tmpl = CapTemplate {
        name,
        name_len,
        caps,
        ttl_ms,
        builtin: false,
    };
    // 解析阶段即拦截绝对非法配置（如永久 safe_access 或超过系统硬上限的 TTL）；
    // PM 侧注册与生效时还会再按当前动态 max_safe_ttl_ms 校验。
    tmpl.validate(MAX_SAFE_TTL_CEILING_MS)?;
    Ok(tmpl)
}

/// 驻留于 `service-pm` 的权限集模板表（3 项不可变内建 + 最多 9 项自定义）。
pub struct TemplateTable {
    entries: [CapTemplate; MAX_TEMPLATES],
    count: usize,
}

impl TemplateTable {
    pub const fn new() -> Self {
        let mut entries = [CapTemplate::EMPTY; MAX_TEMPLATES];
        entries[0] = CapTemplate::builtin(b"minimal", CAP_IPC_USE, 0);
        entries[1] = CapTemplate::builtin(
            b"readonly",
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ,
            0,
        );
        entries[2] = CapTemplate::builtin(
            b"standard",
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE,
            0,
        );
        Self { entries, count: 3 }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.count
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn get(&self, index: usize) -> Option<&CapTemplate> {
        if index < self.count {
            Some(&self.entries[index])
        } else {
            None
        }
    }

    pub fn find(&self, name: &[u8]) -> Option<&CapTemplate> {
        self.entries[..self.count]
            .iter()
            .find(|t| t.name_bytes() == name)
    }

    /// 校验并注册/更新自定义模板；拒绝覆写内建模板，满表返回 `TableFull`。
    pub fn register(
        &mut self,
        mut tmpl: CapTemplate,
        max_safe_ttl_ms: u32,
    ) -> Result<(), TemplateError> {
        tmpl.builtin = false;
        tmpl.validate(max_safe_ttl_ms)?;
        for existing in self.entries[..self.count].iter_mut() {
            if existing.name_bytes() == tmpl.name_bytes() {
                if existing.builtin {
                    return Err(TemplateError::BuiltinImmutable);
                }
                *existing = tmpl;
                return Ok(());
            }
        }
        if self.count >= MAX_TEMPLATES {
            return Err(TemplateError::TableFull);
        }
        self.entries[self.count] = tmpl;
        self.count += 1;
        Ok(())
    }
}

impl Default for TemplateTable {
    fn default() -> Self {
        Self::new()
    }
}

/// 当前 Workspace 的 `SYSTEM` 级配置策略（单一事实源）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemPolicy {
    pub max_safe_ttl_ms: u32,
    pub user_caps: u32,
    pub ws_quota_blocks: [u32; MAX_WORKSPACES],
    pub allow_experimental: bool,
}

impl SystemPolicy {
    pub const fn new() -> Self {
        Self {
            max_safe_ttl_ms: DEFAULT_MAX_SAFE_TTL_MS,
            user_caps: BASE_CAP_MASK,
            ws_quota_blocks: [0; MAX_WORKSPACES],
            allow_experimental: false,
        }
    }
}

impl Default for SystemPolicy {
    fn default() -> Self {
        Self::new()
    }
}

/// 一次性、有时限、绑定调用者与操作码的受控 `SYSTEM` 配置变更凭证。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemTicket {
    pub token_id: u64,
    pub issuer_pid: u32,
    pub op: u32,
    pub deadline_ticks: u64,
    pub active: bool,
}

impl SystemTicket {
    pub const EMPTY: Self = Self {
        token_id: 0,
        issuer_pid: 0,
        op: 0,
        deadline_ticks: 0,
        active: false,
    };
}

/// `service-pm` 内的受控 `SYSTEM` 配置门禁状态机（同一时刻至多 1 张待核销凭证）。
pub struct SystemGate {
    pub policy: SystemPolicy,
    persisted_ws_quota: u32,
    next_token: u64,
    ticket: SystemTicket,
}

impl SystemGate {
    pub const fn new() -> Self {
        Self {
            policy: SystemPolicy::new(),
            persisted_ws_quota: 0,
            next_token: 1,
            ticket: SystemTicket::EMPTY,
        }
    }

    #[inline]
    pub const fn is_allowed_op(op: u32) -> bool {
        matches!(
            op,
            SYS_OP_SET_MAX_SAFE_TTL
                | SYS_OP_SET_USER_CAPS
                | SYS_OP_SET_WS_QUOTA
                | SYS_OP_SET_EXPERIMENTAL
        )
    }

    /// 为白名单 `SYS_OP_*` 签发单次短时限凭证（新签发自动覆盖任何未核销旧凭证）。
    pub fn issue_ticket(
        &mut self,
        issuer_pid: u32,
        op: u32,
        now_ticks: u64,
    ) -> Result<(u64, u64), u32> {
        if !Self::is_allowed_op(op) {
            return Err(Error::InvalidArg as u32);
        }
        let seq = self.next_token;
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let salt = now_ticks.wrapping_mul(0x9E37_79B9_7F4A_7C15) & 0xFFFF_FFFF;
        let mixed = (seq << 32) ^ salt ^ 0x5A5A_0001;
        let token_id = if mixed == 0 { (seq << 32) | 1 } else { mixed };
        let deadline_ticks = now_ticks.saturating_add(SYSTEM_TICKET_TTL_TICKS);
        self.ticket = SystemTicket {
            token_id,
            issuer_pid,
            op,
            deadline_ticks,
            active: true,
        };
        Ok((token_id, deadline_ticks))
    }

    /// 核销凭证：严格匹配 `active`、`token_id != 0`、`issuer_pid` 与 `op`；
    /// 命中即立即作废（重放恒返 `CapDenied`），超时返 `CapExpired`。
    pub fn consume_ticket(
        &mut self,
        caller_pid: u32,
        op: u32,
        token_id: u64,
        now_ticks: u64,
    ) -> Result<(), u32> {
        if !self.ticket.active
            || token_id == 0
            || token_id != self.ticket.token_id
            || caller_pid != self.ticket.issuer_pid
            || op != self.ticket.op
        {
            return Err(Error::CapDenied as u32);
        }
        // 单次核销：无论是否过期均立即清除 active，杜绝重放。
        self.ticket.active = false;
        if now_ticks > self.ticket.deadline_ticks {
            return Err(Error::CapExpired as u32);
        }
        Ok(())
    }

    /// 更新 `max_safe_ttl_ms`（校验 `[MIN_SAFE_TTL_MS, MAX_SAFE_TTL_CEILING_MS]`），返回旧值。
    pub fn apply_max_safe_ttl(&mut self, new_ms: u32) -> Result<u32, u32> {
        if !(MIN_SAFE_TTL_MS..=MAX_SAFE_TTL_CEILING_MS).contains(&new_ms) {
            return Err(Error::InvalidArg as u32);
        }
        let prev = self.policy.max_safe_ttl_ms;
        self.policy.max_safe_ttl_ms = new_ms;
        Ok(prev)
    }

    /// 更新用户默认基准能力（禁止写入 `CAP_SAFE_ACCESS` 或未知位），返回旧值。
    pub fn apply_user_caps(&mut self, new_caps: u32) -> Result<u32, u32> {
        if (new_caps & !PERMANENT_USER_CAP_MASK) != 0 {
            return Err(Error::InvalidArg as u32);
        }
        let prev = self.policy.user_caps;
        self.policy.user_caps = new_caps;
        Ok(prev)
    }

    /// 更新指定 Workspace 的 2 MiB 块数配额上限，返回旧值（0 表示此前未设额外上限）。
    pub fn apply_ws_quota(&mut self, ws_id: u32, max_blocks: u32) -> Result<u32, u32> {
        let idx = ws_id as usize;
        if idx >= MAX_WORKSPACES || max_blocks == 0 {
            return Err(Error::InvalidArg as u32);
        }
        let prev = self.policy.ws_quota_blocks[idx];
        self.policy.ws_quota_blocks[idx] = max_blocks;
        self.persisted_ws_quota = max_blocks;
        Ok(prev)
    }

    /// K4×S2：切换实验性（`Experimental`）驱动/服务接口准入策略（仅接受 `0 | 1`），返回旧值。
    pub fn apply_allow_experimental(&mut self, raw: u32) -> Result<bool, u32> {
        if raw > 1 {
            return Err(Error::InvalidArg as u32);
        }
        let prev = self.policy.allow_experimental;
        self.policy.allow_experimental = raw != 0;
        Ok(prev)
    }

    /// 从永久用户基准中撤销指定掩码（供 `CAP_TARGET_USER` 撤销复用）。
    pub fn revoke_user_caps(&mut self, mask: u32) {
        self.policy.user_caps &= !mask;
    }

    /// 校验 `/safe` 时限授权截止期是否合法且未超出当前 `max_safe_ttl_ms` 策略上限。
    pub fn check_safe_deadline(&self, now_ticks: u64, deadline_ticks: u64) -> Result<(), Error> {
        if deadline_ticks <= now_ticks {
            return Err(Error::InvalidArg);
        }
        if deadline_ticks - now_ticks > ms_to_ticks(self.policy.max_safe_ttl_ms) {
            return Err(Error::InvalidArg);
        }
        Ok(())
    }

    /// 校验 `WS_OP_GROW` 扩容后是否超出当前 Workspace 块数配额上限。
    pub fn check_ws_grow(
        &self,
        ws_id: usize,
        current_blocks: usize,
        add_blocks: usize,
    ) -> Result<(), Error> {
        if ws_id < MAX_WORKSPACES {
            let limit = self.policy.ws_quota_blocks[ws_id] as usize;
            if limit > 0 {
                let total = current_blocks
                    .checked_add(add_blocks)
                    .ok_or(Error::InvalidArg)?;
                if total > limit {
                    return Err(Error::NoSpace);
                }
            }
        }
        Ok(())
    }
}

impl Default for SystemGate {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// 32 字节 IPC 线协议编解码（严格适配 shared::Message.payload: [u8; 32]）
// ---------------------------------------------------------------------------

/// 读取 `CMD_CAP_TEMPLATE` 请求子操作码（位于 `payload[1]` 高 3 位）。
#[inline]
pub fn tmpl_sub_op(payload: &[u8; 32]) -> u32 {
    u32::from(payload[1] >> 5)
}

/// 编码 `TMPL_OP_GET` 请求：`[0]=CMD_CAP_TEMPLATE, [1]=op<<5, [4..8]=index`。
pub fn encode_tmpl_get_req(payload: &mut [u8; 32], index: u8) {
    *payload = [0; 32];
    payload[0] = CMD_CAP_TEMPLATE;
    payload[1] = (TMPL_OP_GET as u8) << 5;
    payload[4..8].copy_from_slice(&(index as u32).to_le_bytes());
}

/// 编码 `TMPL_OP_GET` 回复（32B 紧凑布局，保留完整 24B 名称与 32 位 `ttl_ms`）：
/// - `[0]` = `CMD_CAP_TEMPLATE`
/// - `[1]` = `(status & 0x0F) | ((total_count & 0x0F) << 4)`
/// - `[2]` = `caps as u8`
/// - `[3]` = `(builtin << 7) | (name_len & 0x1F)`
/// - `[4..8]` = `ttl_ms: u32 LE`
/// - `[8..32]` = `name[..24]`
pub fn encode_tmpl_get_reply(
    payload: &mut [u8; 32],
    status: Error,
    total_count: u8,
    tmpl: Option<&CapTemplate>,
) {
    *payload = [0; 32];
    payload[0] = CMD_CAP_TEMPLATE;
    payload[1] = ((status as u8) & 0x0F) | ((total_count & 0x0F) << 4);
    if let Some(t) = tmpl {
        let len = (t.name_len as usize).min(MAX_TEMPLATE_NAME);
        payload[2] = t.caps as u8;
        payload[3] = (u8::from(t.builtin) << 7) | ((len as u8) & 0x1F);
        payload[4..8].copy_from_slice(&t.ttl_ms.to_le_bytes());
        payload[8..8 + len].copy_from_slice(&t.name[..len]);
    }
}

/// 解码 `TMPL_OP_GET` 回复，返回 `(status, total_count, template)`。
pub fn decode_tmpl_get_reply(payload: &[u8; 32]) -> Option<(Error, u8, CapTemplate)> {
    if payload[0] != CMD_CAP_TEMPLATE {
        return None;
    }
    let status_code = (payload[1] & 0x0F) as usize;
    if status_code > Error::BrokenPipe as usize {
        return None;
    }
    let status = shared::error_from_code(status_code);
    let total_count = payload[1] >> 4;
    let caps = u32::from(payload[2]);
    let builtin = (payload[3] & 0x80) != 0;
    let name_len = payload[3] & 0x1F;
    if (name_len as usize) > MAX_TEMPLATE_NAME {
        return None;
    }
    let ttl_ms = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let mut name = [0u8; MAX_TEMPLATE_NAME];
    let len = name_len as usize;
    name[..len].copy_from_slice(&payload[8..8 + len]);
    Some((
        status,
        total_count,
        CapTemplate {
            name,
            name_len,
            caps,
            ttl_ms,
            builtin,
        },
    ))
}

/// 编码 `TMPL_OP_REGISTER` 请求：
/// - `[0]` = `CMD_CAP_TEMPLATE`
/// - `[1]` = `(TMPL_OP_REGISTER << 5) | (name_len & 0x1F)`
/// - `[2..4]` = `caps: u16 LE`（若高于 16 位非零则置 bit15 以便服务端校验拦截）
/// - `[4..8]` = `ttl_ms: u32 LE`
/// - `[8..32]` = `name[..24]`
pub fn encode_tmpl_register_req(payload: &mut [u8; 32], tmpl: &CapTemplate) {
    *payload = [0; 32];
    let len = (tmpl.name_len as usize).min(MAX_TEMPLATE_NAME);
    payload[0] = CMD_CAP_TEMPLATE;
    payload[1] = ((TMPL_OP_REGISTER as u8) << 5) | ((len as u8) & 0x1F);
    let mut caps16 = (tmpl.caps & 0xFFFF) as u16;
    if (tmpl.caps >> 16) != 0 {
        caps16 |= 0x8000;
    }
    payload[2..4].copy_from_slice(&caps16.to_le_bytes());
    payload[4..8].copy_from_slice(&tmpl.ttl_ms.to_le_bytes());
    payload[8..8 + len].copy_from_slice(&tmpl.name[..len]);
}

/// 解码 `TMPL_OP_REGISTER` 请求。
pub fn decode_tmpl_register_req(payload: &[u8; 32]) -> Option<CapTemplate> {
    if payload[0] != CMD_CAP_TEMPLATE || tmpl_sub_op(payload) != TMPL_OP_REGISTER {
        return None;
    }
    let name_len = payload[1] & 0x1F;
    let len = name_len as usize;
    if len == 0 || len > MAX_TEMPLATE_NAME {
        return None;
    }
    let caps = u32::from(u16::from_le_bytes([payload[2], payload[3]]));
    let ttl_ms = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let mut name = [0u8; MAX_TEMPLATE_NAME];
    name[..len].copy_from_slice(&payload[8..8 + len]);
    Some(CapTemplate {
        name,
        name_len,
        caps,
        ttl_ms,
        builtin: false,
    })
}

/// 编码 `TMPL_OP_APPLY` 请求：
/// - `[0]` = `CMD_CAP_TEMPLATE`
/// - `[1]` = `(TMPL_OP_APPLY << 5) | (name_len & 0x1F)`
/// - `[4..8]` = `target_pid: u32 LE`
/// - `[8..32]` = `name[..24]`
pub fn encode_tmpl_apply_req(payload: &mut [u8; 32], target_pid: u32, name: &[u8]) -> bool {
    if name.is_empty() || name.len() > MAX_TEMPLATE_NAME {
        return false;
    }
    *payload = [0; 32];
    payload[0] = CMD_CAP_TEMPLATE;
    payload[1] = ((TMPL_OP_APPLY as u8) << 5) | ((name.len() as u8) & 0x1F);
    payload[4..8].copy_from_slice(&target_pid.to_le_bytes());
    payload[8..8 + name.len()].copy_from_slice(name);
    true
}

/// 解码 `TMPL_OP_APPLY` 请求，返回 `(target_pid, name_buf, name_len)`。
pub fn decode_tmpl_apply_req(payload: &[u8; 32]) -> Option<(u32, [u8; MAX_TEMPLATE_NAME], u8)> {
    if payload[0] != CMD_CAP_TEMPLATE || tmpl_sub_op(payload) != TMPL_OP_APPLY {
        return None;
    }
    let name_len = payload[1] & 0x1F;
    let len = name_len as usize;
    if len == 0 || len > MAX_TEMPLATE_NAME {
        return None;
    }
    let target_pid = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let mut name = [0u8; MAX_TEMPLATE_NAME];
    name[..len].copy_from_slice(&payload[8..8 + len]);
    Some((target_pid, name, name_len))
}

// ---------------------------------------------------------------------------
// S2 策略与自定义 CAP 模板冷重启持久化零分配线协议编解码
// （严格匹配 `lore_store::policy_store` v1 规范二进制格式，零堆分配供 `service-pm` 直接使用）
// ---------------------------------------------------------------------------

/// 持久化策略二进制格式版本号（与 `lore_store::POLICY_FORMAT_VERSION` 一致）。
pub const POLICY_FORMAT_VERSION: u8 = 1;
/// 持久化策略固定头长度（17 字节，与 `lore_store::POLICY_HEADER_LEN` 一致）。
pub const POLICY_HEADER_LEN: usize = 17;
/// 可持久化的自定义 CAP 模板上限（与 `lore_store::MAX_PERSISTED_TEMPLATES` 一致）。
pub const MAX_PERSISTED_TEMPLATES: usize = 9;
/// 合法持久化策略载荷绝对最大字节数（17 + 9 * (1 + 24 + 8) = 314 字节）。
pub const POLICY_WIRE_MAX: usize =
    POLICY_HEADER_LEN + MAX_PERSISTED_TEMPLATES * (1 + MAX_TEMPLATE_NAME + 8);

const _: () = {
    assert!(POLICY_WIRE_MAX == 314);
    assert!(MAX_TEMPLATES - 3 == MAX_PERSISTED_TEMPLATES);
};

/// 将当前 `SystemGate` 与自定义 `TemplateTable` 零分配编码为 `lore_store::policy_store` v1 规范二进制。
///
/// 自定义模板按 ASCII 名称升序排列（内建模板不落盘），保证语义等价策略编码逐字节一致以触发扇区去重。
pub fn encode_policy_wire(
    gate: &SystemGate,
    templates: &TemplateTable,
    out: &mut [u8],
) -> Option<usize> {
    let mut custom_idx = [0usize; MAX_PERSISTED_TEMPLATES];
    let mut custom_count = 0usize;

    for i in 0..templates.len() {
        let tmpl = templates.get(i)?;
        if tmpl.builtin {
            continue;
        }
        if custom_count >= MAX_PERSISTED_TEMPLATES {
            return None;
        }
        if !is_valid_template_name(tmpl.name_bytes()) {
            return None;
        }
        custom_idx[custom_count] = i;
        custom_count += 1;
    }

    // 规范字典序插入排序（最多 9 项，零堆分配）。
    for i in 1..custom_count {
        let key_idx = custom_idx[i];
        let key_name = templates.get(key_idx)?.name_bytes();
        let mut j = i;
        while j > 0 {
            let prev_name = templates.get(custom_idx[j - 1])?.name_bytes();
            if prev_name > key_name {
                custom_idx[j] = custom_idx[j - 1];
                j -= 1;
            } else {
                break;
            }
        }
        custom_idx[j] = key_idx;
    }

    // 防御性检查重复名称并核算总字节数。
    let mut total = POLICY_HEADER_LEN;
    for i in 0..custom_count {
        let cur = templates.get(custom_idx[i])?;
        if i > 0 && templates.get(custom_idx[i - 1])?.name_bytes() == cur.name_bytes() {
            return None;
        }
        total = total.checked_add(1 + cur.name_bytes().len() + 8)?;
    }
    if out.len() < total {
        return None;
    }

    let ws_quota = if gate.persisted_ws_quota != 0 {
        gate.persisted_ws_quota
    } else {
        gate.policy
            .ws_quota_blocks
            .iter()
            .copied()
            .find(|&q| q > 0)
            .unwrap_or(0)
    };

    out[0] = POLICY_FORMAT_VERSION;
    out[1] = u8::from(gate.policy.allow_experimental);
    out[2..4].copy_from_slice(&0u16.to_le_bytes());
    out[4..8].copy_from_slice(&gate.policy.max_safe_ttl_ms.to_le_bytes());
    out[8..12].copy_from_slice(&gate.policy.user_caps.to_le_bytes());
    out[12..16].copy_from_slice(&ws_quota.to_le_bytes());
    out[16] = custom_count as u8;

    let mut pos = POLICY_HEADER_LEN;
    for &idx in &custom_idx[..custom_count] {
        let tmpl = templates.get(idx)?;
        let nb = tmpl.name_bytes();
        out[pos] = nb.len() as u8;
        pos += 1;
        out[pos..pos + nb.len()].copy_from_slice(nb);
        pos += nb.len();
        out[pos..pos + 4].copy_from_slice(&tmpl.caps.to_le_bytes());
        pos += 4;
        out[pos..pos + 4].copy_from_slice(&tmpl.ttl_ms.to_le_bytes());
        pos += 4;
    }

    debug_assert_eq!(pos, total);
    Some(pos)
}

/// 严格校验并原子恢复 `lore_store::policy_store` v1 持久化策略与自定义 CAP 模板。
///
/// 校验失败时原样保留 `gate` 与 `templates`，杜绝部分写入；拒绝越界 TTL、永久 `CAP_SAFE_ACCESS`、
/// 未知能力位、非法/重复模板名、覆写内建模板以及截断或尾部垃圾字节。
pub fn decode_policy_wire(
    bytes: &[u8],
    gate: &mut SystemGate,
    templates: &mut TemplateTable,
) -> Result<(), u32> {
    if bytes.len() < POLICY_HEADER_LEN {
        return Err(Error::InvalidArg as u32);
    }
    if bytes[0] != POLICY_FORMAT_VERSION {
        return Err(Error::InvalidArg as u32);
    }
    let allow_raw = bytes[1];
    if allow_raw > 1 {
        return Err(Error::InvalidArg as u32);
    }
    let reserved = u16::from_le_bytes([bytes[2], bytes[3]]);
    if reserved != 0 {
        return Err(Error::InvalidArg as u32);
    }
    let max_safe_ttl_ms = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if !(MIN_SAFE_TTL_MS..=MAX_SAFE_TTL_CEILING_MS).contains(&max_safe_ttl_ms) {
        return Err(Error::InvalidArg as u32);
    }
    let user_caps = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if (user_caps & !PERMANENT_USER_CAP_MASK) != 0 {
        return Err(Error::InvalidArg as u32);
    }
    let ws_quota_blocks = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let template_count = bytes[16] as usize;
    if template_count > MAX_PERSISTED_TEMPLATES {
        return Err(Error::InvalidArg as u32);
    }

    let mut next_templates = TemplateTable::new();
    let mut pos = POLICY_HEADER_LEN;
    for _ in 0..template_count {
        let &name_len_u8 = bytes.get(pos).ok_or(Error::InvalidArg as u32)?;
        pos += 1;
        let name_len = name_len_u8 as usize;
        if name_len == 0 || name_len > MAX_TEMPLATE_NAME {
            return Err(Error::InvalidArg as u32);
        }
        let name_end = pos.checked_add(name_len).ok_or(Error::InvalidArg as u32)?;
        let name_slice = bytes.get(pos..name_end).ok_or(Error::InvalidArg as u32)?;
        pos = name_end;
        if !is_valid_template_name(name_slice) {
            return Err(Error::InvalidArg as u32);
        }
        if let Some(existing) = next_templates.find(name_slice) {
            if existing.builtin {
                return Err(Error::CapDenied as u32);
            }
            return Err(Error::InvalidArg as u32);
        }
        let caps_end = pos.checked_add(4).ok_or(Error::InvalidArg as u32)?;
        let caps_slice = bytes.get(pos..caps_end).ok_or(Error::InvalidArg as u32)?;
        let caps = u32::from_le_bytes([caps_slice[0], caps_slice[1], caps_slice[2], caps_slice[3]]);
        pos = caps_end;

        let ttl_end = pos.checked_add(4).ok_or(Error::InvalidArg as u32)?;
        let ttl_slice = bytes.get(pos..ttl_end).ok_or(Error::InvalidArg as u32)?;
        let ttl_ms = u32::from_le_bytes([ttl_slice[0], ttl_slice[1], ttl_slice[2], ttl_slice[3]]);
        pos = ttl_end;

        let mut name = [0u8; MAX_TEMPLATE_NAME];
        name[..name_len].copy_from_slice(name_slice);
        let tmpl = CapTemplate {
            name,
            name_len: name_len_u8,
            caps,
            ttl_ms,
            builtin: false,
        };
        // 按绝对硬上限校验（拒绝永久 safe_access、未知位、越界 TTL 及覆写内建模板）；
        // 动态 max_safe_ttl_ms 仍在 apply 时强制校验，避免收紧 max_safe_ttl_ms 后冷重启整表失效。
        next_templates
            .register(tmpl, MAX_SAFE_TTL_CEILING_MS)
            .map_err(|e| e.to_error() as u32)?;
    }

    if pos != bytes.len() {
        return Err(Error::InvalidArg as u32);
    }

    gate.policy.max_safe_ttl_ms = max_safe_ttl_ms;
    gate.policy.user_caps = user_caps;
    gate.policy.allow_experimental = allow_raw == 1;
    gate.policy.ws_quota_blocks = [ws_quota_blocks; MAX_WORKSPACES];
    gate.persisted_ws_quota = ws_quota_blocks;
    *templates = next_templates;
    Ok(())
}

// ---------------------------------------------------------------------------
// ADR-T8 声明式“下次启动生效”蓝图零堆分配线协议编解码（严格对齐 `lore_store::blueprint_store` `SBP\x01`）
// ---------------------------------------------------------------------------

pub const BLUEPRINT_MAGIC: [u8; 4] = *b"SBP\x01";
pub const BLUEPRINT_HEADER_LEN: usize = 20;
pub const MAX_BLUEPRINT_PKGS: usize = 4;
pub const BLUEPRINT_WIRE_MAX: usize = BLUEPRINT_HEADER_LEN + MAX_BLUEPRINT_PKGS * 32;

pub const BP_FLAG_HAS_PACKAGES: u8 = 1 << 0;
pub const BP_FLAG_HAS_EXP: u8 = 1 << 1;
pub const BP_FLAG_HAS_MAX_TTL: u8 = 1 << 2;
pub const BP_FLAG_HAS_USER_CAPS: u8 = 1 << 3;
pub const BP_ALL_FLAGS: u8 =
    BP_FLAG_HAS_PACKAGES | BP_FLAG_HAS_EXP | BP_FLAG_HAS_MAX_TTL | BP_FLAG_HAS_USER_CAPS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlueprintWire {
    pub revision: u32,
    pub flags: u8,
    pub allow_experimental: bool,
    pub max_safe_ttl_ms: u32,
    pub user_caps: u32,
    pub pkg_count: u8,
    pub pkg_revisions: [[u8; 32]; MAX_BLUEPRINT_PKGS],
}

impl BlueprintWire {
    pub const EMPTY: Self = Self {
        revision: 0,
        flags: 0,
        allow_experimental: false,
        max_safe_ttl_ms: 0,
        user_caps: 0,
        pkg_count: 0,
        pkg_revisions: [[0; 32]; MAX_BLUEPRINT_PKGS],
    };
}

pub fn encode_blueprint_wire(bp: &BlueprintWire, out: &mut [u8]) -> Result<usize, Error> {
    if bp.revision == 0 || bp.flags == 0 || (bp.flags & !BP_ALL_FLAGS) != 0 {
        return Err(Error::InvalidArg);
    }
    let pkg_count = if (bp.flags & BP_FLAG_HAS_PACKAGES) != 0 {
        let c = bp.pkg_count as usize;
        if c > MAX_BLUEPRINT_PKGS {
            return Err(Error::InvalidArg);
        }
        c
    } else {
        if bp.pkg_count != 0 {
            return Err(Error::InvalidArg);
        }
        0
    };
    if (bp.flags & BP_FLAG_HAS_MAX_TTL) != 0
        && !(MIN_SAFE_TTL_MS..=MAX_SAFE_TTL_CEILING_MS).contains(&bp.max_safe_ttl_ms)
    {
        return Err(Error::InvalidArg);
    }
    if (bp.flags & BP_FLAG_HAS_USER_CAPS) != 0 && (bp.user_caps & !PERMANENT_USER_CAP_MASK) != 0 {
        return Err(Error::InvalidArg);
    }
    let total = BLUEPRINT_HEADER_LEN + pkg_count * 32;
    if out.len() < total {
        return Err(Error::NoSpace);
    }
    let mut sorted = [[0u8; 32]; MAX_BLUEPRINT_PKGS];
    sorted[..pkg_count].copy_from_slice(&bp.pkg_revisions[..pkg_count]);
    for i in 1..pkg_count {
        let mut j = i;
        while j > 0 && sorted[j - 1] > sorted[j] {
            sorted.swap(j - 1, j);
            j -= 1;
        }
    }
    for i in 1..pkg_count {
        if sorted[i - 1] == sorted[i] {
            return Err(Error::InvalidArg);
        }
    }
    let exp_u8 = if (bp.flags & BP_FLAG_HAS_EXP) != 0 {
        u8::from(bp.allow_experimental)
    } else {
        0
    };
    let ttl = if (bp.flags & BP_FLAG_HAS_MAX_TTL) != 0 {
        bp.max_safe_ttl_ms
    } else {
        0
    };
    let ucaps = if (bp.flags & BP_FLAG_HAS_USER_CAPS) != 0 {
        bp.user_caps
    } else {
        0
    };
    out[..4].copy_from_slice(&BLUEPRINT_MAGIC);
    out[4] = bp.flags;
    out[5] = exp_u8;
    out[6] = pkg_count as u8;
    out[7] = 0;
    out[8..12].copy_from_slice(&bp.revision.to_le_bytes());
    out[12..16].copy_from_slice(&ttl.to_le_bytes());
    out[16..20].copy_from_slice(&ucaps.to_le_bytes());
    for (i, rev) in sorted.iter().take(pkg_count).enumerate() {
        let off = BLUEPRINT_HEADER_LEN + i * 32;
        out[off..off + 32].copy_from_slice(rev);
    }
    Ok(total)
}

pub fn decode_blueprint_wire(bytes: &[u8]) -> Result<BlueprintWire, Error> {
    if bytes.len() < BLUEPRINT_HEADER_LEN || bytes[..4] != BLUEPRINT_MAGIC {
        return Err(Error::InvalidArg);
    }
    let flags = bytes[4];
    if flags == 0 || (flags & !BP_ALL_FLAGS) != 0 {
        return Err(Error::InvalidArg);
    }
    let exp_raw = bytes[5];
    if exp_raw > 1 || ((flags & BP_FLAG_HAS_EXP) == 0 && exp_raw != 0) {
        return Err(Error::InvalidArg);
    }
    let pkg_count = bytes[6] as usize;
    if pkg_count > MAX_BLUEPRINT_PKGS || ((flags & BP_FLAG_HAS_PACKAGES) == 0 && pkg_count != 0) {
        return Err(Error::InvalidArg);
    }
    if bytes[7] != 0 {
        return Err(Error::InvalidArg);
    }
    let revision = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
    if revision == 0 {
        return Err(Error::InvalidArg);
    }
    let max_safe_ttl_ms = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    if (flags & BP_FLAG_HAS_MAX_TTL) != 0 {
        if !(MIN_SAFE_TTL_MS..=MAX_SAFE_TTL_CEILING_MS).contains(&max_safe_ttl_ms) {
            return Err(Error::InvalidArg);
        }
    } else if max_safe_ttl_ms != 0 {
        return Err(Error::InvalidArg);
    }
    let user_caps = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    if (flags & BP_FLAG_HAS_USER_CAPS) != 0 {
        if (user_caps & !PERMANENT_USER_CAP_MASK) != 0 {
            return Err(Error::InvalidArg);
        }
    } else if user_caps != 0 {
        return Err(Error::InvalidArg);
    }
    if bytes.len() != BLUEPRINT_HEADER_LEN + pkg_count * 32 {
        return Err(Error::InvalidArg);
    }
    let mut pkg_revisions = [[0u8; 32]; MAX_BLUEPRINT_PKGS];
    for i in 0..pkg_count {
        let off = BLUEPRINT_HEADER_LEN + i * 32;
        pkg_revisions[i].copy_from_slice(&bytes[off..off + 32]);
        if i > 0 && pkg_revisions[i - 1] >= pkg_revisions[i] {
            return Err(Error::InvalidArg);
        }
    }
    Ok(BlueprintWire {
        revision,
        flags,
        allow_experimental: exp_raw == 1,
        max_safe_ttl_ms,
        user_caps,
        pkg_count: pkg_count as u8,
        pkg_revisions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_templates_comments_whitespace_and_none() {
        let src = b"\
# Comment line
   
  name = safe-edit_1  
caps = store_read, ipc_use, fs_read, fs_write, safe_access
  ttl_ms = 5000\r\n";
        let t = parse_template(src).unwrap();
        assert_eq!(t.name_bytes(), b"safe-edit_1");
        assert_eq!(t.caps, ALL_USER_CAP_MASK);
        assert_eq!(t.ttl_ms, 5000);
        assert!(!t.builtin);
        assert_eq!(t.validate(DEFAULT_MAX_SAFE_TTL_MS), Ok(()));

        let none_tmpl = parse_template(b"name = empty\ncaps = none\n").unwrap();
        assert_eq!(none_tmpl.name_bytes(), b"empty");
        assert_eq!(none_tmpl.caps, 0);
        assert_eq!(none_tmpl.ttl_ms, 0);

        let empty_caps = parse_template(b"name = zero\ncaps =   \n").unwrap();
        assert_eq!(empty_caps.caps, 0);
    }

    #[test]
    fn parse_rejects_malformed_unknown_duplicate_missing_and_bad_names() {
        assert_eq!(parse_template(b"name no_equals"), Err(TemplateError::InvalidSyntax));
        assert_eq!(
            parse_template(b"name = a\ncaps = ipc_use\nextra = 1\n"),
            Err(TemplateError::UnknownKey)
        );
        assert_eq!(
            parse_template(b"name = a\nname = b\ncaps = ipc_use\n"),
            Err(TemplateError::DuplicateKey)
        );
        assert_eq!(
            parse_template(b"name = a\ncaps = ipc_use\ncaps = fs_read\n"),
            Err(TemplateError::DuplicateKey)
        );
        assert_eq!(
            parse_template(b"name = a\ncaps = ipc_use\nttl_ms = 0\nttl_ms = 0\n"),
            Err(TemplateError::DuplicateKey)
        );
        assert_eq!(parse_template(b"name = a\n"), Err(TemplateError::MissingField));
        assert_eq!(parse_template(b"caps = ipc_use\n"), Err(TemplateError::MissingField));
        assert_eq!(
            parse_template(b"name = bad/name\ncaps = ipc_use\n"),
            Err(TemplateError::InvalidName)
        );
        assert_eq!(
            parse_template(b"name = \ncaps = ipc_use\n"),
            Err(TemplateError::InvalidName)
        );
        assert_eq!(
            parse_template(b"name = 1234567890123456789012345\ncaps = ipc_use\n"),
            Err(TemplateError::InvalidName)
        );
        assert_eq!(
            parse_template(b"name = ok\ncaps = root_sudo\n"),
            Err(TemplateError::UnknownCap)
        );
        assert_eq!(
            parse_template(b"name = ok\ncaps = none, fs_read\n"),
            Err(TemplateError::UnknownCap)
        );
        assert_eq!(
            parse_template(b"name = ok\ncaps = fs_read,\n"),
            Err(TemplateError::UnknownCap)
        );
        assert_eq!(
            parse_template(b"name = ok\ncaps = fs_read\nttl_ms = abc\n"),
            Err(TemplateError::InvalidNumber)
        );
    }

    #[test]
    fn permanent_safe_access_and_policy_ceiling_are_rejected() {
        // safe_access with ttl_ms = 0 (default or explicit) MUST fail.
        assert_eq!(
            parse_template(b"name = perm\ncaps = fs_read, safe_access\n"),
            Err(TemplateError::SafeRequiresTtl)
        );
        assert_eq!(
            parse_template(b"name = perm\ncaps = fs_read, safe_access\nttl_ms = 0\n"),
            Err(TemplateError::SafeRequiresTtl)
        );
        assert_eq!(
            parse_template(b"name = short\ncaps = safe_access\nttl_ms = 999\n"),
            Err(TemplateError::SafeRequiresTtl)
        );
        // Exceeding hard ceiling rejected at parse time.
        assert_eq!(
            parse_template(b"name = huge\ncaps = safe_access\nttl_ms = 300001\n"),
            Err(TemplateError::TtlExceedsPolicy)
        );
        // Valid under hard ceiling, rejected when policy max_safe_ttl_ms is tightened.
        let t = parse_template(b"name = long\ncaps = fs_read, safe_access\nttl_ms = 20000\n")
            .unwrap();
        assert_eq!(t.validate(60_000), Ok(()));
        assert_eq!(t.validate(10_000), Err(TemplateError::TtlExceedsPolicy));

        // Unknown cap bit directly in struct rejected by validate().
        let mut raw = t;
        raw.caps |= 1 << 10;
        assert_eq!(raw.validate(60_000), Err(TemplateError::UnknownCapBit));
    }

    #[test]
    fn template_table_builtins_immutable_custom_replace_and_full() {
        let mut table = TemplateTable::new();
        assert_eq!(table.len(), 3);
        assert!(!table.is_empty());

        let min = table.find(b"minimal").unwrap();
        assert_eq!(min.caps, CAP_IPC_USE);
        assert!(min.builtin);
        let ro = table.find(b"readonly").unwrap();
        assert_eq!(ro.caps, CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ);
        assert!(ro.builtin);
        let std = table.find(b"standard").unwrap();
        assert_eq!(
            std.caps,
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ | CAP_FS_WRITE
        );
        assert!(std.builtin);

        // Cannot overwrite built-in template (even if caller sets builtin=true).
        let mut hijack = parse_template(b"name = readonly\ncaps = ipc_use\n").unwrap();
        hijack.builtin = true;
        assert_eq!(
            table.register(hijack, DEFAULT_MAX_SAFE_TTL_MS),
            Err(TemplateError::BuiltinImmutable)
        );
        assert_eq!(
            table.find(b"readonly").unwrap().caps,
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ
        );

        // Register custom template and replace it in-place without growing count.
        let c1 = parse_template(b"name = custom0\ncaps = fs_read\n").unwrap();
        table.register(c1, DEFAULT_MAX_SAFE_TTL_MS).unwrap();
        assert_eq!(table.len(), 4);
        assert!(!table.find(b"custom0").unwrap().builtin);

        let c1_v2 = parse_template(b"name = custom0\ncaps = fs_read, fs_write\n").unwrap();
        table.register(c1_v2, DEFAULT_MAX_SAFE_TTL_MS).unwrap();
        assert_eq!(table.len(), 4);
        assert_eq!(
            table.find(b"custom0").unwrap().caps,
            CAP_FS_READ | CAP_FS_WRITE
        );

        // Fill remaining 8 slots (total = MAX_TEMPLATES = 12).
        for i in 1..=(MAX_TEMPLATES - 4) {
            let mut src = [0u8; 40];
            let mut n = 0;
            for &b in b"name = slot_" {
                src[n] = b;
                n += 1;
            }
            src[n] = b'0' + (i as u8);
            n += 1;
            for &b in b"\ncaps = ipc_use\n" {
                src[n] = b;
                n += 1;
            }
            let t = parse_template(&src[..n]).unwrap();
            table.register(t, DEFAULT_MAX_SAFE_TTL_MS).unwrap();
        }
        assert_eq!(table.len(), MAX_TEMPLATES);

        // 13th distinct template -> TableFull.
        let overflow = parse_template(b"name = overflow\ncaps = ipc_use\n").unwrap();
        assert_eq!(
            table.register(overflow, DEFAULT_MAX_SAFE_TTL_MS),
            Err(TemplateError::TableFull)
        );
        // Updating an existing custom slot still succeeds even when table is full.
        table.register(c1, DEFAULT_MAX_SAFE_TTL_MS).unwrap();
        assert_eq!(table.len(), MAX_TEMPLATES);
    }

    #[test]
    fn system_gate_ticket_lifecycle_and_adversarial_rejections() {
        let mut gate = SystemGate::new();
        assert_eq!(gate.policy.max_safe_ttl_ms, DEFAULT_MAX_SAFE_TTL_MS);
        assert_eq!(gate.policy.user_caps, BASE_CAP_MASK);

        // Unknown op rejected at ticket issuance.
        assert_eq!(gate.issue_ticket(9, 99, 1000), Err(Error::InvalidArg as u32));

        // Happy path: issue and consume within TTL.
        let (tok, dl) = gate
            .issue_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, 1_000_000)
            .unwrap();
        assert_ne!(tok, 0);
        assert_eq!(dl, 1_000_000 + SYSTEM_TICKET_TTL_TICKS);

        // Wrong caller -> CapDenied (ticket remains intact until matching consumption).
        assert_eq!(
            gate.consume_ticket(10, SYS_OP_SET_MAX_SAFE_TTL, tok, 1_000_100),
            Err(Error::CapDenied as u32)
        );
        // Wrong op -> CapDenied.
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_USER_CAPS, tok, 1_000_100),
            Err(Error::CapDenied as u32)
        );
        // Forged / zero token -> CapDenied.
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, 0, 1_000_100),
            Err(Error::CapDenied as u32)
        );
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, tok ^ 1, 1_000_100),
            Err(Error::CapDenied as u32)
        );

        // Exact match at boundary (now == deadline) succeeds.
        assert_eq!(gate.consume_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, tok, dl), Ok(()));

        // Replay of the exact same ticket MUST fail with CapDenied.
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, tok, dl),
            Err(Error::CapDenied as u32)
        );

        // Expired ticket returns CapExpired and is consumed so subsequent retry returns CapDenied.
        let (tok2, dl2) = gate
            .issue_ticket(9, SYS_OP_SET_USER_CAPS, 5_000_000)
            .unwrap();
        assert_ne!(tok2, tok);
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_USER_CAPS, tok2, dl2 + 1),
            Err(Error::CapExpired as u32)
        );
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_USER_CAPS, tok2, dl2),
            Err(Error::CapDenied as u32)
        );

        // Issuing a new ticket supersedes an unredeemed older ticket.
        let (old_tok, _) = gate
            .issue_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, 6_000_000)
            .unwrap();
        let (new_tok, new_dl) = gate
            .issue_ticket(9, SYS_OP_SET_WS_QUOTA, 6_000_100)
            .unwrap();
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_MAX_SAFE_TTL, old_tok, 6_000_200),
            Err(Error::CapDenied as u32)
        );
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_WS_QUOTA, new_tok, new_dl),
            Ok(())
        );
    }

    #[test]
    fn system_gate_policy_mutations_and_enforcement_bounds() {
        let mut gate = SystemGate::new();

        // max_safe_ttl_ms bounds [1_000, 300_000].
        assert_eq!(gate.apply_max_safe_ttl(0), Err(Error::InvalidArg as u32));
        assert_eq!(gate.apply_max_safe_ttl(999), Err(Error::InvalidArg as u32));
        assert_eq!(
            gate.apply_max_safe_ttl(MAX_SAFE_TTL_CEILING_MS + 1),
            Err(Error::InvalidArg as u32)
        );
        assert_eq!(gate.apply_max_safe_ttl(10_000), Ok(DEFAULT_MAX_SAFE_TTL_MS));
        assert_eq!(gate.policy.max_safe_ttl_ms, 10_000);

        // Safe deadline check enforces tightened max_safe_ttl_ms immediately.
        let now = 1_000_000u64;
        assert_eq!(gate.check_safe_deadline(now, now), Err(Error::InvalidArg));
        assert_eq!(
            gate.check_safe_deadline(now, now + ms_to_ticks(10_000)),
            Ok(())
        );
        assert_eq!(
            gate.check_safe_deadline(now, now + ms_to_ticks(10_001)),
            Err(Error::InvalidArg)
        );

        // user_caps rejects CAP_SAFE_ACCESS and unknown bits.
        assert_eq!(
            gate.apply_user_caps(ALL_USER_CAP_MASK),
            Err(Error::InvalidArg as u32)
        );
        assert_eq!(
            gate.apply_user_caps(CAP_SAFE_ACCESS),
            Err(Error::InvalidArg as u32)
        );
        assert_eq!(gate.apply_user_caps(1 << 8), Err(Error::InvalidArg as u32));
        assert_eq!(
            gate.apply_user_caps(PERMANENT_USER_CAP_MASK),
            Ok(BASE_CAP_MASK)
        );
        assert_eq!(gate.policy.user_caps, PERMANENT_USER_CAP_MASK);
        gate.revoke_user_caps(CAP_FS_WRITE);
        assert_eq!(
            gate.policy.user_caps,
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ
        );

        // ws_quota bounds & grow enforcement.
        assert_eq!(gate.apply_ws_quota(8, 4), Err(Error::InvalidArg as u32));
        assert_eq!(gate.apply_ws_quota(2, 0), Err(Error::InvalidArg as u32));
        assert_eq!(gate.check_ws_grow(2, 1, 10), Ok(())); // 0 = no extra PM ceiling yet
        assert_eq!(gate.apply_ws_quota(2, 3), Ok(0));
        assert_eq!(gate.check_ws_grow(2, 1, 2), Ok(()));
        assert_eq!(gate.check_ws_grow(2, 1, 3), Err(Error::NoSpace));
        assert_eq!(gate.apply_ws_quota(2, 16), Ok(3));
        assert_eq!(gate.check_ws_grow(2, 1, 3), Ok(()));

        // K4×S2 allow_experimental policy: default off, accepts 0|1, rejects >1, audited via ticket.
        assert!(!gate.policy.allow_experimental);
        assert_eq!(
            gate.apply_allow_experimental(2),
            Err(Error::InvalidArg as u32)
        );
        let (tok_exp, dl_exp) = gate
            .issue_ticket(9, SYS_OP_SET_EXPERIMENTAL, 7_000_000)
            .unwrap();
        assert_eq!(
            gate.consume_ticket(9, SYS_OP_SET_EXPERIMENTAL, tok_exp, dl_exp),
            Ok(())
        );
        assert_eq!(gate.apply_allow_experimental(1), Ok(false));
        assert!(gate.policy.allow_experimental);
        assert_eq!(gate.apply_allow_experimental(0), Ok(true));
        assert!(!gate.policy.allow_experimental);
    }

    #[test]
    fn wire_codecs_roundtrip_full_24_byte_names_inside_32_byte_payload() {
        let max_name = b"tmpl_24_bytes_exact_0123";
        assert_eq!(max_name.len(), MAX_TEMPLATE_NAME);
        let mut tmpl = CapTemplate::EMPTY;
        tmpl.name.copy_from_slice(max_name);
        tmpl.name_len = MAX_TEMPLATE_NAME as u8;
        tmpl.caps = ALL_USER_CAP_MASK;
        tmpl.ttl_ms = 45_678;
        tmpl.builtin = true;

        let mut payload = [0u8; 32];
        encode_tmpl_get_req(&mut payload, 7);
        assert_eq!(payload[0], CMD_CAP_TEMPLATE);
        assert_eq!(tmpl_sub_op(&payload), TMPL_OP_GET);
        assert_eq!(u32::from_le_bytes(payload[4..8].try_into().unwrap()), 7);

        encode_tmpl_get_reply(&mut payload, Error::Success, 12, Some(&tmpl));
        let (st, total, decoded) = decode_tmpl_get_reply(&payload).unwrap();
        assert_eq!(st, Error::Success);
        assert_eq!(total, 12);
        assert_eq!(decoded, tmpl);

        encode_tmpl_get_reply(&mut payload, Error::NotFound, 3, None);
        let (st2, total2, _) = decode_tmpl_get_reply(&payload).unwrap();
        assert_eq!(st2, Error::NotFound);
        assert_eq!(total2, 3);

        encode_tmpl_register_req(&mut payload, &tmpl);
        assert_eq!(tmpl_sub_op(&payload), TMPL_OP_REGISTER);
        let reg = decode_tmpl_register_req(&payload).unwrap();
        assert_eq!(reg.name_bytes(), max_name);
        assert_eq!(reg.caps, ALL_USER_CAP_MASK);
        assert_eq!(reg.ttl_ms, 45_678);
        assert!(!reg.builtin);

        assert!(encode_tmpl_apply_req(&mut payload, 8, max_name));
        assert_eq!(tmpl_sub_op(&payload), TMPL_OP_APPLY);
        let (pid, name_buf, name_len) = decode_tmpl_apply_req(&payload).unwrap();
        assert_eq!(pid, 8);
        assert_eq!(&name_buf[..name_len as usize], max_name);
        assert!(!encode_tmpl_apply_req(&mut payload, 8, b""));
        assert!(!encode_tmpl_apply_req(&mut payload, 8, b"1234567890123456789012345"));
    }

    #[test]
    fn parse_u32_mask_accepts_hex_and_dec_and_rejects_invalid() {
        assert_eq!(parse_u32_mask("0x0f"), Some(0x0f));
        assert_eq!(parse_u32_mask("0X1F"), Some(0x1f));
        assert_eq!(parse_u32_mask("0x0"), Some(0));
        assert_eq!(parse_u32_mask("15"), Some(15));
        assert_eq!(parse_u32_mask("0"), Some(0));
        assert_eq!(parse_u32_mask(""), None);
        assert_eq!(parse_u32_mask("0x"), None);
        assert_eq!(parse_u32_mask("0x123456789"), None);
        assert_eq!(parse_u32_mask("0xg"), None);
        assert_eq!(parse_u32_mask("-1"), None);
    }

    #[test]
    fn policy_wire_matches_lore_store_policy_store_both_directions() {
        extern crate alloc;
        use alloc::string::String;
        use alloc::vec;
        use lore_store::{
            decode_policy as lore_decode, encode_policy as lore_encode, PersistedPolicy,
            PersistedTemplate,
        };

        // 1. Encode via cap_policy::encode_policy_wire (unsorted registration order) -> decode via lore_store::decode_policy
        let mut gate = SystemGate::new();
        gate.apply_max_safe_ttl(45_000).unwrap();
        gate.apply_user_caps(CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ)
            .unwrap();
        gate.apply_ws_quota(2, 16).unwrap();
        gate.apply_allow_experimental(1).unwrap();

        let mut table = TemplateTable::new();
        let t_z = parse_template(b"name = z_ops\ncaps = fs_read, safe_access\nttl_ms = 5000\n")
            .unwrap();
        let t_a = parse_template(b"name = a-dev\ncaps = store_read, ipc_use, fs_read\n").unwrap();
        table.register(t_z, gate.policy.max_safe_ttl_ms).unwrap();
        table.register(t_a, gate.policy.max_safe_ttl_ms).unwrap();

        let mut wire = [0u8; POLICY_WIRE_MAX];
        let len = encode_policy_wire(&gate, &table, &mut wire).unwrap();

        // Buffer too small must return None.
        assert_eq!(encode_policy_wire(&gate, &table, &mut wire[..len - 1]), None);

        let lore_decoded = lore_decode(&wire[..len]).expect("lore_store must decode wire bytes");
        assert_eq!(lore_decoded.max_safe_ttl_ms, 45_000);
        assert_eq!(
            lore_decoded.user_caps,
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ
        );
        assert_eq!(lore_decoded.ws_quota_blocks, 16);
        assert!(lore_decoded.allow_experimental);
        assert_eq!(lore_decoded.templates.len(), 2);
        assert_eq!(lore_decoded.templates[0].name, "a-dev");
        assert_eq!(
            lore_decoded.templates[0].caps,
            CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ
        );
        assert_eq!(lore_decoded.templates[0].ttl_ms, 0);
        assert_eq!(lore_decoded.templates[1].name, "z_ops");
        assert_eq!(
            lore_decoded.templates[1].caps,
            CAP_FS_READ | CAP_SAFE_ACCESS
        );
        assert_eq!(lore_decoded.templates[1].ttl_ms, 5000);

        // Byte-for-byte identity with lore_store::encode_policy.
        let lore_reencoded = lore_encode(&lore_decoded).unwrap();
        assert_eq!(&wire[..len], lore_reencoded.as_slice());

        // 2. Encode via lore_store::encode_policy -> restore via cap_policy::decode_policy_wire
        let from_lore = PersistedPolicy {
            max_safe_ttl_ms: 20_000,
            user_caps: PERMANENT_USER_CAP_MASK,
            ws_quota_blocks: 32,
            allow_experimental: true,
            templates: vec![
                PersistedTemplate {
                    name: String::from("safe_op"),
                    caps: CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS,
                    ttl_ms: 15_000,
                },
                PersistedTemplate {
                    name: String::from("audit-ro"),
                    caps: CAP_FS_READ,
                    ttl_ms: 0,
                },
            ],
        };
        let lore_bytes = lore_encode(&from_lore).unwrap();

        let mut restored_gate = SystemGate::new();
        let mut restored_table = TemplateTable::new();
        decode_policy_wire(&lore_bytes, &mut restored_gate, &mut restored_table).unwrap();

        assert_eq!(restored_gate.policy.max_safe_ttl_ms, 20_000);
        assert_eq!(restored_gate.policy.user_caps, PERMANENT_USER_CAP_MASK);
        assert!(restored_gate.policy.allow_experimental);
        assert_eq!(restored_gate.check_ws_grow(2, 20, 12), Ok(()));
        assert_eq!(restored_gate.check_ws_grow(2, 20, 13), Err(Error::NoSpace));
        assert_eq!(restored_table.len(), 5); // 3 built-ins + 2 custom
        assert!(restored_table.find(b"minimal").unwrap().builtin);
        assert!(restored_table.find(b"readonly").unwrap().builtin);
        assert!(restored_table.find(b"standard").unwrap().builtin);
        let ro = restored_table.find(b"audit-ro").unwrap();
        assert!(!ro.builtin);
        assert_eq!(ro.caps, CAP_FS_READ);
        assert_eq!(ro.ttl_ms, 0);
        let safe = restored_table.find(b"safe_op").unwrap();
        assert!(!safe.builtin);
        assert_eq!(safe.caps, CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS);
        assert_eq!(safe.ttl_ms, 15_000);

        // Re-encoding after restore is byte-identical (sector deduplication invariant).
        let mut rewire = [0u8; POLICY_WIRE_MAX];
        let relen = encode_policy_wire(&restored_gate, &restored_table, &mut rewire).unwrap();
        assert_eq!(&rewire[..relen], lore_bytes.as_slice());

        // Subsequent ws_quota update overrides restored persisted_ws_quota cleanly.
        restored_gate.apply_ws_quota(2, 64).unwrap();
        let relen2 = encode_policy_wire(&restored_gate, &restored_table, &mut rewire).unwrap();
        assert_eq!(lore_decode(&rewire[..relen2]).unwrap().ws_quota_blocks, 64);
    }

    #[test]
    fn policy_wire_decode_enforces_security_bounds_and_atomicity() {
        extern crate alloc;
        use alloc::string::String;
        use alloc::vec;
        use lore_store::{encode_policy as lore_encode, PersistedPolicy, PersistedTemplate};

        let mut gate = SystemGate::new();
        let mut table = TemplateTable::new();
        let initial_policy = gate.policy;

        // Helper asserting decode failure leaves gate and table untouched.
        let mut assert_rejected = |wire: &[u8], expected_err: u32| {
            let res = decode_policy_wire(wire, &mut gate, &mut table);
            assert_eq!(res, Err(expected_err));
            assert_eq!(gate.policy, initial_policy);
            assert_eq!(table.len(), 3);
        };

        // 1. Permanent CAP_SAFE_ACCESS in user_caps rejected.
        let bad_user_caps = lore_encode(&PersistedPolicy {
            max_safe_ttl_ms: 60_000,
            user_caps: PERMANENT_USER_CAP_MASK | CAP_SAFE_ACCESS,
            ws_quota_blocks: 0,
            allow_experimental: false,
            templates: vec![],
        })
        .unwrap();
        assert_rejected(&bad_user_caps, Error::InvalidArg as u32);

        // 2. Permanent CAP_SAFE_ACCESS (ttl_ms = 0) in template rejected.
        let bad_perm_safe_tpl = lore_encode(&PersistedPolicy {
            max_safe_ttl_ms: 60_000,
            user_caps: BASE_CAP_MASK,
            ws_quota_blocks: 0,
            allow_experimental: false,
            templates: vec![PersistedTemplate {
                name: String::from("evil_safe"),
                caps: CAP_FS_READ | CAP_SAFE_ACCESS,
                ttl_ms: 0,
            }],
        })
        .unwrap();
        assert_rejected(&bad_perm_safe_tpl, Error::InvalidArg as u32);

        // 3. Attempting to overwrite built-in template ("readonly") rejected with CapDenied.
        let overwrite_builtin = lore_encode(&PersistedPolicy {
            max_safe_ttl_ms: 60_000,
            user_caps: BASE_CAP_MASK,
            ws_quota_blocks: 0,
            allow_experimental: false,
            templates: vec![
                PersistedTemplate {
                    name: String::from("good_first"),
                    caps: CAP_FS_READ,
                    ttl_ms: 0,
                },
                PersistedTemplate {
                    name: String::from("readonly"),
                    caps: CAP_IPC_USE,
                    ttl_ms: 0,
                },
            ],
        })
        .unwrap();
        assert_rejected(&overwrite_builtin, Error::CapDenied as u32);

        // 4. Out-of-bounds max_safe_ttl_ms rejected.
        for bad_ttl in [0u32, MIN_SAFE_TTL_MS - 1, MAX_SAFE_TTL_CEILING_MS + 1] {
            let bad = lore_encode(&PersistedPolicy {
                max_safe_ttl_ms: bad_ttl,
                user_caps: BASE_CAP_MASK,
                ws_quota_blocks: 0,
                allow_experimental: false,
                templates: vec![],
            })
            .unwrap();
            assert_rejected(&bad, Error::InvalidArg as u32);
        }

        // 5. Unknown cap bit in template rejected.
        let bad_cap_bit = lore_encode(&PersistedPolicy {
            max_safe_ttl_ms: 60_000,
            user_caps: BASE_CAP_MASK,
            ws_quota_blocks: 0,
            allow_experimental: false,
            templates: vec![PersistedTemplate {
                name: String::from("unknown_bit"),
                caps: 1 << 9,
                ttl_ms: 0,
            }],
        })
        .unwrap();
        assert_rejected(&bad_cap_bit, Error::InvalidArg as u32);

        // 6. Malformed header (bad version, reserved != 0, allow_experimental > 1, trailing byte, truncation).
        let mut valid = lore_encode(&PersistedPolicy {
            max_safe_ttl_ms: 30_000,
            user_caps: BASE_CAP_MASK,
            ws_quota_blocks: 8,
            allow_experimental: false,
            templates: vec![],
        })
        .unwrap();
        assert_rejected(&valid[..POLICY_HEADER_LEN - 1], Error::InvalidArg as u32);
        valid[0] = 2;
        assert_rejected(&valid, Error::InvalidArg as u32);
        valid[0] = 1;
        valid[1] = 2;
        assert_rejected(&valid, Error::InvalidArg as u32);
        valid[1] = 0;
        valid[2] = 1;
        assert_rejected(&valid, Error::InvalidArg as u32);
        valid[2] = 0;
        valid.push(0xAA);
        assert_rejected(&valid, Error::InvalidArg as u32);
    }

    #[test]
    fn blueprint_wire_matches_lore_store_blueprint_codec_byte_for_byte() {
        extern crate alloc;
        use lore_store::{
            decode_blueprint as lore_dec, encode_blueprint as lore_enc, Hash, NextBootBlueprint,
        };

        let mut bp = BlueprintWire::EMPTY;
        bp.revision = 5;
        bp.flags = BP_ALL_FLAGS;
        bp.allow_experimental = true;
        bp.max_safe_ttl_ms = 42_000;
        bp.user_caps = CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ;
        bp.pkg_count = 2;
        bp.pkg_revisions[0] = [0x99; 32];
        bp.pkg_revisions[1] = [0x11; 32];

        let mut wire = [0u8; BLUEPRINT_WIRE_MAX];
        let n = encode_blueprint_wire(&bp, &mut wire).unwrap();
        let lore_bp = lore_dec(&wire[..n]).unwrap();
        assert_eq!(
            lore_bp,
            NextBootBlueprint {
                revision: 5,
                packages: Some(alloc::vec![Hash::from([0x11; 32]), Hash::from([0x99; 32])]),
                allow_experimental: Some(true),
                max_safe_ttl_ms: Some(42_000),
                user_caps: Some(CAP_STORE_READ | CAP_IPC_USE | CAP_FS_READ),
            }
        );
        let re = lore_enc(&lore_bp).unwrap();
        assert_eq!(&wire[..n], re.as_slice());
        let round = decode_blueprint_wire(&re).unwrap();
        assert_eq!(round.revision, 5);
        assert_eq!(round.pkg_count, 2);
        assert_eq!(round.pkg_revisions[0], [0x11; 32]);
        assert_eq!(round.pkg_revisions[1], [0x99; 32]);
    }
}
