//! service-shell —— 交互 shell 服务（Task J，well-known pid 10，D49）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89600000 = 0x89000000 + 0x600000，QEMU loader 装配期装入，
//! run.sh），pm 经 process_create(源=cache 区 HPA) 运行期创建——与
//! service-exec 同模式（D46/D49）。
//!
//! 进程形态约束（cache 区 G 阶段只读、VS 段 R|X）：
//! - 映像区（VA 0x40000000..0x40200000）**零写入**——本进程零可变 static
//!   （.bss/.data 为空；shell_entry.S 不清 bss、栈不进映像）；
//! - 可写状态 = MM 区块（VA 0x40400000..0x40600000，pm 经 map_block 映射）：
//!   栈 0x40400000..0x40404000（16KiB，向下生长）、读行缓冲
//!   0x40404000..0x40404100（256B）、消息缓冲 0x40404104 起（send/recv
//!   各 40B）。
//!
//! 行为（D49）：读行循环——getchar syscall 11 轮询（非阻塞：NoData →
//! yield，输入缓冲在本进程，内核不缓存）+ echo + backspace（0x7f/0x08，
//! 回显 "\x08 \x08"）；命令表 help/echo/run/ps/cat/exit；
//! **前台独占控制台**（run 后 ipc_send 存活探针等 app 死亡才继续读输入）；
//! cat 向 store checkout（G 的 D40③ interception 检查点——本进程快照经
//! G 用户级 revoke 无 STORE_READ → CapDenied 结构化错误行，不绕过）；
//! exit 走 pm 退出协议（exit_request → 批准 → 内核 exit）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../shell_entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, putstr};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::shell_protocol::{APP_CRASH, APP_HELLO, CMD_PS, CMD_RUN, J_GO_MAGIC};
use sos_services::store_protocol::{CMD_CHECKOUT, ERR_CAP_DENIED, ST_PID};
use sos_services::syscall;

// ---- 可写状态块布局（VM 区块 0x40400000，R|W；映像区零写入）----
/// 读行缓冲（256B，含 NUL 终止）。
const LINE_BASE: usize = 0x4040_4000;
/// 行缓冲容量（含 NUL）。
const LINE_CAP: usize = 256;
/// 当前行长（u32 LE；紧随行缓冲之后）。
const LEN_PTR: usize = 0x4040_4100;
/// send 消息缓冲（Message = 40B）。
const SEND_MSG: usize = 0x4040_4104;
/// recv 消息缓冲（Message = 40B）。
const RECV_MSG: usize = 0x4040_412C;

/// 服务入口（shell_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-shell: boot at VA 0x40000000 (pid 10, well-known shell; image from package cache 0x89600000 R|X, writable state at 0x40400000, D49)\n");

    // 等 pm 的 GO（创建 + 可写块映射后发送；GO 到达即映射已就位）。
    // payload 经 volatile 读取：内核在 ecall 期间写入 recv 缓冲，编译器对
    // 跨 ecall 的普通载荷读存在 layout 敏感的 O2 误调度（见 service_pm
    // payload_u32 注释——Task I 实测同病类），volatile 强制真实加载。
    let mut msg = Message::new();
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == J_GO_MAGIC {
            break;
        }
    }
    putstr("[sos-services] service-shell: go received — read-line loop (getchar syscall 11 non-blocking poll + yield; commands: help/echo/run/ps/cat/exit)\n");

    line_reset();
    prompt();
    loop {
        let (err, ch) = syscall::getchar();
        if err == Error::NoData {
            // 非阻塞语义：无输入 → yield，输入缓冲在本进程（内核不缓存）。
            syscall::yield_now();
            continue;
        }
        if err != Error::Success {
            continue;
        }
        match ch {
            b'\r' | b'\n' => {
                putstr("\n");
                execute_line();
                line_reset();
                prompt();
            }
            0x7f | 0x08 => {
                // backspace：删末字符 + 终端惯例回显（\b 空格 \b）。
                let n = line_len();
                if n > 0 {
                    set_len(n - 1);
                    putstr("\x08 \x08");
                }
            }
            c if c >= 0x20 && c < 0x7f => {
                // 可打印字符：入缓冲 + echo（回显 = 输入链可见证据）。
                let n = line_len();
                if n < LINE_CAP - 1 {
                    // SAFETY：单 hart 顺序执行；行缓冲在可写区块内。
                    // write_volatile：与 line_len 的 read_volatile 配对——
                    // 跨 ecall 的普通读/写存在 layout 敏感的 O2 误调度
                    // （riscv64 后端，本仓库 Task I 实测同病类），行缓冲与
                    // 长度是本进程与内核输入链之间的共享面，全部 volatile。
                    unsafe { core::ptr::write_volatile((LINE_BASE + n) as *mut u8, c) };
                    set_len(n + 1);
                    syscall::putchar(c);
                }
            }
            _ => {
                // 其余控制字符（\t 等）忽略——POC 最小行编辑面。
            }
        }
    }
}

/// 执行一行命令：先经 read_volatile 把行缓冲拷贝到栈上局部数组（行长
/// 钳制 LINE_CAP），再在局部数组上拆首 token = 命令、其余（去前导空格）
/// = 参数并分发。
///
/// 结构（2026-08-15 O2 误编译实证）：原实现 = tokenize 直接对行缓冲
/// 切片扫描（from_raw_parts(LINE_BASE, n) + 索引循环）。该形态在 O2 下
/// 产生 layout 敏感的误编译——实测行缓冲内容与长度字段均正确（内核
/// 陷阱内转储实证 7 = "echo hi"），但本函数读到的行长变成 0x1FC000
/// （2MiB − 16KiB），put_arg 以巨大长度走查整个区块直到 0x40600000
/// 页错误死亡（fatal scause=13 stval=0x40600000 实证；O1 构建与加调试
/// 行均不触发——layout 敏感）。加固：行长钳制 LINE_CAP（真实不变量：
/// 缓冲 256B，超长读取本身越界）+ 全部经 read_volatile 拷贝到栈上
/// 局部数组后扫描（volatile 语义消除跨 ecall 缓存误调度；局部数组无
/// 指针来源问题）。语义与加固前一致（行长 ≤ 255 的正常路径逐字节等价）。
fn execute_line() {
    let n = line_len().min(LINE_CAP);
    let mut buf = [0u8; LINE_CAP];
    // SAFETY：行缓冲在可写区块内；n 已钳制 ≤ LINE_CAP。
    for i in 0..n {
        buf[i] = unsafe { core::ptr::read_volatile((LINE_BASE + i) as *const u8) };
    }
    let buf = &buf[..n];
    let mut i = 0usize;
    while i < n && buf[i] == b' ' {
        i += 1;
    }
    let cmd_start = i;
    while i < n && buf[i] != b' ' {
        i += 1;
    }
    let cmd = &buf[cmd_start..i];
    while i < n && buf[i] == b' ' {
        i += 1;
    }
    let arg = &buf[i..n];
    match cmd {
        b"help" => {
            putstr("[sos-services] service-shell: help — commands: echo <text> / run <hello|crash> / ps / cat <rev> / exit\n");
        }
        b"echo" => {
            put_arg(arg);
            putstr("\n");
        }
        b"run" => run_cmd(arg),
        b"ps" => ps_cmd(),
        b"cat" => cat_cmd(arg),
        b"exit" => exit_cmd(),
        b"" => {
            // 空行：仅提示。
        }
        _ => {
            putstr("[sos-services] service-shell: unknown command: ");
            put_arg(cmd);
            putstr(" (type 'help' for command list)\n");
        }
    }
}

/// run <hello|crash>：shell → pm（CMD_RUN）→ pm 分配区块 → assembler
/// launch（store checkout 物化 + process_create，D48）→ pm watch + 回复。
/// **前台独占**：等 app 死亡（ipc_send 存活探针——活 → Success、死 →
/// InvalidPid）后才返回读行循环（job control 非目标，D49）。
fn run_cmd(arg: &[u8]) {
    let tag = match arg {
        b"hello" => APP_HELLO,
        b"crash" => APP_CRASH,
        _ => {
            putstr("[sos-services] service-shell: unknown app: ");
            put_arg(arg);
            putstr(" (known: hello / crash)\n");
            return;
        }
    };
    putstr("[sos-services] service-shell: run ");
    put_arg(arg);
    putstr(" -> service-pm (J launch, D48)\n");

    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_RUN;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: run send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_RUN);
    let reply_err = vu32(&reply, 4);
    let pid = vu64(&reply, 8) as usize;
    if reply_err != 0 || pid == 0 {
        putstr("[sos-services] service-shell: run failed (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        return;
    }
    putstr("[sos-services] service-shell: app pid ");
    putdec(pid);
    putstr(" running — foreground wait for app exit (exclusive console discipline, D49)\n");

    // 存活探针等 app 死亡（hello：pm 协议退出；crash：F1b 死亡转换）。
    let probe = send_msg_mut();
    *probe = Message::new();
    loop {
        let perr = syscall::ipc_send(pid, probe);
        if perr == Error::InvalidPid {
            break;
        }
        syscall::yield_now();
    }
    putstr("[sos-services] service-shell: app pid ");
    putdec(pid);
    putstr(" exited — console back to shell\n");
}

/// ps：shell → pm（CMD_PS）→ pm 打印清单并回复条目数。
fn ps_cmd() {
    putstr("[sos-services] service-shell: ps -> service-pm\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: ps send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(PM_PID, CMD_PS);
    let count = vu64(&reply, 8) as usize;
    putstr("[sos-services] service-shell: ps -> ");
    putdec(count);
    putstr(" entries (list printed by service-pm)\n");
}

/// cat <rev>：shell → store checkout。本进程快照经 G 的用户级 revoke 无
/// STORE_READ → store 的 D40③ interception 检查点结构化拒绝 CapDenied
/// （G 的语义，不绕过——cap 检查先于区块/revision 使用，见
/// service_store handle_checkout）。rev 参数仅回显，不参与判别。
fn cat_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr("[sos-services] service-shell: usage: cat <rev>\n");
        return;
    }
    putstr("[sos-services] service-shell: cat ");
    put_arg(arg);
    putstr(" -> service-store checkout\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CHECKOUT;
    // hpa = 0：cap 检查先于区块使用（handle_checkout 的 interception 在
    // mm_map/rev 读取之前）——本进程无 STORE_READ，hpa 不会被触碰。
    msg.payload[4..12].copy_from_slice(&0u64.to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("[sos-services] service-shell: cat send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = wait_reply(ST_PID, CMD_CHECKOUT);
    let reply_err = vu32(&reply, 4);
    if reply_err == ERR_CAP_DENIED {
        putstr("[sos-services] service-shell: cat ");
        put_arg(arg);
        putstr(" -> CapDenied (no CAP_STORE_READ; D40-3 interception at store)\n");
    } else {
        putstr("[sos-services] service-shell: cat: unexpected reply err ");
        putdec(reply_err as usize);
        putstr(" — structured, not silent\n");
    }
}

/// exit：shell → pm 退出协议（D43）→ 批准 → 内核 exit。
fn exit_cmd() {
    putstr("[sos-services] service-shell: exit -> pm exit protocol (D43)\n");
    let msg = send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXIT_REQUEST;
    let serr = syscall::ipc_send(PM_PID, msg);
    putstr("[sos-services] service-shell: exit_request sent to service-pm (pid 1), err ");
    putdec(serr as usize);
    putstr("\n");
    loop {
        let rmsg = recv_msg_mut();
        let err = syscall::ipc_recv(rmsg);
        // sender/命令均 volatile 判别（理由见 GO 等待注释）。
        let sender = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
        if err == Error::Success && sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            break;
        }
    }
    putstr("[sos-services] service-shell: exit granted by service-pm — kernel exit (pm protocol final step)\n");
    syscall::process_exit();
}

/// 等待指定 sender + 命令回显的回复（非匹配消息忽略——本进程只接收自己
/// 请求的回复；单 hart 顺序执行下无并发流量）。
fn wait_reply(sender: usize, cmd: u8) -> Message {
    loop {
        let rmsg = recv_msg_mut();
        let err = syscall::ipc_recv(rmsg);
        // volatile：内核在 ecall 期间写入。
        let s = unsafe { core::ptr::read_volatile(&rmsg.sender as *const u32) };
        let c = unsafe { core::ptr::read_volatile(rmsg.payload.as_ptr()) };
        if err == Error::Success && s as usize == sender && c == cmd {
            return *rmsg;
        }
    }
}

/// Message.payload 的 4 字节对齐 offset 读 u32（volatile 强制真实加载——
/// 依据见 service_pm payload_u32：O2 跨 ecall 陈旧寄存器误调度，Task I 实测）。
fn vu32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 4 对齐；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合，
/// 避免 8 字节对齐假设；理由见 [`vu32`]）。
fn vu64(msg: &Message, off: usize) -> u64 {
    (vu32(msg, off) as u64) | ((vu32(msg, off + 4) as u64) << 32)
}

/// 行长（u32 LE @ LEN_PTR）。
#[inline]
fn line_len() -> usize {
    // SAFETY：LEN_PTR 在可写区块内；本进程唯一写入者。
    unsafe { core::ptr::read_volatile(LEN_PTR as *const u32) as usize }
}

fn set_len(n: usize) {
    // SAFETY：同 line_len。
    unsafe { core::ptr::write_volatile(LEN_PTR as *mut u32, n as u32) }
}

fn line_reset() {
    set_len(0);
}

fn put_arg(arg: &[u8]) {
    // 参数为纯 ASCII 输入（读行过滤 0x20..0x7f）；按字节打印。
    for c in arg {
        syscall::putchar(*c);
    }
}

fn prompt() {
    putstr("sos> ");
}

#[inline]
fn send_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(SEND_MSG as *mut Message) }
}

#[inline]
fn recv_msg_mut() -> &'static mut Message {
    // SAFETY：同 send_msg_mut。
    unsafe { &mut *(RECV_MSG as *mut Message) }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-shell PANIC: ");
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
