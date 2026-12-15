//! `schema` —— ScriptOS 类型化服务指令契约注册表（「一切皆指令」元数据层）。
//!
//! 为 `service-ipc-reg` 提供紧凑、无堆分配的指令签名描述（`OpcodeSpec`，8 字节/条），
//! 显式记录每条服务指令的操作码、数据面参数类型、返回类型、生命周期通道、三态 IPC 模式与所需的 Capability 门禁位。

use crate::blk_protocol::{self, BLK_PID, NAME_BLK};
use crate::cap_protocol::{self, CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_STORE_READ};
use crate::mm_protocol;
use crate::net_protocol::{self, NAME_NET};
use crate::pm_protocol::{self, IP_PID, MM_PID, PM_PID};
use crate::reg_protocol::{self, CMD_QUERY_SCHEMA, CMD_REG_OP, NAME_MM, NAME_PM, NAME_REG};
use crate::shell_protocol;
use crate::store_protocol::{self, NAME_STOR, ST_PID};
use crate::vfs_protocol::{self, NAME_VFS, VFS_PID};
use shared::Error;

pub const SCHEMA_VERSION: u8 = 1;
pub const MAX_SCHEMA_OPS: usize = 8;

/// K4 接口生命周期通道（压缩编码于 `OpcodeSpec.arg_kind` 高 2 位 `bits 6..=7`，零线协议膨胀）。
pub const CHANNEL_SHIFT: u8 = 6;
pub const ARG_KIND_MASK: u8 = 0x3F;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum InterfaceChannel {
    Stable = 0,
    Experimental = 1,
    Deprecated = 2,
}

/// ADR-T4 三态 IPC 调用模型（压缩编码于 `OpcodeSpec.ret_kind` 高 2 位 `bits 6..=7`，保持 8 字节/条零膨胀）。
pub const IPC_MODE_SHIFT: u8 = 6;
pub const RET_KIND_MASK: u8 = 0x3F;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum IpcMode {
    /// 同步请求-响应 RPC（默认控制面语义）。
    Invoke = 0,
    /// 单向异步投递 / 事件通知（无需阻塞等待业务返回）。
    Send = 1,
    /// 持续流式 / 受控块租约（`BlockLease`）大数据面传输。
    Stream = 2,
}

/// 指令请求数据面类型标签。
pub const ARG_NONE: u8 = 0;
pub const ARG_SCALAR: u8 = 1;
pub const ARG_BLOCK_REF: u8 = 2;
pub const ARG_PAGE_SPEC: u8 = 3;
pub const ARG_CAP_SPEC: u8 = 4;
pub const ARG_SCHEMA_OP: u8 = 5;
/// 一个十进制 u32，编码至请求的 payload[4..8]。
pub const ARG_INLINE_U32: u8 = 6;
/// 一个右侧补空格的四字节标签，编码至 payload[4..8]。
pub const ARG_INLINE_TAG: u8 = 7;
/// 无参数内联文本可调用指令（严格拒绝多余命令行参数，返回标准 `[4..8]=err, [8..24]=2×u64`）。
pub const ARG_INLINE_VOID: u8 = 8;

/// 指令回复类型标签。
pub const RET_STATUS: u8 = 0;
pub const RET_U64_PAIR: u8 = 1;
pub const RET_HASH_REF: u8 = 2;
pub const RET_SCHEMA_PAGE: u8 = 3;

/// 单条服务指令的 8 字节紧凑类型化签名。
/// - `arg_kind` 低 6 位为数据面参数类型，高 2 位（`bits 6..=7`）编码 [`InterfaceChannel`]；
/// - `ret_kind` 低 6 位为返回类型，高 2 位（`bits 6..=7`）编码 [`IpcMode`]。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct OpcodeSpec {
    pub opcode: u8,
    pub arg_kind: u8,
    pub ret_kind: u8,
    pub cap_mask: u8,
    pub mnem: [u8; 4],
}

const _: () = assert!(core::mem::size_of::<OpcodeSpec>() == 8);

impl OpcodeSpec {
    pub const EMPTY: Self = Self {
        opcode: 0,
        arg_kind: 0,
        ret_kind: 0,
        cap_mask: 0,
        mnem: [0; 4],
    };

    pub const fn new(opcode: u8, arg_kind: u8, ret_kind: u8, cap_mask: u8, mnem: [u8; 4]) -> Self {
        Self {
            opcode,
            arg_kind: arg_kind & ARG_KIND_MASK,
            ret_kind: ret_kind & RET_KIND_MASK,
            cap_mask,
            mnem,
        }
    }

    /// 绑定 K4 接口生命周期通道（不改变 8 字节线协议体积）。
    pub const fn with_channel(mut self, ch: InterfaceChannel) -> Self {
        self.arg_kind = (self.arg_kind & ARG_KIND_MASK) | ((ch as u8) << CHANNEL_SHIFT);
        self
    }

    /// 绑定 ADR-T4 三态 IPC 调用模式（`Invoke` / `Send` / `Stream`，不改变 8 字节线协议体积）。
    pub const fn with_mode(mut self, mode: IpcMode) -> Self {
        self.ret_kind = (self.ret_kind & RET_KIND_MASK) | ((mode as u8) << IPC_MODE_SHIFT);
        self
    }

    /// 提取去除通道高 2 位后的基础参数类型标签。
    pub const fn base_arg_kind(self) -> u8 {
        self.arg_kind & ARG_KIND_MASK
    }

    /// 提取去除三态模式高 2 位后的基础返回类型标签。
    pub const fn base_ret_kind(self) -> u8 {
        self.ret_kind & RET_KIND_MASK
    }

    /// 提取 K4 接口生命周期通道（未定义保留位 `3` 按 fail-closed 视为 `Experimental`）。
    pub const fn channel(self) -> InterfaceChannel {
        match self.arg_kind >> CHANNEL_SHIFT {
            0 => InterfaceChannel::Stable,
            2 => InterfaceChannel::Deprecated,
            _ => InterfaceChannel::Experimental,
        }
    }

    pub const fn channel_label(self) -> &'static str {
        match self.channel() {
            InterfaceChannel::Stable => "stable",
            InterfaceChannel::Experimental => "exp",
            InterfaceChannel::Deprecated => "depr",
        }
    }

    /// 提取 ADR-T4 三态 IPC 调用模式。
    pub const fn ipc_mode(self) -> IpcMode {
        match self.ret_kind >> IPC_MODE_SHIFT {
            1 => IpcMode::Send,
            2 => IpcMode::Stream,
            _ => IpcMode::Invoke,
        }
    }

    pub const fn ipc_mode_label(self) -> &'static str {
        match self.ipc_mode() {
            IpcMode::Invoke => "invk",
            IpcMode::Send => "send",
            IpcMode::Stream => "strm",
        }
    }

    pub const fn to_bytes(self) -> [u8; 8] {
        [
            self.opcode,
            self.arg_kind,
            self.ret_kind,
            self.cap_mask,
            self.mnem[0],
            self.mnem[1],
            self.mnem[2],
            self.mnem[3],
        ]
    }

    pub const fn from_bytes(b: [u8; 8]) -> Self {
        Self {
            opcode: b[0],
            arg_kind: b[1],
            ret_kind: b[2],
            cap_mask: b[3],
            mnem: [b[4], b[5], b[6], b[7]],
        }
    }

    pub fn arg_label(&self) -> &'static str {
        match self.base_arg_kind() {
            ARG_NONE | ARG_INLINE_VOID => "void",
            ARG_SCALAR => "u64",
            ARG_BLOCK_REF => "blk",
            ARG_PAGE_SPEC => "page",
            ARG_CAP_SPEC => "cap",
            ARG_SCHEMA_OP => "schm",
            ARG_INLINE_U32 => "u32",
            ARG_INLINE_TAG => "tag4",
            _ => "?",
        }
    }

    pub fn ret_label(&self) -> &'static str {
        match self.base_ret_kind() {
            RET_STATUS => "st",
            RET_U64_PAIR => "u64",
            RET_HASH_REF => "hash",
            RET_SCHEMA_PAGE => "schm",
            _ => "?",
        }
    }

    pub fn text_callable(&self) -> bool {
        matches!(
            self.base_arg_kind(),
            ARG_INLINE_VOID | ARG_INLINE_U32 | ARG_INLINE_TAG
        ) && self.base_ret_kind() == RET_U64_PAIR
            && self.ipc_mode() == IpcMode::Invoke
    }
}

/// 将单个命令词编码为注册表使用的四字节标签。
pub fn text_tag(word: &[u8]) -> Option<[u8; 4]> {
    if word.is_empty() || word.iter().any(u8::is_ascii_whitespace) {
        return None;
    }
    let mut tag = *b"    ";
    tag.get_mut(..word.len())?.copy_from_slice(word);
    Some(tag)
}

/// 根据已发布的内联签名编码请求。无法文本调用的签名返回 NotFound。
pub fn text_request(spec: &OpcodeSpec, args: &[u8], payload: &mut [u8; 32]) -> Result<(), Error> {
    if spec.base_ret_kind() != RET_U64_PAIR || spec.ipc_mode() != IpcMode::Invoke {
        return Err(Error::NotFound);
    }
    let arg = match spec.base_arg_kind() {
        ARG_INLINE_VOID => {
            if args.iter().any(|b| !b.is_ascii_whitespace()) {
                return Err(Error::InvalidArg);
            }
            [0; 4]
        }
        ARG_INLINE_U32 => core::str::from_utf8(args)
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or(Error::InvalidArg)?
            .to_le_bytes(),
        ARG_INLINE_TAG => text_tag(args).ok_or(Error::InvalidArg)?,
        _ => return Err(Error::NotFound),
    };
    *payload = [0; 32];
    payload[0] = spec.opcode;
    payload[4..8].copy_from_slice(&arg);
    Ok(())
}

/// 将 1..=2 条 `OpcodeSpec` 编码入 `CMD_REG_OP` 的 32B 消息载荷。
pub fn encode_reg_op(
    payload: &mut [u8; 32],
    service_tag: u32,
    owner_pid: u32,
    version: u8,
    want_reply: bool,
    specs: &[OpcodeSpec],
) {
    *payload = [0u8; 32];
    let n = specs.len().min(2);
    payload[0] = CMD_REG_OP;
    payload[1] = n as u8;
    payload[2] = version;
    payload[3] = u8::from(want_reply);
    payload[4..8].copy_from_slice(&service_tag.to_le_bytes());
    payload[8..12].copy_from_slice(&owner_pid.to_le_bytes());
    for (i, spec) in specs.iter().take(n).enumerate() {
        let off = 12 + i * 8;
        payload[off..off + 8].copy_from_slice(&spec.to_bytes());
    }
}

pub fn decode_reg_op(payload: &[u8; 32]) -> Option<(u32, u32, u8, bool, usize, [OpcodeSpec; 2])> {
    if payload[0] != CMD_REG_OP {
        return None;
    }
    let count = (payload[1] as usize).min(2);
    if count == 0 {
        return None;
    }
    let version = payload[2];
    let want_reply = payload[3] != 0;
    let tag = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let owner = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
    let mut out = [OpcodeSpec::EMPTY; 2];
    for (i, slot) in out.iter_mut().enumerate().take(count) {
        let off = 12 + i * 8;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&payload[off..off + 8]);
        *slot = OpcodeSpec::from_bytes(raw);
    }
    Some((tag, owner, version, want_reply, count, out))
}

pub fn encode_query_req(payload: &mut [u8; 32], service_idx: u8, op_offset: u8) {
    *payload = [0u8; 32];
    payload[0] = CMD_QUERY_SCHEMA;
    payload[1] = service_idx;
    payload[2] = op_offset;
}

// 高位区分具名回复和包含 0..=2 条签名的普通分页回复。
pub const QUERY_CALL: u8 = 0x80;

/// 具名解析返回同一次查询选中的指令签名与调用方句柄槽。
pub fn encode_call_query(payload: &mut [u8; 32], service_tag: [u8; 4], mnemonic: [u8; 4]) {
    *payload = [0; 32];
    payload[0] = CMD_QUERY_SCHEMA;
    payload[3] = QUERY_CALL;
    payload[4..8].copy_from_slice(&service_tag);
    payload[8..12].copy_from_slice(&mnemonic);
}

pub fn encode_call_reply(payload: &mut [u8; 32], binding: Result<(u32, usize, OpcodeSpec), Error>) {
    *payload = [0; 32];
    payload[0] = CMD_QUERY_SCHEMA;
    payload[3] = QUERY_CALL;
    match binding {
        Ok((owner, slot, spec)) => {
            payload[8..12].copy_from_slice(&owner.to_le_bytes());
            payload[12..16].copy_from_slice(&(slot as u32).to_le_bytes());
            payload[16..24].copy_from_slice(&spec.to_bytes());
        }
        Err(err) => payload[4..8].copy_from_slice(&(err as u32).to_le_bytes()),
    }
}

pub fn decode_call_reply(payload: &[u8; 32]) -> Result<(usize, usize, OpcodeSpec), u32> {
    if payload[0] != CMD_QUERY_SCHEMA || payload[3] != QUERY_CALL {
        return Err(Error::InvalidArg as u32);
    }
    let err = u32::from_le_bytes(payload[4..8].try_into().unwrap());
    if err != 0 {
        return Err(err);
    }
    let owner = u32::from_le_bytes(payload[8..12].try_into().unwrap()) as usize;
    let slot = u32::from_le_bytes(payload[12..16].try_into().unwrap()) as usize;
    let spec = OpcodeSpec::from_bytes(payload[16..24].try_into().unwrap());
    Ok((owner, slot, spec))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SchemaPage {
    pub total_services: u8,
    pub total_ops: u8,
    pub version: u8,
    pub returned_ops: u8,
    pub service_tag: u32,
    pub owner_pid: u32,
    pub ops: [OpcodeSpec; 2],
}

#[allow(clippy::too_many_arguments)]
pub fn encode_query_reply(
    payload: &mut [u8; 32],
    total_services: u8,
    service_tag: u32,
    owner_pid: u32,
    version: u8,
    total_ops: u8,
    slice: &[OpcodeSpec],
) {
    *payload = [0u8; 32];
    let n = slice.len().min(2);
    payload[0] = CMD_QUERY_SCHEMA;
    payload[1] = total_services;
    payload[2] = total_ops;
    payload[3] = (version & 0x0F) | (((n as u8) & 0x0F) << 4);
    payload[4..8].copy_from_slice(&service_tag.to_le_bytes());
    payload[8..12].copy_from_slice(&owner_pid.to_le_bytes());
    for (i, spec) in slice.iter().take(n).enumerate() {
        let off = 12 + i * 8;
        payload[off..off + 8].copy_from_slice(&spec.to_bytes());
    }
}

pub fn decode_query_reply(payload: &[u8; 32]) -> Option<SchemaPage> {
    if payload[0] != CMD_QUERY_SCHEMA {
        return None;
    }
    let total_services = payload[1];
    let total_ops = payload[2];
    let version = payload[3] & 0x0F;
    let returned_ops = (payload[3] >> 4).min(2);
    let service_tag = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let owner_pid = u32::from_le_bytes([payload[8], payload[9], payload[10], payload[11]]);
    let mut ops = [OpcodeSpec::EMPTY; 2];
    for (i, slot) in ops.iter_mut().enumerate().take(returned_ops as usize) {
        let off = 12 + i * 8;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(&payload[off..off + 8]);
        *slot = OpcodeSpec::from_bytes(raw);
    }
    Some(SchemaPage {
        total_services,
        total_ops,
        version,
        returned_ops,
        service_tag,
        owner_pid,
        ops,
    })
}

pub const REG_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(reg_protocol::CMD_REGISTER, ARG_SCALAR, RET_STATUS, 0, *b"reg "),
    OpcodeSpec::new(reg_protocol::CMD_LOOKUP, ARG_INLINE_TAG, RET_U64_PAIR, 0, *b"look"),
    OpcodeSpec::new(CMD_REG_OP, ARG_SCHEMA_OP, RET_STATUS, 0, *b"op  ").with_mode(IpcMode::Send),
    OpcodeSpec::new(CMD_QUERY_SCHEMA, ARG_SCALAR, RET_SCHEMA_PAGE, 0, *b"qry ")
        .with_mode(IpcMode::Stream),
];

pub const MM_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(mm_protocol::CMD_ALLOC, ARG_SCALAR, RET_U64_PAIR, 0, *b"al2m"),
    OpcodeSpec::new(mm_protocol::CMD_FREE, ARG_SCALAR, RET_STATUS, 0, *b"fr2m"),
    OpcodeSpec::new(mm_protocol::CMD_ALLOC_PAGE, ARG_PAGE_SPEC, RET_U64_PAIR, 0, *b"al4k"),
    OpcodeSpec::new(mm_protocol::CMD_RECLAIM, ARG_SCALAR, RET_U64_PAIR, 0, *b"rclm"),
    OpcodeSpec::new(mm_protocol::CMD_MEM_INFO, ARG_NONE, RET_U64_PAIR, 0, *b"info"),
    OpcodeSpec::new(mm_protocol::CMD_MM_COMMIT, ARG_SCALAR, RET_U64_PAIR, 0, *b"comm"),
    OpcodeSpec::new(mm_protocol::CMD_MM_STATS, ARG_INLINE_VOID, RET_U64_PAIR, 0, *b"stat"),
    OpcodeSpec::new(mm_protocol::CMD_MM_CACHE, ARG_SCALAR, RET_U64_PAIR, 0, *b"tier"),
];

pub const STORE_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(store_protocol::CMD_COMMIT, ARG_BLOCK_REF, RET_HASH_REF, 0, *b"cmit")
        .with_mode(IpcMode::Stream),
    OpcodeSpec::new(
        store_protocol::CMD_CHECKOUT,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_STORE_READ as u8,
        *b"cout",
    )
    .with_mode(IpcMode::Stream),
    OpcodeSpec::new(store_protocol::CMD_BRANCH, ARG_SCALAR, RET_STATUS, 0, *b"brch"),
    OpcodeSpec::new(store_protocol::CMD_FS_ROOT, ARG_BLOCK_REF, RET_HASH_REF, 0, *b"frot"),
];

pub const BLK_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(blk_protocol::CMD_READ, ARG_BLOCK_REF, RET_U64_PAIR, 0, *b"read")
        .with_mode(IpcMode::Stream),
    OpcodeSpec::new(blk_protocol::CMD_WRITE, ARG_BLOCK_REF, RET_U64_PAIR, 0, *b"writ")
        .with_mode(IpcMode::Stream),
    OpcodeSpec::new(blk_protocol::CMD_SIZE, ARG_INLINE_U32, RET_U64_PAIR, 0, *b"size"),
    OpcodeSpec::new(blk_protocol::CMD_SIZE, ARG_INLINE_U32, RET_U64_PAIR, 0, *b"sz0 ")
        .with_channel(InterfaceChannel::Deprecated),
    OpcodeSpec::new(blk_protocol::CMD_SIZE, ARG_INLINE_U32, RET_U64_PAIR, 0, *b"xdbg")
        .with_channel(InterfaceChannel::Experimental),
];

pub const NET_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(net_protocol::CMD_SEND, ARG_BLOCK_REF, RET_U64_PAIR, CAP_IPC_USE as u8, *b"send")
        .with_mode(IpcMode::Send),
    OpcodeSpec::new(net_protocol::CMD_RECV, ARG_BLOCK_REF, RET_U64_PAIR, CAP_IPC_USE as u8, *b"recv")
        .with_mode(IpcMode::Stream),
    OpcodeSpec::new(net_protocol::CMD_METRICS, ARG_INLINE_VOID, RET_U64_PAIR, CAP_IPC_USE as u8, *b"metr"),
    OpcodeSpec::new(net_protocol::CMD_SWITCH, ARG_SCALAR, RET_STATUS, CAP_IPC_USE as u8, *b"swch"),
    OpcodeSpec::new(net_protocol::CMD_IFCONFIG, ARG_INLINE_U32, RET_U64_PAIR, CAP_IPC_USE as u8, *b"ifcf"),
    OpcodeSpec::new(net_protocol::CMD_PING, ARG_SCALAR, RET_U64_PAIR, CAP_IPC_USE as u8, *b"ping"),
    OpcodeSpec::new(net_protocol::CMD_DNS, ARG_BLOCK_REF, RET_U64_PAIR, CAP_IPC_USE as u8, *b"dns "),
    OpcodeSpec::new(net_protocol::CMD_HTTP, ARG_BLOCK_REF, RET_U64_PAIR, CAP_IPC_USE as u8, *b"http")
        .with_mode(IpcMode::Stream),
];

/// K4 用户态设备驱动静态接口契约描述（纯 `const`，零堆分配）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverContract {
    pub service_tag: u32,
    pub name: &'static str,
    pub major: u8,
    pub minor: u8,
    pub mmio_pages: u8,
    pub ramdisk_blocks: u8,
    pub dma_blocks: u8,
    pub kcap: &'static str,
    pub ops: &'static [OpcodeSpec],
}

pub const DRIVER_CONTRACTS: &[DriverContract] = &[
    DriverContract {
        service_tag: NAME_BLK,
        name: "blk",
        major: 1,
        minor: 0,
        mmio_pages: 2,
        ramdisk_blocks: 16,
        dma_blocks: 0,
        kcap: "KCAP_DEV_MAP(PM)",
        ops: BLK_OPS,
    },
    DriverContract {
        service_tag: NAME_NET,
        name: "net",
        major: 1,
        minor: 0,
        mmio_pages: 1,
        ramdisk_blocks: 0,
        dma_blocks: 1,
        kcap: "KCAP_DEV_MAP(PM)",
        ops: NET_OPS,
    },
];

pub const VFS_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(vfs_protocol::CMD_LS, ARG_BLOCK_REF, RET_U64_PAIR, CAP_FS_READ as u8, *b"ls  "),
    OpcodeSpec::new(
        vfs_protocol::CMD_READ,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_FS_READ as u8,
        *b"read",
    )
    .with_mode(IpcMode::Stream),
    OpcodeSpec::new(
        vfs_protocol::CMD_WRITE,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_FS_WRITE as u8,
        *b"writ",
    )
    .with_mode(IpcMode::Stream),
    OpcodeSpec::new(
        vfs_protocol::CMD_COMMIT_OVERLAY,
        ARG_BLOCK_REF,
        RET_STATUS,
        CAP_FS_WRITE as u8,
        *b"cmit",
    ),
    OpcodeSpec::new(
        vfs_protocol::CMD_DISCARD_OVERLAY,
        ARG_BLOCK_REF,
        RET_STATUS,
        CAP_FS_WRITE as u8,
        *b"disc",
    ),
    OpcodeSpec::new(
        vfs_protocol::CMD_MERGE_BRANCH,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_FS_WRITE as u8,
        *b"merg",
    ),
    OpcodeSpec::new(
        vfs_protocol::CMD_WS_ENV_LOAD,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_FS_READ as u8,
        *b"envl",
    ),
    OpcodeSpec::new(
        vfs_protocol::CMD_WS_ENV_COMMIT,
        ARG_BLOCK_REF,
        RET_U64_PAIR,
        CAP_FS_WRITE as u8,
        *b"envc",
    ),
];

pub const PM_OPS: &[OpcodeSpec] = &[
    OpcodeSpec::new(crate::bin_protocol::CMD_EXEC, ARG_BLOCK_REF, RET_U64_PAIR, 0, *b"exec"),
    OpcodeSpec::new(shell_protocol::CMD_RUN, ARG_BLOCK_REF, RET_U64_PAIR, 0, *b"run "),
    OpcodeSpec::new(cap_protocol::CMD_CAP_QUERY, ARG_CAP_SPEC, RET_U64_PAIR, 0, *b"capq"),
    OpcodeSpec::new(cap_protocol::CMD_CAP_GRANT, ARG_CAP_SPEC, RET_STATUS, 0, *b"capg"),
    OpcodeSpec::new(cap_protocol::CMD_CAP_TEMPLATE, ARG_CAP_SPEC, RET_U64_PAIR, 0, *b"tmpl"),
    OpcodeSpec::new(cap_protocol::CMD_SYSTEM_REQUEST, ARG_CAP_SPEC, RET_U64_PAIR, 0, *b"sysr"),
    OpcodeSpec::new(pm_protocol::CMD_PROC_STATS, ARG_SCALAR, RET_U64_PAIR, 0, *b"stat"),
    OpcodeSpec::new(pm_protocol::CMD_PROC_MAPS, ARG_SCALAR, RET_U64_PAIR, 0, *b"maps"),
];

/// 在目标机启动阶段经能力句柄向 `service-ipc-reg` 发布本服务的类型化指令清单（零堆分配、零可变 static）。
#[cfg(target_arch = "riscv64")]
pub fn publish_schema(service_tag: u32, owner_pid: usize, specs: &[OpcodeSpec]) {
    use shared::{Error, Message, HANDLE_RIGHT_SEND};
    let (err, handle) = crate::syscall::handle_mint(IP_PID, HANDLE_RIGHT_SEND);
    let mut msg = Message::new();
    let mut idx = 0usize;
    while idx < specs.len() {
        let end = (idx + 2).min(specs.len());
        encode_reg_op(
            &mut msg.payload,
            service_tag,
            owner_pid as u32,
            SCHEMA_VERSION,
            false,
            &specs[idx..end],
        );
        if err == Error::Success {
            let _ = crate::syscall::handle_send(handle, &msg);
        } else {
            let _ = crate::syscall::ipc_send(IP_PID, &msg);
        }
        idx = end;
    }
}

pub const CORE_DEFAULTS: &[(u32, usize, &[OpcodeSpec])] = &[
    (NAME_REG, IP_PID, REG_OPS),
    (NAME_PM, PM_PID, PM_OPS),
    (NAME_MM, MM_PID, MM_OPS),
    (NAME_STOR, ST_PID, STORE_OPS),
    (NAME_BLK, BLK_PID, BLK_OPS),
    (NAME_VFS, VFS_PID, VFS_OPS),
    (NAME_NET, net_protocol::NET_PID, NET_OPS),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_calls_encode_the_published_wire_layout() {
        let spec = BLK_OPS.iter().find(|s| s.mnem == *b"size").unwrap();
        let mut buf = [0xff; 32];
        text_request(spec, b"4294967295", &mut buf).unwrap();
        assert_eq!(buf[0], blk_protocol::CMD_SIZE);
        assert_eq!(blk_protocol::disk_id(buf[0], &buf), u32::MAX);
        assert_eq!(&buf[1..4], &[0; 3]);
        assert_eq!(&buf[8..], &[0; 24]);
        for invalid in [&b""[..], b"-1", b"0 1", b"4294967296"] {
            assert_eq!(text_request(spec, invalid, &mut buf), Err(Error::InvalidArg));
        }
        let lookup = REG_OPS.iter().find(|s| s.mnem == *b"look").unwrap();
        text_request(lookup, b"vfs", &mut buf).unwrap();
        assert_eq!(buf[0], reg_protocol::CMD_LOOKUP);
        assert_eq!(&buf[4..8], &NAME_VFS.to_le_bytes());
        assert_eq!(text_tag(b"stor"), Some(*b"stor"));
        for invalid in [&b""[..], b"too-long", b"a b"] {
            assert_eq!(text_request(lookup, invalid, &mut buf), Err(Error::InvalidArg));
        }
        assert_eq!(text_request(&MM_OPS[0], b"0", &mut buf), Err(Error::NotFound));
        let mm_stat = MM_OPS.iter().find(|s| s.mnem == *b"stat").unwrap();
        assert!(mm_stat.text_callable());
        text_request(mm_stat, b"", &mut buf).unwrap();
        assert_eq!(buf[0], mm_protocol::CMD_MM_STATS);
        assert_eq!(text_request(mm_stat, b"1", &mut buf), Err(Error::InvalidArg));
        let custom = OpcodeSpec::new(42, ARG_INLINE_U32, RET_U64_PAIR, 0, *b"ping");
        text_request(&custom, b"7", &mut buf).unwrap();
        assert_eq!((buf[0], buf[4]), (42, 7));
    }

    #[test]
    fn named_query_distinguishes_a_transferred_slot_from_a_failed_lookup() {
        let mut buf = [0; 32];
        encode_call_query(&mut buf, *b"blk ", *b"size");
        assert_eq!(buf[0], CMD_QUERY_SCHEMA);
        assert_eq!(buf[3], QUERY_CALL);
        assert_eq!(&buf[4..12], b"blk size");
        let spec = BLK_OPS[2];
        encode_call_reply(&mut buf, Ok((BLK_PID as u32, 0, spec)));
        assert_eq!(decode_call_reply(&buf), Ok((BLK_PID, 0, spec)));
        encode_call_reply(&mut buf, Err(Error::NoFreeSlot));
        assert_eq!(decode_call_reply(&buf), Err(Error::NoFreeSlot as u32));
        encode_query_reply(&mut buf, 1, NAME_BLK, BLK_PID as u32, SCHEMA_VERSION, 3, &[]);
        assert_eq!(decode_call_reply(&buf), Err(Error::InvalidArg as u32));
    }

    #[test]
    fn reg_op_and_query_reply_roundtrip_exact() {
        let mut buf = [0u8; 32];
        encode_reg_op(&mut buf, NAME_VFS, VFS_PID as u32, SCHEMA_VERSION, true, &VFS_OPS[..2]);
        let (tag, owner, ver, want_reply, count, ops) = decode_reg_op(&buf).unwrap();
        assert_eq!(tag, NAME_VFS);
        assert_eq!(owner, VFS_PID as u32);
        assert_eq!(ver, SCHEMA_VERSION);
        assert!(want_reply);
        assert_eq!(count, 2);
        assert_eq!(ops[0], VFS_OPS[0]);
        assert_eq!(ops[1], VFS_OPS[1]);

        let mut qrep = [0u8; 32];
        encode_query_reply(
            &mut qrep,
            6,
            NAME_VFS,
            VFS_PID as u32,
            SCHEMA_VERSION,
            VFS_OPS.len() as u8,
            &VFS_OPS[4..6],
        );
        let page = decode_query_reply(&qrep).unwrap();
        assert_eq!(page.total_services, 6);
        assert_eq!(page.total_ops, VFS_OPS.len() as u8);
        assert_eq!(page.version, SCHEMA_VERSION);
        assert_eq!(page.returned_ops, 2);
        assert_eq!(page.service_tag, NAME_VFS);
        assert_eq!(page.owner_pid, VFS_PID as u32);
        assert_eq!(page.ops[0].mnem, *b"disc");
        assert_eq!(page.ops[1].mnem, *b"merg");
    }

    #[test]
    fn opcode_spec_channel_and_tri_modal_ipc_bit_packing_roundtrip_without_wire_growth() {
        assert_eq!(core::mem::size_of::<OpcodeSpec>(), 8);
        for arg_kind in [
            ARG_NONE,
            ARG_SCALAR,
            ARG_BLOCK_REF,
            ARG_PAGE_SPEC,
            ARG_CAP_SPEC,
            ARG_SCHEMA_OP,
            ARG_INLINE_U32,
            ARG_INLINE_TAG,
        ] {
            for (ch, ch_label) in [
                (InterfaceChannel::Stable, "stable"),
                (InterfaceChannel::Experimental, "exp"),
                (InterfaceChannel::Deprecated, "depr"),
            ] {
                for (mode, mode_label) in [
                    (IpcMode::Invoke, "invk"),
                    (IpcMode::Send, "send"),
                    (IpcMode::Stream, "strm"),
                ] {
                    let spec = OpcodeSpec::new(3, arg_kind, RET_U64_PAIR, 0, *b"demo")
                        .with_channel(ch)
                        .with_mode(mode);
                    assert_eq!(spec.base_arg_kind(), arg_kind);
                    assert_eq!(spec.base_ret_kind(), RET_U64_PAIR);
                    assert_eq!(spec.ret_label(), "u64");
                    assert_eq!(spec.channel(), ch);
                    assert_eq!(spec.channel_label(), ch_label);
                    assert_eq!(spec.ipc_mode(), mode);
                    assert_eq!(spec.ipc_mode_label(), mode_label);
                    let wire = OpcodeSpec::from_bytes(spec.to_bytes());
                    assert_eq!(wire, spec);
                    assert_eq!(wire.base_arg_kind(), arg_kind);
                    assert_eq!(wire.base_ret_kind(), RET_U64_PAIR);
                    assert_eq!(wire.channel(), ch);
                    assert_eq!(wire.ipc_mode(), mode);
                }
            }
        }

        // Verify tri-modal tags across CORE_DEFAULTS: Invoke, Send, and Stream all present.
        assert_eq!(
            REG_OPS.iter().find(|s| s.mnem == *b"op  ").unwrap().ipc_mode(),
            IpcMode::Send
        );
        assert_eq!(
            VFS_OPS.iter().find(|s| s.mnem == *b"read").unwrap().ipc_mode(),
            IpcMode::Stream
        );
        assert_eq!(
            NET_OPS.iter().find(|s| s.mnem == *b"http").unwrap().ipc_mode(),
            IpcMode::Stream
        );

        // Deprecated and Experimental inline-u32 Invoke specs remain text-callable and encode cleanly.
        let sz0 = BLK_OPS.iter().find(|s| s.mnem == *b"sz0 ").unwrap();
        let xdbg = BLK_OPS.iter().find(|s| s.mnem == *b"xdbg").unwrap();
        assert_eq!(sz0.channel(), InterfaceChannel::Deprecated);
        assert_eq!(xdbg.channel(), InterfaceChannel::Experimental);
        assert_eq!(sz0.ipc_mode(), IpcMode::Invoke);
        assert!(sz0.text_callable());
        assert!(xdbg.text_callable());
        let mut payload = [0u8; 32];
        text_request(sz0, b"1", &mut payload).unwrap();
        assert_eq!(payload[0], blk_protocol::CMD_SIZE);
        assert_eq!(blk_protocol::disk_id(payload[0], &payload), 1);
        text_request(xdbg, b"1", &mut payload).unwrap();
        assert_eq!(payload[0], blk_protocol::CMD_SIZE);
        assert_eq!(blk_protocol::disk_id(payload[0], &payload), 1);
    }

    #[test]
    fn driver_contracts_match_registered_service_names_and_register_all_blk_ops() {
        assert_eq!(DRIVER_CONTRACTS.len(), 2);
        for d in DRIVER_CONTRACTS {
            let tag = u32::from_le_bytes(text_tag(d.name.as_bytes()).unwrap());
            assert_eq!(d.service_tag, tag);
            assert!(d.ops.len() <= MAX_SCHEMA_OPS);
            assert_eq!(d.major, 1);
            assert_eq!(d.minor, 0);
            assert_eq!(d.kcap, "KCAP_DEV_MAP(PM)");
        }
        assert_eq!(DRIVER_CONTRACTS[0].service_tag, NAME_BLK);
        assert_eq!(DRIVER_CONTRACTS[0].mmio_pages, 2);
        assert_eq!(DRIVER_CONTRACTS[0].ramdisk_blocks, 16);
        assert_eq!(DRIVER_CONTRACTS[0].dma_blocks, 0);
        assert_eq!(DRIVER_CONTRACTS[1].service_tag, NAME_NET);
        assert_eq!(DRIVER_CONTRACTS[1].mmio_pages, 1);
        assert_eq!(DRIVER_CONTRACTS[1].ramdisk_blocks, 0);
        assert_eq!(DRIVER_CONTRACTS[1].dma_blocks, 1);

        // Verify all 5 BLK_OPS (including size/sz0/xdbg sharing CMD_SIZE) register cleanly.
        let mut entries = [reg_protocol::ProviderEntry::EMPTY; 1];
        reg_protocol::ProviderEntry::update(
            &mut entries,
            NAME_BLK,
            BLK_PID as u32,
            reg_protocol::KIND_PROC,
            |e| e.set_ops(BLK_OPS),
        )
        .unwrap();
        assert_eq!(entries[0].op_count as usize, BLK_OPS.len());
    }
}
