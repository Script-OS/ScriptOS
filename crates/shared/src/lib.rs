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
/// 主动让出当前时间片（a0 = 0 立即轮转不休眠；a0 > 0 允许内核在无其他就绪进程时 `wfi` 休眠至多 `a0` ticks）。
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
/// a0 = WS_OP_*，a1 = 目标 ws_id，a2 = 参数（grow/shrink 传 2MiB 块数，daemon 传 0|1，其余为 0）。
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
/// 中止并回收非运行态的用户进程（`Suspended`/`Ready`/`WaitingIpc`/`Faulted`，需 `KCAP_PROC`，禁止中止根服务；不触发死亡通知，保留代数防 ABA）：a0 = pid。
pub const SYSCALL_PROCESS_ABORT: u32 = 20;
/// 缺页挂起回复原语（需 `KCAP_PROC`）：a0 = target_pid，a1 = `FAULT_ACTION_RESUME(0) | FAULT_ACTION_KILL(1)`。
pub const SYSCALL_FAULT_REPLY: u32 = 21;
/// 查询目标进程内核遥测计数（需 `KCAP_PROC`）：a0 = target_pid，a1 = out_va（写入 5×u64 LE，40 字节：`[ipc_sent, ipc_recv, ipc_bytes, syscalls, page_faults]`）；成功时 a1 = 进程状态码。
pub const SYSCALL_PROC_METRICS: u32 = 22;
/// 内核/系统服务日志写入（仅限引导与系统服务 `pid < SHELL_PID`，普通用户应用/包返回 `CapDenied`）：
/// a0 = 用户态缓冲区 VA，a1 = 字节长度（<= 4096）。内核校验可读页后分片转发至 HiveBase `WS_OP_KLOG_WRITE`。
pub const SYSCALL_KLOG: u32 = 23;

/// `SYSCALL_FAULT_REPLY` 动作码。
pub const FAULT_ACTION_RESUME: u32 = 0;
pub const FAULT_ACTION_KILL: u32 = 1;

/// 4KiB 弹性用户栈与硬件护栏页虚拟地址契约（`sos-kernel` 与 `sos-services` 单一事实源）。
/// - 初始映射顶部 2 页（8 KiB：`0x402F_E000..0x4030_0000`）；
/// - 按需经微内核 `MAGIC_PAGE_FAULT` 上调弹性扩容至最多 16 页（64 KiB：`0x402F_0000..0x4030_0000`）；
/// - `USER_STACK_GUARD_VA`（`0x402E_F000`）永久未映射作为硬件护栏页。
pub const USER_STACK_TOP_VA: usize = 0x4030_0000;
pub const USER_STACK_ELASTIC_MIN_VA: usize = 0x402F_0000;
pub const USER_STACK_GUARD_VA: usize = 0x402E_F000;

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
/// 冻结后台非前台 Workspace（a1 = 目标 ws_id，0 CPU 时间片、0 宿主时钟中断）。
pub const WS_OP_FREEZE: u32 = 13;
/// 解冻已冻结 Workspace（a1 = 目标 ws_id，恢复调度与定时器）。
pub const WS_OP_THAW: u32 = 14;
/// 配置 Workspace 后台守护模式（a1 = 目标 ws_id，a2 = 0 关 | 1 开；开启后切后台不自动冻结）。
pub const WS_OP_DAEMON: u32 = 15;
/// 查询前台切换单调代次（只读、所有用户进程可调用；每次 `WS_OP_SWITCH` 改变前台时单调递增）。
pub const WS_OP_FG_EPOCH: u32 = 16;
/// 转储指定 Workspace 的虚拟控制台 4KiB 环形缓冲（需 `KCAP_PROC`；a1 = target_ws_id，a2 = clear(0|1)；返回 a1 = 转储字节数）。
pub const WS_OP_VCON_DUMP: u32 = 17;
/// 原子消费调用方 Workspace 挂起的前台 `Ctrl-C` (`0x03`) 中断标志（VS 微内核内部调用；返回 a1 = 0|1）。
pub const WS_OP_TAKE_INTR: u32 = 18;
/// 向调用方 Workspace 的 16 KiB `dmesg` 环形日志缓冲追加 1..=8 字节（a1 = LE 打包 u64 字节，a2 = len(1..=8)；VS 微内核内部调用，零指针翻译）。
pub const WS_OP_KLOG_WRITE: u32 = 19;
/// 转储调用方 Workspace 的 16 KiB `dmesg` 环形日志缓冲到前台 UART（需 `KCAP_PROC`；a1 = clear(0|1)，a2 = 0；返回 a1 = 转储字节数）。
pub const WS_OP_KLOG_DUMP: u32 = 20;
/// 设置/清除指定存活 Workspace 的自定义 ASCII 名称（1..=16 字节 `[a-zA-Z0-9_-]`，空串清除）：
/// a1 = ws_id，a2 = name_lo_le_u64，a3 = name_hi_le_u64（需 `KCAP_PROC`，零指针翻译）。
pub const WS_OP_SET_NAME: u32 = 21;
/// 查询指定 Workspace 自定义名称半字（只读、所有用户进程可调用）：
/// a1 = ws_id，a2 = half（0 => lo8 LE u64，1 => hi8 LE u64；未命名返回 0）。
pub const WS_OP_GET_NAME: u32 = 22;
/// Workspace 邮箱一帧最多包含四个 64 位字。
pub const WS_FRAME_MAX: usize = 32;

/// `WS_OP_CREATE` 的模式参数（传入 `arg0` / `a1`）：
/// - `0`（默认）：创建 32 MiB 完整交互式工作区（独立 `sos-kernel`、服务栈与 RAMDISK，Hart 0 调度）；
/// - `1`（`--compute`）：创建 2 MiB 轻量无 MMIO 并行计算工作区（Hart 1 并发执行）。
pub const WS_CREATE_INTERACTIVE: usize = 0;
pub const WS_CREATE_COMPUTE: usize = 1;

/// Workspace 对外运行状态码（`WS_OP_STATUS` 返回值低 4 位 `val & 0x0F`）。
pub const WS_STATE_RUNNING: u32 = 0;
pub const WS_STATE_DEAD: u32 = 1;
pub const WS_STATE_DONE: u32 = 2;
pub const WS_STATE_FROZEN: u32 = 3;
/// `WS_OP_STATUS` 返回值中的后台守护标志位（bit 4，与低 4 位状态码及高 56 位 `region_start << 8` 正交）。
pub const WS_STATUS_FLAG_DAEMON: usize = 1 << 4;
/// `WS_OP_STATUS` 返回值中的交互工作区标志位（bit 5：1 = 交互式工作区，0 = 计算工作区）。
pub const WS_STATUS_FLAG_INTERACTIVE: usize = 1 << 5;
/// `WS_OP_STATUS` 返回值中的当前前台标志位（bit 6：1 = 当前独占前台控制台的工作区）。
pub const WS_STATUS_FLAG_FOREGROUND: usize = 1 << 6;

/// 进程死亡通知魔数（payload[0..4] LE）与原因偏移。
pub const MAGIC_DEATH: u32 = 0xF1B0_0001;
pub const DEATH_CAUSE_OFF: usize = 4;
/// 正常退出时的 u32 返回值，随同一条死亡通知交付。
pub const DEATH_STATUS_OFF: usize = 8;

/// 微内核缺页上调魔数（`"PFLT"`，payload[0..4] LE，sender 恒为 `0`）。
/// 布局：`[0..4]=MAGIC_PAGE_FAULT, [4..8]=fault_pid, [8..12]=scause, [12..16]=0, [16..24]=stval, [24..32]=sepc`。
pub const MAGIC_PAGE_FAULT: u32 = 0x5046_4C54;

/// 微内核前台 `Ctrl-C` (`0x03`) 中断通知魔数（`"INTR"`，payload[0..4] LE，sender 恒为 `0`）。
pub const MAGIC_INTERRUPT: u32 = 0x494E_5452;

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
    assert!(USER_STACK_TOP_VA % 4096 == 0);
    assert!(USER_STACK_ELASTIC_MIN_VA % 4096 == 0);
    assert!(USER_STACK_GUARD_VA % 4096 == 0);
    assert!(USER_STACK_TOP_VA - USER_STACK_ELASTIC_MIN_VA == 16 * 4096);
    assert!(USER_STACK_GUARD_VA + 4096 == USER_STACK_ELASTIC_MIN_VA);
    assert!((WS_STATUS_FLAG_DAEMON | WS_STATUS_FLAG_INTERACTIVE | WS_STATUS_FLAG_FOREGROUND) < (1 << 8));
    assert!((WS_STATUS_FLAG_DAEMON & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_INTERACTIVE & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_FOREGROUND & 0x0f) == 0);
    assert!((WS_STATUS_FLAG_DAEMON & WS_STATUS_FLAG_INTERACTIVE) == 0);
    assert!((WS_STATUS_FLAG_DAEMON & WS_STATUS_FLAG_FOREGROUND) == 0);
    assert!((WS_STATUS_FLAG_INTERACTIVE & WS_STATUS_FLAG_FOREGROUND) == 0);
};

#[cfg(test)]
mod abi_tests {
    use super::*;

    #[test]
    fn elastic_stack_and_observability_abi_constants_match_contract() {
        assert_eq!(SYSCALL_FAULT_REPLY, 21);
        assert_eq!(SYSCALL_PROC_METRICS, 22);
        assert_eq!(SYSCALL_KLOG, 23);
        assert_eq!(FAULT_ACTION_RESUME, 0);
        assert_eq!(FAULT_ACTION_KILL, 1);
        assert_eq!(MAGIC_PAGE_FAULT, u32::from_be_bytes(*b"PFLT"));
        assert_eq!(MAGIC_INTERRUPT, u32::from_be_bytes(*b"INTR"));
        assert_eq!(USER_STACK_TOP_VA, 0x4030_0000);
        assert_eq!(USER_STACK_ELASTIC_MIN_VA, 0x402F_0000);
        assert_eq!(USER_STACK_GUARD_VA, 0x402E_F000);
        assert_eq!(USER_STACK_TOP_VA - USER_STACK_ELASTIC_MIN_VA, 64 * 1024);
        assert_eq!(USER_STACK_ELASTIC_MIN_VA - USER_STACK_GUARD_VA, 4096);
        assert_eq!(WS_CREATE_INTERACTIVE, 0);
        assert_eq!(WS_CREATE_COMPUTE, 1);
        assert_eq!(WS_OP_FG_EPOCH, 16);
        assert_eq!(WS_OP_VCON_DUMP, 17);
        assert_eq!(WS_OP_TAKE_INTR, 18);
        assert_eq!(WS_OP_KLOG_WRITE, 19);
        assert_eq!(WS_OP_KLOG_DUMP, 20);
        assert_eq!(WS_OP_SET_NAME, 21);
        assert_eq!(WS_OP_GET_NAME, 22);
        assert_eq!(WS_STATUS_FLAG_DAEMON, 1 << 4);
        assert_eq!(WS_STATUS_FLAG_INTERACTIVE, 1 << 5);
        assert_eq!(WS_STATUS_FLAG_FOREGROUND, 1 << 6);
    }
}
