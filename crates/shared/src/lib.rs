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
    QueueFull = 2,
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
