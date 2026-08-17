//! `apps` —— 系统命令应用 crate（Task M1/M2，D52 第三层 ABI）。
//!
//! D52 决策 ①：系统命令集独立为应用 crate（workspace 成员）。本 crate =
//! - [`cmd`]：命令应用模板库——argv 块协议解析（argc/arg，volatile 读 +
//!   边界校验 + NUL/UTF-8 处理，越界 → `None` 不 panic）+ pm 退出协议封装
//!   （`exit_protocol()`，hello 同款：exit_request → 等 pm 批准 → 内核
//!   process_exit）+ M2 纯解析 helper（`parse_pid`/`launch_tag`）。argv
//!   解析核心为纯逻辑（内存访问经 [`VaMem`] 注入），host 上以「可参数化
//!   VA + 假块」真实单测（边界/负向，见 tests/cmd_tests.rs）。
//! - [`client`]（Task M2）：/bin 命令 app 公共运行库——GO 等待（W 块 HPA
//!   缓存）+ IPC send/recv + volatile 载荷读 + vfs/blk/pm 请求封装
//!   （共享块数据面，禁止 IPC 消息流冒充）。仅 riscv64。
//! - `echo` + 12 个命令 bin（src/bin/*.rs）：M2 的 12 命令命令族
//!   （echo/ls/cat/mkdir/rm/write/ps/snapshot/rollback/caps/blktest/run）
//!   + **W1 追加 `ws`**（第 13 命令：workspace 管理——list/status/create/
//!   destroy/restart 经 syscall 12 直调，内核只校验/转发，workspace 语义
//!   在 HiveBase（D28））。
//!
//! argv 块协议（D52；与 sos_services::shell_protocol 的 ARGV_* 常量互指，
//! 两处必须一致）：
//! - 位置：app 块内 ARGV_OFF = 0x1F000（VA 0x4001F000；app 块 = 2MiB RWX
//!   区块，checkout 只写 [0, len) 且 len ≤ 64KiB——与 argv 区不重叠，
//!   linker.ld ASSERT 静态断言布局末端 < ARGV_OFF）。
//! - 布局：|argc u32 LE|argv[0..argc] 指针（绝对 VA）u32 LE × argc|
//!   字符串区 NUL 分隔|。argv 区上限 ARGV_MAX = 1KiB、argc ≤ ARGC_MAX = 16。
//! - 写入方：pm 在 CMD_LAUNCH 之前经共享区块数据面写入（shell 块 argv
//!   字节 → pm → app 块；禁止 IPC 消息流冒充 argv）。
//! - 读取方：本 crate 的 [`cmd::argc`]/[`cmd::arg`]——目标构建直读绝对 VA
//!   （volatile 单字节——pm 经另一映射写同一 HPA，跨进程共享面 O2 纪律，
//!   同仓库 payload_u32/line_len 先例）。

#![no_std]

/// 命令应用模板库（D52 第三层 ABI：argv 块 + pm 退出协议）。
pub mod cmd {
    /// app 块链接基址（统一 VA 0x40000000，D33/D52）。
    pub const ARGV_BASE_VA: usize = 0x4000_0000;
    /// app 块内 argv 块 offset（ARGV_OFF；VA = 0x4001F000）。
    pub const ARGV_OFF: usize = 0x1_F000;
    /// argv 区上限（1KiB；含头 + 指针数组 + 字符串区）。
    pub const ARGV_MAX: usize = 1024;
    /// argc 上限（pm 写入前校验；本库读取时钳制——防御坏块）。
    pub const ARGC_MAX: usize = 16;

    /// argv 区内存读取接口（D52 host 测试接缝）：
    /// - 目标构建 = [`RawVaMem`]：绝对 VA 直读（单字节 volatile——跨进程
    ///   共享面 O2 纪律；字节区直切片物化）。
    /// - host 测试 = 假块切片（macOS 禁止 sub-4GiB 映射，真实内存无法
    ///   承载 u32 VA 域——经本 trait 注入同一解析语义，含成功 deref
    ///   路径，边界/NUL/UTF-8 全部真实执行）。
    pub trait VaMem {
        /// 单字节读（目标实现 = volatile 直读）。
        fn read_u8(&self, va: usize) -> u8;
        /// 字节区物化（解析层完成边界/NUL 校验后调用一次；va 起 len 字节）。
        fn read_bytes<'a>(&'a self, va: usize, len: usize) -> Option<&'a [u8]>;
    }

    /// 目标直读内存（绝对 VA；ZST）。
    pub struct RawVaMem;

    impl VaMem for RawVaMem {
        fn read_u8(&self, va: usize) -> u8 {
            // SAFETY：va 在 argv 区内（解析层边界保证；区 ≤ 1KiB、块 2MiB
            // RWX）。volatile：pm 经另一映射写同一 HPA，跨进程共享面纪律。
            unsafe { core::ptr::read_volatile(va as *const u8) }
        }

        fn read_bytes<'a>(&'a self, va: usize, len: usize) -> Option<&'a [u8]> {
            // SAFETY：va..va+len 已由解析层边界校验落在 argv 区内；app 块
            // 在进程生命周期内常驻（RWX 区块随进程存在）。
            Some(unsafe { core::slice::from_raw_parts(va as *const u8, len) })
        }
    }

    /// 目标直读内存实例（'static——包装函数经 &RAW_VA_MEM 借用以返回
    /// 'static 切片）。
    static RAW_VA_MEM: RawVaMem = RawVaMem;

    /// u32 LE 字段读取（4 次单字节 volatile——无对齐假设：host 假块 1
    /// 对齐、真实块字段 4 对齐，两端一致）。
    fn read_u32(mem: &dyn VaMem, va: usize) -> u32 {
        let mut b = [0u8; 4];
        for (i, slot) in b.iter_mut().enumerate() {
            *slot = mem.read_u8(va + i);
        }
        u32::from_le_bytes(b)
    }

    /// 读 argv 块头（base + ARGV_OFF）的 argc；> ARGC_MAX 钳制（坏块防御，
    /// 不 panic）。`mem` = 内存注入（目标 = 直读绝对 VA；host 测试 =
    /// 假块切片）。
    pub fn argc_at_with(base: usize, mem: &dyn VaMem) -> usize {
        (read_u32(mem, base + ARGV_OFF) as usize).min(ARGC_MAX)
    }

    /// 第 i 个参数（0 起）。边界校验：i < argc、指针落在 argv 区内、
    /// 字符串在区内 NUL 终止、UTF-8 合法——违规 → `None`（不 panic）。
    /// `mem` = 内存注入（同上；解析语义与目标直读逐字节同构，含成功
    /// deref 路径）。
    pub fn arg_at_with<'a>(base: usize, i: usize, mem: &'a dyn VaMem) -> Option<&'a str> {
        let region = base + ARGV_OFF;
        let n = argc_at_with(base, mem);
        if i >= n {
            return None;
        }
        let header_end = region + 4 + 4 * n;
        let ptr = read_u32(mem, region + 4 + 4 * i) as usize;
        // 指针必须在字符串区内（≥ 头末端、< 区末端）——坏块/恶意指针拒绝。
        if ptr < header_end || ptr >= region + ARGV_MAX {
            return None;
        }
        // NUL 扫描（区内有界；未终止 → None）。
        let mut len = 0usize;
        loop {
            let b = mem.read_u8(ptr + len);
            if b == 0 {
                break;
            }
            len += 1;
            if ptr + len >= region + ARGV_MAX {
                return None;
            }
        }
        // UTF-8 校验（非法 → None）。
        core::str::from_utf8(mem.read_bytes(ptr, len)?).ok()
    }

    // ---- 目标直读包装（本进程 app 块；host 测试经 *_with 注入假块）----

    /// 本进程 app 块（VA 0x40000000 基准）的 argc。
    pub fn argc_at(base: usize) -> usize {
        argc_at_with(base, &RAW_VA_MEM)
    }

    /// 本进程 app 块（VA 0x40000000）的 argc。
    pub fn argc() -> usize {
        argc_at(ARGV_BASE_VA)
    }

    /// 本进程 app 块的第 i 个参数。
    pub fn arg_at(base: usize, i: usize) -> Option<&'static str> {
        arg_at_with(base, i, &RAW_VA_MEM)
    }

    /// 本进程 app 块的第 i 个参数。
    pub fn arg(i: usize) -> Option<&'static str> {
        arg_at(ARGV_BASE_VA, i)
    }

    /// pm 退出协议（hello 同款，D43）：exit_request → 等 pm 批准（判别含
    /// sender == pm——防御性加固，编号空间与服务命令正交）→ 内核
    /// process_exit（pm 流程末步）。协议步骤行包 `if !quiet()` gate
    /// （Task N1：NORMAL 下 app 全程 = 输出 + 提示符，无服务噪音）。
    /// 仅 riscv64（含 ecall）。
    #[cfg(target_arch = "riscv64")]
    pub fn exit_protocol() -> ! {
        use shared::{Error, Message};
        use sos_services::console::{putdec, putstr};
        use sos_services::pm_protocol::PM_PID;
        use sos_services::protocol::CMD_EXIT_REQUEST;
        use sos_services::{quiet, syscall};

        if !quiet() {
            putstr("[sos-services] apps: exit requested via pm protocol (D43)\n");
        }
        let mut req = Message::new();
        req.payload[0] = CMD_EXIT_REQUEST;
        let send_err = syscall::ipc_send(PM_PID, &req);
        if !quiet() {
            putstr("[sos-services] apps: exit_request sent to service-pm (pid 1), err ");
            putdec(send_err as usize);
            putstr("\n");
        }
        loop {
            let mut msg = Message::new();
            let err = syscall::ipc_recv(&mut msg);
            // 批准判别含 sender==pm（防御性加固：编号空间与服务命令正交）。
            if err == Error::Success
                && msg.sender as usize == PM_PID
                && msg.payload[0] == CMD_EXIT_REQUEST
            {
                break;
            }
        }
        if !quiet() {
            putstr("[sos-services] apps: exit granted by service-pm — kernel exit (pm protocol final step)\n");
        }
        syscall::process_exit();
    }

    // ---- Task M2（D52）纯解析 helper（host 可测）----

    /// 十进制 pid 解析（纯数字；空/超 3 位/非数字 → None）。/bin/caps 的
    /// 可选 pid 参数用（默认目标 = shell pid 10）。
    pub fn parse_pid(s: &str) -> Option<usize> {
        if s.is_empty() || s.len() > 3 {
            return None;
        }
        let mut v = 0usize;
        for c in s.bytes() {
            if !(b'0'..=b'9').contains(&c) {
                return None;
            }
            v = v * 10 + (c - b'0') as usize;
        }
        Some(v)
    }

    /// launch app 标签解析（/bin/run 的 argv[1] → pm CMD_RUN 的 app tag；
    /// M1 三 app：hello/crash/echo——其余 → None，结构化报错不猜测）。
    pub fn launch_tag(name: &str) -> Option<u32> {
        match name {
            "hello" => Some(sos_services::shell_protocol::APP_HELLO),
            "crash" => Some(sos_services::shell_protocol::APP_CRASH),
            "echo" => Some(sos_services::shell_protocol::APP_ECHO),
            _ => None,
        }
    }

    /// ws 子命令 → syscall 12 op 码（shared WS_OP_*；/bin/ws 用，host 可测）。
    /// 未知子命令 → None（结构化 usage，不猜测）。
    pub fn ws_sub_op(sub: &str) -> Option<u32> {
        match sub {
            "list" => Some(shared::WS_OP_LIST),
            "status" => Some(shared::WS_OP_STATUS),
            "create" => Some(shared::WS_OP_CREATE),
            "destroy" => Some(shared::WS_OP_DESTROY),
            "restart" => Some(shared::WS_OP_RESTART),
            "switch" => Some(shared::WS_OP_SWITCH),
            _ => None,
        }
    }

    /// ws guest 状态码 → 显示名（shared WS_STATE_*；未知值如实显示码，
    /// 不吞没）。
    pub fn ws_state_name(state: u32) -> Option<&'static str> {
        match state {
            shared::WS_STATE_RUNNING => Some("Running"),
            shared::WS_STATE_DEAD => Some("Dead"),
            shared::WS_STATE_DONE => Some("Done"),
            _ => None,
        }
    }
}

/// Task M2（D52）：命令 app 公共 panic handler（每 bin 以本宏声明——
/// 与 M1 echo 的 handler 同构：打印 bin 标签 + 位置后 spin，可经
/// watchdog 观察；禁止吞没）。
#[macro_export]
macro_rules! app_panic_handler {
    ($label:expr) => {
        #[cfg(target_arch = "riscv64")]
        #[panic_handler]
        fn panic(info: &core::panic::PanicInfo) -> ! {
            use sos_services::console::{putdec, putstr};
            putstr("[sos-services] ");
            putstr($label);
            putstr(" PANIC: ");
            if let Some(location) = info.location() {
                putstr(location.file());
                putstr(":");
                putdec(location.line() as usize);
            } else {
                putstr("unknown location");
            }
            putstr(" — spin (visible via watchdog)\n");
            loop {}
        }
    };
}

/// Task M2（D52）：/bin 命令 app 公共运行库（仅 riscv64）。
///
/// 运行形态（D52 第三层 ABI）：pm 的 handle_exec 经 vfs READ 把 /bin/<cmd>
/// 镜像物化到 MM 池块（镜像块，RWX，链接 VA 0x40000000——argv 块在
/// ARGV_OFF）+ 分配独立 W 块（2MiB，map_block 进 app 根 VA 0x40400000）
/// 后 process_create + GO（EXEC_GO_MAGIC + [4..12]=W 块 HPA u64 LE）。
/// 全部可写命令状态（send/recv 缓冲、W HPA 缓存）在镜像块 .bss；W 块
/// **仅作数据面**：vfs 客户端区块（path @ PATH_OFF、内容 @ DATA_OFF）、
/// blk 缓冲（offset 0x10000）、run 的 argv 转发区（offset SHELL_ARGV_OFF）
/// ——W 块可被 pm 收回复用（/bin/run → CMD_RUN 的 app 区块交接），app
/// 收到 CMD_RUN 回复后不得再触碰 W 块。
#[cfg(target_arch = "riscv64")]
pub mod client {
    use core::cell::UnsafeCell;
    use shared::{Error, Message};
    use sos_services::bin_protocol::{APP_W_VA, EXEC_GO_MAGIC};
    use sos_services::blk_protocol::BLK_PID;
    use sos_services::cap_protocol::CMD_CAP_QUERY;
    use sos_services::console::{putdec, putstr};
    use sos_services::pm_protocol::PM_PID;
    use sos_services::syscall;
    use sos_services::vfs_protocol::{
        DATA_OFF, ERR_CAP_DENIED, ERR_ISDIR, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOSPC, ERR_STORE,
        PATH_OFF, VFS_PID,
    };

    /// W 块 VA 基址（pm 经 map_block 映射；GO 到达前不可访问）。
    pub const W_VA: usize = APP_W_VA;
    /// vfs 客户端区块 path 区 VA（W 块内 offset PATH_OFF）。
    pub const PATH_VA: usize = W_VA + PATH_OFF;
    /// vfs 客户端区块内容/ls 结果区 VA（W 块内 offset DATA_OFF）。
    pub const DATA_VA: usize = W_VA + DATA_OFF;
    /// blk 数据缓冲 VA（W 块内 offset 0x10000——J4 BLK_BUF_OFF 同款几何）。
    pub const BLK_BUF_VA: usize = W_VA + 0x1_0000;
    /// run 的 argv 转发区 VA（W 块内 offset SHELL_ARGV_OFF 0x1C000——
    /// 与 shell 的 argv 区同款布局：NUL 分隔字节）。
    pub const FWD_ARGV_VA: usize = W_VA + 0x1_C000;

    // 消息缓冲与 W HPA 缓存（.bss static——镜像块 RWX；W 块仅作数据面，
    // 见模块头）。
    struct SendBuf(UnsafeCell<Message>);
    /// SAFETY：单 hart 顺序执行（VU 进程无并发路径）。
    unsafe impl Sync for SendBuf {}
    static SEND: SendBuf = SendBuf(UnsafeCell::new(Message::new()));

    struct RecvBuf(UnsafeCell<Message>);
    /// SAFETY：同 SendBuf。
    unsafe impl Sync for RecvBuf {}
    static RECV: RecvBuf = RecvBuf(UnsafeCell::new(Message::new()));

    struct WStore(UnsafeCell<usize>);
    /// SAFETY：同 SendBuf。
    unsafe impl Sync for WStore {}
    static W_HPA: WStore = WStore(UnsafeCell::new(0));

    #[inline]
    pub fn send_msg_mut() -> &'static mut Message {
        // SAFETY：单 hart 顺序执行；本进程唯一使用者。
        unsafe { &mut *SEND.0.get() }
    }

    #[inline]
    pub fn recv_msg_mut() -> &'static mut Message {
        // SAFETY：同 send_msg_mut。
        unsafe { &mut *RECV.0.get() }
    }

    /// 本进程 W 块 HPA（GO 时缓存；M1 汇编器 launch 路径 = 0）。
    #[inline]
    pub fn w_hpa() -> usize {
        // SAFETY：单 hart 顺序执行。
        unsafe { *W_HPA.0.get() }
    }

    /// 等 pm 的 GO（EXEC_GO_MAGIC + [4..12]=W 块 HPA u64 LE）→ 缓存并
    /// 返回 W HPA。GO 到达即 W 块映射已就位（pm 的 map_block 先于 GO 发送
    /// ——K 纪律）。M1 汇编器 launch 路径的 echo 无 W 块 → HPA=0。
    pub fn wait_go() -> usize {
        loop {
            let msg = recv_msg_mut();
            let err = syscall::ipc_recv(msg);
            let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
            if err == Error::Success && magic == EXEC_GO_MAGIC {
                let hpa = (vu32(msg, 4) as u64) | ((vu32(msg, 8) as u64) << 32);
                // SAFETY：单 hart 顺序执行。
                unsafe { *W_HPA.0.get() = hpa as usize };
                return hpa as usize;
            }
        }
    }

    /// Message.payload 的 4 字节对齐 offset 读 u32（volatile 强制真实加载
    /// ——O2 跨 ecall 陈旧寄存器误调度纪律，Task I payload_u32 先例）。
    #[inline]
    pub fn vu32(msg: &Message, off: usize) -> u32 {
        // SAFETY：off 4 对齐；Message 布局见 shared/ 契约。
        unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
    }

    /// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32
    /// 组合，避免 8 字节对齐假设；理由见 [`vu32`]）。
    #[inline]
    pub fn vu64(msg: &Message, off: usize) -> u64 {
        (vu32(msg, off) as u64) | ((vu32(msg, off + 4) as u64) << 32)
    }

    /// 等指定 sender + 命令回显的回复（非匹配忽略；volatile 逐字段拷贝
    /// ——与 service_shell wait_reply 同款纪律，FS-1 实测修复）。
    pub fn wait_reply(sender: usize, cmd: u8) -> Message {
        loop {
            let rmsg = recv_msg_mut();
            let err = syscall::ipc_recv(rmsg);
            // volatile：内核在 ecall 期间写入。
            let s = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
            let c = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
            if err == Error::Success && s as usize == sender && c == cmd {
                let mut out = Message::new();
                out.sender = s;
                out.recver = unsafe { core::ptr::read_volatile(&rmsg.recver as *const u32) };
                for i in 0..32 {
                    out.payload[i] = unsafe {
                        core::ptr::read_volatile(rmsg.payload.as_ptr().add(i))
                    };
                }
                return out;
            }
        }
    }

    /// path 字节 → W 块 PATH_VA（volatile——跨 ecall 共享面纪律）。
    pub fn put_path(path: &str) {
        for (i, b) in path.bytes().enumerate() {
            // SAFETY：PATH_VA + i 在 W 块内（path ≤ 128，vfs 同值）。
            unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, b) };
        }
    }

    /// 内容字节 → W 块 DATA_VA（volatile；vfs 经 MM map 数据面读取）。
    pub fn put_data(bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            // SAFETY：DATA_VA + i 在 W 块内（内容 ≤ FS_CONTENT_MAX）。
            unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, *b) };
        }
    }

    /// 从 DATA_VA 读回 n 字节并打印（cat/ls 结果输出；内容为 ASCII）。
    pub fn print_data(n: usize) {
        let cap = n.min(1024);
        for i in 0..cap {
            let b = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
            syscall::putchar(b);
        }
    }

    /// vfs 单次请求（cmd + path + data_len；path → PATH_VA）→ 等回复。
    /// 返回 (err, val0, val1)。W HPA = 客户端区块参数（GO 携带）。
    pub fn vfs_io(cmd: u8, path: &str, data_len: u32) -> (u32, u64, u64) {
        put_path(path);
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = cmd;
        msg.payload[4..12].copy_from_slice(&(w_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
        msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
        let serr = syscall::ipc_send(VFS_PID, msg);
        if serr != Error::Success {
            putstr("[sos-services] apps: vfs send failed err ");
            putdec(serr as usize);
            putstr("\n");
            return (0xFFFF_FFFF, 0, 0);
        }
        let reply = wait_reply(VFS_PID, cmd);
        (vu32(&reply, 4), vu64(&reply, 8), vu64(&reply, 16))
    }

    /// vfs 错误码 → 名字（结构化错误可见打印；不吞错误，N1）。
    pub fn vfs_err_name(code: u32) -> &'static str {
        match code {
            ERR_NOENT => "ENOENT",
            ERR_ISDIR => "EISDIR",
            ERR_CAP_DENIED => "CapDenied",
            ERR_NOSPC => "ENOSPC",
            ERR_NAMETOOLONG => "ENAMETOOLONG",
            ERR_STORE => "Store",
            _ => "Error",
        }
    }

    /// pm cap_query 单次（Success = 快照含权或授权有效；其余 → 不含权）。
    pub fn pm_cap_query(target: usize, cap: u32) -> bool {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CAP_QUERY;
        msg.payload[4..12].copy_from_slice(&(target as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
        let serr = syscall::ipc_send(PM_PID, msg);
        if serr != Error::Success {
            putstr("[sos-services] apps: cap query send failed err ");
            putdec(serr as usize);
            putstr("\n");
            return false;
        }
        let reply = wait_reply(PM_PID, CMD_CAP_QUERY);
        vu32(&reply, 4) == Error::Success as u32
    }

    /// blk read/write 请求（运行时 hpa/offset 参数）→ 回复 err。
    /// 数据面 = W 块内 BLK_BUF_VA（共享块，禁止 IPC 消息流冒充）。
    pub fn blk_io(cmd: u8, block_no: u64, hpa: usize, offset: u32) -> u32 {
        let msg = send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = cmd;
        msg.payload[4..12].copy_from_slice(&block_no.to_le_bytes());
        msg.payload[12..20].copy_from_slice(&(hpa as u64).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&offset.to_le_bytes());
        let serr = syscall::ipc_send(BLK_PID, msg);
        if serr != Error::Success {
            putstr("[sos-services] apps: blk io send failed err ");
            putdec(serr as usize);
            putstr("\n");
            return 2; // blk ERR_INVALID_ARG
        }
        let reply = wait_reply(BLK_PID, cmd);
        vu32(&reply, 4)
    }

    /// 存活探针等 pid 死亡（ipc_send InvalidPid = 已死；QueueFull/成功 =
    /// 存活）——前台独占纪律（D49 同款）。
    pub fn probe_exit(pid: usize) {
        let msg = send_msg_mut();
        *msg = Message::new();
        loop {
            let perr = syscall::ipc_send(pid, msg);
            if perr == Error::InvalidPid {
                return;
            }
            syscall::yield_now();
        }
    }
}
