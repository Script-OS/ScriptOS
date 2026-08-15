//! `shared` —— 跨 crate 公共契约（Task C2 定义；owner = sos-kernel，D31）。
//!
//! **契约固化即不可变**：以下编号、repr 与结构布局一旦写入并经验证，
//! 后续不得改名/改号（只可追加新编号/新错误码）。契约变更必须回架构师确认。
//!
//! 本 crate 只含语义不变量（const/enum/struct + 文档），**不含任何内核实现**
//! （进程表、调度器、队列均为 sos-kernel 内部实现，不得进入本 crate）。
//!
//! 测试进程（p1.S/p2.S）为 PIC 汇编，按本文件硬编码编号与 Message 布局
//! （offset 互指，见 `Message` 注释）；未来 Rust 用户进程直接依赖本 crate。

#![no_std]

/// syscall 编号表（VU ecall，a7 携带；固化不可变，只可追加）。
pub const SYSCALL_PRINT: u32 = 1;
/// 主动让出 CPU（C1 起存在；C2 保持编号不变）。
pub const SYSCALL_YIELD: u32 = 2;
/// IPC 发送：a0 = 接收方 pid，a1 = 消息指针（`*Message`，用户地址）。
/// 返回 a0 = `Error`（Success/InvalidPid/QueueFull）。
pub const SYSCALL_IPC_SEND: u32 = 3;
/// IPC 接收：a0 = 消息指针（内核写入接收到的消息）。
/// 空队列 → 进程 Blocked（不参与调度），消息投递时唤醒并回填；
/// 唤醒后 a0 = Success。返回 a0 = `Error`。
pub const SYSCALL_IPC_RECV: u32 = 4;

// ---------------------------------------------------------------------------
// Task D1 追加（编号 5+；1-4 编号/语义/布局不可变，见 D31）。
// 服务侧调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）；
// 汇编客户端 P1 按下方 ABI 硬编码请求/回复布局（见 sos-kernel/src/p1.S）。
// ---------------------------------------------------------------------------

/// 创建进程（进程管理服务调用的内核原语）：a0 = 镜像 HPA 源（2MiB 对齐、
/// 位于内核 guest 区域内）、a1 = 镜像大小（>0 且 ≤2MiB 区块）、
/// a2 = 目标 VA（2MiB 对齐、用户区 0x40000000..0x80000000）。
/// 内核构造**该进程独立的 Sv39 根页表**（内核区 U=0 共享、用户区 U=1 独立）
/// 并把目标 VA 映射到镜像 HPA（2MiB 区块粒度）。
/// 成功：a0 = `Error::Success`、a1 = 新 pid；失败：a0 = 具体错误码
/// （NoFreeSlot = 进程表无空闲槽；InvalidArg = VA/HPA/大小非法）。
pub const SYSCALL_PROCESS_CREATE: u32 = 5;

/// 区块映射原语：a0 = 进程 pid、a1 = VA（2MiB 对齐、用户区）、
/// a2 = 2MiB 区块 HPA（2MiB 对齐、内核 guest 区域内）、a3 = perm
/// （bit0=R、bit1=W、bit2=X，非 0 且 ≤7）。返回 a0 = `Error`。
/// 页表操作在内核；区块的分配策略在 Memory Manager 服务（D2，D13）。
pub const SYSCALL_MAP_BLOCK: u32 = 6;

/// 区块解除映射原语：a0 = 进程 pid、a1 = VA（2MiB 对齐、用户区）。
/// 清空该进程用户中间表的对应 leaf（幂等：未映射的 VA 同样返回 Success）。
/// 返回 a0 = `Error`（InvalidPid = 进程不存在；InvalidArg = VA 非法）。
pub const SYSCALL_UNMAP_BLOCK: u32 = 7;

/// 退出当前进程（无参数）：释放进程槽（独立 Sv39 根销毁、IPC 队列槽归还
/// 内核池），调度器不再选中。不返回（当前上下文被释放，内核切到下一进程）。
pub const SYSCALL_PROCESS_EXIT: u32 = 8;

// ---------------------------------------------------------------------------
// Task F1b 追加（编号 9；0–8 编号/语义/布局不可变，见 D31/D33/D43）。
// 调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 死亡观察注册/清除（F1b，D43 + 用户裁决 2026-08-14「批准时撤销 watch」）：
/// a0 = 被观察 pid、a1 = op（[`WATCH_OP_REGISTER`] 注册 / [`WATCH_OP_CLEAR`]
/// 清除）。注册时 watcher = **调用者自身**（每进程一个 watcher 槽，重复
/// watch 覆盖旧值）；清除时**仅当现有 watcher == 调用者时生效**，watcher
/// 为第三方 → InvalidArg 结构化拒绝（内核打印区分文案）；现有 watcher 为
/// 无 → 幂等 Success（无观察关系可撤销，pm 对非自身创建的进程批准退出时
/// 走此路径）。被观察进程发生死亡转换（exit
/// syscall 或 VU 致命 fault）时，内核向 watcher 投递死亡记录 Message
/// （sender = 死亡 pid、payload 见 [`MAGIC_DEATH`]/[`DeathCause`]）。
/// **协议退出无死亡记录**：pm 在批准 exit_request 前调清除 → 请求方随后
/// 内核 exit 的死亡转换不再投递；死亡记录只覆盖绕协议 exit 与 VU 致命
/// fault 两类非协议死亡。
/// 返回 a0 = `Error`（Success / InvalidPid = pid 不存在或已退出；
/// InvalidArg = op 非 0/1，或清除时现有 watcher 为第三方）。
pub const SYSCALL_WATCH: u32 = 9;

/// watch op：注册（watcher = 调用者自身；重复注册覆盖旧值）。
pub const WATCH_OP_REGISTER: u32 = 0;
/// watch op：清除（仅当现有 watcher == 调用者时生效；第三方 watcher →
/// InvalidArg；无 watcher → 幂等 Success）。
pub const WATCH_OP_CLEAR: u32 = 1;

// ---------------------------------------------------------------------------
// Task G 追加（编号 10；0–9 编号/语义/布局不可变，见 D31/D33/D45）。
// 调用方：sos-services 的 service-pm（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 读 mtime（rdtime 转发，D45 时限语义的时钟源）：VU 进程不可直接执行
/// rdtime（VS 的 scounteren 未使能 TM → 非法指令死亡转换），经本 syscall
/// 转发。返回 u64：a0 = 低 32 位、a1 = 高 32 位（与 RISC-V mtime 全宽
/// 一致；QEMU virt CLINT = 10MHz → 100ns/tick）。
pub const SYSCALL_TIME: u32 = 10;

// ---------------------------------------------------------------------------
// Task J 追加（编号 11；0–10 编号/语义/布局不可变，见 D31/D33/D45）。
// 调用方：sos-services 的 service-shell（Rust，直接依赖本 crate）。
// ---------------------------------------------------------------------------

/// 控制台输入（D47，Task J）：非阻塞 getchar——VU 进程经本 syscall 请求
/// 一个输入字符，内核经 VS ecall a7=2（SBI legacy console_getchar）转发
/// HS → M 态 rustsbi（固件补丁提供非阻塞语义，见 crates/boot/build-fw.sh）。
/// 返回 a0 = `Error`（Success = 有字符、a1 = 字符值 0..=255；
/// NoData = 当前无输入）。**内核不缓存**：输入缓冲在 shell 层
/// （读行循环 = getchar 轮询 + yield）。
pub const SYSCALL_GETCHAR: u32 = 11;

/// 死亡记录魔数（payload[0..4]，u32 LE）：与单字节命令编号空间正交
/// （服务层据魔数判别死亡记录——payload[0] 会与命令编号撞车，判别必须
/// 先于命令 match）。
pub const MAGIC_DEATH: u32 = 0xF1B0_0001;
/// 死亡记录 cause 偏移：payload[4..8] = `DeathCause`（u32 LE）。
pub const DEATH_CAUSE_OFF: usize = 4;

/// 死亡原因（F1b，D43；watch 死亡记录载荷，值固化不可变）。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathCause {
    /// 进程经 exit syscall 死亡（协议路径末步或绕协议直接 exit）。
    Exit = 0,
    /// VU 致命 fault 死亡（非法指令 scause=2 / 用户态 load/store page
    /// fault 13/15 / 未知 syscall）。
    Fault = 1,
}

/// syscall 结构化错误（a0 返回；repr 与取值固化不可变，只可追加）。
/// 禁止空结果吞没：所有失败路径必须返回具体错误码并被调用方观察。
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// 成功。
    Success = 0,
    /// 接收方 pid 不存在（send 参数错误）。
    InvalidPid = 1,
    /// 接收方消息队列已满（非阻塞 send；阻塞 send 属演进项，不实现）。
    /// D1 起亦含「队列扩容申请失败（内核 IPC 池耗尽）」；E6 的池耗尽
    /// 回收重试与归因是 D2 的验证面，本步只保留该语义入口。
    QueueFull = 2,
    /// 进程表无空闲槽（process_create；Task D1 追加）。
    NoFreeSlot = 3,
    /// 参数非法：VA/HPA 未 2MiB 对齐、大小越界、perm 非法、HPA 越出
    /// 内核 guest 区域（process_create/map_block/unmap_block；Task D1 追加）。
    InvalidArg = 4,
    /// 名字未注册（IPC 注册服务 lookup；Task D2 追加——最小可见性语义，
    /// 服务层名字注册表经真实 IPC 查询，见 sos-services/src/bin/service_ipc_reg.rs）。
    NotFound = 5,
    /// 权限不足（Task G 追加，D45）：cap_query 目标进程既无快照权也无
    /// 有效临时授权（服务层 Capability 语义；内核不承载权限语义）。
    CapDenied = 6,
    /// 授权已过期（Task G 追加，D45）：cap_query 目标进程的临时授权
    /// deadline ≤ 当前 rdtime（每次检查真实过期，过期授权即被消费；
    /// 与 CapDenied 结构化区分）。
    CapExpired = 7,
    /// 无输入数据（Task J 追加，D47）：getchar（syscall 11）当前无字符
    /// 可读（SBI legacy console_getchar 返回 -1 的映射）。非阻塞语义的
    /// 结构化表达，与「字符存在」的 Success 区分；禁止空结果吞没。
    NoData = 8,
}

/// IPC 消息：定长载荷 + sender/recver 标识（D31）。
///
/// 布局（`#[repr(C)]`，汇编进程按以下偏移硬编码，互指）：
/// - sender  @ offset 0（u32，内核在 send 时填写发送方 pid）
/// - recver  @ offset 4（u32，内核填写接收方 pid）
/// - payload @ offset 8（[u8; 32] 定长载荷，进程自定内容）
/// - 总大小 = 40 字节
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Message {
    pub sender: u32,
    pub recver: u32,
    pub payload: [u8; 32],
}

impl Message {
    /// 空消息（payload 全零）。
    pub const fn new() -> Self {
        Self {
            sender: 0,
            recver: 0,
            payload: [0; 32],
        }
    }
}

/// Message 大小与布局的编译期校验（契约固化的一部分）。
const _: () = {
    assert!(core::mem::size_of::<Message>() == 40);
    assert!(core::mem::offset_of!(Message, sender) == 0);
    assert!(core::mem::offset_of!(Message, recver) == 4);
    assert!(core::mem::offset_of!(Message, payload) == 8);
};
