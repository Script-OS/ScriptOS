//! `sos-services` —— 系统服务栈支持库（Task D1，D33）。
//!
//! 本 crate 的 bin（service-pm / client-test）是 **VU 用户态进程**：每进程
//! 独立 Sv39 根（E5）、统一链接 VA 0x40000000、镜像由 QEMU loader 装配期
//! 装入（D29 同机制）。所有能力经 `shared/` 契约（D31）的 VU ecall 进入
//! sos-kernel，本 crate **不含任何内核实现**（调度、页表、队列都在内核）。
//!
//! 模块：
//! - [`syscall`]：VU ecall 封装（print/yield/ipc_send/ipc_recv/process_create/
//!   map_block/unmap_block/process_exit，编号见 shared/）。
//! - [`console`]：经 print syscall 的输出（putstr/putdec/puthex）。
//! - [`protocol`]：service-pm 请求/回复 Message.payload 布局（P1 汇编客户端
//!   按同布局硬编码，见 sos-kernel/src/p1.S 注释互指）。

#![no_std]

/// service-pm 请求/回复协议（Task D1 约定；P1 汇编客户端互指）。
///
/// Message.payload 为 [u8; 32]，sender/recver 由内核填写（D31）。
/// - 请求：payload[0] = 命令；参数字段按 4 字节对齐的小端整数。
/// - 回复：payload[0] = 命令回显；payload[4..8] = `Error`（u32 LE）；
///   payload[8..16] = 新 pid（u64 LE，仅 Error::Success 时有效）。
pub mod protocol {
    /// 命令 1：创建进程。参数：payload[4..8]=镜像大小 u32 LE、
    /// payload[8..16]=镜像 HPA u64 LE、payload[16..24]=目标 VA u64 LE。
    pub const CMD_CREATE: u8 = 1;
    /// 命令 2：客户端校验完成（service-pm 打印 D1 OK 后 process_exit）。
    pub const CMD_DONE: u8 = 2;
}

/// VU ecall 封装（编号/语义见 shared/ 契约；内核在 sepc+4 后恢复）。
pub mod syscall {
    use core::arch::asm;
    use shared::{Error, Message, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT, SYSCALL_PRINT, SYSCALL_YIELD};

    /// 从内核返回的 usize 重建 Error（Error 为 repr(u32)，内核写入 a0 即其值）。
    fn err_of(v: usize) -> Error {
        match v {
            0 => Error::Success,
            1 => Error::InvalidPid,
            2 => Error::QueueFull,
            3 => Error::NoFreeSlot,
            _ => Error::InvalidArg,
        }
    }

    /// 打印一个字符（SYSCALL_PRINT）。
    #[inline]
    pub fn putchar(c: u8) {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PRINT,
                in("a0") c as usize,
                options(nostack, preserves_flags)
            );
        }
    }

    /// 主动让出 CPU（SYSCALL_YIELD，轮转主驱动是内核定时器）。
    #[inline]
    pub fn yield_now() {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_YIELD,
                options(nostack, preserves_flags)
            );
        }
    }

    /// IPC 发送（SYSCALL_IPC_SEND）：a0=接收方 pid、a1=消息指针。
    /// 返回结构化 Error（InvalidPid/QueueFull/Success）。
    #[inline]
    pub fn ipc_send(recver: usize, msg: *const Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") recver => err,
                in("a1") msg,
                in("a7") SYSCALL_IPC_SEND,
                options(nostack, preserves_flags)
            );
        }
        err_of(err)
    }

    /// IPC 接收（SYSCALL_IPC_RECV）：a0=消息指针。空队列 → 进程 Blocked
    /// （调度器跳过），消息投递时唤醒并回填，a0=Success。
    #[inline]
    pub fn ipc_recv(msg: *mut Message) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") msg => err,
                in("a7") SYSCALL_IPC_RECV,
                options(nostack, preserves_flags)
            );
        }
        err_of(err)
    }

    /// 创建进程（SYSCALL_PROCESS_CREATE）：a0=镜像 HPA、a1=大小、a2=目标 VA。
    /// 成功 (Error::Success, 新 pid)；失败 (具体错误码, 0)。
    #[inline]
    pub fn process_create(hpa: usize, size: usize, va: usize) -> (Error, usize) {
        let (err, pid): (usize, usize);
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") hpa => err,
                inlateout("a1") size => pid,
                in("a2") va,
                in("a7") SYSCALL_PROCESS_CREATE,
                options(nostack, preserves_flags)
            );
        }
        (err_of(err), pid)
    }

    /// 区块映射（SYSCALL_MAP_BLOCK）：a0=pid、a1=VA、a2=HPA、a3=perm。
    #[inline]
    pub fn map_block(pid: usize, va: usize, hpa: usize, perm: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a2") hpa,
                in("a3") perm,
                in("a7") shared::SYSCALL_MAP_BLOCK,
                options(nostack, preserves_flags)
            );
        }
        err_of(err)
    }

    /// 区块解除映射（SYSCALL_UNMAP_BLOCK）：a0=pid、a1=VA。
    #[inline]
    pub fn unmap_block(pid: usize, va: usize) -> Error {
        let err: usize;
        unsafe {
            asm!(
                "ecall",
                inlateout("a0") pid => err,
                in("a1") va,
                in("a7") shared::SYSCALL_UNMAP_BLOCK,
                options(nostack, preserves_flags)
            );
        }
        err_of(err)
    }

    /// 退出当前进程（SYSCALL_PROCESS_EXIT）：槽释放、独立根销毁、队列槽
    /// 归还内核池。不返回。
    #[inline]
    pub fn process_exit() -> ! {
        unsafe {
            asm!(
                "ecall",
                in("a7") SYSCALL_PROCESS_EXIT,
                options(noreturn)
            );
        }
    }
}

/// 经 print syscall 的输出。
pub mod console {
    use crate::syscall::putchar;

    pub fn putstr(s: &str) {
        for c in s.bytes() {
            putchar(c);
        }
    }

    pub fn putdec(mut n: usize) {
        if n == 0 {
            putchar(b'0');
            return;
        }
        let mut buf = [0u8; 20];
        let mut i = buf.len();
        while n > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        for b in &buf[i..] {
            putchar(*b);
        }
    }

    pub fn puthex(v: usize) {
        putstr("0x");
        for shift in (0..usize::BITS).step_by(4).rev() {
            let nibble = ((v >> shift) & 0xf) as u8;
            putchar(if nibble < 10 { b'0' + nibble } else { b'a' + nibble - 10 });
        }
    }
}
