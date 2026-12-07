//! `shared` —— ScriptOS 跨层公共契约。
//!
//! 仅承载微内核与用户态服务/底座共享的常量、错误码与 IPC 消息布局，不含任何运行时状态或策略实现。

#![no_std]

pub mod startup;
pub mod app_fs;
pub mod stdin;
pub mod stdout;

/// QEMU virt MMIO pages used by HiveBase and the interactive Workspace drivers.
pub mod virt_mmio {
    pub const UART: usize = 0x1000_0000;
    pub const NET: usize = 0x1000_8000; // virtio slot 7
    /// [Workspace A/B][FAT/CAS], virtio slots 3–6.
    pub const BLOCK: [[usize; 2]; 2] = [[0x1000_4000, 0x1000_5000], [0x1000_6000, 0x1000_7000]];
}

/// 控制台字符输出（a0 = ASCII/UTF-8 字节）。
pub const SYSCALL_PRINT: u32 = 1;
/// 主动让出当前时间片。
pub const SYSCALL_YIELD: u32 = 2;
/// 非阻塞 IPC 发送：a0 = 接收方 pid，a1 = `*const Message`。
pub const SYSCALL_IPC_SEND: u32 = 3;
/// 阻塞式 IPC 接收：a0 = `*mut Message`。空队列时挂起等待，投递时唤醒回填。
pub const SYSCALL_IPC_RECV: u32 = 4;
/// 创建进程原语：a0 = 镜像 GPA，a1 = 镜像大小（<= 2MiB），a2 = 目标用户 VA。
/// 成功：a0 = Success，a1 = 新 pid。
pub const SYSCALL_PROCESS_CREATE: u32 = 5;
/// 映射 2MiB 区块原语：a0 = pid，a1 = 用户 VA，a2 = GPA，a3 = perm（bit0=R, bit1=W, bit2=X）。
pub const SYSCALL_MAP_BLOCK: u32 = 6;
/// 解除 2MiB 区块映射原语：a0 = pid，a1 = 用户 VA（幂等）。
pub const SYSCALL_UNMAP_BLOCK: u32 = 7;
/// 退出当前进程，释放独立地址空间与消息队列槽位。a0 的低 32 位是正常退出码。
pub const SYSCALL_PROCESS_EXIT: u32 = 8;
/// 死亡观察注册/清除：a0 = 目标 pid，a1 = WATCH_OP_*。
pub const SYSCALL_WATCH: u32 = 9;
/// 读取单调时钟（mtime ticks）：返回 a0 = 低 32 位，a1 = 高 32 位。
pub const SYSCALL_TIME: u32 = 10;
/// 非阻塞控制台输入：有字符返回 (Success, byte)，无字符返回 (NoData, 0)。
pub const SYSCALL_GETCHAR: u32 = 11;
/// Workspace 操作转发（VS 微内核校验参数后经 ecall 转发给 HS 层 HiveBase）：
/// a0 = WS_OP_*，a1 = 目标 ws_id，a2 = 参数（grow/shrink 传 2MiB 块数，其余为 0）。
pub const SYSCALL_WORKSPACE: u32 = 12;
/// 映射单个 4KiB 物理页（强制 W^X，禁止同时置 W 与 X）：
/// a0 = pid，a1 = 4KiB 对齐用户 VA，a2 = 4KiB 对齐 GPA，a3 = perm（R=1, RW=3, RX=5）。
pub const SYSCALL_MAP_PAGE: u32 = 13;
/// 解除单个 4KiB 页映射（用于释放页或构造未映射 Guard Page）：a0 = pid，a1 = 4KiB 对齐用户 VA。
pub const SYSCALL_UNMAP_PAGE: u32 = 14;
/// 启动处于 Suspended 装配态的进程（配合 `process_create(0, 0, entry_va)` 按需装载完 4KiB 页后原子就绪）：
/// a0 = pid，a1 = 入口虚拟地址 `entry_va`，a2 = 初始用户栈顶 `user_sp`（0 表示保持原值）。
pub const SYSCALL_PROCESS_START: u32 = 15;
/// 铸造指向存活目标进程的轻量级能力句柄（绑定目标槽位当前 `generation`，防御 PID 复用 ABA）：
/// a0 = target_pid，a1 = rights（`HANDLE_RIGHT_*`）。成功：a0 = Success，a1 = handle_slot。
pub const SYSCALL_HANDLE_MINT: u32 = 16;
/// 经能力句柄发送 IPC 或探活：a0 = handle_slot，a1 = `*const Message`（`0` 表示仅校验目标进程同代存活，不入队空消息）。
pub const SYSCALL_HANDLE_SEND: u32 = 17;
/// 受控能力句柄转授（仅允许权限单调收窄 `new_rights ⊆ rights`，且源句柄须含 `HANDLE_RIGHT_GRANT`）：
/// a0 = handle_slot，a1 = dst_pid，a2 = new_rights。成功：a0 = Success，a1 = dst_handle_slot。
pub const SYSCALL_HANDLE_GRANT: u32 = 18;
/// 显式销毁本进程持有的能力句柄槽：a0 = handle_slot。
pub const SYSCALL_HANDLE_DROP: u32 = 19;

/// 页权限位（供 `map_page` / `map_block` 使用）。
pub const PAGE_PERM_R: usize = 0b001;
pub const PAGE_PERM_RW: usize = 0b011;
pub const PAGE_PERM_RX: usize = 0b101;

/// 能力句柄权限位。
pub const HANDLE_RIGHT_SEND: usize = 1 << 0;
pub const HANDLE_RIGHT_GRANT: usize = 1 << 1;
pub const HANDLE_RIGHTS_ALL: usize = HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT;

/// watch 操作：注册当前调用者为目标进程的死亡观察者。
pub const WATCH_OP_REGISTER: u32 = 0;
/// watch 操作：清除当前调用者在目标进程上的观察注册。
pub const WATCH_OP_CLEAR: u32 = 1;

/// Workspace 操作码。
pub const WS_OP_LIST: u32 = 0;
pub const WS_OP_STATUS: u32 = 1;
pub const WS_OP_CREATE: u32 = 2;
pub const WS_OP_DESTROY: u32 = 3;
pub const WS_OP_RESTART: u32 = 4;
pub const WS_OP_SWITCH: u32 = 5;
pub const WS_OP_SELF: u32 = 6;
pub const WS_OP_GROW: u32 = 7;
pub const WS_OP_QUOTA: u32 = 8;
pub const WS_OP_SHRINK: u32 = 9;
/// VU 发送整帧：a1 = dst | (len << 8)，a2..a5 为小端载荷字。VS 在一次陷入内向 HS 分片提交。
pub const WS_OP_CHAN_SEND: u32 = 10;
/// VU 非阻塞接收整帧：成功时 a1 = src | (len << 8)，a2..a5 返回有效载荷字。VS 从 HS 分片读取。
pub const WS_OP_CHAN_RECV: u32 = 11;
/// 查询指定 Workspace 的受控通道性能指标与并行执行统计。
pub const WS_OP_CHAN_METRICS: u32 = 12;
/// Workspace 邮箱一帧最多包含四个 64 位字。
pub const WS_FRAME_MAX: usize = 32;

/// Workspace 对外运行状态码。
pub const WS_STATE_RUNNING: u32 = 0;
pub const WS_STATE_DEAD: u32 = 1;
pub const WS_STATE_DONE: u32 = 2;

/// 进程死亡通知魔数（payload[0..4] LE）与原因偏移。
pub const MAGIC_DEATH: u32 = 0xF1B0_0001;
pub const DEATH_CAUSE_OFF: usize = 4;
/// 正常退出时的 u32 返回值，随同一条死亡通知交付。
pub const DEATH_STATUS_OFF: usize = 8;

/// 进程死亡原因。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathCause {
    Exit = 0,
    Fault = 1,
}

/// 系统调用与服务公共结构化错误码。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Success = 0,
    InvalidPid = 1,
    QueueFull = 2,
    NoFreeSlot = 3,
    InvalidArg = 4,
    NotFound = 5,
    CapDenied = 6,
    CapExpired = 7,
    NoData = 8,
    NoSpace = 9,
    Io = 10,
}

/// 解码同仓内核 ABI 的状态码。未知值表示 ABI 不一致。
pub fn error_from_code(v: usize) -> Error {
    match v {
        0 => Error::Success,
        1 => Error::InvalidPid,
        2 => Error::QueueFull,
        3 => Error::NoFreeSlot,
        4 => Error::InvalidArg,
        5 => Error::NotFound,
        6 => Error::CapDenied,
        7 => Error::CapExpired,
        8 => Error::NoData,
        9 => Error::NoSpace,
        10 => Error::Io,
        _ => panic!("unknown kernel error code"),
    }
}

/// 定长 40 字节 IPC 消息（内核填充 sender/recver）。
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message {
    pub sender: u32,
    pub recver: u32,
    pub payload: [u8; 32],
}

impl Message {
    pub const fn new() -> Self {
        Self {
            sender: 0,
            recver: 0,
            payload: [0; 32],
        }
    }
}

impl Default for Message {
    fn default() -> Self {
        Self::new()
    }
}

const _: () = {
    assert!(core::mem::size_of::<Message>() == 40);
    assert!(core::mem::offset_of!(Message, sender) == 0);
    assert!(core::mem::offset_of!(Message, recver) == 4);
    assert!(core::mem::offset_of!(Message, payload) == 8);
};
