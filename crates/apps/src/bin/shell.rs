//! apps/bin/shell —— Task Shell-app（D54）：`/bin/shell` = 第 14 命令。
//!
//! OS 启动后默认交互 REPL（替代 NORMAL 服务 shell）。分离式 4KiB W^X PIE 布局：
//! 代码/只读数据/数据/.bss/16KiB Guard-Page 栈按 4KiB W^X 页装载于 `0x4010_0000`
//! 附近；独立 2MiB 非可执行（`PERM_RW`）共享数据面块映射在 `VA 0x4040_0000`
//! （`SHELL_W_VA`）——承载 `LAST_STATUS_OFF`、`PATH_OFF`、`DATA_OFF`、`SHELL_ARGV_OFF`、
//! `ENV_OFF`、`PIPE_BUF_OFF`、四层脚本快照与 `stdin` 窗口。
//!
//! v1 + 行编辑：提示符 `[A]/[B]sos:cwd>` + getchar 11 + echo/backspace
//! + Ctrl+A/E/B/F/K/U/W/L/C、方向键、Tab（命令表 + vfs LS 路径）
//! + W2-FIX 前台跳变重印。ENV-1/PIPE-1：export/unset/printenv + `$VAR`
//! + `|` `>` `>>` `<`（stdout 捕获 + `/tmp/.pipe` 顺序交接）。
//! HIST-1/2：50 条内存环 + ↑/↓/Ctrl+P/N；`/tmp/.history` 整文件读写。
//!
//! vfs 客户端自写（数据面 VA 指向 2MiB 共享数据面块 `0x4040_0000`）。
//! boot shell argc=0 合法；退出走 `exit_protocol()`（PM 批准后待 `MAGIC_DEATH`
//! 回收 4KiB 页与数据面块并触发关机级联）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
#[path = "shell/service_call.rs"]
mod service_call;

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{
    classify, command_path, conditional_chain, encode_exec_argv, env_get, env_set,
    env_unset, expand_line, has_unclosed_quote, is_help_opt_bytes, join_tokens,
    parse_fg_arg, parse_jobs_arg, parse_shell_args, parse_shutdown_args, parse_stage, path_next,
    plan_cd, resolve_path, split_background, split_cmd, split_pipes, strip_shell_comment,
    unquote_single, vfs_err_msg, CdErr, CdPlan, CommandStage, FgCmd, ShellArgErr, ShellCliMode,
    ShellCmd, ShutdownCmd, ABOUT_BODY, ABOUT_TAIL, ARGC_MAX, ENV_MAX, ENV_OFF, EXEC_FLAG_CAPTURE,
    FEAT_LINES, HELP_LINES, MOUNT_HELP, NORMAL_BANNER, PIPELINE_MAX, PIPE_BUF_OFF, PKG_HELP,
    POWEROFF_HELP, SHELL_HELP, SHELL_PATH_MAX, UMOUNT_HELP,
};
#[cfg(target_arch = "riscv64")]
use apps::line_edit::{self, decode, Esc, Key, HIST_CAP, LINE_CAP};
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message, WS_OP_FG_EPOCH, WS_OP_SELF, WS_SELF_FLAG_POWEROFF};
#[cfg(target_arch = "riscv64")]
use sos_services::asm_protocol::{
    QuarantineReport, CMD_PKG_APPLY, CMD_PKG_EXPORT, CMD_PKG_INSTALL, CMD_PKG_LIST,
    CMD_PKG_UNINSTALL, CMD_PKG_VERIFY, MAX_KEYS, QBOX_REPORT_WIRE_LEN,
};
#[cfg(target_arch = "riscv64")]
use sos_services::bin_protocol::{sealed_bin_app, CMD_EXEC};
#[cfg(target_arch = "riscv64")]
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{decimal_bytes, putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::package_image::{
    parse_package_spec, DynPkgInstallHeader, DYN_PKG_INSTALL_HDR_LEN,
};
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::{
    decode_job_info_reply, JobInfo, CMD_EXEC_BG, CMD_LIST_JOBS, CMD_PIPE_GO, CMD_PIPE_STAGE,
    CMD_SHELL_INIT, CMD_SYSTEM_SHUTDOWN, CMD_WAIT_JOB, JOB_STATE_DONE, JOB_STATE_RUNNING,
    LIST_JOBS_OP_GET, LIST_JOBS_OP_REAP, MAX_JOBS, PM_PID, SHELL_INIT_FLAG_FIRST_BOOT,
    SHELL_INIT_FLAG_TOP_LEVEL,
};
#[cfg(target_arch = "riscv64")]
use sos_services::schema::text_tag;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::{
    script_offset, LAST_STATUS_OFF, SCRIPT_DEPTH_MAX, SHELL_ARGV_MAX, SHELL_ARGV_OFF,
    SHELL_CWD_OFF, SHELL_CWD_SLOT_SIZE, SHELL_W_VA,
};
#[cfg(target_arch = "riscv64")]
use sos_services::store_protocol::ASM_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{
    CMD_LIST_MOUNTS, CMD_LS, CMD_MOUNT, CMD_READ, CMD_RM, CMD_STAT, CMD_UMOUNT, CMD_WRITE,
    CMD_WS_ENV_LOAD, DATA_OFF, ERR_ISDIR, ERR_NAMETOOLONG, ERR_NOENT, ERR_NOTDIR, MOUNT_OPT_BIND,
    MOUNT_OPT_DISK, MOUNT_OPT_RDONLY, PATH_OFF, VFS_PID, WRITE_APPEND,
};
#[cfg(target_arch = "riscv64")]
use sos_services::ws_env::{
    canonical_set, canonical_unset, default_base_packed, encode_canonical, merge_three_tier,
    prune_overlay_against_base, validate_canonical,
};

/// 独立 2MiB 非可执行（`PERM_RW`）共享数据面块基址（与 4KiB W^X PIE 代码/栈分离）。
#[cfg(target_arch = "riscv64")]
const SELF_BASE: usize = 0x4040_0000;
#[cfg(target_arch = "riscv64")]
const _: () = assert!(SELF_BASE == SHELL_W_VA);
/// vfs path 区 VA（数据面块 + PATH_OFF）。
#[cfg(target_arch = "riscv64")]
const PATH_VA: usize = SELF_BASE + PATH_OFF;
/// vfs 内容区 VA（数据面块 + DATA_OFF；STAT + Tab 路径补全 LS）。
#[cfg(target_arch = "riscv64")]
const DATA_VA: usize = SELF_BASE + DATA_OFF;
/// 子命令 argv 转发区 VA（数据面块 + SHELL_ARGV_OFF；pm 隐式源）。
#[cfg(target_arch = "riscv64")]
const FWD_ARGV_VA: usize = SELF_BASE + SHELL_ARGV_OFF;
// 行缓冲容量统一复用 `apps::line_edit::LINE_CAP`（512 字节，含 NUL；O2 钳制）。

// 可变状态在 4KiB W^X PIE 的 .bss（RW 非可执行；PM 装载时清零）。行缓冲/cwd 一律 volatile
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
static OLDPWD_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
struct CwdBuf(core::cell::UnsafeCell<[u8; SHELL_PATH_MAX]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for CwdBuf {}
#[cfg(target_arch = "riscv64")]
static CWD: CwdBuf = CwdBuf(core::cell::UnsafeCell::new([0; SHELL_PATH_MAX]));
#[cfg(target_arch = "riscv64")]
static OLDPWD: CwdBuf = CwdBuf(core::cell::UnsafeCell::new([0; SHELL_PATH_MAX]));

#[cfg(target_arch = "riscv64")]
static WS_ID: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static SESSION_SHOULD_EXIT: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
struct ExecScratch {
    binpath: [u8; SHELL_PATH_MAX],
    cwd: [u8; SHELL_PATH_MAX],
    argv: [u8; SHELL_ARGV_MAX],
    flat_args: [u8; LINE_CAP],
    absolute: [u8; SHELL_PATH_MAX],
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
    flat_args: [0; LINE_CAP],
    absolute: [0; SHELL_PATH_MAX],
}));

#[cfg(target_arch = "riscv64")]
struct HistIoBuf(core::cell::UnsafeCell<[u8; 4096]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for HistIoBuf {}
#[cfg(target_arch = "riscv64")]
static HIST_IO_BUF: HistIoBuf = HistIoBuf(core::cell::UnsafeCell::new([0; 4096]));

#[cfg(target_arch = "riscv64")]
struct TabScratch {
    scratch: [[u8; 48]; 24],
    scratch_len: [usize; 24],
    ls_tmp: [u8; 2048],
    cwd: [u8; SHELL_PATH_MAX],
    dir: [u8; SHELL_PATH_MAX],
}
#[cfg(target_arch = "riscv64")]
struct TabScratchCell(core::cell::UnsafeCell<TabScratch>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for TabScratchCell {}
#[cfg(target_arch = "riscv64")]
static TAB_SCRATCH: TabScratchCell = TabScratchCell(core::cell::UnsafeCell::new(TabScratch {
    scratch: [[0; 48]; 24],
    scratch_len: [0; 24],
    ls_tmp: [0; 2048],
    cwd: [0; SHELL_PATH_MAX],
    dir: [0; SHELL_PATH_MAX],
}));

/// 每层脚本求值缓冲（深度 `0..=SCRIPT_DEPTH_MAX`），避免 4 层嵌套在 16KiB Guard-Page 栈上累积大数组。
#[cfg(target_arch = "riscv64")]
struct EvalSlot {
    buf: [u8; LINE_CAP],
    argb: [u8; LINE_CAP],
    script_args: [u8; LINE_CAP],
}
#[cfg(target_arch = "riscv64")]
struct EvalSlots(core::cell::UnsafeCell<[EvalSlot; SCRIPT_DEPTH_MAX + 1]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for EvalSlots {}
#[cfg(target_arch = "riscv64")]
static EVAL_SLOTS: EvalSlots = EvalSlots(core::cell::UnsafeCell::new(
    [const {
        EvalSlot {
            buf: [0; LINE_CAP],
            argb: [0; LINE_CAP],
            script_args: [0; LINE_CAP],
        }
    }; SCRIPT_DEPTH_MAX + 1],
));

#[cfg(target_arch = "riscv64")]
struct EnvBuf(core::cell::UnsafeCell<[u8; ENV_MAX]>);
#[cfg(target_arch = "riscv64")]
unsafe impl Sync for EnvBuf {}
/// ADR-T1 Layer 3 归并后有效环境快照（`Workspace Base ⊕ Session Overlay`，按 ASCII 键升序规范化）。
#[cfg(target_arch = "riscv64")]
static ENV: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static ENV_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
/// ADR-T1 Layer 1 `Workspace Base` 本地镜像（来自 `/pkg/@env` 单调版本元数据）。
#[cfg(target_arch = "riscv64")]
static BASE_ENV: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static BASE_ENV_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static BASE_REV: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
/// ADR-T1 Layer 2 `Session Overlay` 会话增量覆盖集与删除墓碑集。
#[cfg(target_arch = "riscv64")]
static OVERLAY_SET: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static OVERLAY_SET_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
#[cfg(target_arch = "riscv64")]
static OVERLAY_TOMB: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static OVERLAY_TOMB_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));
// Aliases use the same packed key/value format but stay local to this Shell.
#[cfg(target_arch = "riscv64")]
static ALIASES: EnvBuf = EnvBuf(core::cell::UnsafeCell::new([0; ENV_MAX]));
#[cfg(target_arch = "riscv64")]
static ALIASES_LEN: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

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
static SESSION_TOP_LEVEL: U32Cell = U32Cell(core::cell::UnsafeCell::new(0));

#[cfg(target_arch = "riscv64")]
const HIST_PATH: &[u8] = b"/mnt/disk/.history";

#[cfg(target_arch = "riscv64")]
#[inline]
fn is_top_level_session() -> bool {
    unsafe { core::ptr::read_volatile(SESSION_TOP_LEVEL.0.get()) != 0 }
}

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
sos_app::entry!(shell_main);

#[cfg(target_arch = "riscv64")]
fn cur_fg_epoch() -> usize {
    let (err, ep) = syscall::workspace(WS_OP_FG_EPOCH as usize, 0, 0);
    if err == Error::Success {
        ep
    } else {
        0
    }
}

#[cfg(target_arch = "riscv64")]
fn negotiate_shell_session() -> Result<(usize, u32), u32> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SHELL_INIT;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("shell: session init send failed\n");
        return Err(serr as u32);
    }
    let reply = client::wait_reply(PM_PID, CMD_SHELL_INIT);
    let err = client::vu32(&reply, 4);
    if err != 0 {
        if err == Error::NoFreeSlot as u32 {
            putstr("shell: maximum concurrent shell sessions (4) reached\n");
        } else {
            putstr("shell: session init failed (err ");
            putdec(err as usize);
            putstr(")\n");
        }
        return Err(err);
    }
    let hpa = client::vu64(&reply, 8) as usize;
    let flags = client::vu32(&reply, 16);
    client::set_w_hpa(hpa);
    Ok((hpa, flags))
}

#[cfg(target_arch = "riscv64")]
fn sync_cwd_to_shared_slot() {
    let mut buf = [0u8; SHELL_PATH_MAX];
    let n = cwd_copy(&mut buf).min(SHELL_CWD_SLOT_SIZE.saturating_sub(4));
    let base = SELF_BASE + SHELL_CWD_OFF;
    unsafe {
        for (i, &b) in (n as u32).to_le_bytes().iter().enumerate() {
            core::ptr::write_volatile((base + i) as *mut u8, b);
        }
        for (i, &b) in buf[..n].iter().enumerate() {
            core::ptr::write_volatile((base + 4 + i) as *mut u8, b);
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn init_session_cwd(is_top_level: bool) {
    if !is_top_level {
        let base = SELF_BASE + SHELL_CWD_OFF;
        let mut lb = [0u8; 4];
        for (i, slot) in lb.iter_mut().enumerate() {
            *slot = unsafe { core::ptr::read_volatile((base + i) as *const u8) };
        }
        let len = u32::from_le_bytes(lb) as usize;
        if (1..=SHELL_PATH_MAX.min(SHELL_CWD_SLOT_SIZE - 4)).contains(&len) {
            let first = unsafe { core::ptr::read_volatile((base + 4) as *const u8) };
            if first == b'/' {
                for i in 0..len {
                    let b = unsafe { core::ptr::read_volatile((base + 4 + i) as *const u8) };
                    unsafe { core::ptr::write_volatile((CWD.0.get() as *mut u8).add(i), b) };
                }
                unsafe { core::ptr::write_volatile(CWD_LEN.0.get(), len as u32) };
                return;
            }
        }
    }
    unsafe {
        core::ptr::write_volatile(CWD.0.get() as *mut u8, b'/');
        core::ptr::write_volatile(CWD_LEN.0.get(), 1);
    }
    sync_cwd_to_shared_slot();
}

#[cfg(target_arch = "riscv64")]
fn pack_positional_args(args: &[&str], out: &mut [u8]) -> usize {
    let mut pos = 0usize;
    for (idx, &s) in args.iter().enumerate() {
        let bytes = s.as_bytes();
        let sep = usize::from(idx > 0);
        if pos + sep + bytes.len() > out.len() {
            break;
        }
        if sep != 0 {
            out[pos] = b' ';
            pos += 1;
        }
        out[pos..pos + bytes.len()].copy_from_slice(bytes);
        pos += bytes.len();
    }
    pos
}

#[cfg(target_arch = "riscv64")]
fn forward_captured_pipe_to_stdout() {
    let base = SELF_BASE + PIPE_BUF_OFF;
    let len = unsafe { core::ptr::read_volatile(base as *const u32) } as usize;
    let n = len.min(shared::stdout::CAPACITY);
    if n > 0 {
        let bytes = unsafe { core::slice::from_raw_parts((base + 8) as *const u8, n) };
        sos_app::write(bytes);
    }
}

#[cfg(target_arch = "riscv64")]
fn shell_main() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    while argc < argv.len() {
        let Some(raw) = sos_app::arg(argc) else {
            break;
        };
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("shell: invalid UTF-8 argument\n");
            return 2;
        };
        argv[argc] = s;
        argc += 1;
    }

    let mode = match parse_shell_args(&argv[..argc]) {
        Ok(ShellCliMode::Help) => {
            sos_app::write(SHELL_HELP.as_bytes());
            return 0;
        }
        Ok(m) => m,
        Err(ShellArgErr::MissingCommandString) => {
            putstr("shell: -c: option requires an argument\n");
            return 2;
        }
        Err(ShellArgErr::UnknownOption) => {
            putstr("shell: unknown option (try 'shell --help')\n");
            return 2;
        }
    };

    let (_w_hpa, init_flags) = match negotiate_shell_session() {
        Ok(v) => v,
        Err(_) => return 126,
    };
    let is_top_level = (init_flags & SHELL_INIT_FLAG_TOP_LEVEL) != 0;
    let is_first_boot = (init_flags & SHELL_INIT_FLAG_FIRST_BOOT) != 0;

    unsafe {
        core::ptr::write_volatile((SELF_BASE + LAST_STATUS_OFF) as *mut u32, 0);
        core::ptr::write_volatile(SESSION_SHOULD_EXIT.0.get(), 0);
        core::ptr::write_volatile(SESSION_TOP_LEVEL.0.get(), u32::from(is_top_level));
    }
    init_three_tier_env();
    init_session_cwd(is_top_level);
    if !is_top_level {
        inherit_parent_startup_env();
    }

    match mode {
        ShellCliMode::Help => 0,
        ShellCliMode::Command {
            script,
            args_start,
        } => {
            let mut pos_buf = [0u8; LINE_CAP];
            let pos_len = pack_positional_args(&argv[args_start..argc], &mut pos_buf);
            eval_script(script.as_bytes(), 0, &pos_buf[..pos_len]);
            read_last_status()
        }
        ShellCliMode::ScriptFile { path, args_start } => {
            let mut cwd_buf = [0u8; SHELL_PATH_MAX];
            let mut resolved = [0u8; SHELL_PATH_MAX];
            let cn = cwd_copy(&mut cwd_buf);
            let rn = resolve_path(&cwd_buf[..cn], path.as_bytes(), &mut resolved);
            let off = script_offset(0).unwrap_or(0x4_0000);
            let (err, len, _) = vfs_request(CMD_READ, &resolved[..rn], off, 0, 0);
            if err != 0 {
                putstr("shell: ");
                put_bytes(&resolved[..rn]);
                putstr(": ");
                putstr(vfs_err_msg(err));
                putstr("\n");
                return if err == ERR_NOENT { 127 } else { 126 };
            }
            let mut pos_buf = [0u8; LINE_CAP];
            let pos_len = pack_positional_args(&argv[args_start..argc], &mut pos_buf);
            let script_bytes = unsafe {
                core::slice::from_raw_parts((SELF_BASE + off) as *const u8, len as usize)
            };
            eval_script(script_bytes, 1, &pos_buf[..pos_len]);
            read_last_status()
        }
        ShellCliMode::Interactive => run_interactive_repl(is_top_level, is_first_boot),
    }
}

#[cfg(target_arch = "riscv64")]
fn run_interactive_repl(is_top_level: bool, is_first_boot: bool) -> u32 {
    let mut initialized = !is_top_level;
    if !is_top_level {
        let (err, state) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
        if err == Error::Success {
            unsafe { core::ptr::write_volatile(WS_ID.0.get(), (state & 0xff) as u32) };
        }
        hist_load_file();
        line_reset();
    }
    let mut foreground = false;
    let mut last_fg_epoch = cur_fg_epoch();
    let mut idle_polls: usize = 0;
    let mut esc = Esc::Idle;
    let mut prev_was_cr = false;
    let mut tab_again = false;
    let mut hist_nav = 0usize;
    loop {
        if !foreground || idle_polls == 0 {
            let (err, state) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
            if is_top_level && err == Error::Success && (state & WS_SELF_FLAG_POWEROFF) != 0 {
                drain_session_for_poweroff();
                return 0;
            }
            let active = err == Error::Success && (state >> 8) & 1 != 0;
            if active && !foreground {
                if !initialized {
                    let id = state & 0xff;
                    unsafe { core::ptr::write_volatile(WS_ID.0.get(), id as u32) };
                    if is_first_boot {
                        putstr(NORMAL_BANNER);
                        putstr("Workspace ");
                        let mut name_buf = [0u8; 16];
                        let nlen = syscall::ws_get_name(id, &mut name_buf);
                        if nlen > 0 {
                            put_bytes(&name_buf[..nlen]);
                        } else {
                            putstr("ws");
                            putdec(id);
                        }
                        putstr(" ready — type 'help' for commands, 'dmesg' for boot log.\n");
                        initialize_session(id);
                        initialized = true;
                        last_fg_epoch = cur_fg_epoch();
                        // 初始化脚本也可以切换工作区。
                        continue;
                    } else {
                        sync_workspace_base_env();
                        hist_load_file();
                        line_reset();
                        initialized = true;
                    }
                }
                last_fg_epoch = cur_fg_epoch();
                print_prompt();
            }
            foreground = active;
        }
        let (err, ch) = if foreground {
            syscall::getchar()
        } else {
            (Error::NoData, 0)
        };
        if err == Error::NoData {
            idle_polls = (idle_polls + 1) % 64;
            syscall::yield_wait(50_000_000);
            let (perr, pstate) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
            if is_top_level && perr == Error::Success && (pstate & WS_SELF_FLAG_POWEROFF) != 0 {
                drain_session_for_poweroff();
                return 0;
            }
            let ep = cur_fg_epoch();
            if ep != last_fg_epoch {
                let serr = perr;
                let state = pstate;
                let active = serr == Error::Success && (state >> 8) & 1 != 0;
                if active && foreground {
                    last_fg_epoch = ep;
                    putstr("\n");
                    print_prompt();
                    let n = line_len().min(LINE_CAP);
                    let c = line_cur().min(n);
                    for i in 0..n {
                        syscall::putchar(unsafe {
                            core::ptr::read_volatile((LINE.0.get() as *const u8).add(i))
                        });
                    }
                    set_last_draw(n);
                    backspaces(n - c);
                } else if !active {
                    foreground = false;
                    last_fg_epoch = ep;
                }
            }
            continue;
        }
        if err != Error::Success {
            continue;
        }
        if line_edit::collapse_crlf(&mut prev_was_cr, ch) {
            continue;
        }
        let Some(key) = decode(&mut esc, ch) else {
            continue;
        };
        if key != Key::Tab {
            tab_again = false;
        }
        if ch == 0x04 && key == Key::Delete && line_len() == 0 {
            putstr("\n");
            hist_flush_if_dirty();
            return read_last_status();
        }
        match key {
            Key::Enter => {
                putstr("\n");
                hist_push_current();
                hist_nav = 0;
                execute_line();
                line_reset();
                if unsafe { core::ptr::read_volatile(SESSION_SHOULD_EXIT.0.get()) } != 0 {
                    hist_flush_if_dirty();
                    return read_last_status();
                }
                // 前台子命令可能刚把键盘交给另一个 Shell；同步当前前台代次，避免切回时重复打印提示符。
                last_fg_epoch = cur_fg_epoch();
                foreground = false;
                idle_polls = 0;
            }
            Key::Interrupt => {
                putstr("^C\n");
                set_last_status(130);
                hist_nav = 0;
                line_reset();
                print_prompt();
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
    print_prompt();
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
            for &b in &buf[cur..len] {
                syscall::putchar(b);
            }
            line_edit::end(len, &mut cur);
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
fn disk_available() -> bool {
    let ws_id = unsafe { core::ptr::read_volatile(WS_ID.0.get()) } as usize;
    if ws_id >= shared::virt_mmio::BLOCK.len() {
        return false;
    }
    let (err, kind, _) = vfs_io(CMD_STAT, b"/mnt/disk", 0);
    err == 0 && kind == 2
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
    if !disk_available() {
        return;
    }
    let count = hist_count();
    let head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
    let tmp = unsafe { &mut *HIST_IO_BUF.0.get() };
    let n =
        unsafe { line_edit::hist_dump(&*HIST.0.get(), &*HIST_LENS.0.get(), count, head, tmp) };
    for (i, &b) in tmp[..n].iter().enumerate() {
        unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, b) };
    }
    let _ = vfs_io(CMD_WRITE, HIST_PATH, n as u32);
}

#[cfg(target_arch = "riscv64")]
fn hist_load_file() {
    if !disk_available() {
        return;
    }
    let (err, len, _) = vfs_io(CMD_READ, HIST_PATH, 0);
    if err != 0 {
        return;
    }
    let tmp = unsafe { &mut *HIST_IO_BUF.0.get() };
    let n = (len as usize).min(tmp.len());
    for (i, slot) in tmp[..n].iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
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
        core::ptr::write_volatile(HIST_DIRTY.0.get(), 0);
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
const TAB_CAND_CAP: usize = line_edit::COMMAND_COUNT + 24;

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn do_tab(buf: &mut [u8; LINE_CAP], len: &mut usize, cur: &mut usize, tab_again: &mut bool) {
    let (start, end) = line_edit::token_span(&buf[..], *len, *cur);
    let tok = &buf[start..end];
    let mut names: [&[u8]; TAB_CAND_CAP] = [&[]; TAB_CAND_CAP];
    let tab = unsafe { &mut *TAB_SCRATCH.0.get() };
    let mut unique_dir = false;
    let mut replace_start = start;
    let mut match_prefix = tok;

    let n = if line_edit::is_command_token(&buf[..], start) && !tok.contains(&b'/') {
        let base_n = line_edit::filter_commands(tok, &mut names);
        let mut pkg_dir_unused = false;
        let pk = ls_prefix(b"/pkg/", tok, false, tab, &mut pkg_dir_unused);
        let mut pkg_refs: [&[u8]; 24] = [&[]; 24];
        for i in 0..pk {
            pkg_refs[i] = &tab.scratch[i][..tab.scratch_len[i]];
        }
        line_edit::merge_unique_candidates(&mut names, base_n, &pkg_refs[..pk])
    } else if let Some(owner) = line_edit::subcommand_owner(&buf[..], start)
        .filter(|owner| !line_edit::subcommands_for(owner).is_empty() && !tok.starts_with(b"/"))
    {
        line_edit::filter_subcommands(owner, tok, &mut names)
    } else {
        let (dir_part, name) = line_edit::split_path_token(tok);
        replace_start = start + dir_part.len();
        match_prefix = name;
        let k = ls_prefix(dir_part, name, true, tab, &mut unique_dir);
        for i in 0..k {
            names[i] = &tab.scratch[i][..tab.scratch_len[i]];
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
        if line_edit::replace_token(buf, len, cur, replace_start, end, &filled[..fl]) {
            store_line(buf, *len, *cur);
            refresh();
        }
        *tab_again = false;
        return;
    }
    let p = line_edit::common_prefix_len(&names[..n]);
    if p > match_prefix.len() {
        if line_edit::replace_token(buf, len, cur, replace_start, end, &names[0][..p]) {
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

/// 路径或 `/pkg` 目录条目补全：LS `dir_part`（空 = cwd），按 `prefix` 过滤。返回匹配数。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn ls_prefix(
    dir_part: &[u8],
    prefix: &[u8],
    include_dirs: bool,
    tab: &mut TabScratch,
    unique_dir: &mut bool,
) -> usize {
    *unique_dir = false;
    let cn = cwd_copy(&mut tab.cwd);
    let dn = if dir_part.is_empty() {
        tab.cwd[..cn]
            .iter()
            .enumerate()
            .for_each(|(i, b)| tab.dir[i] = *b);
        cn
    } else {
        resolve_path(&tab.cwd[..cn], dir_part, &mut tab.dir)
    };
    if dn == 0 {
        return 0;
    }
    let (err, data_len, _) = vfs_io(CMD_LS, &tab.dir[..dn], 0);
    if err != 0 {
        return 0;
    }
    let data_len = (data_len as usize).min(tab.ls_tmp.len());
    for (i, slot) in tab.ls_tmp[..data_len].iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
    }
    line_edit::parse_ls_candidates(
        &tab.ls_tmp[..data_len],
        prefix,
        include_dirs,
        &mut tab.scratch,
        &mut tab.scratch_len,
        unique_dir,
    )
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
    eval_line(&raw[..n], 0, b"");
}

/// false 表示 exit 结束当前脚本。状态码与交互命令共用 LAST_STATUS_OFF。
#[cfg(target_arch = "riscv64")]
fn eval_line(raw: &[u8], depth: usize, args: &[u8]) -> bool {
    let raw = strip_shell_comment(raw);
    if raw.trim_ascii().is_empty() {
        return true;
    }
    if has_unclosed_quote(raw) {
        putstr("shell: syntax error: unclosed quote\n");
        set_last_status(2);
        return true;
    }
    let Some(chain) = conditional_chain(raw) else {
        putstr("shell: invalid conditional or pipeline\n");
        set_last_status(2);
        return true;
    };
    for (condition, pipeline) in chain {
        if condition.matches(read_last_status()) {
            if !eval_pipeline(pipeline, depth, args) {
                return false;
            }
            if read_last_status() == 130 {
                break;
            }
        }
    }
    true
}

#[cfg(target_arch = "riscv64")]
const fn pipe_file(stage_out_idx: usize) -> &'static [u8] {
    if stage_out_idx % 2 == 0 {
        b"/tmp/.pipe"
    } else {
        b"/tmp/.pipe1"
    }
}

#[cfg(target_arch = "riscv64")]
fn prepare_stage<'line, 'args>(
    raw: &[u8],
    script_args: &[u8],
    last_status: u32,
    expanded: &'line mut [u8],
    arg_buf: &'args mut [u8],
) -> Option<CommandStage<'line, 'args>> {
    let envn = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let env = unsafe { &*ENV.0.get() };
    let Some(n) = expand_line(raw, &env[..envn], script_args, last_status, expanded) else {
        putstr("shell: invalid expansion or line too long\n");
        set_last_status(2);
        return None;
    };
    if has_unclosed_quote(&expanded[..n]) {
        putstr("shell: syntax error: unclosed quote\n");
        set_last_status(2);
        return None;
    }
    let stage = parse_stage(&expanded[..n], arg_buf);
    if stage.is_none() {
        putstr("shell: missing command or redirection target\n");
        set_last_status(2);
    }
    stage
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn eval_pipeline(raw: &[u8], depth: usize, args: &[u8]) -> bool {
    if depth > SCRIPT_DEPTH_MAX {
        return true;
    }
    let Some((raw_cmd, is_bg)) = split_background(raw) else {
        putstr("shell: syntax error near '&'\n");
        set_last_status(2);
        return true;
    };
    if raw_cmd.is_empty() {
        return true;
    }
    let mut stages: [&[u8]; PIPELINE_MAX] = [&[]; PIPELINE_MAX];
    let ns = split_pipes(raw_cmd, &mut stages);
    if ns == 0 {
        putstr("shell: invalid pipeline\n");
        set_last_status(2);
        return true;
    }
    let prev_status = read_last_status();
    // 每层递归独占 EVAL_SLOTS[depth]；子脚本递归严格递增 depth + 1，互不别名。
    let slot = unsafe { &mut *(*EVAL_SLOTS.0.get()).as_mut_ptr().add(depth) };
    // 复用两个阶段缓冲。执行首级前，先发现后续阶段展开后的重定向语法错误。
    for stage in stages[..ns].iter().skip(1) {
        if prepare_stage(stage, args, prev_status, &mut slot.buf, &mut slot.argb).is_none() {
            return true;
        }
    }
    if is_bg {
        if ns > 1 {
            putstr("shell: background pipeline unsupported\n");
            set_last_status(2);
            return true;
        }
        let Some(CommandStage { cmd, args: arg, io }) =
            prepare_stage(stages[0], args, prev_status, &mut slot.buf, &mut slot.argb)
        else {
            return true;
        };
        if io.stdout.is_some() {
            putstr("shell: background output redirection unsupported\n");
            set_last_status(2);
            return true;
        }
        if classify(cmd) != ShellCmd::Path {
            putstr("shell: cannot run builtin in background\n");
            set_last_status(2);
            return true;
        }
        exec_bg_cmd(cmd, arg, io.stdin);
        return true;
    }

    // 2..=4 级原生 PIE 管道优先走微内核 4KiB 并发流式环形管道（SYSCALL_PIPE），
    // 零 `/tmp/.pipe` 磁盘抖动且无 16 KiB 截断上限；内建/别名/WASM/脚本自动回落顺序管道。
    if ns >= 2 && try_eval_native_pipeline(&stages[..ns], args, prev_status, slot) {
        return true;
    }

    let mut pipe0_used = false;
    let mut pipe1_used = false;
    let mut keep_running = true;
    for si in 0..ns {
        let Some(CommandStage { cmd, args: arg, io }) =
            prepare_stage(stages[si], args, prev_status, &mut slot.buf, &mut slot.argb)
        else {
            break;
        };
        let mut kind = classify(cmd);
        let binding = if kind == ShellCmd::Path {
            let alen = alias_len();
            if alen >= 4 {
                env_get(&(unsafe { &*ALIASES.0.get() })[..alen], cmd).map(split_cmd)
            } else {
                None
            }
        } else {
            None
        };
        if binding.is_some() {
            kind = ShellCmd::Call;
        }
        let input = io.stdin.or_else(|| (si > 0).then_some(pipe_file(si - 1)));
        let explicit_capture = io.stdout.is_some() || si + 1 < ns;
        let can_capture_to_pipe_buf = matches!(
            kind,
            ShellCmd::Path
                | ShellCmd::Call
                | ShellCmd::History
                | ShellCmd::Alias
                | ShellCmd::Jobs
        ) || (kind == ShellCmd::Pkg
            && (arg == b"list" || arg == b"action" || arg == b"action list"))
            || (kind == ShellCmd::Mount && arg.is_empty());
        if explicit_capture && !can_capture_to_pipe_buf {
            putstr("shell: builtin output capture unsupported\n");
            set_last_status(2);
            break;
        }
        let forward_parent_stdout =
            !explicit_capture && sos_app::is_stdout_captured() && can_capture_to_pipe_buf;
        let capture = explicit_capture || forward_parent_stdout;
        if capture {
            unsafe {
                core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF) as *mut u32, 0);
                core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF + 4) as *mut u32, 0);
            }
        }
        match kind {
            ShellCmd::Empty => {}
            ShellCmd::Cd => set_last_status(cd_cmd(arg)),
            ShellCmd::Exit => {
                if !arg.is_empty() {
                    let code = core::str::from_utf8(arg)
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok());
                    let Some(code) = code else {
                        putstr("shell: exit expects a numeric status\n");
                        set_last_status(2);
                        if depth == 0 {
                            unsafe { core::ptr::write_volatile(SESSION_SHOULD_EXIT.0.get(), 1) };
                        }
                        keep_running = false;
                        break;
                    };
                    set_last_status(code);
                }
                if depth == 0 {
                    unsafe { core::ptr::write_volatile(SESSION_SHOULD_EXIT.0.get(), 1) };
                }
                keep_running = false;
                break;
            }
            ShellCmd::Help => {
                help_grouped();
                set_last_status(0);
            }
            ShellCmd::About => {
                about_cmd();
                set_last_status(0);
            }
            ShellCmd::Feat => {
                feat_cmd();
                set_last_status(0);
            }
            ShellCmd::Export => set_last_status(export_cmd(arg)),
            ShellCmd::Unset => set_last_status(unset_cmd(arg)),
            ShellCmd::Printenv => set_last_status(printenv_cmd(arg)),
            ShellCmd::Alias => set_last_status(alias_cmd(arg, capture)),
            ShellCmd::Unalias => set_last_status(unalias_cmd(arg)),
            ShellCmd::History => set_last_status(history_cmd(arg, capture)),
            ShellCmd::Jobs => set_last_status(jobs_cmd(arg, capture)),
            ShellCmd::Fg => set_last_status(fg_cmd(arg)),
            ShellCmd::Mount => {
                let status = if input.is_some() {
                    putstr("mount: unexpected standard input\n");
                    2
                } else {
                    mount_cmd(arg, capture)
                };
                set_last_status(status);
                if status != 0 {
                    break;
                }
            }
            ShellCmd::Umount => {
                let status = if input.is_some() {
                    putstr("umount: unexpected standard input\n");
                    2
                } else {
                    umount_cmd(arg)
                };
                set_last_status(status);
                if status != 0 {
                    break;
                }
            }
            ShellCmd::Poweroff => {
                let status = if input.is_some() {
                    putstr("poweroff: unexpected standard input\n");
                    2
                } else {
                    poweroff_cmd(arg, capture)
                };
                set_last_status(status);
                if status != 0 {
                    break;
                }
            }
            ShellCmd::Pkg => {
                let status = if input.is_some() {
                    putstr("pkg: unexpected standard input\n");
                    2
                } else {
                    pkg_cmd(arg, capture)
                };
                set_last_status(status);
                if status != 0 {
                    break;
                }
            }
            ShellCmd::Call => {
                let (service, op, args) = match binding {
                    Some((service, op)) => (service, op, arg),
                    None => {
                        let (service, rest) = split_cmd(arg);
                        let (op, args) = split_cmd(rest);
                        (service, op, args)
                    }
                };
                set_last_status(service_call::invoke(service, op, args, capture));
            }
            ShellCmd::Path => match exec_cmd(cmd, arg, input, capture, depth) {
                Launch::Failed => break,
                Launch::Process => {
                    if read_last_status() == 130 {
                        break;
                    }
                }
                Launch::Script(len) => {
                    let Some(child_args) = file_args(arg, input, &mut slot.script_args) else {
                        break;
                    };
                    run_script(depth, len, child_args);
                }
            },
        }
        if capture {
            let saved = if let Some(p) = io.stdout {
                let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
                let cn = cwd_copy(&mut scratch.cwd);
                let pn = resolve_path(&scratch.cwd[..cn], p, &mut scratch.binpath);
                let dest = &scratch.binpath[..pn];
                match dump_pipe_to(dest, io.append) {
                    Ok(()) => true,
                    Err(code) => {
                        putstr("shell: ");
                        put_bytes(dest);
                        putstr(": ");
                        putstr(vfs_err_msg(code));
                        putstr("\n");
                        false
                    }
                }
            } else if si + 1 < ns {
                let target = pipe_file(si);
                if si % 2 == 0 {
                    pipe0_used = true;
                } else {
                    pipe1_used = true;
                }
                match dump_pipe_to(target, false) {
                    Ok(()) => true,
                    Err(code) => {
                        putstr("shell: pipe write failed: ");
                        putstr(vfs_err_msg(code));
                        putstr("\n");
                        false
                    }
                }
            } else {
                forward_captured_pipe_to_stdout();
                true
            };
            if !saved {
                set_last_status(1);
                break;
            }
        }
    }
    if pipe0_used {
        let _ = vfs_io(CMD_RM, b"/tmp/.pipe", 0);
    }
    if pipe1_used {
        let _ = vfs_io(CMD_RM, b"/tmp/.pipe1", 0);
    }
    keep_running
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn run_script(depth: usize, len: usize, args: &[u8]) {
    let offset = script_offset(depth).expect("PM returned a script outside its window");
    // PM finished copying before replying. Child scripts use the next depth's window.
    let script = unsafe { core::slice::from_raw_parts((SELF_BASE + offset) as *const u8, len) };
    eval_script(script, depth + 1, args);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn initialize_session(workspace: usize) {
    use sos_services::shell_protocol::{workspace_init, WORKSPACE_INIT_VA};
    use sos_services::vfs_protocol::FS_CONTENT_MAX;

    sync_workspace_base_env();
    hist_load_file();
    line_reset();
    if workspace >= 2 {
        return;
    }
    // The boot image maps the complete first cache slot read-only in both Shells.
    let image = unsafe {
        core::slice::from_raw_parts(WORKSPACE_INIT_VA as *const u8, 8 + 2 * FS_CONTENT_MAX)
    };
    match workspace_init(image, workspace) {
        Some([]) => {}
        Some(script) => {
            eval_script(script, 1, b"");
            let code = read_last_status();
            if code != 0 {
                putstr("shell: init.sos returned ");
                putdec(code as usize);
                putstr("\n");
            }
        }
        None => putstr("shell: invalid Workspace init template\n"),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn eval_script(script: &[u8], depth: usize, args: &[u8]) {
    set_last_status(0);
    for line in script.split(|b| *b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        if line.len() >= LINE_CAP {
            putstr("shell: script line too long\n");
            set_last_status(2);
            break;
        }
        if !eval_line(line, depth, args) {
            break;
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn help_grouped() {
    for line in HELP_LINES {
        sos_app::write(line.as_bytes());
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn about_cmd() {
    sos_app::write(ABOUT_BODY.as_bytes());
    sos_app::write(ABOUT_TAIL.as_bytes());
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn feat_cmd() {
    for line in FEAT_LINES {
        sos_app::write(line.as_bytes());
    }
}

#[cfg(target_arch = "riscv64")]
fn oldpwd_copy(out: &mut [u8; SHELL_PATH_MAX]) -> usize {
    let n = (unsafe { core::ptr::read_volatile(OLDPWD_LEN.0.get()) } as usize).min(SHELL_PATH_MAX);
    for i in 0..n {
        out[i] = unsafe { core::ptr::read_volatile((OLDPWD.0.get() as *const u8).add(i)) };
    }
    n
}

#[cfg(target_arch = "riscv64")]
fn write_cwd_and_oldpwd(prev_cwd: &[u8], new_cwd: &[u8]) {
    let pn = prev_cwd.len().min(SHELL_PATH_MAX);
    for (i, &b) in prev_cwd[..pn].iter().enumerate() {
        unsafe { core::ptr::write_volatile((OLDPWD.0.get() as *mut u8).add(i), b) };
    }
    unsafe { core::ptr::write_volatile(OLDPWD_LEN.0.get(), pn as u32) };

    let nn = new_cwd.len().min(SHELL_PATH_MAX);
    for (i, &b) in new_cwd[..nn].iter().enumerate() {
        unsafe { core::ptr::write_volatile((CWD.0.get() as *mut u8).add(i), b) };
    }
    unsafe { core::ptr::write_volatile(CWD_LEN.0.get(), nn as u32) };
    sync_cwd_to_shared_slot();
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn cd_cmd(arg: &[u8]) -> u32 {
    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let cn = cwd_copy(&mut scratch.cwd);
    let mut old_buf = [0u8; SHELL_PATH_MAX];
    let on = oldpwd_copy(&mut old_buf);

    let (plan, mut n) = match plan_cd(&scratch.cwd[..cn], &old_buf[..on], arg, &mut scratch.binpath)
    {
        Ok(res) => res,
        Err(CdErr::OldpwdNotSet) => {
            putstr("cd: OLDPWD not set\n");
            return 1;
        }
        Err(CdErr::PathTooLong) => {
            putstr("cd: path too long\n");
            return 1;
        }
    };
    if plan == CdPlan::Help {
        putstr(
            "cd - Change working directory\n\n\
Usage: cd [path | -]\n\
  (none)   Navigate to /data (fallback /)\n\
  -        Switch to previous directory (OLDPWD) and print it\n",
        );
        return 0;
    }

    let (err, kind, _) = vfs_io(CMD_STAT, &scratch.binpath[..n], 0);
    if plan == CdPlan::DefaultDataOrRoot {
        if err != 0 || kind != 2 {
            scratch.binpath[0] = b'/';
            n = 1;
        }
        write_cwd_and_oldpwd(&scratch.cwd[..cn], &scratch.binpath[..n]);
        return 0;
    }
    if err != 0 {
        putstr("cd: ");
        put_bytes(if plan == CdPlan::Previous {
            &scratch.binpath[..n]
        } else {
            arg
        });
        putstr(": ");
        putstr(vfs_err_msg(err));
        putstr("\n");
        return 1;
    }
    if kind != 2 {
        putstr("cd: ");
        put_bytes(if plan == CdPlan::Previous {
            &scratch.binpath[..n]
        } else {
            arg
        });
        putstr(": not a directory\n");
        return 1;
    }
    write_cwd_and_oldpwd(&scratch.cwd[..cn], &scratch.binpath[..n]);
    if plan == CdPlan::Previous {
        put_bytes(&scratch.binpath[..n]);
        putstr("\n");
    }
    0
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn report_lookup_error(cmd: &[u8], stat_err: u32) {
    if stat_err == ERR_NOENT {
        set_last_status(127);
        putstr("shell: ");
        put_bytes(cmd);
        putstr(": command not found\n");
    } else {
        set_last_status(126);
        putstr("shell: ");
        put_bytes(cmd);
        putstr(": ");
        putstr(vfs_err_msg(stat_err));
        putstr("\n");
    }
}

#[cfg(target_arch = "riscv64")]
enum Launch {
    Process,
    Script(usize),
    Failed,
}

/// 平铺工具与脚本通过最后一个文件名参数接收输入。
#[cfg(target_arch = "riscv64")]
fn file_args<'a>(arg: &'a [u8], input: Option<&'a [u8]>, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let Some(path) = input else {
        return Some(arg);
    };
    if arg.is_empty() {
        return Some(path);
    }
    match join_tokens(&[arg, path], buf) {
        Some(n) => Some(&buf[..n]),
        None => {
            putstr("shell: arguments too long\n");
            set_last_status(2);
            None
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn query_bin_action(path: &[u8]) -> Option<sos_services::action_view::ActionTarget> {
    let name = path.strip_prefix(b"/bin/")?;
    if name.is_empty() || name.contains(&b'/') || sealed_bin_app(path).is_some() {
        return None;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    if !sos_services::action_view::encode_action_query_by_name(
        &mut msg.payload,
        sos_services::reg_protocol::CMD_ACTION_QUERY,
        name,
    ) {
        return None;
    }
    if syscall::ipc_send(sos_services::pm_protocol::IP_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(
        sos_services::pm_protocol::IP_PID,
        sos_services::reg_protocol::CMD_ACTION_QUERY,
    );
    match sos_services::action_view::decode_action_query_reply(
        &reply.payload,
        sos_services::reg_protocol::CMD_ACTION_QUERY,
    ) {
        Ok((_, Some(entry))) => Some(entry.target),
        _ => None,
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn exec_cmd(cmd: &[u8], arg: &[u8], input: Option<&[u8]>, capture: bool, depth: usize) -> Launch {
    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let cn = cwd_copy(&mut scratch.cwd);
    let cwd = &scratch.cwd[..cn];
    let bn = match lookup_command(cwd, cmd, &mut scratch.binpath) {
        Ok(n) => n,
        Err(err) => {
            report_lookup_error(cmd, err);
            return Launch::Failed;
        }
    };
    let path = &scratch.binpath[..bn];
    let sealed = sealed_bin_app(path);
    if sealed.is_none() {
        if let Some(sos_services::action_view::ActionTarget::TypedRpc { iface, op }) =
            query_bin_action(path)
        {
            let status = service_call::invoke(iface.as_trimmed(), op.as_trimmed(), arg, capture);
            set_last_status(status);
            return Launch::Process;
        }
    }
    if is_top_level_session() && input.is_none() && sealed.is_some_and(|app| app.name == "shutdown") {
        hist_flush_if_dirty();
    }
    let mut stdin_len = 0;
    let mut flags = if capture { EXEC_FLAG_CAPTURE } else { 0 };
    let arg = if sealed.is_some_and(|app| app.name != "run") {
        let Some(args) = file_args(arg, input, &mut scratch.flat_args) else {
            return Launch::Failed;
        };
        args
    } else {
        if let Some(source) = input {
            let result = command_path(cwd, b"", source, &mut scratch.absolute)
                .ok_or(ERR_NAMETOOLONG)
                .and_then(|n| read_input(&scratch.absolute[..n]));
            match result {
                Ok(len) => {
                    stdin_len = len;
                    flags |= shared::stdin::PRESENT;
                }
                Err(err) => {
                    putstr("shell: ");
                    put_bytes(source);
                    putstr(": ");
                    putstr(vfs_err_msg(err));
                    putstr("\n");
                    set_last_status(1);
                    return Launch::Failed;
                }
            }
        }
        arg
    };
    let argv_cmd = sealed.map_or(path, |app| app.name.as_bytes());
    let Some(argv_len) = encode_exec_argv(argv_cmd, arg, cwd, &mut scratch.argv) else {
        putstr("shell: exec failed: argv too long\n");
        set_last_status(1);
        return Launch::Failed;
    };
    for i in 0..argv_len {
        unsafe { core::ptr::write_volatile((FWD_ARGV_VA + i) as *mut u8, scratch.argv[i]) };
    }
    write_path(path);
    let elen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    unsafe {
        let src = &*ENV.0.get();
        for i in 0..elen {
            core::ptr::write_volatile((SELF_BASE + ENV_OFF + i) as *mut u8, src[i]);
        }
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXEC;
    msg.payload[2..4].copy_from_slice(&stdin_len.to_le_bytes());
    let words = [
        bn as u32,
        argv_len as u32,
        SHELL_ARGV_OFF as u32,
        elen as u32,
        ENV_OFF as u32,
        flags,
        depth as u32,
    ];
    for (chunk, word) in msg.payload[4..].chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("shell: exec send failed (err ");
        putdec(serr as usize);
        putstr(")\n");
        set_last_status(1);
        return Launch::Failed;
    }
    let reply = client::wait_reply(PM_PID, CMD_EXEC);
    let reply_err = client::vu32(&reply, 4);
    let pid = client::vu64(&reply, 8) as usize;
    if reply_err != 0 {
        putstr("shell: cannot execute ");
        put_bytes(path);
        putstr(" (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        set_last_status(126);
        return Launch::Failed;
    }
    if pid == 0 {
        return Launch::Script(client::vu32(&reply, 16) as usize);
    }
    client::probe_exit(pid);
    if cmd_may_mutate_base_env(cmd) {
        sync_workspace_base_env();
    }
    let status = read_last_status();
    set_last_status(status);
    if status == 130 {
        putstr("\x1b[?25h\x1b[?1049l\x1b[0m");
    }
    Launch::Process
}

/// 尝试将 `2..=4` 级全原生 PIE 管道路由至 `service-pm` 的微内核 4KiB 并发流式环形管道（`CMD_PIPE_STAGE` + `CMD_PIPE_GO`）。
/// 返回 `true` 表示本次管道已处理完成（成功或明确报错）；返回 `false` 表示存在内建/别名/WASM/脚本，需回落顺序文件管道。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn try_eval_native_pipeline(
    stages: &[&[u8]],
    script_args: &[u8],
    prev_status: u32,
    slot: &mut EvalSlot,
) -> bool {
    let ns = stages.len();
    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let cn = cwd_copy(&mut scratch.cwd);
    let cwd = &scratch.cwd[..cn];

    // 预检：所有阶段均为非别名、非 `/bin/run` 的可定位外部命令，且无中段文件重定向。
    for (si, stage_raw) in stages.iter().enumerate() {
        let Some(CommandStage { cmd, io, .. }) =
            prepare_stage(stage_raw, script_args, prev_status, &mut slot.buf, &mut slot.argb)
        else {
            return true;
        };
        if classify(cmd) != ShellCmd::Path {
            return false;
        }
        let alen = alias_len();
        if alen >= 4 && env_get(&(unsafe { &*ALIASES.0.get() })[..alen], cmd).is_some() {
            return false;
        }
        if (si > 0 && io.stdin.is_some()) || (si + 1 < ns && io.stdout.is_some()) {
            return false;
        }
        let Ok(bn) = lookup_command(cwd, cmd, &mut scratch.binpath) else {
            return false;
        };
        if sealed_bin_app(&scratch.binpath[..bn]).is_some_and(|a| a.name == "run")
            || query_bin_action(&scratch.binpath[..bn]).is_some()
        {
            return false;
        }
    }

    let elen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    unsafe {
        let src = &*ENV.0.get();
        for i in 0..elen {
            core::ptr::write_volatile((SELF_BASE + ENV_OFF + i) as *mut u8, src[i]);
        }
    }

    let mut out_path = [0u8; SHELL_PATH_MAX];
    let mut out_path_len = 0usize;
    let mut out_append = false;

    for (si, stage_raw) in stages.iter().enumerate() {
        let Some(CommandStage { cmd, args: arg, io }) =
            prepare_stage(stage_raw, script_args, prev_status, &mut slot.buf, &mut slot.argb)
        else {
            return true;
        };
        let Ok(bn) = lookup_command(cwd, cmd, &mut scratch.binpath) else {
            return false;
        };
        let path = &scratch.binpath[..bn];
        let sealed = sealed_bin_app(path);
        let mut flags = 0u32;
        let mut stdin_len = 0u32;

        if si == 0 {
            if let Some(source) = io.stdin {
                let result = command_path(cwd, b"", source, &mut scratch.absolute)
                    .ok_or(ERR_NAMETOOLONG)
                    .and_then(|n| read_input(&scratch.absolute[..n]));
                match result {
                    Ok(len) => {
                        stdin_len = len as u32;
                        flags |= shared::stdin::PRESENT;
                    }
                    Err(err) => {
                        putstr("shell: ");
                        put_bytes(source);
                        putstr(": ");
                        putstr(vfs_err_msg(err));
                        putstr("\n");
                        set_last_status(1);
                        return true;
                    }
                }
            }
        }
        if si + 1 == ns {
            if let Some(dest) = io.stdout {
                flags |= EXEC_FLAG_CAPTURE;
                out_path_len = resolve_path(cwd, dest, &mut out_path);
                out_append = io.append;
                unsafe {
                    core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF) as *mut u32, 0);
                    core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF + 4) as *mut u32, 0);
                }
            } else if sos_app::is_stdout_captured() {
                flags |= EXEC_FLAG_CAPTURE;
                unsafe {
                    core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF) as *mut u32, 0);
                    core::ptr::write_volatile((SELF_BASE + PIPE_BUF_OFF + 4) as *mut u32, 0);
                }
            }
        }

        let argv_cmd = sealed.map_or(path, |app| app.name.as_bytes());
        let Some(argv_len) = encode_exec_argv(argv_cmd, arg, cwd, &mut scratch.argv) else {
            putstr("shell: exec failed: argv too long\n");
            set_last_status(1);
            return true;
        };
        for i in 0..argv_len {
            unsafe { core::ptr::write_volatile((FWD_ARGV_VA + i) as *mut u8, scratch.argv[i]) };
        }
        write_path(path);

        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_PIPE_STAGE;
        msg.payload[1] = si as u8;
        msg.payload[2] = ns as u8;
        msg.payload[4..8].copy_from_slice(&(bn as u32).to_le_bytes());
        msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
        msg.payload[16..20].copy_from_slice(&(elen as u32).to_le_bytes());
        msg.payload[20..24].copy_from_slice(&(ENV_OFF as u32).to_le_bytes());
        msg.payload[24..28].copy_from_slice(&flags.to_le_bytes());
        msg.payload[28..32].copy_from_slice(&stdin_len.to_le_bytes());
        if syscall::ipc_send(PM_PID, msg) != Error::Success {
            return false;
        }
        let reply = client::wait_reply(PM_PID, CMD_PIPE_STAGE);
        let reply_err = client::vu32(&reply, 4);
        if reply_err != 0 {
            if reply_err == Error::InvalidArg as u32 {
                // 非 ELF64 阶段（如 `.wasm` 或脚本）透明回落顺序管道。
                return false;
            }
            putstr("shell: cannot execute ");
            put_bytes(path);
            putstr(" (err ");
            putdec(reply_err as usize);
            putstr(")\n");
            set_last_status(126);
            return true;
        }
    }

    let go = client::send_msg_mut();
    *go = Message::new();
    go.payload[0] = CMD_PIPE_GO;
    go.payload[1] = ns as u8;
    go.payload[4..8].copy_from_slice(&(elen as u32).to_le_bytes());
    go.payload[8..12].copy_from_slice(&(ENV_OFF as u32).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, go);
    if serr != Error::Success {
        putstr("shell: pipe start failed\n");
        set_last_status(1);
        return true;
    }
    let reply = client::wait_reply(PM_PID, CMD_PIPE_GO);
    let reply_err = client::vu32(&reply, 4);
    if reply_err != 0 {
        putstr("shell: pipeline failed (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        set_last_status(126);
        return true;
    }
    sync_workspace_base_env();
    let status = client::vu32(&reply, 16);
    set_last_status(status);
    if status == 130 {
        putstr("\x1b[?25h\x1b[?1049l\x1b[0m");
        return true;
    }
    if out_path_len > 0 {
        let dest = &out_path[..out_path_len];
        if let Err(code) = dump_pipe_to(dest, out_append) {
            putstr("shell: ");
            put_bytes(dest);
            putstr(": ");
            putstr(vfs_err_msg(code));
            putstr("\n");
            set_last_status(1);
        }
    } else if sos_app::is_stdout_captured() {
        forward_captured_pipe_to_stdout();
    }
    true
}

/// 异步后台启动单个 4KiB W^X PIE（`cmd &` -> `CMD_EXEC_BG`），打印 `[<job_id>] <pid>` 并立即返回提示符。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn exec_bg_cmd(cmd: &[u8], arg: &[u8], input: Option<&[u8]>) {
    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let cn = cwd_copy(&mut scratch.cwd);
    let cwd = &scratch.cwd[..cn];
    let bn = match lookup_command(cwd, cmd, &mut scratch.binpath) {
        Ok(n) => n,
        Err(err) => {
            report_lookup_error(cmd, err);
            return;
        }
    };
    let path = &scratch.binpath[..bn];
    let sealed = sealed_bin_app(path);
    let mut stdin_len = 0u16;
    let mut flags = 0u32;
    if let Some(source) = input {
        let result = command_path(cwd, b"", source, &mut scratch.absolute)
            .ok_or(ERR_NAMETOOLONG)
            .and_then(|n| read_input(&scratch.absolute[..n]));
        match result {
            Ok(len) => {
                stdin_len = len;
                flags |= shared::stdin::PRESENT;
            }
            Err(err) => {
                putstr("shell: ");
                put_bytes(source);
                putstr(": ");
                putstr(vfs_err_msg(err));
                putstr("\n");
                set_last_status(1);
                return;
            }
        }
    }
    let argv_cmd = sealed.map_or(path, |app| app.name.as_bytes());
    let Some(argv_len) = encode_exec_argv(argv_cmd, arg, cwd, &mut scratch.argv) else {
        putstr("shell: exec failed: argv too long\n");
        set_last_status(1);
        return;
    };
    for i in 0..argv_len {
        unsafe { core::ptr::write_volatile((FWD_ARGV_VA + i) as *mut u8, scratch.argv[i]) };
    }
    write_path(path);
    let elen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    unsafe {
        let src = &*ENV.0.get();
        for i in 0..elen {
            core::ptr::write_volatile((SELF_BASE + ENV_OFF + i) as *mut u8, src[i]);
        }
    }

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_EXEC_BG;
    msg.payload[2..4].copy_from_slice(&stdin_len.to_le_bytes());
    let words = [
        bn as u32,
        argv_len as u32,
        SHELL_ARGV_OFF as u32,
        elen as u32,
        ENV_OFF as u32,
        flags,
        0u32,
    ];
    for (chunk, word) in msg.payload[4..].chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("shell: bg exec send failed\n");
        set_last_status(1);
        return;
    }
    let reply = client::wait_reply(PM_PID, CMD_EXEC_BG);
    let reply_err = client::vu32(&reply, 4);
    let pid = client::vu32(&reply, 8) as usize;
    let job_id = client::vu32(&reply, 12) as usize;
    if reply_err != 0 {
        putstr("shell: cannot run ");
        put_bytes(path);
        putstr(" in background (err ");
        putdec(reply_err as usize);
        putstr(")\n");
        set_last_status(126);
        return;
    }
    putstr("[");
    putdec(job_id);
    putstr("] ");
    putdec(pid);
    putstr("\n");
    set_last_status(0);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn jobs_cmd(arg: &[u8], capture: bool) -> u32 {
    let mut cap_len = 0usize;
    let mut cap_trunc = false;
    match parse_jobs_arg(arg) {
        Ok(true) => {
            emit_shell_out(
                b"jobs - List running and completed background jobs\n\n\
Usage: jobs [-h | --help]\n",
                capture,
                &mut cap_len,
                &mut cap_trunc,
            );
            finish_shell_capture(capture, cap_len, cap_trunc);
            return 0;
        }
        Err(()) => {
            putstr("usage: jobs [-h | --help]\n");
            return 2;
        }
        Ok(false) => {}
    }

    let mut list = [JobInfo::EMPTY; MAX_JOBS];
    let mut count = 0usize;
    let mut has_done = false;
    for idx in 0..MAX_JOBS {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_LIST_JOBS;
        req.payload[1] = LIST_JOBS_OP_GET;
        req.payload[2] = idx as u8;
        if syscall::ipc_send(PM_PID, req) != Error::Success {
            break;
        }
        let reply = client::wait_reply(PM_PID, CMD_LIST_JOBS);
        if let Ok(info) = decode_job_info_reply(&reply.payload) {
            if info.state == JOB_STATE_DONE {
                has_done = true;
            }
            list[count] = info;
            count += 1;
        }
    }

    // 按 job_id 升序排列输出。
    for i in 1..count {
        let mut j = i;
        while j > 0 && list[j - 1].job_id > list[j].job_id {
            list.swap(j - 1, j);
            j -= 1;
        }
    }

    if count == 0 {
        emit_shell_out(b"(no jobs)\n", capture, &mut cap_len, &mut cap_trunc);
    } else {
        let mut dbuf = [0u8; 20];
        for j in &list[..count] {
            emit_shell_out(b"[", capture, &mut cap_len, &mut cap_trunc);
            emit_shell_out(
                decimal_bytes(j.job_id as usize, &mut dbuf),
                capture,
                &mut cap_len,
                &mut cap_trunc,
            );
            emit_shell_out(b"]  ", capture, &mut cap_len, &mut cap_trunc);
            if j.state == JOB_STATE_RUNNING {
                emit_shell_out(b"Running  ", capture, &mut cap_len, &mut cap_trunc);
            } else {
                emit_shell_out(b"Done(", capture, &mut cap_len, &mut cap_trunc);
                emit_shell_out(
                    decimal_bytes(j.exit_status as usize, &mut dbuf),
                    capture,
                    &mut cap_len,
                    &mut cap_trunc,
                );
                emit_shell_out(b")  ", capture, &mut cap_len, &mut cap_trunc);
            }
            emit_shell_out(b"pid ", capture, &mut cap_len, &mut cap_trunc);
            emit_shell_out(
                decimal_bytes(j.pid as usize, &mut dbuf),
                capture,
                &mut cap_len,
                &mut cap_trunc,
            );
            emit_shell_out(b"  ", capture, &mut cap_len, &mut cap_trunc);
            emit_shell_out(j.name_bytes(), capture, &mut cap_len, &mut cap_trunc);
            emit_shell_out(b"\n", capture, &mut cap_len, &mut cap_trunc);
        }
    }

    if has_done {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_LIST_JOBS;
        req.payload[1] = LIST_JOBS_OP_REAP;
        if syscall::ipc_send(PM_PID, req) == Error::Success {
            let _ = client::wait_reply(PM_PID, CMD_LIST_JOBS);
        }
    }

    finish_shell_capture(capture, cap_len, cap_trunc);
    0
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn fg_cmd(arg: &[u8]) -> u32 {
    let req_id = match parse_fg_arg(arg) {
        Ok(FgCmd::Help) => {
            putstr(
                "fg - Bring a background job to the foreground (weight 400)\n\n\
Usage: fg [job_id | %job_id]\n",
            );
            return 0;
        }
        Ok(FgCmd::Latest) => 0u32,
        Ok(FgCmd::Job(id)) => id,
        Err(()) => {
            putstr("usage: fg [job_id | %job_id]\n");
            return 2;
        }
    };

    let req = client::send_msg_mut();
    *req = Message::new();
    req.payload[0] = CMD_WAIT_JOB;
    req.payload[4..8].copy_from_slice(&req_id.to_le_bytes());
    if syscall::ipc_send(PM_PID, req) != Error::Success {
        putstr("fg: pm send failed\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_WAIT_JOB);
    let err = client::vu32(&reply, 4);
    if err != 0 {
        if req_id == 0 {
            putstr("fg: no current job\n");
        } else {
            putstr("fg: %");
            putdec(req_id as usize);
            putstr(": no such job\n");
        }
        return 1;
    }
    let status = client::vu32(&reply, 16);
    if status == 130 {
        putstr("\x1b[?25h\x1b[?1049l\x1b[0m");
    }
    status
}



#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn write_path(path: &[u8]) {
    for (i, b) in path.iter().enumerate() {
        unsafe { core::ptr::write_volatile((PATH_VA + i) as *mut u8, *b) };
    }
    // lorefs/tmpfs 按 C 字符串扫 path；不写 NUL 会吃到上一次更长路径的尾（
    // `/bin/write` 之后 `cat` → `/bin/catte`）。
    unsafe { core::ptr::write_volatile((PATH_VA + path.len()) as *mut u8, 0) };
}

#[cfg(target_arch = "riscv64")]
fn vfs_io(cmd: u8, path: &[u8], data_len: u32) -> (u32, u64, u64) {
    vfs_request(cmd, path, DATA_OFF, data_len, 0)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn vfs_request(
    cmd: u8, path: &[u8], data_off: usize, data_len: u32, offset: u32,
) -> (u32, u64, u64) {
    write_path(path);
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(PATH_OFF as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(path.len() as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&(data_off as u32).to_le_bytes());
    msg.payload[24..28].copy_from_slice(&data_len.to_le_bytes());
    msg.payload[28..32].copy_from_slice(&offset.to_le_bytes());
    let serr = syscall::ipc_send(VFS_PID, msg);
    if serr != Error::Success {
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
fn lookup_command(cwd: &[u8], cmd: &[u8], out: &mut [u8]) -> Result<usize, u32> {
    let envn = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let packed = unsafe { &*ENV.0.get() };
    let path = env_get(&packed[..envn], b"PATH").unwrap_or(b"/bin:/pkg");
    let explicit = cmd.contains(&b'/');
    let mut start = 0;
    loop {
        let dir = if explicit {
            &[][..]
        } else {
            let (dir, next) = path_next(path, start);
            start = next;
            dir.ok_or(ERR_NOENT)?
        };
        let Some(n) = command_path(cwd, dir, cmd, out) else {
            if explicit {
                return Err(ERR_NAMETOOLONG);
            }
            continue;
        };
        let candidate = &out[..n];
        // 封存 `/bin/*` 系统工具与零包装器 `TypedRpc` 动作属于 OS 控制面，无需绕行 VFS `CMD_STAT`，
        // 绝不因 `ERR_CAP_DENIED` 静默自提权复活 `CAP_FS_READ | CAP_FS_WRITE`！
        if sealed_bin_app(candidate).is_some()
            || matches!(
                query_bin_action(candidate),
                Some(sos_services::action_view::ActionTarget::TypedRpc { .. })
            )
        {
            return Ok(n);
        }
        let (err, kind, _) = vfs_io(CMD_STAT, candidate, 0);
        if err == 0 && kind == 1 {
            return Ok(n);
        }
        if explicit || !matches!(err, 0 | ERR_NOENT | ERR_NOTDIR) {
            return Err(if err == 0 { ERR_ISDIR } else { err });
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn read_input(path: &[u8]) -> Result<u16, u32> {
    let (err, len, _) = vfs_request(CMD_READ, path, shared::stdin::BLOCK_OFF, 0, 0);
    if err != 0 {
        return Err(err);
    }
    let n = len as usize;
    // 原生载体可见整张末页。借出该页前清除上一次输入留下的尾部。
    let tail = n.next_multiple_of(sos_services::elf::PAGE_SIZE) - n;
    unsafe { core::ptr::write_bytes((SELF_BASE + shared::stdin::BLOCK_OFF + n) as *mut u8, 0, tail) };
    Ok(n as u16)
}

#[cfg(target_arch = "riscv64")]
fn dump_pipe_to(path: &[u8], append: bool) -> Result<(), u32> {
    let base = SELF_BASE + PIPE_BUF_OFF;
    let len = unsafe { core::ptr::read_volatile(base as *const u32) } as usize;
    let truncated = unsafe { core::ptr::read_volatile((base + 4) as *const u32) };
    if truncated != 0 {
        putstr("[shell] warning: pipe output truncated at 16376 bytes\n");
    }
    let n = len.min(shared::stdout::CAPACITY);
    let off = if append { WRITE_APPEND } else { 0 };
    let err = vfs_request(CMD_WRITE, path, PIPE_BUF_OFF + 8, n as u32, off).0;
    if err == 0 {
        Ok(())
    } else {
        Err(err)
    }
}

#[cfg(target_arch = "riscv64")]
fn emit_data_va(len: usize, capture: bool) {
    let pipe = SELF_BASE + PIPE_BUF_OFF;
    let n = if capture { len.min(shared::stdout::CAPACITY) } else { len };
    for i in 0..n {
        let byte = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
        if capture {
            unsafe { core::ptr::write_volatile((pipe + 8 + i) as *mut u8, byte) };
        } else {
            syscall::putchar(byte);
        }
    }
    if capture {
        unsafe {
            core::ptr::write_volatile(pipe as *mut u32, n as u32);
            core::ptr::write_volatile(
                (pipe + 4) as *mut u32,
                u32::from(len > shared::stdout::CAPACITY),
            );
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn pkg_action_cmd(operands: &[u8], capture: bool) -> u32 {
    use sos_services::action_view::{
        encode_action_mutation, ActionMutation, ActionName, InterfaceId, OperationId,
        ACTION_OP_BIND_PKG, ACTION_OP_LIST,
    };
    use sos_services::asm_protocol::CMD_PKG_ACTION;

    let (sub, rest) = split_cmd(operands);
    let msg = client::send_msg_mut();
    *msg = Message::new();
    let is_list = matches!((sub, rest), (b"", b"") | (b"list", b""));
    if is_list {
        msg.payload[0] = CMD_PKG_ACTION;
        msg.payload[1] = ACTION_OP_LIST;
        msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    } else if sub == b"clear" && rest.is_empty() {
        encode_action_mutation(&mut msg.payload, CMD_PKG_ACTION, &ActionMutation::Clear);
    } else if sub == b"unbind" {
        let (act_raw, tail) = split_cmd(rest);
        if act_raw.is_empty() || !tail.is_empty() {
            put_bytes(b"pkg: usage: pkg action unbind <action>\n");
            return 2;
        }
        let Ok(name) = ActionName::parse(act_raw) else {
            put_bytes(b"pkg: invalid action name\n");
            return 1;
        };
        encode_action_mutation(&mut msg.payload, CMD_PKG_ACTION, &ActionMutation::Unbind { name });
    } else if sub == b"bind" {
        let (act_raw, r1) = split_cmd(rest);
        let (iface_raw, r2) = split_cmd(r1);
        let (op_raw, tail) = split_cmd(r2);
        if act_raw.is_empty() || iface_raw.is_empty() || op_raw.is_empty() || !tail.is_empty() {
            put_bytes(b"pkg: usage: pkg action bind <action> <iface> <op>\n");
            return 2;
        }
        let (Ok(name), Some(iface), Some(op)) = (
            ActionName::parse(act_raw),
            InterfaceId::parse(iface_raw),
            OperationId::parse(op_raw),
        ) else {
            put_bytes(b"pkg: invalid action or rpc target\n");
            return 1;
        };
        encode_action_mutation(
            &mut msg.payload,
            CMD_PKG_ACTION,
            &ActionMutation::BindRpc { name, iface, op },
        );
    } else if sub == b"bind-pkg" {
        let (act_raw, r1) = split_cmd(rest);
        let (spec_raw, tail) = split_cmd(r1);
        if act_raw.is_empty() || spec_raw.is_empty() || !tail.is_empty() || spec_raw.len() > 128 {
            put_bytes(b"pkg: usage: pkg action bind-pkg <action> <pkg-path>\n");
            return 2;
        }
        let Ok(name) = ActionName::parse(act_raw) else {
            put_bytes(b"pkg: invalid action name\n");
            return 1;
        };
        for (i, &b) in spec_raw.iter().enumerate() {
            unsafe { core::ptr::write_volatile((DATA_VA + i) as *mut u8, b) };
        }
        let nb = name.as_bytes();
        msg.payload[0] = CMD_PKG_ACTION;
        msg.payload[1] = ACTION_OP_BIND_PKG;
        msg.payload[2] = nb.len() as u8;
        msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
        msg.payload[12..16].copy_from_slice(&(spec_raw.len() as u32).to_le_bytes());
        msg.payload[16..16 + nb.len()].copy_from_slice(nb);
    } else {
        put_bytes(b"pkg: usage: pkg action [list | bind <act> <iface> <op> | bind-pkg <act> <pkg> | unbind <act> | clear]\n");
        return 2;
    }
    let send = syscall::ipc_send(ASM_PID, msg);
    let (status, len) = if send == Error::Success {
        let reply = client::wait_reply(ASM_PID, CMD_PKG_ACTION);
        (client::vu32(&reply, 4), client::vu32(&reply, 8) as usize)
    } else {
        (send as u32, 0)
    };
    if status != 0 {
        put_bytes(b"pkg action: ");
        put_bytes(match shared::error_from_code(status as usize) {
            Error::CapDenied => b"cannot shadow sealed /bin or access denied\n",
            Error::NotFound => b"target package or action not found\n",
            Error::InvalidArg => b"invalid action specification\n",
            Error::NoSpace | Error::NoFreeSlot => b"action table full\n",
            _ => b"operation failed\n",
        });
        return status;
    }
    if is_list {
        emit_data_va(len, capture);
    }
    0
}

#[cfg(target_arch = "riscv64")]
fn parse_pkg_key_list(field: &str, out: &mut [u32; MAX_KEYS]) -> Option<usize> {
    if field.is_empty() || field == "-" {
        return Some(0);
    }
    let mut count = 0usize;
    for item in field.split(',') {
        let tag = text_tag(item.as_bytes())?;
        let key = u32::from_le_bytes(tag);
        if count >= MAX_KEYS || out[..count].contains(&key) {
            return None;
        }
        out[count] = key;
        count += 1;
    }
    Some(count)
}

#[cfg(target_arch = "riscv64")]
fn parse_pkg_caps_field(field: &str) -> Option<u32> {
    if field.is_empty() || field == "-" {
        return Some(0);
    }
    let mut mask = 0u32;
    for name in field.split(',') {
        let bit = match name {
            "store_read" => CAP_STORE_READ,
            "ipc_use" => CAP_IPC_USE,
            "fs_read" => CAP_FS_READ,
            "fs_write" => CAP_FS_WRITE,
            "safe_access" => CAP_SAFE_ACCESS,
            _ => return None,
        };
        mask |= bit;
    }
    Some(mask)
}

#[cfg(target_arch = "riscv64")]
fn parse_pkg_tenants_attr(spec: &str) -> Option<u32> {
    let val = spec.strip_prefix("tenants=")?;
    if val == "all" {
        return Some(u32::MAX);
    }
    let mut mask = 0u32;
    for tok in val.split(',') {
        let id_str = tok.strip_prefix("ws:")?;
        let ws_id: u32 = id_str.parse().ok()?;
        if ws_id >= 32 {
            return None;
        }
        mask |= 1u32 << ws_id;
    }
    (mask != 0).then_some(mask)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn pkg_install_cmd(operands: &[u8]) -> u32 {
    let (first_tok, r0) = split_cmd(operands);
    let (quarantine, bin_tok, r1) = if matches!(first_tok, b"-q" | b"--quarantine") {
        let (b, next) = split_cmd(r0);
        (true, b, next)
    } else {
        (false, first_tok, r0)
    };
    let (spec_tok, r2) = split_cmd(r1);
    let (ver_tok, r3) = split_cmd(r2);
    if bin_tok.is_empty() || spec_tok.is_empty() || ver_tok.is_empty() {
        put_bytes(b"pkg: usage: pkg install [-q|--quarantine] <bin-path> <[source/]name> <version> [provides|-] [deps|-] [caps|-]\n");
        return 2;
    }
    let (prov_tok, r4) = split_cmd(r3);
    let (deps_tok, r5) = split_cmd(r4);
    let (caps_tok, r6) = split_cmd(r5);
    let (extra_tok, r7) = split_cmd(r6);
    if !r7.is_empty() {
        put_bytes(b"pkg: too many arguments to pkg install\n");
        return 2;
    }
    let (Ok(spec_s), Ok(ver_s), Ok(prov_s), Ok(deps_s), Ok(caps_s), Ok(extra_s)) = (
        core::str::from_utf8(spec_tok),
        core::str::from_utf8(ver_tok),
        core::str::from_utf8(prov_tok),
        core::str::from_utf8(deps_tok),
        core::str::from_utf8(caps_tok),
        core::str::from_utf8(extra_tok),
    ) else {
        put_bytes(b"pkg: invalid utf-8 argument\n");
        return 1;
    };
    let Some((source, name)) = parse_package_spec(spec_s) else {
        put_bytes(b"pkg: invalid package identity\n");
        return 1;
    };
    let mut p_keys = [0u32; MAX_KEYS];
    let mut d_keys = [0u32; MAX_KEYS];
    let Some(p_len) = parse_pkg_key_list(prov_s, &mut p_keys) else {
        put_bytes(b"pkg: invalid provides contract keys\n");
        return 1;
    };
    let Some(d_len) = parse_pkg_key_list(deps_s, &mut d_keys) else {
        put_bytes(b"pkg: invalid dependency contract keys\n");
        return 1;
    };
    let Some(caps_mask) = parse_pkg_caps_field(caps_s) else {
        put_bytes(b"pkg: invalid capability list\n");
        return 1;
    };
    let tenant_mask = if extra_s.is_empty() {
        u32::MAX
    } else {
        let Some(m) = parse_pkg_tenants_attr(extra_s) else {
            put_bytes(b"pkg: invalid tenants attribute\n");
            return 1;
        };
        m
    };

    let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
    let cn = cwd_copy(&mut scratch.cwd);
    let Some(path_n) = command_path(&scratch.cwd[..cn], b"", bin_tok, &mut scratch.binpath) else {
        put_bytes(b"pkg: binary path too long\n");
        return 1;
    };
    let Ok(mut hdr) = DynPkgInstallHeader::from_spec(
        source,
        name,
        ver_s,
        &p_keys[..p_len],
        &d_keys[..d_len],
        caps_mask,
        tenant_mask,
    ) else {
        put_bytes(b"pkg: invalid package specification\n");
        return 1;
    };
    if quarantine {
        hdr.flags = sos_services::package_image::DYN_PKG_FLAG_QUARANTINED;
    }
    hdr.path_len = path_n as u16;
    let mut hdr_wire = [0u8; DYN_PKG_INSTALL_HDR_LEN];
    hdr.encode(&mut hdr_wire);
    let req_len = DYN_PKG_INSTALL_HDR_LEN + path_n;
    unsafe {
        core::ptr::copy_nonoverlapping(
            hdr_wire.as_ptr(),
            (SELF_BASE + DATA_OFF) as *mut u8,
            DYN_PKG_INSTALL_HDR_LEN,
        );
        core::ptr::copy_nonoverlapping(
            scratch.binpath.as_ptr(),
            (SELF_BASE + DATA_OFF + DYN_PKG_INSTALL_HDR_LEN) as *mut u8,
            path_n,
        );
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PKG_INSTALL;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(req_len as u32).to_le_bytes());
    let send = syscall::ipc_send(ASM_PID, msg);
    let (status, slot) = if send == Error::Success {
        let reply = client::wait_reply(ASM_PID, CMD_PKG_INSTALL);
        (client::vu32(&reply, 4), client::vu32(&reply, 8) as usize)
    } else {
        (send as u32, 0)
    };
    if status != 0 {
        put_bytes(b"pkg: install failed (");
        put_bytes(match shared::error_from_code(status as usize) {
            Error::InvalidArg => b"invalid carrier, duplicate version, or bad spec",
            Error::NotFound => b"binary path not found",
            Error::CapDenied => b"permission denied",
            Error::NoSpace | Error::NoFreeSlot => b"dynamic catalog or CAS full",
            _ => b"storage I/O failed",
        });
        put_bytes(b")\n");
        return 1;
    }
    put_bytes(b"pkg install ");
    put_bytes(spec_tok);
    put_bytes(b"@");
    put_bytes(ver_tok);
    put_bytes(b" -> ok (slot ");
    putdec(slot);
    put_bytes(if quarantine {
        b" [dyn,quarantine])\n"
    } else {
        b" [dyn])\n"
    });
    0
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn pkg_verify_cmd(operands: &[u8]) -> u32 {
    let (first_tok, mut rest) = split_cmd(operands);
    if first_tok.is_empty() {
        put_bytes(b"pkg: usage: pkg verify [--timeout-ms <ms>] <[source/]name[@version]> [args...]\n");
        return 2;
    }
    let mut timeout_ms: u32 = 1500;
    let spec_tok = if matches!(first_tok, b"-t" | b"--timeout-ms") {
        let (ms_tok, after_ms) = split_cmd(rest);
        let Some(ms) = core::str::from_utf8(ms_tok)
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&v| (100..=15_000).contains(&v))
        else {
            put_bytes(b"pkg: invalid --timeout-ms (expected 100..15000)\n");
            return 2;
        };
        timeout_ms = ms;
        let (sp, after_sp) = split_cmd(after_ms);
        rest = after_sp;
        sp
    } else {
        first_tok
    };
    if spec_tok.is_empty() || spec_tok.len() > 96 {
        put_bytes(b"pkg: usage: pkg verify [--timeout-ms <ms>] <[source/]name[@version]> [args...]\n");
        return 2;
    }

    let mut args_wire = [0u8; 256];
    let mut args_len = 0usize;
    let mut arg_count = 0u8;
    while !rest.is_empty() {
        let (tok, next) = split_cmd(rest);
        rest = next;
        if tok.is_empty() {
            break;
        }
        if arg_count >= 8 || args_len + tok.len() + 1 > args_wire.len() || tok.contains(&0) {
            put_bytes(b"pkg: trial arguments exceed 8 args / 256B limit\n");
            return 2;
        }
        args_wire[args_len..args_len + tok.len()].copy_from_slice(tok);
        args_wire[args_len + tok.len()] = 0;
        args_len += tok.len() + 1;
        arg_count += 1;
    }

    unsafe {
        core::ptr::copy_nonoverlapping(
            spec_tok.as_ptr(),
            (SELF_BASE + DATA_OFF) as *mut u8,
            spec_tok.len(),
        );
        if args_len > 0 {
            core::ptr::copy_nonoverlapping(
                args_wire.as_ptr(),
                (SELF_BASE + DATA_OFF + spec_tok.len()) as *mut u8,
                args_len,
            );
        }
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PKG_VERIFY;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(spec_tok.len() as u32).to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(args_len as u32).to_le_bytes());
    msg.payload[20..24].copy_from_slice(&timeout_ms.to_le_bytes());
    msg.payload[24] = arg_count;
    let send = syscall::ipc_send(ASM_PID, msg);
    let status = if send == Error::Success {
        let reply = client::wait_reply(ASM_PID, CMD_PKG_VERIFY);
        client::vu32(&reply, 4)
    } else {
        send as u32
    };
    if status != 0 {
        put_bytes(b"pkg: verify failed (");
        put_bytes(match shared::error_from_code(status as usize) {
            Error::NotFound => b"dynamic package not found",
            Error::CapDenied => b"permission denied or static package",
            Error::NoSpace | Error::NoFreeSlot => b"no free quarantine workspace or HPA",
            Error::InvalidArg => b"ambiguous version or invalid spec",
            _ => b"quarantine trial I/O failed",
        });
        put_bytes(b")\n");
        return 1;
    }

    let mut rep_raw = [0u8; QBOX_REPORT_WIRE_LEN];
    unsafe {
        core::ptr::copy_nonoverlapping(
            (SELF_BASE + DATA_OFF) as *const u8,
            rep_raw.as_mut_ptr(),
            QBOX_REPORT_WIRE_LEN,
        );
    }
    let Some(report) = QuarantineReport::decode(&rep_raw) else {
        put_bytes(b"pkg: verify failed (malformed quarantine report)\n");
        return 1;
    };
    put_bytes(b"pkg verify ");
    put_bytes(spec_tok);
    if report.is_pass() {
        put_bytes(b" -> PASS (");
    } else {
        put_bytes(b" -> REJECT(");
        put_bytes(report.verdict_str().as_bytes());
        put_bytes(b") (");
    }
    put_bytes(b"ws=qbox-");
    putdec(report.sandbox_ws as usize);
    put_bytes(b" destroyed=");
    putdec(usize::from(report.destroyed()));
    put_bytes(b" carrier=");
    put_bytes(match report.carrier {
        1 => b"elf",
        2 => b"wasm",
        _ => b"?",
    });
    put_bytes(b" exit=");
    putdec(report.exit_code as usize);
    put_bytes(b" sys=");
    putdec(report.syscalls as usize);
    put_bytes(b" ipc=");
    putdec(report.ipc_sent as usize);
    put_bytes(b" pf=");
    putdec(report.page_faults as usize);
    put_bytes(b" cap=");
    putdec(report.cap_checks as usize);
    put_bytes(b"/");
    putdec(report.cap_denials as usize);
    put_bytes(b" time=");
    putdec(report.elapsed_ms as usize);
    put_bytes(b"ms)");
    if report.promoted() {
        put_bytes(b" [promoted -> verified]");
    }
    put_bytes(b"\n");
    if report.is_pass() && report.destroyed() {
        0
    } else {
        1
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn pkg_uninstall_cmd(operands: &[u8]) -> u32 {
    let (spec_tok, rest) = split_cmd(operands);
    if spec_tok.is_empty() || !rest.is_empty() || spec_tok.len() > 96 {
        put_bytes(b"pkg: usage: pkg uninstall <[source/]name[@version]>\n");
        return 2;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            spec_tok.as_ptr(),
            (SELF_BASE + DATA_OFF) as *mut u8,
            spec_tok.len(),
        );
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PKG_UNINSTALL;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(spec_tok.len() as u32).to_le_bytes());
    let send = syscall::ipc_send(ASM_PID, msg);
    let (status, slot) = if send == Error::Success {
        let reply = client::wait_reply(ASM_PID, CMD_PKG_UNINSTALL);
        (client::vu32(&reply, 4), client::vu32(&reply, 8) as usize)
    } else {
        (send as u32, 0)
    };
    if status != 0 {
        put_bytes(b"pkg: uninstall failed (");
        put_bytes(match shared::error_from_code(status as usize) {
            Error::NotFound => b"dynamic package not found",
            Error::CapDenied => b"package is active or static",
            Error::InvalidArg => b"ambiguous version or invalid spec",
            _ => b"storage I/O failed",
        });
        put_bytes(b")\n");
        return 1;
    }
    put_bytes(b"pkg uninstall ");
    put_bytes(spec_tok);
    put_bytes(b" -> ok (slot ");
    putdec(slot);
    put_bytes(b" freed)\n");
    0
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn mount_cmd(arg: &[u8], capture: bool) -> u32 {
    let (sub, r1) = split_cmd(arg);
    if sub.is_empty() {
        let (err, len, _) = vfs_request(CMD_LIST_MOUNTS, b"/", DATA_OFF, 0, 0);
        if err != 0 {
            put_bytes(b"mount: ");
            put_bytes(vfs_err_msg(err).as_bytes());
            syscall::putchar(b'\n');
            return 1;
        }
        emit_data_va(len as usize, capture);
        return 0;
    }
    if matches!(sub, b"help" | b"-h" | b"--help") {
        putstr(MOUNT_HELP);
        return 0;
    }
    match sub {
        b"ramfs" => {
            let (tgt_tok, r2) = split_cmd(r1);
            let (mode_tok, r3) = split_cmd(r2);
            if tgt_tok.is_empty() || !r3.is_empty() {
                putstr(MOUNT_HELP);
                return 2;
            }
            let (flags, mode_label) = match mode_tok {
                b"" | b"rw" => (0u32, &b"rw"[..]),
                b"ro" => (MOUNT_OPT_RDONLY, &b"ro"[..]),
                _ => {
                    putstr(MOUNT_HELP);
                    return 2;
                }
            };
            let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
            let cn = cwd_copy(&mut scratch.cwd);
            let dn = resolve_path(&scratch.cwd[..cn], tgt_tok, &mut scratch.binpath);
            if dn == 0 {
                put_bytes(b"mount: invalid target path\n");
                return 1;
            }
            let (err, _, _) = vfs_request(CMD_MOUNT, &scratch.binpath[..dn], DATA_OFF, 0, flags);
            if err != 0 {
                put_bytes(b"mount: ");
                put_bytes(vfs_err_msg(err).as_bytes());
                syscall::putchar(b'\n');
                return 1;
            }
            put_bytes(b"mount ramfs ");
            put_bytes(&scratch.binpath[..dn]);
            put_bytes(b" -> ok (");
            put_bytes(mode_label);
            put_bytes(b")\n");
            0
        }
        b"bind" => {
            let (src_tok, r2) = split_cmd(r1);
            let (tgt_tok, r3) = split_cmd(r2);
            let (mode_tok, r4) = split_cmd(r3);
            if src_tok.is_empty() || tgt_tok.is_empty() || !r4.is_empty() {
                putstr(MOUNT_HELP);
                return 2;
            }
            let (flags, mode_label) = match mode_tok {
                b"" | b"rw" => (MOUNT_OPT_BIND, &b"rw"[..]),
                b"ro" => (MOUNT_OPT_BIND | MOUNT_OPT_RDONLY, &b"ro"[..]),
                _ => {
                    putstr(MOUNT_HELP);
                    return 2;
                }
            };
            let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
            let cn = cwd_copy(&mut scratch.cwd);
            let mut src_path = [0u8; SHELL_PATH_MAX];
            let sn = resolve_path(&scratch.cwd[..cn], src_tok, &mut src_path);
            let dn = resolve_path(&scratch.cwd[..cn], tgt_tok, &mut scratch.binpath);
            if sn == 0 || dn == 0 {
                put_bytes(b"mount: invalid path\n");
                return 1;
            }
            unsafe {
                core::ptr::copy_nonoverlapping(
                    src_path.as_ptr(),
                    (SELF_BASE + DATA_OFF) as *mut u8,
                    sn,
                );
            }
            let (err, _, _) =
                vfs_request(CMD_MOUNT, &scratch.binpath[..dn], DATA_OFF, sn as u32, flags);
            if err != 0 {
                put_bytes(b"mount: ");
                put_bytes(vfs_err_msg(err).as_bytes());
                syscall::putchar(b'\n');
                return 1;
            }
            put_bytes(b"mount bind ");
            put_bytes(&src_path[..sn]);
            put_bytes(b" -> ");
            put_bytes(&scratch.binpath[..dn]);
            put_bytes(b" ok (");
            put_bytes(mode_label);
            put_bytes(b")\n");
            0
        }
        b"disk" | b"/mnt/disk" => {
            let (mode_tok, r2) = split_cmd(r1);
            if !r2.is_empty() {
                putstr(MOUNT_HELP);
                return 2;
            }
            let (flags, mode_label) = match mode_tok {
                b"" | b"rw" => (MOUNT_OPT_DISK, &b"rw"[..]),
                b"ro" => (MOUNT_OPT_DISK | MOUNT_OPT_RDONLY, &b"ro"[..]),
                _ => {
                    putstr(MOUNT_HELP);
                    return 2;
                }
            };
            let (err, _, _) = vfs_request(CMD_MOUNT, b"/mnt/disk", DATA_OFF, 0, flags);
            if err != 0 {
                put_bytes(b"mount: ");
                put_bytes(vfs_err_msg(err).as_bytes());
                syscall::putchar(b'\n');
                return 1;
            }
            put_bytes(b"mount /mnt/disk -> ok (");
            put_bytes(mode_label);
            put_bytes(b")\n");
            0
        }
        _ => {
            putstr(MOUNT_HELP);
            2
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn umount_cmd(arg: &[u8]) -> u32 {
    let (tgt_tok, rest) = split_cmd(arg);
    if tgt_tok.is_empty() || !rest.is_empty() {
        putstr(UMOUNT_HELP);
        return 2;
    }
    if matches!(tgt_tok, b"help" | b"-h" | b"--help") {
        putstr(UMOUNT_HELP);
        return 0;
    }
    let mut dst_buf = [0u8; SHELL_PATH_MAX];
    let target: &[u8] = if tgt_tok == b"disk" {
        b"/mnt/disk"
    } else {
        let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
        let cn = cwd_copy(&mut scratch.cwd);
        let dn = resolve_path(&scratch.cwd[..cn], tgt_tok, &mut dst_buf);
        if dn == 0 {
            put_bytes(b"umount: invalid target path\n");
            return 1;
        }
        &dst_buf[..dn]
    };
    let (err, _, _) = vfs_request(CMD_UMOUNT, target, DATA_OFF, 0, 0);
    if err != 0 {
        put_bytes(b"umount: ");
        put_bytes(vfs_err_msg(err).as_bytes());
        syscall::putchar(b'\n');
        return 1;
    }
    put_bytes(b"umount ");
    put_bytes(target);
    put_bytes(b" -> ok\n");
    0
}

#[cfg(target_arch = "riscv64")]
fn drain_session_for_poweroff() {
    hist_flush_if_dirty();
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_SHUTDOWN;
    if syscall::ipc_send(PM_PID, msg) == Error::Success {
        let _ = client::wait_reply(PM_PID, CMD_SYSTEM_SHUTDOWN);
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn poweroff_cmd(arg: &[u8], capture: bool) -> u32 {
    let mut toks = [""; ARGC_MAX];
    let mut n = 0usize;
    let mut rest = arg;
    while n < toks.len() {
        let (tok, next) = split_cmd(rest);
        if tok.is_empty() {
            break;
        }
        let Ok(s) = core::str::from_utf8(tok) else {
            putstr("poweroff: usage: poweroff [now | -P | -h | --help]\n");
            return 2;
        };
        toks[n] = s;
        n += 1;
        rest = next;
    }
    if !split_cmd(rest).0.is_empty() {
        putstr("poweroff: usage: poweroff [now | -P | -h | --help]\n");
        return 2;
    }
    match parse_shutdown_args(&toks[..n]) {
        Ok(ShutdownCmd::Help) => {
            let mut cap_len = 0usize;
            let mut cap_trunc = false;
            emit_shell_out(POWEROFF_HELP.as_bytes(), capture, &mut cap_len, &mut cap_trunc);
            finish_shell_capture(capture, cap_len, cap_trunc);
            0
        }
        Err(()) => {
            putstr("poweroff: usage: poweroff [now | -P | -h | --help]\n");
            2
        }
        Ok(ShutdownCmd::PowerOff) => {
            if is_top_level_session() {
                hist_flush_if_dirty();
            }
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_SYSTEM_SHUTDOWN;
            if syscall::ipc_send(PM_PID, msg) != Error::Success {
                putstr("poweroff: pm send failed\n");
                return 1;
            }
            let reply = client::wait_reply(PM_PID, CMD_SYSTEM_SHUTDOWN);
            let err = syscall::err_of(client::vu32(&reply, 4) as usize);
            if err != Error::Success {
                putstr("poweroff: ");
                putstr(if err == Error::CapDenied {
                    "CapDenied"
                } else {
                    "Failed"
                });
                putstr("\n");
                return 1;
            }
            0
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn pkg_cmd(arg: &[u8], capture: bool) -> u32 {
    let (op, operands) = split_cmd(arg);
    if op.is_empty() || matches!(op, b"help" | b"-h" | b"--help") {
        putstr(PKG_HELP);
        return 0;
    }
    if op == b"action" {
        return pkg_action_cmd(operands, capture);
    }
    if op == b"install" {
        return pkg_install_cmd(operands);
    }
    if op == b"verify" {
        return pkg_verify_cmd(operands);
    }
    if op == b"uninstall" {
        return pkg_uninstall_cmd(operands);
    }
    let (file, rest) = split_cmd(operands);
    let mut export_path_len = 0usize;
    let (cmd, graph_len) = match (op, file, rest) {
        (b"list", b"", b"") => (CMD_PKG_LIST, 0),
        (b"apply", path, b"") if !path.is_empty() => {
            let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
            let cn = cwd_copy(&mut scratch.cwd);
            let Some(n) = command_path(&scratch.cwd[..cn], b"", path, &mut scratch.binpath) else {
                put_bytes(b"pkg: graph path too long\n");
                return 1;
            };
            let (err, len, _) = vfs_io(CMD_READ, &scratch.binpath[..n], 0);
            if err != 0 {
                put_bytes(b"pkg: ");
                put_bytes(vfs_err_msg(err).as_bytes());
                syscall::putchar(b'\n');
                return 1;
            }
            (CMD_PKG_APPLY, len as u32)
        }
        (b"export", path, b"") if !path.is_empty() => {
            let scratch = unsafe { &mut *EXEC_SCRATCH.0.get() };
            let cn = cwd_copy(&mut scratch.cwd);
            let Some(n) = command_path(&scratch.cwd[..cn], b"", path, &mut scratch.binpath) else {
                put_bytes(b"pkg: export path too long\n");
                return 1;
            };
            export_path_len = n;
            (CMD_PKG_EXPORT, 0)
        }
        _ => {
            putstr(PKG_HELP);
            return 2;
        }
    };
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = cmd;
    msg.payload[4..12].copy_from_slice(&(client::w_hpa() as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&graph_len.to_le_bytes());
    let send = syscall::ipc_send(ASM_PID, msg);
    let (status, len) = if send == Error::Success {
        let reply = client::wait_reply(ASM_PID, cmd);
        (client::vu32(&reply, 4), client::vu32(&reply, 8) as usize)
    } else {
        (send as u32, 0)
    };
    if status != 0 {
        put_bytes(b"pkg: ");
        put_bytes(match shared::error_from_code(status as usize) {
            Error::InvalidArg => b"invalid graph\n",
            Error::NotFound => b"version or dependency missing\n",
            Error::CapDenied => b"registration or access denied\n",
            Error::NoSpace | Error::NoFreeSlot => b"capacity exceeded\n",
            Error::Io => b"storage I/O failed\n",
            _ => b"service unavailable\n",
        });
        return status;
    }
    if cmd == CMD_PKG_LIST {
        emit_data_va(len, capture);
    } else if cmd == CMD_PKG_EXPORT {
        let scratch = unsafe { &*EXEC_SCRATCH.0.get() };
        let dest = &scratch.binpath[..export_path_len];
        let (werr, _, _) = vfs_io(CMD_WRITE, dest, len as u32);
        if werr != 0 {
            put_bytes(b"pkg: ");
            put_bytes(dest);
            put_bytes(b": ");
            put_bytes(vfs_err_msg(werr).as_bytes());
            syscall::putchar(b'\n');
            return 1;
        }
        put_bytes(b"pkg export ");
        put_bytes(dest);
        put_bytes(b" -> ok (");
        putdec(len);
        put_bytes(b" bytes)\n");
    }
    0
}

#[cfg(target_arch = "riscv64")]
fn alias_len() -> usize {
    (unsafe { core::ptr::read_volatile(ALIASES_LEN.0.get()) } as usize).min(ENV_MAX)
}

#[cfg(target_arch = "riscv64")]
fn emit_shell_out(bytes: &[u8], capture: bool, pos: &mut usize, truncated: &mut bool) {
    if !capture {
        put_bytes(bytes);
        return;
    }
    let pipe = SELF_BASE + PIPE_BUF_OFF;
    for &b in bytes {
        if *pos < shared::stdout::CAPACITY {
            unsafe { core::ptr::write_volatile((pipe + 8 + *pos) as *mut u8, b) };
            *pos += 1;
        } else {
            *truncated = true;
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn finish_shell_capture(capture: bool, cap_len: usize, cap_trunc: bool) {
    if capture {
        let pipe = SELF_BASE + PIPE_BUF_OFF;
        unsafe {
            core::ptr::write_volatile(pipe as *mut u32, cap_len as u32);
            core::ptr::write_volatile((pipe + 4) as *mut u32, u32::from(cap_trunc));
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn history_cmd(arg: &[u8], capture: bool) -> u32 {
    let (opt, rest) = split_cmd(arg);
    let mut cap_len = 0usize;
    let mut cap_trunc = false;
    let status = match (opt, rest) {
        (b"", b"") => {
            let count = hist_count();
            let head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
            if count == 0 {
                emit_shell_out(b"history: (empty)\n", capture, &mut cap_len, &mut cap_trunc);
            } else {
                let mut pfx_buf = [0u8; 8];
                for num in 1..=count {
                    let step = count + 1 - num;
                    let entry = unsafe {
                        line_edit::hist_get(&*HIST.0.get(), &*HIST_LENS.0.get(), count, head, step)
                    };
                    if let Some(line) = entry {
                        let pfx = line_edit::hist_index_prefix(num, &mut pfx_buf);
                        emit_shell_out(pfx, capture, &mut cap_len, &mut cap_trunc);
                        emit_shell_out(line, capture, &mut cap_len, &mut cap_trunc);
                        emit_shell_out(b"\n", capture, &mut cap_len, &mut cap_trunc);
                    }
                }
            }
            0
        }
        (b"-w", b"") => {
            hist_save_file();
            unsafe { core::ptr::write_volatile(HIST_DIRTY.0.get(), 0) };
            0
        }
        (b"-c", b"") => {
            let mut count = hist_count();
            let mut head = unsafe { core::ptr::read_volatile(HIST_HEAD.0.get()) as usize };
            line_edit::hist_clear(&mut count, &mut head);
            unsafe {
                core::ptr::write_volatile(HIST_COUNT.0.get(), count as u32);
                core::ptr::write_volatile(HIST_HEAD.0.get(), head as u32);
            }
            hist_save_file();
            unsafe { core::ptr::write_volatile(HIST_DIRTY.0.get(), 0) };
            emit_shell_out(b"history: cleared\n", capture, &mut cap_len, &mut cap_trunc);
            0
        }
        (b"-h" | b"--help" | b"help", b"") => {
            emit_shell_out(
                b"history - Display, save, or clear shell command history\n\n\
Usage: history [-w | -c | -h | --help]\n\
  (none)       Print numbered command history\n\
  -w           Write history buffer to /mnt/disk/.history\n\
  -c           Clear command history buffer and /mnt/disk/.history\n\
  -h, --help   Show this usage message\n",
                capture,
                &mut cap_len,
                &mut cap_trunc,
            );
            0
        }
        _ => {
            putstr("usage: history [-w | -c | -h | --help]\n");
            2
        }
    };
    finish_shell_capture(capture, cap_len, cap_trunc);
    status
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn alias_cmd(arg: &[u8], capture: bool) -> u32 {
    let mut cap_len = 0usize;
    let mut cap_trunc = false;
    if arg.is_empty() {
        let alen = alias_len();
        let packed = unsafe { &*ALIASES.0.get() };
        let cnt = if alen >= 4 {
            u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize
        } else {
            0
        };
        if cnt == 0 {
            emit_shell_out(b"(no aliases)\n", capture, &mut cap_len, &mut cap_trunc);
        } else {
            let mut i = 4usize;
            for _ in 0..cnt {
                let start = i;
                while i < alen && packed[i] != 0 {
                    i += 1;
                }
                let ent = &packed[start..i];
                if i < alen {
                    i += 1;
                }
                if let Some(eq) = ent.iter().position(|&b| b == b'=') {
                    emit_shell_out(b"alias ", capture, &mut cap_len, &mut cap_trunc);
                    emit_shell_out(&ent[..eq], capture, &mut cap_len, &mut cap_trunc);
                    emit_shell_out(b"='", capture, &mut cap_len, &mut cap_trunc);
                    emit_shell_out(&ent[eq + 1..], capture, &mut cap_len, &mut cap_trunc);
                    emit_shell_out(b"'\n", capture, &mut cap_len, &mut cap_trunc);
                }
            }
        }
        finish_shell_capture(capture, cap_len, cap_trunc);
        return 0;
    }
    let (name, binding) = split_cmd(arg);
    if is_help_opt_bytes(name) && binding.is_empty() {
        emit_shell_out(
            b"alias - List or define typed service command aliases\n\n\
Usage: alias [name svc op]\n\
  (none)             List all registered aliases\n\
  <name> <svc> <op>  Bind <name> to 'call <svc> <op>'\n\
  -h, --help         Show this usage message\n",
            capture,
            &mut cap_len,
            &mut cap_trunc,
        );
        finish_shell_capture(capture, cap_len, cap_trunc);
        return 0;
    }
    let (service, op) = split_cmd(binding);
    use sos_services::schema::text_tag;
    if classify(name) != ShellCmd::Path
        || name.contains(&b'/')
        || name.contains(&b'=')
        || text_tag(service).is_none()
        || text_tag(op).is_none()
    {
        putstr("usage: alias [name svc op]\n");
        return 2;
    }
    let alen = alias_len();
    let Some(new_len) = env_set(unsafe { &mut *ALIASES.0.get() }, alen, name, binding) else {
        putstr("shell: alias table full\n");
        return 1;
    };
    unsafe { core::ptr::write_volatile(ALIASES_LEN.0.get(), new_len as u32) };
    0
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn unalias_cmd(arg: &[u8]) -> u32 {
    let (first, rest) = split_cmd(arg);
    if first.is_empty() {
        putstr("usage: unalias <name...> | -a\n");
        return 2;
    }
    if is_help_opt_bytes(first) && rest.is_empty() {
        putstr(
            "unalias - Remove registered command aliases\n\n\
Usage: unalias <name...> | -a\n\
  <name...>   Remove one or more aliases by name\n\
  -a          Clear all registered aliases\n",
        );
        return 0;
    }
    if first == b"-a" && rest.is_empty() {
        let aliases = unsafe { &mut *ALIASES.0.get() };
        aliases[..4].fill(0);
        unsafe { core::ptr::write_volatile(ALIASES_LEN.0.get(), 0) };
        return 0;
    }
    let mut status = 0u32;
    let mut cur = arg;
    while !cur.is_empty() {
        let (name, next) = split_cmd(cur);
        cur = next;
        if name.is_empty() {
            break;
        }
        let alen = alias_len();
        let aliases = unsafe { &mut *ALIASES.0.get() };
        if alen >= 4 && env_get(&aliases[..alen], name).is_some() {
            if let Some(new_len) = env_unset(aliases, alen, name) {
                unsafe { core::ptr::write_volatile(ALIASES_LEN.0.get(), new_len as u32) };
            }
        } else {
            putstr("unalias: ");
            put_bytes(name);
            putstr(": not found\n");
            status = 1;
        }
    }
    status
}

#[cfg(target_arch = "riscv64")]
fn cmd_may_mutate_base_env(cmd: &[u8]) -> bool {
    let base = cmd.strip_prefix(b"/bin/").unwrap_or(cmd);
    matches!(
        base,
        b"env" | b"rollback" | b"lore" | b"snapshot" | b"run" | b"shell"
    )
}

#[cfg(target_arch = "riscv64")]
fn rebuild_effective_env() -> bool {
    unsafe {
        let blen = (core::ptr::read_volatile(BASE_ENV_LEN.0.get()) as usize).min(ENV_MAX);
        let slen = (core::ptr::read_volatile(OVERLAY_SET_LEN.0.get()) as usize).min(ENV_MAX);
        let tlen = (core::ptr::read_volatile(OVERLAY_TOMB_LEN.0.get()) as usize).min(ENV_MAX);
        let base = &(&*BASE_ENV.0.get())[..blen];
        let oset = &(&*OVERLAY_SET.0.get())[..slen];
        let tomb = &(&*OVERLAY_TOMB.0.get())[..tlen];
        if let Ok(elen) = merge_three_tier(base, oset, tomb, &mut *ENV.0.get()) {
            core::ptr::write_volatile(ENV_LEN.0.get(), elen as u32);
            true
        } else {
            false
        }
    }
}

#[cfg(target_arch = "riscv64")]
fn init_three_tier_env() {
    unsafe {
        let blen = default_base_packed(&mut *BASE_ENV.0.get()).unwrap_or(4);
        let slen = encode_canonical(&[], &mut *OVERLAY_SET.0.get()).unwrap_or(4);
        let tlen = encode_canonical(&[], &mut *OVERLAY_TOMB.0.get()).unwrap_or(4);
        core::ptr::write_volatile(BASE_ENV_LEN.0.get(), blen as u32);
        core::ptr::write_volatile(BASE_REV.0.get(), 0);
        core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), slen as u32);
        core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), tlen as u32);
    }
    let _ = rebuild_effective_env();
}

/// ADR-T1 + ADR-T6：嵌套子 Shell 启动时先同步 `/pkg/@env` 作为 `Workspace Base`，
/// 再将父进程通过只读启动页传入的环境快照与 `Base` 求差注入本子会话独立 `Session Overlay`，
/// 确保子会话完整继承父会话未提交的 `export`/`unset`，同时子会话内的修改绝不反向污染父会话。
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn inherit_parent_startup_env() {
    sync_workspace_base_env();
    let env_va = shared::startup::NATIVE_VA + shared::startup::ARGV_SIZE;
    let mut raw = [0u8; ENV_MAX];
    for (i, slot) in raw.iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((env_va + i) as *const u8) };
    }
    let cnt = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    let mut pos = 4usize;
    let mut seen = 0usize;
    while seen < cnt && pos < ENV_MAX {
        if raw[pos] == 0 {
            seen += 1;
        }
        pos += 1;
    }
    if seen != cnt || validate_canonical(&raw[..pos]).is_err() {
        return;
    }
    let parent_env = &raw[..pos];
    unsafe {
        let blen = (core::ptr::read_volatile(BASE_ENV_LEN.0.get()) as usize).min(ENV_MAX);
        let mut slen = encode_canonical(&[], &mut *OVERLAY_SET.0.get()).unwrap_or(4);
        let mut tlen = encode_canonical(&[], &mut *OVERLAY_TOMB.0.get()).unwrap_or(4);
        let base = &(&*BASE_ENV.0.get())[..blen];

        // 1. 父快照新增或覆盖的键值写入 OVERLAY_SET。
        let mut p_off = 4usize;
        for _ in 0..cnt {
            let start = p_off;
            while p_off < parent_env.len() && parent_env[p_off] != 0 {
                p_off += 1;
            }
            let entry = &parent_env[start..p_off];
            p_off += 1;
            if let Some(eq) = entry.iter().position(|&b| b == b'=') {
                let k = &entry[..eq];
                let v = &entry[eq + 1..];
                if env_get(base, k) != Some(v) {
                    if let Ok(ns) = canonical_set(&mut *OVERLAY_SET.0.get(), slen, k, v) {
                        slen = ns;
                    }
                }
            }
        }

        // 2. Base 存在但已被父会话 unset 遮蔽的键写入 OVERLAY_TOMB。
        if blen >= 4 {
            let b_cnt = u32::from_le_bytes([base[0], base[1], base[2], base[3]]) as usize;
            let mut b_off = 4usize;
            for _ in 0..b_cnt {
                let start = b_off;
                while b_off < base.len() && base[b_off] != 0 {
                    b_off += 1;
                }
                let entry = &base[start..b_off];
                b_off += 1;
                if let Some(eq) = entry.iter().position(|&b| b == b'=') {
                    let k = &entry[..eq];
                    if env_get(parent_env, k).is_none() {
                        if let Ok(nt) = canonical_set(&mut *OVERLAY_TOMB.0.get(), tlen, k, b"") {
                            tlen = nt;
                        }
                    }
                }
            }
        }

        core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), slen as u32);
        core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), tlen as u32);
    }
    let _ = rebuild_effective_env();
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn sync_workspace_base_env() {
    let (err, plen, rev) = vfs_request(CMD_WS_ENV_LOAD, b"/", DATA_OFF, 0, 0);
    if err != 0 {
        return;
    }
    let n = (plen as usize).min(ENV_MAX);
    if n < 4 {
        return;
    }
    let mut tmp = [0u8; ENV_MAX];
    for (i, slot) in tmp[..n].iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((DATA_VA + i) as *const u8) };
    }
    if validate_canonical(&tmp[..n]).is_err() {
        return;
    }
    unsafe {
        (&mut *BASE_ENV.0.get())[..n].copy_from_slice(&tmp[..n]);
        core::ptr::write_volatile(BASE_ENV_LEN.0.get(), n as u32);
        core::ptr::write_volatile(BASE_REV.0.get(), rev as u32);
        let slen = (core::ptr::read_volatile(OVERLAY_SET_LEN.0.get()) as usize).min(ENV_MAX);
        let tlen = (core::ptr::read_volatile(OVERLAY_TOMB_LEN.0.get()) as usize).min(ENV_MAX);
        let (new_slen, new_tlen) = prune_overlay_against_base(
            &(&*BASE_ENV.0.get())[..n],
            &mut *OVERLAY_SET.0.get(),
            slen,
            &mut *OVERLAY_TOMB.0.get(),
            tlen,
        );
        core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), new_slen as u32);
        core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), new_tlen as u32);
    }
    let _ = rebuild_effective_env();
}

#[cfg(target_arch = "riscv64")]
fn export_cmd(arg: &[u8]) -> u32 {
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b'=' && arg[i] != b' ' {
        i += 1;
    }
    if i == 0 {
        return printenv_cmd(b"");
    }
    let key = &arg[..i];
    if is_help_opt_bytes(key) && arg[i..].trim_ascii().is_empty() {
        putstr(
            "export - Set variable in Shell Session Overlay (ADR-T1 Layer 2)\n\n\
Usage: export [KEY=VAL]\n\
  (none)     Print effective environment variables\n\
  KEY=VAL    Override or add KEY in current session (use 'env commit' to persist)\n",
        );
        return 0;
    }
    let raw_val = if i < arg.len() && (arg[i] == b'=' || arg[i] == b' ') {
        let mut j = i + 1;
        while j < arg.len() && arg[j] == b' ' {
            j += 1;
        }
        &arg[j..]
    } else {
        b""
    };
    let mut val_buf = [0u8; LINE_CAP];
    let val = match unquote_single(raw_val, &mut val_buf) {
        Some(n) => &val_buf[..n],
        None => raw_val,
    };
    unsafe {
        let blen = (core::ptr::read_volatile(BASE_ENV_LEN.0.get()) as usize).min(ENV_MAX);
        let slen = (core::ptr::read_volatile(OVERLAY_SET_LEN.0.get()) as usize).min(ENV_MAX);
        let tlen = (core::ptr::read_volatile(OVERLAY_TOMB_LEN.0.get()) as usize).min(ENV_MAX);
        let Ok((new_tlen, _)) = canonical_unset(&mut *OVERLAY_TOMB.0.get(), tlen, key) else {
            putstr("export: invalid variable name\n");
            return 1;
        };
        let new_slen = if env_get(&(&*BASE_ENV.0.get())[..blen], key) == Some(val) {
            let Ok((ns, _)) = canonical_unset(&mut *OVERLAY_SET.0.get(), slen, key) else {
                putstr("export: invalid variable name\n");
                return 1;
            };
            ns
        } else {
            let Ok(ns) = canonical_set(&mut *OVERLAY_SET.0.get(), slen, key, val) else {
                putstr("shell: environment full\n");
                return 1;
            };
            ns
        };
        core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), new_tlen as u32);
        core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), new_slen as u32);
        if !rebuild_effective_env() {
            core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), tlen as u32);
            core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), slen as u32);
            let _ = rebuild_effective_env();
            putstr("shell: environment full\n");
            return 1;
        }
    }
    0
}

#[cfg(target_arch = "riscv64")]
fn unset_cmd(arg: &[u8]) -> u32 {
    let (first, rest) = split_cmd(arg);
    if first.is_empty() {
        return 1;
    }
    if is_help_opt_bytes(first) && rest.is_empty() {
        putstr(
            "unset - Mask or clear variables in Shell Session Overlay (ADR-T1 Layer 2)\n\n\
Usage: unset <KEY> | unset -o <KEY> | unset --reset\n\
  <KEY>      Unset KEY in session (adds tombstone if KEY exists in Base)\n\
  -o <KEY>   Drop session override/tombstone for KEY, restoring Base\n\
  --reset    Clear entire Session Overlay back to committed Workspace Base\n",
        );
        return 0;
    }
    if first == b"--reset" && rest.is_empty() {
        unsafe {
            let slen = encode_canonical(&[], &mut *OVERLAY_SET.0.get()).unwrap_or(4);
            let tlen = encode_canonical(&[], &mut *OVERLAY_TOMB.0.get()).unwrap_or(4);
            core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), slen as u32);
            core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), tlen as u32);
        }
        let _ = rebuild_effective_env();
        return 0;
    }
    let (overlay_only, key_tok) = if first == b"-o" {
        let (k, tail) = split_cmd(rest);
        if k.is_empty() || !tail.is_empty() {
            putstr("usage: unset [-o] <KEY> | unset --reset\n");
            return 2;
        }
        (true, k)
    } else {
        (false, first)
    };
    unsafe {
        let blen = (core::ptr::read_volatile(BASE_ENV_LEN.0.get()) as usize).min(ENV_MAX);
        let slen = (core::ptr::read_volatile(OVERLAY_SET_LEN.0.get()) as usize).min(ENV_MAX);
        let tlen = (core::ptr::read_volatile(OVERLAY_TOMB_LEN.0.get()) as usize).min(ENV_MAX);
        let Ok((new_slen, _)) = canonical_unset(&mut *OVERLAY_SET.0.get(), slen, key_tok) else {
            return 1;
        };
        let new_tlen = if !overlay_only && env_get(&(&*BASE_ENV.0.get())[..blen], key_tok).is_some()
        {
            let Ok(nt) = canonical_set(&mut *OVERLAY_TOMB.0.get(), tlen, key_tok, b"") else {
                return 1;
            };
            nt
        } else {
            let Ok((nt, _)) = canonical_unset(&mut *OVERLAY_TOMB.0.get(), tlen, key_tok) else {
                return 1;
            };
            nt
        };
        core::ptr::write_volatile(OVERLAY_SET_LEN.0.get(), new_slen as u32);
        core::ptr::write_volatile(OVERLAY_TOMB_LEN.0.get(), new_tlen as u32);
    }
    if rebuild_effective_env() {
        0
    } else {
        1
    }
}

#[cfg(target_arch = "riscv64")]
fn printenv_cmd(arg: &[u8]) -> u32 {
    let plen = unsafe { core::ptr::read_volatile(ENV_LEN.0.get()) as usize };
    let packed = unsafe { &*ENV.0.get() };
    if arg.is_empty() {
        if plen < 4 {
            return 1;
        }
        let cnt = u32::from_le_bytes([packed[0], packed[1], packed[2], packed[3]]) as usize;
        let mut i = 4usize;
        for _ in 0..cnt {
            let start = i;
            while i < plen && packed[i] != 0 {
                i += 1;
            }
            sos_app::write(&packed[start..i]);
            sos_app::write(b"\n");
            if i < plen {
                i += 1;
            }
        }
        return 0;
    }
    let mut i = 0usize;
    while i < arg.len() && arg[i] != b' ' {
        i += 1;
    }
    if let Some(v) = env_get(&packed[..plen], &arg[..i]) {
        sos_app::write(v);
        sos_app::write(b"\n");
        0
    } else {
        1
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

/// 彩色工作区提示符（自定义名称优先，否则默认 `ws<id>`）：
/// - `last_status == 0`: `\x1b[36m[<name>]\x1b[0m \x1b[1;34m<cwd>\x1b[0m \x1b[32m>\x1b[0m `
/// - `last_status != 0`: `\x1b[36m[<name>]\x1b[0m \x1b[1;34m<cwd>\x1b[0m \x1b[31m[<status>] >\x1b[0m `
#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn print_prompt() {
    let id = unsafe { core::ptr::read_volatile(WS_ID.0.get()) as usize };
    let status = read_last_status();
    let mut name_buf = [0u8; 16];
    let nlen = syscall::ws_get_name(id, &mut name_buf);
    putstr("\x1b[36m[");
    if nlen > 0 {
        put_bytes(&name_buf[..nlen]);
    } else {
        putstr("ws");
        putdec(id);
    }
    putstr("]\x1b[0m \x1b[1;34m");
    let n = (unsafe { core::ptr::read_volatile(CWD_LEN.0.get()) } as usize).min(SHELL_PATH_MAX);
    for i in 0..n {
        syscall::putchar(unsafe { core::ptr::read_volatile((CWD.0.get() as *const u8).add(i)) });
    }
    if status == 0 {
        putstr("\x1b[0m \x1b[32m>\x1b[0m ");
    } else {
        putstr("\x1b[0m \x1b[31m[");
        putdec(status as usize);
        putstr("] >\x1b[0m ");
    }
}

/// host 构建桩：仅使 bin 目标可链接（cargo test -p apps 的 bin harness）。
#[cfg(not(target_arch = "riscv64"))]
fn main() {}
