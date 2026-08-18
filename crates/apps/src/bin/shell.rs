//! apps/bin/shell —— Task Shell-app（D54）：`/bin/shell` = 第 14 命令。
//!
//! OS 启动后默认交互 REPL（替代 NORMAL 服务 shell）。单块布局（AD-3）：
//! 镜像块即数据面（VA 0x40000000）——PATH_OFF 0x14000 / DATA_OFF 0x18000 /
//! SHELL_ARGV_OFF 0x1C000 / ARGV_OFF 0x1F000；代码/栈 < 0x14000。
//!
//! v1 = 核心 REPL/解析/分发：提示符 `[A]/[B]sos:cwd>` + getchar 11 轮询
//! + echo/backspace + W2-FIX 前台跳变重印；tokenize → 内建
//! （cd/exit/help/about/feat，无 demo）| PATH exec（vfs STAT `/bin/<cmd>`
//! → argv 转发 0x1C000 → CMD_EXEC → 前台探针）；FS 授权自刷新；N2 banner。
//! env/历史/管道/嵌套 shell = ROADMAP §2.1。
//!
//! vfs 客户端自写（协议同构 client::vfs_io，数据面 VA 指向本块内区，
//! 禁止使用 client 的 W_VA=0x40400000）。boot shell argc=0 合法。
//! 退出走 exit_protocol()。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{
    classify, encode_exec_argv, exit_protocol, resolve_path, split_cmd, ShellCmd, SHELL_PATH_MAX,
    ABOUT_BODY, ABOUT_TAIL, FEAT_LINES, HELP_BUILTIN_LINE, HELP_FEAT_LINE, HELP_FILE_LINE,
    HELP_SYS_LINE, NORMAL_BANNER,
};
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message, WS_OP_SELF};
#[cfg(target_arch = "riscv64")]
use sos_services::bin_protocol::CMD_EXEC;
#[cfg(target_arch = "riscv64")]
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CMD_CAP_GRANT};
#[cfg(target_arch = "riscv64")]
use sos_services::clean;
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::demo_protocol::DEMO_FS_REGRANT_TICKS;
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::PM_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::{SHELL_ARGV_MAX, SHELL_ARGV_OFF, SHELL_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{
    CMD_STAT, DATA_OFF, ERR_CAP_DENIED, ERR_EXISTS, ERR_NOTDIR, PATH_OFF, VFS_PID,
};

/// 自身镜像块基址（AD-3：数据面与代码同块）。
#[cfg(target_arch = "riscv64")]
const SELF_BASE: usize = 0x4000_0000;
/// vfs path 区 VA（本块 + PATH_OFF）。
#[cfg(target_arch = "riscv64")]
const PATH_VA: usize = SELF_BASE + PATH_OFF;
/// vfs 内容区 VA（本块 + DATA_OFF；v1 只 STAT，槽位保留）。
#[cfg(target_arch = "riscv64")]
#[allow(dead_code)]
const DATA_VA: usize = SELF_BASE + DATA_OFF;
/// 子命令 argv 转发区 VA（本块 + SHELL_ARGV_OFF；pm 隐式源）。
#[cfg(target_arch = "riscv64")]
const FWD_ARGV_VA: usize = SELF_BASE + SHELL_ARGV_OFF;
/// 行缓冲容量（含 NUL；O2 钳制）。
#[cfg(target_arch = "riscv64")]
const LINE_CAP: usize = 256;
/// 协议/证据行前缀（AD-7）。
#[cfg(target_arch = "riscv64")]
const PREFIX: &str = "[sos-services] apps-shell: ";

// 可变状态在镜像块 .bss（RWX；entry.S 清零）。行缓冲/cwd 一律 volatile
// ——O2 跨 ecall 陈旧寄存器误调度（service_shell 行长病史）。
// UnsafeCell：避免 static mut 引用告警（零警门禁）；单 hart 无并发。
#[cfg(target_arch = "riscv64")]
struct LineBuf(core::cell::UnsafeCell<[u8; LINE_CAP]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for LineBuf {}
#[cfg(target_arch = "riscv64")]
static LINE: LineBuf = LineBuf(core::cell::UnsafeCell::new([0; LINE_CAP]));

#[cfg(target_arch = "riscv64")]
struct U32Cell(core::cell::UnsafeCell<u32>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for U32Cell {}
#[cfg(target_arch = "riscv64")]
static LINE_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static CWD_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
struct CwdBuf(core::cell::UnsafeCell<[u8; SHELL_PATH_MAX]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for CwdBuf {}
#[cfg(target_arch = "riscv64")]
static CWD: CwdBuf = CwdBuf(core::cell::UnsafeCell::new([0; SHELL_PATH_MAX]));

#[cfg(target_arch = "riscv64")]
struct TagCell(core::cell::UnsafeCell<u8>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for TagCell {}
#[cfg(target_arch = "riscv64")]
static WS_TAG: TagCell = TagCell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-shell: boot at VA 0x40000000 (D54 /bin/shell REPL, single-block data plane)\n");
    }
    // GO 载荷 W HPA = 本块 HPA（Task B boot exec 同款 EXEC_GO_MAGIC）。
    let _hpa = client::wait_go();

    // cwd 初始 = "/"。
    unsafe {
        core::ptr::write_volatile(CWD.0.get() as *mut u8, b'/');
        core::ptr::write_volatile(CWD_LEN.0.get(), 1);
    }
    // W2：op 6 查自身 ws id + 前台位。
    let (werr, wdata) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
    let tag: u8 = if werr == Error::Success {
        if (wdata & 0xff) == 0 {
            b'A'
        } else {
            b'B'
        }
    } else {
        b'A'
    };
    unsafe { core::ptr::write_volatile(WS_TAG.0.get(), tag) };
    let mut was_foreground = werr == Error::Success && ((wdata >> 8) & 1) == 1;

    // N2 banner：用户可见，不 gate。NORMAL 默认 shell 自有文案——
    // 不复用 service-shell BANNER（VERIFY 测试驱动字节稳定；本面
    // 不带 service-shell: 前缀、不推销已删的 demo ×7）。
    putstr(NORMAL_BANNER);
    if !quiet() {
        putstr("[sos-services] apps-shell: go received — read-line loop (getchar syscall 11 non-blocking poll + yield)\n");
    }

    line_reset();
    prompt();
    let mut idle_polls: usize = 0;
    loop {
        let (err, ch) = syscall::getchar();
        if err == Error::NoData {
            // W2-FIX：每 512 次 NoData 查 fg 位，false→true 立即重印提示符。
            idle_polls += 1;
            if idle_polls >= 512 {
                idle_polls = 0;
                let (serr, sdata) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
                if serr == Error::Success {
                    let fg = ((sdata >> 8) & 1) == 1;
                    if fg && !was_foreground {
                        prompt();
                    }
                    was_foreground = fg;
                }
            }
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
                let n = line_len();
                if n > 0 {
                    set_len(n - 1);
                    putstr("\x08 \x08");
                }
            }
            c if c >= 0x20 && c < 0x7f => {
                let n = line_len();
                if n < LINE_CAP - 1 {
                    unsafe { core::ptr::write_volatile((LINE.0.get() as *mut u8).add(n), c) };
                    set_len(n + 1);
                    syscall::putchar(c);
                }
            }
            _ => {}
        }
    }
}

/// 行缓冲 volatile 拷到栈上再扫描（O2 行长纪律）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn execute_line() {
    let n = line_len().min(LINE_CAP);
    let mut buf = [0u8; LINE_CAP];
    for i in 0..n {
        buf[i] = unsafe { core::ptr::read_volatile((LINE.0.get() as *const u8).add(i)) };
    }
    let (cmd, arg) = split_cmd(&buf[..n]);
    match classify(cmd) {
        ShellCmd::Empty => {}
        ShellCmd::Cd => cd_cmd(arg),
        ShellCmd::Exit => exit_protocol(),
        ShellCmd::Help => help_grouped(),
        ShellCmd::About => about_cmd(),
        ShellCmd::Feat => feat_cmd(),
        ShellCmd::Path => exec_cmd(cmd, arg),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn help_grouped() {
    putstr(PREFIX);
    putstr("help - command groups:\n");
    putstr(HELP_FILE_LINE);
    putstr(HELP_SYS_LINE);
    putstr(HELP_BUILTIN_LINE);
    putstr(HELP_FEAT_LINE);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn about_cmd() {
    putstr(PREFIX);
    putstr(ABOUT_BODY);
    putstr(PREFIX);
    putstr(ABOUT_TAIL);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn feat_cmd() {
    putstr(PREFIX);
    for line in FEAT_LINES {
        putstr(line);
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn cd_cmd(arg: &[u8]) {
    if arg.is_empty() {
        putstr(PREFIX);
        putstr("usage: cd <path>\n");
        return;
    }
    let mut cwd = [0u8; SHELL_PATH_MAX];
    let cn = cwd_copy(&mut cwd);
    let mut path = [0u8; SHELL_PATH_MAX];
    let n = resolve_path(&cwd[..cn], arg, &mut path);
    if n == 0 {
        putstr(PREFIX);
        putstr("cd: path too long\n");
        return;
    }
    if !quiet() {
        putstr(PREFIX);
        putstr("cd ");
        put_bytes(arg);
        putstr(" -> service-vfs stat\n");
    }
    let (err, kind, _) = vfs_io(CMD_STAT, &path[..n], 0);
    if err != 0 {
        putstr(PREFIX);
        putstr("cd ");
        put_bytes(arg);
        putstr(" -> ");
        putstr(vfs_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    if kind != 2 {
        putstr(PREFIX);
        putstr("cd ");
        put_bytes(arg);
        putstr(" -> ENOTDIR (target is a file, structured)\n");
        return;
    }
    for i in 0..n {
        unsafe { core::ptr::write_volatile((CWD.0.get() as *mut u8).add(i), path[i]) };
    }
    unsafe { core::ptr::write_volatile(CWD_LEN.0.get(), n as u32) };
    // 委托行：'D'/'V' 打印、'N' 静默。
    if !clean() {
        putstr(PREFIX);
        putstr("cd -> ok (cwd = ");
        for i in 0..n {
            syscall::putchar(unsafe { core::ptr::read_volatile((CWD.0.get() as *const u8).add(i)) });
        }
        putstr(")\n");
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn unknown_command_line(cmd: &[u8], stat_err: u32) {
    putstr(PREFIX);
    putstr("unknown command: ");
    put_bytes(cmd);
    if stat_err == sos_services::vfs_protocol::ERR_NOENT || stat_err == 0xFFFF_FFFE {
        putstr(" (not in /bin — PATH lookup failed)\n");
    } else {
        putstr(" (PATH lookup failed: vfs err ");
        putdec(stat_err as usize);
        putstr(")\n");
    }
}

/// 命令名前 4 字节 → tag（不足右侧空格；与 TAG_* / BIN_APPS 同规则）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn cmd_tag(cmd: &[u8]) -> u32 {
    let mut b = [b' '; 4];
    let n = cmd.len().min(4);
    b[..n].copy_from_slice(&cmd[..n]);
    u32::from_le_bytes(b)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn exec_cmd(cmd: &[u8], arg: &[u8]) {
    let mut binpath = [0u8; SHELL_PATH_MAX];
    let prefix = b"/bin/";
    if prefix.len() + cmd.len() > SHELL_PATH_MAX {
        unknown_command_line(cmd, 0xFFFF_FFFE);
        return;
    }
    binpath[..prefix.len()].copy_from_slice(prefix);
    binpath[prefix.len()..prefix.len() + cmd.len()].copy_from_slice(cmd);
    let bn = prefix.len() + cmd.len();
    let (mut err, mut kind, _) = vfs_io(CMD_STAT, &binpath[..bn], 0);
    if err == ERR_CAP_DENIED {
        if !quiet() {
            putstr(PREFIX);
            putstr("FS grant lapsed (long background idle) — self re-grant via pm CMD_CAP_GRANT (W2), retry PATH lookup\n");
        }
        if shell_fs_regrant() {
            let (e2, k2, _) = vfs_io(CMD_STAT, &binpath[..bn], 0);
            err = e2;
            kind = k2;
        }
    }
    if err != 0 || kind != 1 {
        unknown_command_line(cmd, err);
        return;
    }
    let tag = cmd_tag(cmd);
    let mut cwd = [0u8; SHELL_PATH_MAX];
    let cn = cwd_copy(&mut cwd);
    let mut argv_buf = [0u8; SHELL_ARGV_MAX];
    let argv_len = match encode_exec_argv(cmd, arg, &cwd[..cn], &mut argv_buf) {
        Some(l) => l,
        None => {
            putstr(PREFIX);
            putstr("exec failed (argv too long)\n");
            return;
        }
    };
    for i in 0..argv_len {
        unsafe { core::ptr::write_volatile((FWD_ARGV_VA + i) as *mut u8, argv_buf[i]) };
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXEC;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr(PREFIX);
        putstr("exec send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return;
    }
    let reply = client::wait_reply(PM_PID, CMD_EXEC);
    let reply_err = client::vu32(&reply, 4);
    let pid = client::vu64(&reply, 8) as usize;
    if reply_err != 0 || pid == 0 {
        putstr(PREFIX);
        putstr("exec failed (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        return;
    }
    client::probe_exit(pid);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn shell_fs_regrant() -> bool {
    let mut failed = 0usize;
    if !grant_one(SHELL_PID, CAP_FS_READ) {
        failed += 1;
    }
    if !grant_one(SHELL_PID, CAP_FS_WRITE) {
        failed += 1;
    }
    if !grant_one(PM_PID, CAP_FS_READ) {
        failed += 1;
    }
    if !grant_one(PM_PID, CAP_FS_WRITE) {
        failed += 1;
    }
    if failed > 0 {
        if !quiet() {
            putstr(PREFIX);
            putstr("W2 FS re-grant FAILED (");
            putdec(failed);
            putstr(" caps) — subsequent PATH lookups will report CapDenied (structured, not silent)\n");
        }
        return false;
    }
    true
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn grant_one(target: usize, cap: u32) -> bool {
    let deadline = syscall::time() + DEMO_FS_REGRANT_TICKS;
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_GRANT;
    msg.payload[4..12].copy_from_slice(&(target as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&cap.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&deadline.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        if !quiet() {
            putstr(PREFIX);
            putstr("W2 grant send failed err ");
            putdec(serr as usize);
            putstr("\n");
        }
        return false;
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_GRANT);
    if client::vu32(&reply, 4) != 0 {
        if !quiet() {
            putstr(PREFIX);
            putstr("W2 grant reply err ");
            putdec(client::vu32(&reply, 4) as usize);
            putstr("\n");
        }
        return false;
    }
    true
}

/// 协议同构 client::vfs_io：载荷布局相同，HPA = 本块，path/data VA =
/// 0x40000000+OFF（不用 W_VA 数据面）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn vfs_io(cmd: u8, path: &[u8], data_len: u32) -> (u32, u64, u64) {
    for (i, b) in path.iter().enumerate() {
        unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, *b) };
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
    let serr = syscall::ipc_send(VFS_PID, msg);
    if serr != Error::Success {
        if !quiet() {
            putstr(PREFIX);
            putstr("vfs send failed err ");
            putdec(serr as usize);
            putstr("\n");
        }
        return (0xFFFF_FFFF, 0, 0);
    }
    let reply = client::wait_reply(VFS_PID, cmd);
    (client::vu32(&reply, 4), client::vu64(&reply, 8), client::vu64(&reply, 16))
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn vfs_err_name(code: u32) -> &'static str {
    match code {
        ERR_NOTDIR => "ENOTDIR",
        ERR_EXISTS => "EEXIST",
        _ => client::vfs_err_name(code),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn cwd_copy(out: &mut [u8; SHELL_PATH_MAX]) -> usize {
    let n = (unsafe { core::ptr::read_volatile(CWD_LEN.0.get()) } as usize).min(SHELL_PATH_MAX);
    for i in 0..n {
        out[i] = unsafe { core::ptr::read_volatile((CWD.0.get() as *const u8).add(i)) };
    }
    n
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn put_bytes(s: &[u8]) {
    for b in s {
        syscall::putchar(*b);
    }
}

#[cfg(target_arch = "riscv64")]
fn line_len() -> usize {
    unsafe { core::ptr::read_volatile(LINE_LEN.0.get()) as usize }
}

#[cfg(target_arch = "riscv64")]
fn set_len(n: usize) {
    unsafe { core::ptr::write_volatile(LINE_LEN.0.get(), n as u32) };
}

#[cfg(target_arch = "riscv64")]
fn line_reset() {
    set_len(0);
}

/// `[A]sos:cwd>` / `[B]sos:cwd>`（格式逐字延续；用户可见不 gate）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn prompt() {
    let tag = unsafe { core::ptr::read_volatile(WS_TAG.0.get()) };
    syscall::putchar(b'[');
    syscall::putchar(tag);
    syscall::putchar(b']');
    putstr("sos:");
    let n = (unsafe { core::ptr::read_volatile(CWD_LEN.0.get()) } as usize).min(SHELL_PATH_MAX);
    for i in 0..n {
        syscall::putchar(unsafe { core::ptr::read_volatile((CWD.0.get() as *const u8).add(i)) });
    }
    putstr("> ");
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-shell");

/// host 构建桩：仅使 bin 目标可链接（cargo test -p apps 的 bin harness）。
#[cfg(not(target_arch = "riscv64"))]
fn main() {}
