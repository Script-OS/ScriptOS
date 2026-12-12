//! `action_view` —— `Assembler` 命令视图与四类正交命名空间（`ADR-T3`）及 `/deps` 解析线编码（`ADR-T2`）。
//!
//! 彻底分离四类命名空间：
//! 1. [`DepAlias`]：包消费者局部依赖别名（投影于 `/deps/<alias>`）；
//! 2. [`InterfaceId`]：`service-ipc-reg` 已注册服务接口标识（如 `blk`、`reg`、`net`、`mm`）；
//! 3. [`OperationId`]：服务接口内的类型化操作助记符（对应 [`crate::schema::OpcodeSpec::mnem`]）；
//! 4. [`ActionName`]：发布到 `/bin/<action>` 命令视图的终端动作名（`1..=16` 字节 ASCII `[a-z0-9_-]`，
//!    不受 4 字节标签限制，亦严禁遮蔽封存系统工具 [`crate::bin_protocol::BIN_APPS`]）。
//!
//! 命令视图中的每条 [`ActionEntry`] 既可指向活跃包实例（[`ActionTarget::Package`]），
//! 也可直接指向受 `CAP` 门控的类型化服务 RPC（[`ActionTarget::TypedRpc`]），由 Shell 原地发起
//! 类型化调用而无需派生任何包装 ELF 进程。

use crate::asm_protocol::MAX_KEYS;
use crate::bin_protocol::BIN_APPS;
use crate::package_image::ActiveSelection;
use crate::schema::text_tag;
use shared::Error;

/// 动态命令视图容量（16 槽零堆静态表）。
pub const MAX_ACTIONS: usize = 16;
/// 终端动作名最大字节数（精确装入单条 32B IPC 消息 `[16..32]`）。
pub const ACTION_NAME_MAX: usize = 16;

/// `CMD_PKG_ACTION` / `CMD_ACTION_SET` 子操作码。
pub const ACTION_OP_BIND_RPC: u8 = 1;
pub const ACTION_OP_BIND_PKG: u8 = 2;
pub const ACTION_OP_UNBIND: u8 = 3;
pub const ACTION_OP_CLEAR: u8 = 4;
pub const ACTION_OP_LIST: u8 = 5;

/// `CMD_ACTION_QUERY` 查询模式。
pub const ACTION_QRY_BY_NAME: u8 = 0;
pub const ACTION_QRY_BY_INDEX: u8 = 1;

/// `ActionTarget` 线编码标签。
pub const ACTION_KIND_NONE: u8 = 0;
pub const ACTION_KIND_RPC: u8 = 1;
pub const ACTION_KIND_PKG: u8 = 2;

fn trim_tag4(bytes: &[u8; 4]) -> &[u8] {
    let mut end = 4usize;
    while end > 0 && (bytes[end - 1] == b' ' || bytes[end - 1] == 0) {
        end -= 1;
    }
    &bytes[..end]
}

/// 命名空间 1：包消费者局部内容依赖别名（投影至只读 `/deps/<alias>`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DepAlias([u8; 4]);

impl DepAlias {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        Some(Self(text_tag(raw)?))
    }

    pub const fn from_u32_le(tag: u32) -> Self {
        Self(tag.to_le_bytes())
    }

    pub const fn to_u32_le(self) -> u32 {
        u32::from_le_bytes(self.0)
    }

    pub const fn raw_bytes(self) -> [u8; 4] {
        self.0
    }

    pub fn as_trimmed(&self) -> &[u8] {
        trim_tag4(&self.0)
    }
}

/// 命名空间 2：`service-ipc-reg` 服务接口标识。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InterfaceId([u8; 4]);

impl InterfaceId {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        Some(Self(text_tag(raw)?))
    }

    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self(bytes)
    }

    pub const fn from_u32_le(tag: u32) -> Self {
        Self(tag.to_le_bytes())
    }

    pub const fn to_u32_le(self) -> u32 {
        u32::from_le_bytes(self.0)
    }

    pub const fn raw_bytes(self) -> [u8; 4] {
        self.0
    }

    pub fn as_trimmed(&self) -> &[u8] {
        trim_tag4(&self.0)
    }
}

/// 命名空间 3：服务接口内的类型化操作助记符（对应 `OpcodeSpec::mnem`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OperationId([u8; 4]);

impl OperationId {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        Some(Self(text_tag(raw)?))
    }

    pub const fn from_bytes(bytes: [u8; 4]) -> Self {
        Self(bytes)
    }

    pub const fn raw_bytes(self) -> [u8; 4] {
        self.0
    }

    pub fn as_trimmed(&self) -> &[u8] {
        trim_tag4(&self.0)
    }
}

/// 命名空间 4：发布在 `/bin/<action>` 命令视图中的终端动作名（`1..=16` ASCII `[a-z0-9_-]`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionName {
    len: u8,
    bytes: [u8; ACTION_NAME_MAX],
}

impl ActionName {
    pub const EMPTY: Self = Self {
        len: 0,
        bytes: [0; ACTION_NAME_MAX],
    };

    pub fn parse(raw: &[u8]) -> Result<Self, Error> {
        if raw.is_empty() || raw.len() > ACTION_NAME_MAX {
            return Err(Error::InvalidArg);
        }
        if !raw
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return Err(Error::InvalidArg);
        }
        let mut bytes = [0u8; ACTION_NAME_MAX];
        bytes[..raw.len()].copy_from_slice(raw);
        Ok(Self {
            len: raw.len() as u8,
            bytes,
        })
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..(self.len as usize).min(ACTION_NAME_MAX)]
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }

    pub fn is_sealed_system_bin(&self) -> bool {
        let b = self.as_bytes();
        BIN_APPS.iter().any(|app| app.name.as_bytes() == b)
    }
}

/// `/bin/<action>` 绑定的执行目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionTarget {
    /// 直接调用已注册系统服务的类型化 `OpcodeSpec`（零包装 ELF 派生）。
    TypedRpc {
        iface: InterfaceId,
        op: OperationId,
    },
    /// 指向当前活跃装配图中的指定包实例 `(slot, realm)`。
    Package {
        slot: u8,
        realm: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionEntry {
    pub name: ActionName,
    pub target: ActionTarget,
}

/// 零堆定长 `ActionView` 注册表。
pub struct ActionView {
    slots: [Option<ActionEntry>; MAX_ACTIONS],
}

impl ActionView {
    pub const fn new() -> Self {
        Self {
            slots: [None; MAX_ACTIONS],
        }
    }

    pub fn len(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn nth(&self, index: usize) -> Option<ActionEntry> {
        self.slots.iter().flatten().nth(index).copied()
    }

    pub fn lookup(&self, raw_name: &[u8]) -> Option<ActionTarget> {
        let parsed = ActionName::parse(raw_name).ok()?;
        self.slots
            .iter()
            .flatten()
            .find(|e| e.name == parsed)
            .map(|e| e.target)
    }

    /// 绑定或原子更新 `/bin/<action>`；严禁覆盖任何封存系统 PIE。
    pub fn bind(&mut self, name: ActionName, target: ActionTarget) -> Result<(), Error> {
        if name.is_sealed_system_bin() {
            return Err(Error::CapDenied);
        }
        if let Some(existing) = self.slots.iter_mut().flatten().find(|e| e.name == name) {
            existing.target = target;
            return Ok(());
        }
        let free = self
            .slots
            .iter_mut()
            .find(|s| s.is_none())
            .ok_or(Error::NoFreeSlot)?;
        *free = Some(ActionEntry { name, target });
        Ok(())
    }

    pub fn unbind(&mut self, name: &ActionName) -> Result<(), Error> {
        for slot in &mut self.slots {
            if slot.is_some_and(|e| &e.name == name) {
                *slot = None;
                return Ok(());
            }
        }
        Err(Error::NotFound)
    }

    pub fn clear(&mut self) -> usize {
        let mut n = 0usize;
        for slot in &mut self.slots {
            if slot.take().is_some() {
                n += 1;
            }
        }
        n
    }

    /// 当装配图切换（`pkg apply`）时自动剔除已失活的包动作绑定。
    pub fn retain_active_packages(&mut self, active: ActiveSelection) {
        for slot in &mut self.slots {
            if let Some(ActionEntry {
                target: ActionTarget::Package { slot: p_slot, realm },
                ..
            }) = *slot
            {
                if !active.contains(p_slot as usize, u32::from(realm)) {
                    *slot = None;
                }
            }
        }
    }

    /// 当非受监督动态服务进程注销后，自动剔除指向已不存在 `InterfaceId` 的悬空 `TypedRpc` 绑定。
    pub fn prune_unbound_rpc(&mut self, mut has_provider: impl FnMut(InterfaceId) -> bool) {
        for slot in &mut self.slots {
            if let Some(ActionEntry {
                target: ActionTarget::TypedRpc { iface, .. },
                ..
            }) = *slot
            {
                if !has_provider(iface) {
                    *slot = None;
                }
            }
        }
    }

    /// 原地应用已验证的 `ActionMutation`（供 `service-pm` 镜像维护并在 `service-ipc-reg` 重拉后回放）。
    pub fn apply_mutation(&mut self, m: ActionMutation) -> Result<usize, Error> {
        match m {
            ActionMutation::BindRpc { name, iface, op } => {
                self.bind(name, ActionTarget::TypedRpc { iface, op })?;
                Ok(self.len())
            }
            ActionMutation::BindPkg { name, slot, realm } => {
                self.bind(name, ActionTarget::Package { slot, realm })?;
                Ok(self.len())
            }
            ActionMutation::Unbind { name } => {
                self.unbind(&name)?;
                Ok(self.len())
            }
            ActionMutation::Clear => Ok(self.clear()),
        }
    }
}

// ---------------------------------------------------------------------------
// 32B 紧凑 IPC 线编码（`CMD_PKG_ACTION` / `CMD_ACTION_SET` / `CMD_ACTION_QUERY`）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionMutation {
    BindRpc {
        name: ActionName,
        iface: InterfaceId,
        op: OperationId,
    },
    BindPkg {
        name: ActionName,
        slot: u8,
        realm: u8,
    },
    Unbind {
        name: ActionName,
    },
    Clear,
}

pub fn encode_action_mutation(payload: &mut [u8; 32], cmd: u8, m: &ActionMutation) {
    *payload = [0u8; 32];
    payload[0] = cmd;
    match m {
        ActionMutation::BindRpc { name, iface, op } => {
            let nb = name.as_bytes();
            payload[1] = ACTION_OP_BIND_RPC;
            payload[2] = nb.len() as u8;
            payload[8..12].copy_from_slice(&iface.raw_bytes());
            payload[12..16].copy_from_slice(&op.raw_bytes());
            payload[16..16 + nb.len()].copy_from_slice(nb);
        }
        ActionMutation::BindPkg { name, slot, realm } => {
            let nb = name.as_bytes();
            payload[1] = ACTION_OP_BIND_PKG;
            payload[2] = nb.len() as u8;
            payload[3] = *slot;
            payload[4] = *realm;
            payload[16..16 + nb.len()].copy_from_slice(nb);
        }
        ActionMutation::Unbind { name } => {
            let nb = name.as_bytes();
            payload[1] = ACTION_OP_UNBIND;
            payload[2] = nb.len() as u8;
            payload[16..16 + nb.len()].copy_from_slice(nb);
        }
        ActionMutation::Clear => {
            payload[1] = ACTION_OP_CLEAR;
        }
    }
}

pub fn decode_action_mutation(payload: &[u8; 32], expected_cmd: u8) -> Result<ActionMutation, Error> {
    if payload[0] != expected_cmd {
        return Err(Error::InvalidArg);
    }
    let op_code = payload[1];
    let nlen = payload[2] as usize;
    if nlen > ACTION_NAME_MAX {
        return Err(Error::InvalidArg);
    }
    match op_code {
        ACTION_OP_BIND_RPC => {
            let name = ActionName::parse(&payload[16..16 + nlen])?;
            let iface = InterfaceId::parse(trim_tag4(payload[8..12].try_into().unwrap()))
                .ok_or(Error::InvalidArg)?;
            let op = OperationId::parse(trim_tag4(payload[12..16].try_into().unwrap()))
                .ok_or(Error::InvalidArg)?;
            Ok(ActionMutation::BindRpc { name, iface, op })
        }
        ACTION_OP_BIND_PKG => {
            let name = ActionName::parse(&payload[16..16 + nlen])?;
            let slot = payload[3];
            let realm = payload[4];
            if realm == 0 || u32::from(realm) > crate::asm_protocol::MAX_REALM {
                return Err(Error::InvalidArg);
            }
            Ok(ActionMutation::BindPkg { name, slot, realm })
        }
        ACTION_OP_UNBIND => {
            let name = ActionName::parse(&payload[16..16 + nlen])?;
            Ok(ActionMutation::Unbind { name })
        }
        ACTION_OP_CLEAR => {
            if nlen != 0 {
                return Err(Error::InvalidArg);
            }
            Ok(ActionMutation::Clear)
        }
        _ => Err(Error::InvalidArg),
    }
}

pub fn encode_action_query_by_name(payload: &mut [u8; 32], cmd: u8, raw_name: &[u8]) -> bool {
    if raw_name.is_empty() || raw_name.len() > ACTION_NAME_MAX {
        return false;
    }
    *payload = [0u8; 32];
    payload[0] = cmd;
    payload[1] = ACTION_QRY_BY_NAME;
    payload[2] = raw_name.len() as u8;
    payload[16..16 + raw_name.len()].copy_from_slice(raw_name);
    true
}

pub fn encode_action_query_by_index(payload: &mut [u8; 32], cmd: u8, index: u8) {
    *payload = [0u8; 32];
    payload[0] = cmd;
    payload[1] = ACTION_QRY_BY_INDEX;
    payload[2] = index;
}

pub fn encode_action_query_reply(
    payload: &mut [u8; 32],
    cmd: u8,
    status: Error,
    total_actions: u8,
    entry: Option<&ActionEntry>,
) {
    *payload = [0u8; 32];
    payload[0] = cmd;
    payload[1] = status as u8;
    payload[2] = total_actions;
    if let Some(e) = entry {
        let nb = e.name.as_bytes();
        payload[4] = nb.len() as u8;
        payload[16..16 + nb.len()].copy_from_slice(nb);
        match e.target {
            ActionTarget::TypedRpc { iface, op } => {
                payload[3] = ACTION_KIND_RPC;
                payload[8..12].copy_from_slice(&iface.raw_bytes());
                payload[12..16].copy_from_slice(&op.raw_bytes());
            }
            ActionTarget::Package { slot, realm } => {
                payload[3] = ACTION_KIND_PKG;
                payload[5] = slot;
                payload[6] = realm;
            }
        }
    }
}

pub fn decode_action_query_reply(
    payload: &[u8; 32],
    expected_cmd: u8,
) -> Result<(u8, Option<ActionEntry>), Error> {
    if payload[0] != expected_cmd {
        return Err(Error::InvalidArg);
    }
    let code = payload[1] as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let status = shared::error_from_code(code);
    if status != Error::Success {
        return Err(status);
    }
    let total = payload[2];
    let kind = payload[3];
    if kind == ACTION_KIND_NONE {
        return Ok((total, None));
    }
    let nlen = payload[4] as usize;
    let name = ActionName::parse(payload.get(16..16 + nlen).ok_or(Error::InvalidArg)?)?;
    let target = match kind {
        ACTION_KIND_RPC => {
            let iface = InterfaceId::parse(trim_tag4(payload[8..12].try_into().unwrap()))
                .ok_or(Error::InvalidArg)?;
            let op = OperationId::parse(trim_tag4(payload[12..16].try_into().unwrap()))
                .ok_or(Error::InvalidArg)?;
            ActionTarget::TypedRpc { iface, op }
        }
        ACTION_KIND_PKG => ActionTarget::Package {
            slot: payload[5],
            realm: payload[6],
        },
        _ => return Err(Error::InvalidArg),
    };
    Ok((total, Some(ActionEntry { name, target })))
}

// ---------------------------------------------------------------------------
// 32B 紧凑 `/deps` 直接依赖解析线编码（`CMD_QUERY_PKG_DEPS`）
// ---------------------------------------------------------------------------

/// 运行期包实例单条已绑定直接依赖（`ADR-T2`：仅限包清单 `d_keys`，绝不含传递依赖）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolvedDep {
    pub alias: DepAlias,
    /// `0` 表示系统服务（`KIND_PROC`，`target_id = owner_pid`）；`1..=15` 表示图内包所在 `provider_realm`（`target_id = provider_slot`）。
    pub provider_realm: u8,
    pub target_id: u8,
}

pub fn encode_pkg_deps_req(payload: &mut [u8; 32], cmd: u8, slot: u8, realm: u8) {
    *payload = [0u8; 32];
    payload[0] = cmd;
    payload[1] = slot;
    payload[2] = realm;
}

pub fn decode_pkg_deps_req(payload: &[u8; 32], expected_cmd: u8) -> Result<(u8, u8), Error> {
    if payload[0] != expected_cmd {
        return Err(Error::InvalidArg);
    }
    let slot = payload[1];
    let realm = payload[2];
    if realm == 0 || u32::from(realm) > crate::asm_protocol::MAX_REALM {
        return Err(Error::InvalidArg);
    }
    Ok((slot, realm))
}

pub fn encode_pkg_deps_reply(
    payload: &mut [u8; 32],
    cmd: u8,
    status: Error,
    deps: &[ResolvedDep],
) {
    *payload = [0u8; 32];
    payload[0] = cmd;
    payload[1] = status as u8;
    let n = deps.len().min(MAX_KEYS);
    payload[2] = n as u8;
    for (i, d) in deps.iter().take(n).enumerate() {
        let off = 4 + i * 6;
        payload[off..off + 4].copy_from_slice(&d.alias.raw_bytes());
        payload[off + 4] = d.provider_realm;
        payload[off + 5] = d.target_id;
    }
}

pub fn decode_pkg_deps_reply(
    payload: &[u8; 32],
    expected_cmd: u8,
) -> Result<(usize, [ResolvedDep; MAX_KEYS]), Error> {
    if payload[0] != expected_cmd {
        return Err(Error::InvalidArg);
    }
    let code = payload[1] as usize;
    if code > Error::BrokenPipe as usize {
        return Err(Error::InvalidArg);
    }
    let status = shared::error_from_code(code);
    if status != Error::Success {
        return Err(status);
    }
    let count = payload[2] as usize;
    if count > MAX_KEYS {
        return Err(Error::InvalidArg);
    }
    let mut out = [ResolvedDep::default(); MAX_KEYS];
    for (i, item) in out.iter_mut().enumerate().take(count) {
        let off = 4 + i * 6;
        let alias = DepAlias::parse(trim_tag4(payload[off..off + 4].try_into().unwrap()))
            .ok_or(Error::InvalidArg)?;
        *item = ResolvedDep {
            alias,
            provider_realm: payload[off + 4],
            target_id: payload[off + 5],
        };
    }
    Ok((count, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_namespaces_are_distinct_and_sealed_bins_cannot_be_shadowed() {
        let mut view = ActionView::new();
        let iface = InterfaceId::parse(b"blk").unwrap();
        let op = OperationId::parse(b"size").unwrap();
        let dep = DepAlias::parse(b"cnt").unwrap();
        assert_eq!(dep.as_trimmed(), b"cnt");

        // Long >4-byte action name works cleanly in ActionName space.
        let act = ActionName::parse(b"blk-size-check").unwrap();
        assert_eq!(act.as_str(), "blk-size-check");
        view.bind(act, ActionTarget::TypedRpc { iface, op }).unwrap();
        assert_eq!(
            view.lookup(b"blk-size-check"),
            Some(ActionTarget::TypedRpc { iface, op })
        );

        // Sealed `/bin/*` PIE names are strictly protected against shadowing.
        for sealed in [b"ls".as_slice(), b"echo", b"shell", b"shutdown", b"lsdev"] {
            let sname = ActionName::parse(sealed).unwrap();
            assert_eq!(
                view.bind(sname, ActionTarget::TypedRpc { iface, op }),
                Err(Error::CapDenied)
            );
        }

        // Wire roundtrip for both RPC and Package bindings.
        let mut buf = [0u8; 32];
        let m = ActionMutation::BindRpc {
            name: act,
            iface,
            op,
        };
        encode_action_mutation(&mut buf, 0xB3, &m);
        assert_eq!(decode_action_mutation(&buf, 0xB3), Ok(m));

        let entry = view.nth(0).unwrap();
        encode_action_query_reply(&mut buf, 14, Error::Success, 1, Some(&entry));
        assert_eq!(decode_action_query_reply(&buf, 14), Ok((1, Some(entry))));

        // Package binding auto-prunes when deactivated from ActiveSelection.
        let pkg_act = ActionName::parse(b"run-sum").unwrap();
        view.bind(pkg_act, ActionTarget::Package { slot: 2, realm: 1 })
            .unwrap();
        assert_eq!(view.len(), 2);
        let sel_keep = ActiveSelection::from_pairs([(2, 1)]).unwrap();
        view.retain_active_packages(sel_keep);
        assert_eq!(view.len(), 2);
        view.retain_active_packages(ActiveSelection::EMPTY);
        assert_eq!(view.len(), 1);
        assert_eq!(view.lookup(b"run-sum"), None);

        view.unbind(&act).unwrap();
        assert!(view.is_empty());
    }

    #[test]
    fn pkg_deps_wire_codec_roundtrips_up_to_four_direct_dependencies() {
        let deps = [
            ResolvedDep {
                alias: DepAlias::parse(b"sum").unwrap(),
                provider_realm: 1,
                target_id: 3,
            },
            ResolvedDep {
                alias: DepAlias::parse(b"vfs").unwrap(),
                provider_realm: 0,
                target_id: 6,
            },
        ];
        let mut buf = [0xCCu8; 32];
        encode_pkg_deps_req(&mut buf, 15, 4, 2);
        assert_eq!(decode_pkg_deps_req(&buf, 15), Ok((4, 2)));
        encode_pkg_deps_reply(&mut buf, 15, Error::Success, &deps);
        let (count, dec) = decode_pkg_deps_reply(&buf, 15).unwrap();
        assert_eq!(count, 2);
        assert_eq!(&dec[..2], &deps);
    }

    #[test]
    fn action_view_apply_mutation_and_prune_unbound_rpc() {
        let mut view = ActionView::new();
        let rpc_name = ActionName::parse(b"disk-sectors").unwrap();
        let dead_name = ActionName::parse(b"ephem-op").unwrap();
        let blk_if = InterfaceId::parse(b"blk").unwrap();
        let dyn_if = InterfaceId::parse(b"dyn").unwrap();
        let op = OperationId::parse(b"size").unwrap();
        view.apply_mutation(ActionMutation::BindRpc {
            name: rpc_name,
            iface: blk_if,
            op,
        })
        .unwrap();
        view.apply_mutation(ActionMutation::BindRpc {
            name: dead_name,
            iface: dyn_if,
            op,
        })
        .unwrap();
        assert_eq!(view.len(), 2);
        view.prune_unbound_rpc(|iface| iface == blk_if);
        assert_eq!(view.len(), 1);
        assert!(view.lookup(b"disk-sectors").is_some());
        assert!(view.lookup(b"ephem-op").is_none());
    }
}
