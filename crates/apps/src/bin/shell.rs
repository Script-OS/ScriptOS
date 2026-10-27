//! apps/bin/shell —— Task Shell-app（D54）：`/bin/shell` = 第 14 命令。
//!
//! OS 启动后默认交互 REPL（替代 NORMAL 服务 shell）。单块布局（AD-3）：
//! 镜像块即数据面（VA 0x40000000）——PATH_OFF 0x14000 / DATA_OFF 0x18000 /
//! SHELL_ARGV_OFF 0x1C000 / ARGV_OFF 0x1F000；代码/栈 < 0x14000。
//!
//! v1 + 行编辑：提示符 `[A]/[B]sos:cwd>` + getchar 11 + echo/backspace
//! + Ctrl+A/E/B/F/K/U/W/L/C、方向键、Tab（命令表 + vfs LS 路径）
//! + W2-FIX 前台跳变重印。ENV-1/PIPE-1：export/unset/printenv + `$VAR`
//! + `|` `>` `>>` `<`（stdout 捕获 + `/tmp/.pipe` 顺序交接）。
//! HIST-1/2：50 条内存环 + ↑/↓/Ctrl+P/N；`/tmp/.history` 整文件读写。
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
    classify, encode_exec_argv, env_get, env_pack, env_set, env_unset, exit_protocol, expand_vars,
    join_tokens, path_next, resolve_path, split_pipes, strip_redir, IoRedir, ShellCmd, ABOUT_BODY,
    ABOUT_TAIL, ENV_MAX, ENV_OFF, EXEC_FLAG_CAPTURE, FEAT_LINES, HELP_BUILTIN_LINE, HELP_FEAT_LINE,
    HELP_FILE_LINE, HELP_SYS_LINE, NORMAL_BANNER, PIPE_BUF_OFF, SHELL_PATH_MAX,
};
#[cfg(target_arch = "riscv64")]
use apps::line_edit::{self, decode, Esc, Key, HIST_CAP};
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
use sos_services::shell_protocol::{LAST_STATUS_OFF, SHELL_ARGV_MAX, SHELL_ARGV_OFF, SHELL_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{
    CMD_LS, CMD_READ, CMD_STAT, CMD_WRITE, DATA_OFF, ERR_CAP_DENIED, ERR_EXISTS, ERR_NOTDIR,
    ERR_ROFS, PATH_OFF, VFS_PID, WRITE_APPEND,
};

/// 自身镜像块基址（AD-3：数据面与代码同块）。
#[cfg(target_arch = "riscv64")]
const SELF_BASE: usize = 0x4000_0000;
/// vfs path 区 VA（本块 + PATH_OFF）。
#[cfg(target_arch = "riscv64")]
const PATH_VA: usize = SELF_BASE + PATH_OFF;
/// vfs 内容区 VA（本块 + DATA_OFF；STAT + Tab 路径补全 LS）。
#[cfg(target_arch = "riscv64")]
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
static LINE_CUR: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static LAST_DRAW: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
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
struct ExecScratch {
    binpath: [u8; SHELL_PATH_MAX],
    cwd: [u8; SHELL_PATH_MAX],
    argv: [u8; SHELL_ARGV_MAX],
}
#[cfg(target_arch = "riscv64")]
struct ExecScratchCell(core::cell::UnsafeCell<ExecScratch>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for ExecScratchCell {}
#[cfg(target_arch = "riscv64")]
static EXEC_SCRATCH: ExecScratchCell = ExecScratchCell(core::cell::UnsafeCell::new(ExecScratch {
    binpath: [0; SHELL_PATH_MAX],
    cwd: [0; SHELL_PATH_MAX],
    argv: [0; SHELL_ARGV_MAX],
}));

#[cfg(target_arch = "riscv64")]
struct EnvBuf(core::cell::UnsafeCell<[u8; ENV_MAX]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for EnvBuf {}
#[cfg(target_arch = "riscv64")]
static ENV: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static ENV_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
struct HistStore(core::cell::UnsafeCell<[[u8; LINE_CAP]; HIST_CAP]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for HistStore {}
#[cfg(target_arch = "riscv64")]
static HIST: HistStore = HistStore(core::cell::UnsafeCell::new([[0; LINE_CAP]; HIST_CAP]));
#[cfg(target_arch = "riscv64")]
struct HistLens(core::cell::UnsafeCell<[u16; HIST_CAP]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for HistLens {}
#[cfg(target_arch = "riscv64")]
static HIST_LENS: HistLens = HistLens(core::cell::UnsafeCell::new([0; HIST_CAP]));
#[cfg(target_arch = "riscv64")]
static HIST_COUNT: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static HIST_HEAD: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static HIST_DIRTY: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
const HIST_PATH: &[u8] = b"/tmp/.history";

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-shell: boot at VA 0x40000000 (D54 /bin/shell REPL, single-block data plane)\n");
    }
    // GO 载荷 W HPA = 本块 HPA（Task B boot exec 同款 EXEC_GO_MAGIC）。
    let _hpa = client::wait_go();
    unsafe {
        let n = env_pack(&[(b"PATH", b"/bin")], &mut *ENV.0.get()).unwrap_or(4);
        core::ptr::write_volatile(ENV_LEN.0.get(), n as u32);
    }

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

    // 后台 workspace 不得抢串口（B 自检 boot 曾把 [B]sos/banner 打进 A 的
    // 交互面）。只在前台问候；切到前台再印（W2-FIX 跳变路径）。
    let mut greeted = false;
    if was_foreground {
        putstr(NORMAL_BANNER);
        if !quiet() {
            putstr("[sos-services] apps-shell: go received — read-line loop (getchar syscall 11 non-blocking poll + yield)\n");
        }
        hist_load_file();
        line_reset();
        prompt();
        greeted = true;
    }
    let mut idle_polls: usize = 0;
    let mut esc = Esc::Idle;
    let mut tab_again = false;
    let mut hist_nav = 0usize;
    loop {
        let (err, ch) = syscall::getchar();
        if err == Error::NoData {
            // W2-FIX：每 512 次 NoData 查 fg 位，false→true 立即重印提示符。
            idle_polls += 1;
            if idle_polls >= 512 {
                idle_polls = 0;
                hist_flush_if_dirty();
                let (serr, sdata) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
                if serr == Error::Success {
                    let fg = ((sdata >> 8) & 1) == 1;
                    if fg && !was_foreground {
                        if !greeted {
                            putstr(NORMAL_BANNER);
                            hist_load_file();
                            line_reset();
                            greeted = true;
                        }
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
        let Some(key) = decode(&mut esc, ch) else {
            continue;
        };
        if key != Key::Tab {
            tab_again = false;
        }
        match key {
            Key::Enter => {
                putstr("\n");
                hist_push_current();
                hist_nav = 0;
                execute_line();
                line_reset();
                prompt();
            }
            Key::Interrupt => {
                putstr("^C\n");
                hist_nav = 0;
                line_reset();
                prompt();
            }
            Key::Ignore => {}
            other => handle_key(other, &mut tab_again, &mut hist_nav),
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn line_cur() -> usize {
    unsafe { core::ptr::read_volatile(LINE_CUR.0.get()) as usize }
}

#[cfg(target_arch = "riscv64")]
fn set_cur(n: usize) {
    unsafe { core::ptr::write_volatile(LINE_CUR.0.get(), n as u32) };
}

#[cfg(target_arch = "riscv64")]
fn last_draw() -> usize {
    unsafe { core::ptr::read_volatile(LAST_DRAW.0.get()) as usize }
}

#[cfg(target_arch = "riscv64")]
fn set_last_draw(n: usize) {
    unsafe { core::ptr::write_volatile(LAST_DRAW.0.get(), n as u32) };
}

#[cfg(target_arch = "riscv64")]
fn load_line(buf: &mut [u8; LINE_CAP]) -> (usize, usize) {
    let n = line_len().min(LINE_CAP);
    let c = line_cur().min(n);
    for i in 0..n {
        buf[i] = unsafe { core::ptr::read_volatile((LINE.0.get() as *const u8).add(i)) };
    }
    (n, c)
}

#[cfg(target_arch = "riscv64")]
fn store_line(buf: &[u8], n: usize, c: usize) {
    for i in 0..n {
        unsafe { core::ptr::write_volatile((LINE.0.get() as *mut u8).add(i), buf[i]) };
    }
    set_len(n);
    set_cur(c);
}

#[cfg(target_arch = "riscv64")]
fn backspaces(n: usize) {
    for _ in 0..n {
        syscall::putchar(0x08);
    }
}

/// 整行重画：`\\r` + 提示符 + 行 + 擦多余 + 回到光标。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn refresh() {
    syscall::putchar(b'\r');
    prompt();
    let n = line_len().min(LINE_CAP);
    let c = line_cur().min(n);
    for i in 0..n {
        syscall::putchar(unsafe { core::ptr::read_volatile((LINE.0.get() as *const u8).add(i)) });
    }
    let last = last_draw();
    if last > n {
        for _ in 0..(last - n) {
            syscall::putchar(b' ');
        }
        backspaces(last - n);
    }
    set_last_draw(n);
    backspaces(n - c);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn handle_key(key: Key, tab_again: &mut bool, hist_nav: &mut usize) {
    let mut buf = [0u8; LINE_CAP];
    let (mut len, mut cur) = load_line(&mut buf);
    match key {
        Key::Char(c) => {
            if cur == len && len < LINE_CAP - 1 {
                buf[len] = c;
                len += 1;
                cur += 1;
                store_line(&buf, len, cur);
                set_last_draw(len);
                syscall::putchar(c);
                return;
            }
            if line_edit::insert(&mut buf, &mut len, &mut cur, c) {
                store_line(&buf, len, cur);
                refresh();
            }
        }
        Key::Backspace => {
            if cur == len && len > 0 {
                len -= 1;
                cur -= 1;
                store_line(&buf, len, cur);
                set_last_draw(len);
                putstr("\x08 \x08");
                return;
            }
            if line_edit::backspace(&mut buf, &mut len, &mut cur) {
                store_line(&buf, len, cur);
                refresh();
            }
        }
        Key::Delete => {
            if line_edit::delete(&mut buf, &mut len, &mut cur) {
                store_line(&buf, len, cur);
                refresh();
            }
        }
        Key::Left => {
            if line_edit::left(&mut cur) {
                store_line(&buf, len, cur);
                syscall::putchar(0x08);
            }
        }
        Key::Right => {
            if line_edit::right(len, &mut cur) {
                syscall::putchar(buf[cur - 1]);
                store_line(&buf, len, cur);
            }
        }
        Key::Home => {
            backspaces(cur);
            line_edit::home(&mut cur);
            store_line(&buf, len, cur);
        }
        Key::End => {
            while cur < len {
                syscall::putchar(buf[cur]);
                cur += 1;
            }
            store_line(&buf, len, cur);
        }
        Key::KillEnd => {
            line_edit::kill_end(&mut len, cur);
            store_line(&buf, len, cur);
            refresh();
        }
        Key::KillToStart => {
            line_edit::kill_to_start(&mut buf, &mut len, &mut cur);
            store_line(&buf, len, cur);
            refresh();
        }
        Key::KillWord => {
            line_edit::kill_word(&mut buf, &mut len, &mut cur);
            store_line(&buf, len, cur);
            refresh();
        }
        Key::Clear => {
            putstr("\x1b[2J\x1b[H");
            store_line(&buf, len, cur);
            set_last_draw(0);
            refresh();
        }
        Key::Tab => {
            do_tab(&mut buf, &mut len, &mut cur, tab_again);
        }
        Key::Up => {
            let count = hist_count();
            if line_edit::hist_up(count, hist_nav) {
                apply_hist(*hist_nav, &mut buf, &mut len, &mut cur);
            }
        }
        Key::Down => {
            if line_edit::hist_down(hist_nav) {
                apply_hist(*hist_nav, &mut buf, &mut len, &mut cur);
            }
        }
        _ => {}
    }
}

#[cfg(target_arch = "riscv64")]
fn hist_count() -> usize {
    unsafe { core::ptr::read_volatile(HIST_COUNT.0.get()) as usize }
}

#[cfg(target_arch = "riscv64")]
fn hist_push_current() {
    let n = line_len().min(LINE_CAP);
    if n == 0 {
        return;
    }
    let mut tmp = [0u8; LINE_CAP];
    for i in 0..n {
        tmp[i] = unsafe { core::ptr::read_volatile((LINE.0.get() as *const u8).add(i)) };
    }
    let mut count = hist_count();
    let mut head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
    unsafe {
        line_edit::hist_push(
            &mut *HIST.0.get(),
            &mut *HIST_LENS.0.get(),
            &mut count,
            &mut head,
            &tmp[..n],
        );
        core::ptr::write_volatile(HIST_COUNT.0.get(), count as u32);
        core::ptr::write_volatile(HIST_HEAD.0.get(), head as u32);
        core::ptr::write_volatile(HIST_DIRTY.0.get(), 1);
    }
}

#[cfg(target_arch = "riscv64")]
fn hist_flush_if_dirty() {
    if unsafe { core::ptr::read_volatile(HIST_DIRTY.0.get()) } == 0 {
        return;
    }
    hist_save_file();
    unsafe { core::ptr::write_volatile(HIST_DIRTY.0.get(), 0) };
}

#[cfg(target_arch = "riscv64")]
fn hist_save_file() {
    let count = hist_count();
    let head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
    let mut tmp = [0u8; 4096];
    let n =
        unsafe { line_edit::hist_dump(&*HIST.0.get(), &*HIST_LENS.0.get(), count, head, &mut tmp) };
    for i in 0..n {
        unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, tmp[i]) };
    }
    let _ = vfs_io(CMD_WRITE, HIST_PATH, n as u32);
}

#[cfg(target_arch = "riscv64")]
fn hist_load_file() {
    let (err, len, _) = vfs_io(CMD_READ, HIST_PATH, 0);
    if err != 0 {
        return;
    }
    let n = (len as usize).min(4096);
    let mut tmp = [0u8; 4096];
    for i in 0..n {
        tmp[i] = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
    }
    let mut count = 0usize;
    let mut head = 0usize;
    unsafe {
        line_edit::hist_load_text(
            &mut *HIST.0.get(),
            &mut *HIST_LENS.0.get(),
            &mut count,
            &mut head,
            &tmp[..n],
        );
        core::ptr::write_volatile(HIST_COUNT.0.get(), count as u32);
        core::ptr::write_volatile(HIST_HEAD.0.get(), head as u32);
    }
}

#[cfg(target_arch = "riscv64")]
fn apply_hist(nav: usize, buf: &mut [u8; LINE_CAP], len: &mut usize, cur: &mut usize) {
    if nav == 0 {
        *len = 0;
        *cur = 0;
        store_line(buf, 0, 0);
        refresh();
        return;
    }
    let count = hist_count();
    let head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
    let got = unsafe { line_edit::hist_get(&*HIST.0.get(), &*HIST_LENS.0.get(), count, head, nav) };
    if let Some(s) = got {
        let n = s.len().min(LINE_CAP);
        buf[..n].copy_from_slice(&s[..n]);
        *len = n;
        *cur = n;
        store_line(buf, n, n);
        refresh();
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn do_tab(buf: &mut [u8; LINE_CAP], len: &mut usize, cur: &mut usize, tab_again: &mut bool) {
    let (start, end) = line_edit::token_span(&buf[..], *len, *cur);
    let tok = &buf[start..end];
    let mut names: [&[u8]; line_edit::COMMAND_COUNT] = [&[]; line_edit::COMMAND_COUNT];
    let mut scratch: [[u8; 48]; 24] = [[0; 48]; 24];
    let mut scratch_len = [0usize; 24];
    let mut unique_dir = false;

    let n = if line_edit::is_command_token(&buf[..], start) {
        line_edit::filter_commands(tok, &mut names)
    } else {
        let (dir_part, name) = line_edit::split_path_token(tok);
        let k = ls_prefix(
            dir_part,
            name,
            &mut scratch,
            &mut scratch_len,
            &mut unique_dir,
        );
        for i in 0..k {
            names[i] = &scratch[i][..scratch_len[i]];
        }
        k
    };
    if n == 0 {
        syscall::putchar(0x07);
        *tab_again = false;
        return;
    }
    if n == 1 {
        let mut filled = [0u8; 64];
        let mut fl = names[0].len();
        if fl >= filled.len() {
            return;
        }
        filled[..fl].copy_from_slice(names[0]);
        filled[fl] = if unique_dir { b'/' } else { b' ' };
        fl += 1;
        if line_edit::replace_token(buf, len, cur, start, end, &filled[..fl]) {
            store_line(buf, *len, *cur);
            refresh();
        }
        *tab_again = false;
        return;
    }
    let p = line_edit::common_prefix_len(&names[..n]);
    if p > tok.len() {
        if line_edit::replace_token(buf, len, cur, start, end, &names[0][..p]) {
            store_line(buf, *len, *cur);
            refresh();
        }
        *tab_again = true;
        return;
    }
    if *tab_again {
        putstr("\n");
        for i in 0..n {
            put_bytes(names[i]);
            syscall::putchar(b' ');
        }
        putstr("\n");
        set_last_draw(0);
        refresh();
    } else {
        syscall::putchar(0x07);
        *tab_again = true;
    }
}

/// 路径补全：LS `dir_part`（空 = cwd），按 `prefix` 过滤。返回匹配数。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn ls_prefix(
    dir_part: &[u8],
    prefix: &[u8],
    scratch: &mut [[u8; 48]; 24],
    scratch_len: &mut [usize; 24],
    unique_dir: &mut bool,
) -> usize {
    let mut cwd = [0u8; SHELL_PATH_MAX];
    let cn = cwd_copy(&mut cwd);
    let mut dir = [0u8; SHELL_PATH_MAX];
    let dn = if dir_part.is_empty() {
        cwd[..cn].iter().enumerate().for_each(|(i, b)| dir[i] = *b);
        cn
    } else {
        resolve_path(&cwd[..cn], dir_part, &mut dir)
    };
    if dn == 0 {
        return 0;
    }
    let (err, data_len, _) = vfs_io(CMD_LS, &dir[..dn], 0);
    if err != 0 {
        return 0;
    }
    let data_len = (data_len as usize).min(512);
    let mut tmp = [0u8; 512];
    for i in 0..data_len {
        tmp[i] = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
    }
    let mut n = 0usize;
    let mut i = 0usize;
    while i < data_len && n < 24 {
        let s = i;
        while i < data_len && tmp[i] != b'\n' {
            i += 1;
        }
        let mut ent = &tmp[s..i];
        if i < data_len && tmp[i] == b'\n' {
            i += 1;
        }
        if ent.is_empty() {
            continue;
        }
        let is_dir = ent.last() == Some(&b'/');
        if is_dir {
            ent = &ent[..ent.len() - 1];
        }
        if !ent.starts_with(prefix) || ent.len() >= 48 {
            continue;
        }
        scratch[n][..ent.len()].copy_from_slice(ent);
        scratch_len[n] = ent.len();
        if n == 0 {
            *unique_dir = is_dir;
        } else {
            *unique_dir = false;
        }
        n += 1;
    }
    if n != 1 {
        *unique_dir = false;
    }
    n
}

/// 行缓冲 volatile 拷到栈上再扫描（O2 行长纪律）。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn execute_line() {
    let n = line_len().min(LINE_CAP);
    let mut raw = [0u8; LINE_CAP];
    for i in 0..n {
        raw[i] = unsafe { core::ptr::read_volatile((LINE.0.get() as *const u8).add(i)) };
    }
    let mut buf = [0u8; LINE_CAP];
    let envn = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let packed = unsafe { &*ENV.0.get() };
    let Some(en) = expand_vars(&raw[..n], &packed[..envn], &mut buf) else {
        // 展开失败（`${` 未闭合或展开超缓冲）不再静默吞成空命令行。
        putstr(PREFIX);
        putstr("expand failed (unterminated ${ or line too long)\n");
        return;
    };
    let mut stages: [&[u8]; 3] = [&b""[..]; 3];
    let ns = split_pipes(&buf[..en], &mut stages);
    if ns == 0 {
        return;
    }
    for si in 0..ns {
        let mut io = IoRedir::default();
        let mut keep: [&[u8]; 8] = [&b""[..]; 8];
        let kn = strip_redir(stages[si], &mut io, &mut keep);
        if kn == 0 {
            continue;
        }
        let cmd = keep[0];
        let mut argb = [0u8; LINE_CAP];
        let Some(an) = join_tokens(&keep[1..kn], &mut argb) else {
            // 拼接超缓冲：报一行结构化错误后跳过该段，继续下一段/提示符。
            putstr(PREFIX);
            putstr("line too long\n");
            continue;
        };
        let extra = if si > 0 {
            Some(&b"/tmp/.pipe"[..])
        } else {
            io.stdin
        };
        let capture = io.stdout.is_some() || si + 1 < ns;
        match classify(cmd) {
            ShellCmd::Empty => {}
            ShellCmd::Cd => cd_cmd(&argb[..an]),
            ShellCmd::Exit => {
                hist_flush_if_dirty();
                exit_protocol()
            }
            ShellCmd::Help => help_grouped(),
            ShellCmd::About => about_cmd(),
            ShellCmd::Feat => feat_cmd(),
            ShellCmd::Export => export_cmd(&argb[..an]),
            ShellCmd::Unset => unset_cmd(&argb[..an]),
            ShellCmd::Printenv => printenv_cmd(&argb[..an]),
            ShellCmd::Path => exec_cmd(cmd, &argb[..an], extra, capture),
        }
        if capture {
            if let Some(p) = io.stdout {
                let mut path = [0u8; SHELL_PATH_MAX];
                let mut cwd = [0u8; SHELL_PATH_MAX];
                let cn = cwd_copy(&mut cwd);
                let pn = resolve_path(&cwd[..cn], p, &mut path);
                dump_pipe_to(&path[..pn], io.append);
            } else if si + 1 < ns {
                dump_pipe_to(b"/tmp/.pipe", false);
            }
        }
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
            syscall::putchar(unsafe {
                core::ptr::read_volatile((CWD.0.get() as *const u8).add(i))
            });
        }
        putstr(")\n");
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn unknown_command_line(cmd: &[u8], stat_err: u32) {
    set_last_status(127);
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
fn exec_cmd(cmd: &[u8], arg: &[u8], extra: Option<&[u8]>, capture: bool) {
    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let bn = if cmd.iter().any(|&c| c == b'/') {
        let mut cwd = [0u8; SHELL_PATH_MAX];
        let cn = cwd_copy(&mut cwd);
        let n = resolve_path(&cwd[..cn], cmd, &mut scratch.binpath);
        if n == 0 {
            unknown_command_line(cmd, 0xFFFF_FFFE);
            return;
        }
        n
    } else if !lookup_on_path(cmd, &mut scratch.binpath) {
        unknown_command_line(cmd, 0xFFFF_FFFE);
        return;
    } else {
        let mut n = 0usize;
        while n < SHELL_PATH_MAX && scratch.binpath[n] != 0 {
            n += 1;
        }
        n
    };
    let (mut err, mut kind, _) = vfs_io(CMD_STAT, &scratch.binpath[..bn], 0);
    if err == ERR_CAP_DENIED {
        if !quiet() {
            putstr(PREFIX);
            putstr("FS grant lapsed (long background idle) — self re-grant via pm CMD_CAP_GRANT (W2), retry PATH lookup\n");
        }
        if shell_fs_regrant() {
            let (e2, k2, _) = vfs_io(CMD_STAT, &scratch.binpath[..bn], 0);
            err = e2;
            kind = k2;
        }
    }
    if err != 0 || kind != 1 {
        unknown_command_line(cmd, err);
        return;
    }
    let tag = cmd_tag(cmd);
    let cn = cwd_copy(&mut scratch.cwd);
    let mut arg_use = [0u8; 256];
    let mut au = 0usize;
    if !arg.is_empty() {
        let n = arg.len().min(arg_use.len());
        arg_use[..n].copy_from_slice(&arg[..n]);
        au = n;
    }
    if let Some(ex) = extra {
        if au > 0 && au < arg_use.len() {
            arg_use[au] = b' ';
            au += 1;
        }
        let n = ex.len().min(arg_use.len().saturating_sub(au));
        arg_use[au..au + n].copy_from_slice(&ex[..n]);
        au += n;
    }
    let argv_len =
        match encode_exec_argv(cmd, &arg_use[..au], &scratch.cwd[..cn], &mut scratch.argv) {
            Some(l) => l,
            None => {
                putstr(PREFIX);
                putstr("exec failed (argv too long)\n");
                return;
            }
        };
    for i in 0..argv_len {
        unsafe { core::ptr::write_volatile((FWD_ARGV_VA + i) as *mut u8, scratch.argv[i]) };
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXEC;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    let elen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    unsafe {
        let src = &*ENV.0.get();
        for i in 0..elen {
            core::ptr::write_volatile((SELF_BASE + ENV_OFF + i) as *mut u8, src[i]);
        }
    }
    msg.payload[16..20].copy_from_slice(&(elen as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(ENV_OFF as u32).to_le_bytes());
    let flags = if capture { EXEC_FLAG_CAPTURE } else { 0 };
    msg.payload[24..28].copy_from_slice(&flags.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr(PREFIX);
        putstr("exec send failed err ");
        putdec(serr as usize);
        putstr("\n");
        set_last_status(1);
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
        set_last_status(1);
        return;
    }
    client::probe_exit(pid);
    set_last_status(read_last_status());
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
            putstr(
                " caps) — subsequent PATH lookups will report CapDenied (structured, not silent)\n",
            );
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
    // lorefs/tmpfs 按 C 字符串扫 path；不写 NUL 会吃到上一次更长路径的尾（
    // `/bin/write` 之后 `cat` → `/bin/catte`）。
    unsafe { core::ptr::write_volatile((PATH_VA + path.len()) as *mut u8, 0) };
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
    msg.payload[28..32].copy_from_slice(&0u32.to_le_bytes());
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
    (
        client::vu32(&reply, 4),
        client::vu64(&reply, 8),
        client::vu64(&reply, 16),
    )
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn vfs_err_name(code: u32) -> &'static str {
    match code {
        ERR_NOTDIR => "ENOTDIR",
        ERR_EXISTS => "EEXIST",
        ERR_ROFS => "EROFS",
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
#[cfg(target_arch = "riscv64")]
fn lookup_on_path(cmd: &[u8], out: &mut [u8; SHELL_PATH_MAX]) -> bool {
    let envn = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let packed = unsafe { &*ENV.0.get() };
    let path = env_get(&packed[..envn], b"PATH").unwrap_or(b"/bin");
    let mut start = 0usize;
    loop {
        let (dir, next) = path_next(path, start);
        let Some(d) = dir else {
            return false;
        };
        let mut n = 0usize;
        for &b in d {
            if n + 1 + cmd.len() >= SHELL_PATH_MAX {
                return false;
            }
            out[n] = b;
            n += 1;
        }
        if n == 0 || out[n - 1] != b'/' {
            out[n] = b'/';
            n += 1;
        }
        for &b in cmd {
            out[n] = b;
            n += 1;
        }
        if n < SHELL_PATH_MAX {
            out[n] = 0;
        }
        let (mut err, mut kind, _) = vfs_io(CMD_STAT, &out[..n], 0);
        if err == ERR_CAP_DENIED && shell_fs_regrant() {
            let (e2, k2, _) = vfs_io(CMD_STAT, &out[..n], 0);
            err = e2;
            kind = k2;
        }
        if err == 0 && kind == 1 {
            return true;
        }
        start = next;
    }
}

#[cfg(target_arch = "riscv64")]
fn dump_pipe_to(path: &[u8], append: bool) {
    let len =
        unsafe { core::ptr::read_volatile((SELF_BASE + PIPE_BUF_OFF) as *const u32) } as usize;
    let n = len.min(2048);
    for i in 0..n {
        let b =
            unsafe { core::ptr::read_volatile((SELF_BASE + PIPE_BUF_OFF + 4 + i) as *const u8) };
        unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, b) };
    }
    let off = if append { WRITE_APPEND } else { 0 };
    let msg = client::send_msg_mut();
    *msg = Message::new();
    for (i, b) in path.iter().enumerate() {
        unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, *b) };
    }
    unsafe { core::ptr::write_volatile((PATH_VA + path.len()) as *mut u8, 0) };
    msg.payload[0] = CMD_WRITE;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(DATA_OFF as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&(n as u32).to_le_bytes());
    msg.payload[28..32].copy_from_slice(&off.to_le_bytes());
    let _ = syscall::ipc_send(VFS_PID, msg);
    let _ = client::wait_reply(VFS_PID, CMD_WRITE);
}

#[cfg(target_arch = "riscv64")]
fn export_cmd(arg: &[u8]) {
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b'=' && arg[i] != b' ' {
        i += 1;
    }
    if i == 0 {
        printenv_cmd(b"");
        return;
    }
    let key = &arg[..i];
    let val = if i < arg.len() && (arg[i] == b'=' || arg[i] == b' ') {
        let mut j = i + 1;
        while j < arg.len() && arg[j] == b' ' {
            j += 1;
        }
        &arg[j..]
    } else {
        b""
    };
    let plen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    if let Some(n) = env_set(unsafe { &mut *ENV.0.get() }, plen, key, val) {
        unsafe { core::ptr::write_volatile(ENV_LEN.0.get(), n as u32) };
        if !clean() {
            putstr(PREFIX);
            putstr("export ok\n");
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn unset_cmd(arg: &[u8]) {
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b' ' {
        i += 1;
    }
    if i == 0 {
        return;
    }
    let plen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    if let Some(n) = env_unset(unsafe { &mut *ENV.0.get() }, plen, &arg[..i]) {
        unsafe { core::ptr::write_volatile(ENV_LEN.0.get(), n as u32) };
    }
}

#[cfg(target_arch = "riscv64")]
fn printenv_cmd(arg: &[u8]) {
    let plen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let packed = unsafe { &*ENV.0.get() };
    if arg.is_empty() {
        if plen < 4 {
            return;
        }
        let cnt = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize;
        let mut i = 4usize;
        for _ in 0..cnt {
            while i < plen && packed[i] != 0 {
                syscall::putchar(packed[i]);
                i += 1;
            }
            putstr("\n");
            if i < plen {
                i += 1;
            }
        }
        return;
    }
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b' ' {
        i += 1;
    }
    if let Some(v) = env_get(&packed[..plen], &arg[..i]) {
        for &b in v {
            syscall::putchar(b);
        }
        putstr("\n");
    }
}

#[cfg(target_arch = "riscv64")]
fn read_last_status() -> u32 {
    unsafe { core::ptr::read_volatile((SELF_BASE + LAST_STATUS_OFF) as *const u32) }
}

#[cfg(target_arch = "riscv64")]
fn set_last_status(code: u32) {
    unsafe {
        core::ptr::write_volatile((SELF_BASE + LAST_STATUS_OFF) as *mut u32, code);
    }
    if !clean() {
        putstr(PREFIX);
        putstr("last_status ");
        putdec(code as usize);
        putstr("\n");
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
    set_cur(0);
    set_last_draw(0);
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
