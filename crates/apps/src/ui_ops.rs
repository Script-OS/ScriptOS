//! `/bin/ui` —— 4KiB W^X PIE Workspace 与 S3 进程遥测实时监控面板（Phase 2.4b A5）。
//!
//! 帧缓冲 `CURR_FB` / `PREV_FB`（各 7,680 字节）均置于 `.bss` 静态单元（`FrameBuffer::zeroed()`），
//! 不占用 8KiB 初始弹性用户栈，也不膨胀磁盘 ELF `.data`。
//!
//! 支持三种模式：
//! - `ui snapshot`（或 `ui --plain`）：将 80×24 纯文本帧输出到标准输出（可管道给 `wc -l` / `grep`）；
//! - `ui render`（或 `ui --ansi` / 裸 `ui`）：输出完整 ANSI/VT100 彩色帧到控制台；
//! - `ui watch [N]`：首帧全量渲染，后续帧经 `diff_render` 仅刷新脏格区间（支持按 `q` 退出或指定帧数）。

use crate::client;
use crate::cmd::{is_help_flag, parse_ui_mode, UiMode, UI_HELP};
use core::cell::UnsafeCell;
use shared::{
    Error, Message, WS_OP_CHAN_METRICS, WS_OP_LIST, WS_OP_STATUS, WS_STATE_DEAD, WS_STATE_DONE,
    WS_STATE_FROZEN, WS_STATE_RUNNING, WS_STATUS_FLAG_DAEMON,
};
use sos_services::ansi_fb::{Color, FrameBuffer, Rect, DEFAULT_COLS, DEFAULT_ROWS};
use sos_services::bin_protocol::BIN_APPS;
use sos_services::cap_protocol::CMD_SYSTEM_POLICY;
use sos_services::console::{putdec, putstr};
use sos_services::pm_protocol::{decode_proc_stats_reply, ProcStats, CMD_PROC_STATS, PM_PID};
use sos_services::shell_protocol::CMD_PS;
use sos_services::syscall;

/// 交互 watch 模式刷新间隔（200 ms @ 10 MHz CLINT）。
const WATCH_INTERVAL_TICKS: u64 = 2_000_000;

struct FbCell(UnsafeCell<FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>>);
unsafe impl Sync for FbCell {}

static CURR_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));
static PREV_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));

fn arg_str(index: usize) -> Option<&'static str> {
    core::str::from_utf8(sos_app::arg(index)?).ok()
}

fn emit_console(bytes: &[u8]) {
    for &b in bytes {
        syscall::putchar(b);
    }
}

/// 轻量无堆格式化缓冲（用于拼装面板行，避免拉入 `core::fmt` 膨胀体积）。
struct LineBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> LineBuf<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    fn push_bytes(&mut self, s: &[u8]) {
        let avail = N.saturating_sub(self.len);
        let n = s.len().min(avail);
        self.buf[self.len..self.len + n].copy_from_slice(&s[..n]);
        self.len += n;
    }

    fn push_str(&mut self, s: &str) {
        self.push_bytes(s.as_bytes());
    }

    fn push_dec(&mut self, mut v: u64) {
        let mut tmp = [0u8; 20];
        let mut i = tmp.len();
        loop {
            i -= 1;
            tmp[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.push_bytes(&tmp[i..]);
    }

    fn push_hex32(&mut self, v: u32) {
        self.push_bytes(b"0x");
        for shift in (0..32).step_by(4).rev() {
            let nib = ((v >> shift) & 0xF) as u8;
            let ch = if nib < 10 {
                b'0' + nib
            } else {
                b'a' + nib - 10
            };
            self.push_bytes(&[ch]);
        }
    }
}

fn query_ps_summary() -> (usize, usize, u32, usize, u32) {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        return (0, 0, 0, 0, 0);
    }
    let reply = client::wait_reply(PM_PID, CMD_PS);
    if client::vu32(&reply, 4) != 0 {
        return (0, 0, 0, 0, 0);
    }
    let count = client::vu64(&reply, 8) as usize;
    let e_pid = client::vu32(&reply, 16) as usize;
    let e_tag = client::vu32(&reply, 20);
    let j_pid = client::vu32(&reply, 24) as usize;
    let j_tag = client::vu32(&reply, 28);
    (count, e_pid, e_tag, j_pid, j_tag)
}

fn query_system_policy() -> Option<(u32, u32, bool)> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_POLICY;
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(PM_PID, CMD_SYSTEM_POLICY);
    if client::vu32(&reply, 4) != 0 {
        return None;
    }
    Some((
        client::vu32(&reply, 8),
        client::vu32(&reply, 12),
        client::vu32(&reply, 16) != 0,
    ))
}

fn query_proc_stats(pid: usize) -> Option<ProcStats> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PROC_STATS;
    msg.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(PM_PID, CMD_PROC_STATS);
    decode_proc_stats_reply(&reply.payload).ok()
}

fn tag_name(tag: u32) -> &'static str {
    for app in BIN_APPS {
        if app.tag == tag {
            return app.name;
        }
    }
    "app"
}

fn proc_name(pid: usize, e_pid: usize, e_tag: u32, j_pid: usize, j_tag: u32) -> &'static str {
    match pid {
        1 => "service-pm",
        2 => "service-mm",
        3 => "service-ipc-reg",
        4 => "service-store",
        5 => "service-blk",
        6 => "service-vfs",
        7 => "service-assembler",
        8 => "shell",
        p if p == e_pid && e_pid != 0 => tag_name(e_tag),
        p if p == j_pid && j_pid != 0 => tag_name(j_tag),
        _ => "app",
    }
}

#[derive(Clone, Copy)]
struct WsRow {
    id: usize,
    state: u32,
    daemon: bool,
    region: u32,
    hart: usize,
    slices: usize,
}

fn compose_dashboard(fb: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>) {
    fb.clear(Color::Default, Color::Default);

    // 采集实时系统状态。
    let my_ws = syscall::my_ws_id();
    let ticks = syscall::time();
    let (proc_count, e_pid, e_tag, j_pid, j_tag) = query_ps_summary();
    let policy = query_system_policy();

    // 1. 顶部总览面板（行 0..3）
    fb.draw_box(
        Rect {
            x: 0,
            y: 0,
            w: DEFAULT_COLS,
            h: 3,
        },
        b"ScriptOS Workspace & Telemetry Monitor",
        Color::Cyan,
        Color::Default,
    );
    let mut hdr = LineBuf::<76>::new();
    hdr.push_str("ws");
    hdr.push_dec(my_ws as u64);
    hdr.push_str(" | ticks=");
    hdr.push_dec(ticks);
    hdr.push_str(" | procs=");
    hdr.push_dec(proc_count as u64);
    if let Some((max_ttl, _user_caps, exp)) = policy {
        hdr.push_str(" | max_safe_ttl=");
        hdr.push_dec(max_ttl as u64);
        hdr.push_str("ms | exp=");
        hdr.push_str(if exp { "on" } else { "off" });
    }
    fb.draw_text(2, 1, 76, hdr.as_bytes(), Color::White, Color::Default, true);

    // 2. Workspaces 面板（行 3..10）
    fb.draw_box(
        Rect {
            x: 0,
            y: 3,
            w: DEFAULT_COLS,
            h: 7,
        },
        b"Workspaces (HS/VS)",
        Color::Yellow,
        Color::Default,
    );
    fb.draw_text(
        2,
        4,
        76,
        b"WS   STATE  HART  SLICES    REGION      ACTIVITY",
        Color::Yellow,
        Color::Default,
        true,
    );

    let mut ws_rows = [WsRow {
        id: 0,
        state: 0,
        daemon: false,
        region: 0,
        hart: 0,
        slices: 0,
    }; 4];
    let mut ws_n = 0usize;
    let mut max_slices = 1usize;

    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = (ldata >> 8) & 0xFF;
        for id in 0..8usize {
            if bitmap & (1 << id) == 0 || ws_n >= ws_rows.len() {
                continue;
            }
            let (serr, sdata) = syscall::workspace(WS_OP_STATUS as usize, id, 0);
            if serr != Error::Success {
                continue;
            }
            let state = (sdata & 0x0F) as u32;
            let daemon = (sdata & WS_STATUS_FLAG_DAEMON) != 0;
            let region = (sdata >> 8) as u32;
            let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
            let (slices, hart) = if merr == Error::Success {
                (((m2 >> 32) & 0xFFFF), ((m2 >> 48) & 0xFF))
            } else {
                (0, 0)
            };
            if slices > max_slices {
                max_slices = slices;
            }
            ws_rows[ws_n] = WsRow {
                id,
                state,
                daemon,
                region,
                hart,
                slices,
            };
            ws_n += 1;
        }
    }

    for (idx, w) in ws_rows[..ws_n].iter().enumerate() {
        let y = 5 + idx;
        let (state_str, color) = match w.state {
            WS_STATE_RUNNING if w.daemon => ("DMN", Color::Cyan),
            WS_STATE_RUNNING => ("RUN", Color::Green),
            WS_STATE_FROZEN => ("FRZ", Color::Yellow),
            WS_STATE_DEAD => ("DED", Color::Red),
            WS_STATE_DONE => ("DON", Color::Magenta),
            _ => ("UNK", Color::Default),
        };
        let is_self = w.id as u32 == my_ws;

        let mut id_s = LineBuf::<6>::new();
        id_s.push_str("ws");
        id_s.push_dec(w.id as u64);
        fb.draw_text(2, y, 4, id_s.as_bytes(), color, Color::Default, is_self);
        fb.draw_text(7, y, 5, state_str.as_bytes(), color, Color::Default, is_self);

        let mut hart_s = LineBuf::<6>::new();
        hart_s.push_str("h");
        hart_s.push_dec(w.hart as u64);
        fb.draw_text(14, y, 4, hart_s.as_bytes(), Color::White, Color::Default, false);

        let mut sl_s = LineBuf::<10>::new();
        sl_s.push_dec(w.slices as u64);
        fb.draw_text(20, y, 9, sl_s.as_bytes(), Color::White, Color::Default, false);

        let mut reg_s = LineBuf::<12>::new();
        reg_s.push_hex32(w.region);
        fb.draw_text(30, y, 10, reg_s.as_bytes(), Color::Default, Color::Default, false);

        fb.draw_bar(42, y, 22, w.slices, max_slices, color, Color::Default);
    }

    // 3. 进程 S3 遥测面板（行 10..23）
    fb.draw_box(
        Rect {
            x: 0,
            y: 10,
            w: DEFAULT_COLS,
            h: 13,
        },
        b"Processes (S3 Telemetry)",
        Color::Green,
        Color::Default,
    );
    fb.draw_text(
        2,
        11,
        76,
        b"PID NAME              SYS     IPC         PGS STK CAP(C/D) PAGES",
        Color::Green,
        Color::Default,
        true,
    );

    let mut row_idx = 0usize;
    for pid in 1..16usize {
        if row_idx >= 10 {
            break;
        }
        let Some(s) = query_proc_stats(pid) else {
            continue;
        };
        let y = 12 + row_idx;
        let name = proc_name(pid, e_pid, e_tag, j_pid, j_tag);

        let mut pid_s = LineBuf::<4>::new();
        if pid < 10 {
            pid_s.push_str(" ");
        }
        pid_s.push_dec(pid as u64);
        fb.draw_text(2, y, 3, pid_s.as_bytes(), Color::White, Color::Default, true);
        fb.draw_text(6, y, 17, name.as_bytes(), Color::White, Color::Default, false);

        let mut sys_s = LineBuf::<8>::new();
        sys_s.push_dec(s.syscalls as u64);
        fb.draw_text(24, y, 7, sys_s.as_bytes(), Color::Default, Color::Default, false);

        let mut ipc_s = LineBuf::<12>::new();
        ipc_s.push_dec(s.ipc_sent as u64);
        ipc_s.push_str("/");
        ipc_s.push_dec(s.ipc_recv as u64);
        fb.draw_text(32, y, 11, ipc_s.as_bytes(), Color::Default, Color::Default, false);

        let mut pgs_s = LineBuf::<4>::new();
        pgs_s.push_dec(s.mapped_pages as u64);
        fb.draw_text(44, y, 3, pgs_s.as_bytes(), Color::Cyan, Color::Default, false);

        let mut stk_s = LineBuf::<4>::new();
        stk_s.push_dec(s.stack_grows as u64);
        fb.draw_text(48, y, 3, stk_s.as_bytes(), Color::Default, Color::Default, false);

        let mut cap_s = LineBuf::<8>::new();
        cap_s.push_dec(s.cap_checks as u64);
        cap_s.push_str("/");
        cap_s.push_dec(s.cap_denials as u64);
        let cap_color = if s.cap_denials > 0 {
            Color::Red
        } else {
            Color::Default
        };
        fb.draw_text(52, y, 8, cap_s.as_bytes(), cap_color, Color::Default, false);

        fb.draw_bar(
            61,
            y,
            17,
            s.mapped_pages as usize,
            32,
            Color::Cyan,
            Color::Default,
        );
        row_idx += 1;
    }

    // 4. 底栏提示（行 23）
    fb.draw_text(
        1,
        23,
        78,
        b"keys: [q] quit  modes: ui snapshot | ui render | ui watch [N]",
        Color::Cyan,
        Color::Default,
        false,
    );
}

fn quit_key_pressed() -> bool {
    let (err, ch) = syscall::getchar();
    err == Error::Success && matches!(ch, b'q' | b'Q' | 0x03)
}

fn run_watch(
    curr: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    prev: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    max_frames: Option<usize>,
) -> u32 {
    compose_dashboard(curr);
    let _first_bytes = curr.render_ansi(&mut emit_console);
    prev.copy_from(curr);

    let mut rendered = 1usize;
    let mut total_dirty = 0usize;
    let mut total_diff_bytes = 0usize;

    loop {
        if let Some(limit) = max_frames {
            if rendered >= limit {
                break;
            }
            let mut quit = false;
            for _ in 0..4 {
                if quit_key_pressed() {
                    quit = true;
                    break;
                }
                syscall::yield_wait(100_000);
            }
            if quit {
                break;
            }
        } else {
            let deadline = syscall::time().saturating_add(WATCH_INTERVAL_TICKS);
            let mut quit = false;
            while syscall::time() < deadline {
                if quit_key_pressed() {
                    quit = true;
                    break;
                }
                syscall::yield_wait(100_000);
            }
            if quit {
                break;
            }
        }

        compose_dashboard(curr);
        let (dirty, bytes) = curr.diff_render(prev, &mut emit_console);
        total_dirty += dirty;
        total_diff_bytes += bytes;
        prev.copy_from(curr);
        rendered += 1;
    }

    // 将光标移出 24 行画布区域后打印结构化总结。
    putstr("\x1b[25;1H\x1b[0m\nui watch -> ok (");
    putdec(rendered);
    putstr(" frames, ");
    putdec(total_dirty);
    putstr(" dirty cells, ");
    putdec(total_diff_bytes);
    putstr(" diff bytes)\n");
    0
}

pub fn ui() -> u32 {
    let a0 = arg_str(0);
    let a1 = arg_str(1);
    let extra = arg_str(2);
    if let Some(sub) = a0 {
        if is_help_flag(sub) {
            putstr(UI_HELP);
            return 0;
        }
    }
    let mode = match extra {
        Some(_) => None,
        None => parse_ui_mode(a0, a1),
    };
    let Some(mode) = mode else {
        putstr(UI_HELP);
        return 1;
    };

    // SAFETY: `/bin/ui` 为单线程独立进程，独占 `.bss` 中的两个静态帧缓冲。
    let curr = unsafe { &mut *CURR_FB.0.get() };
    let prev = unsafe { &mut *PREV_FB.0.get() };

    match mode {
        UiMode::Snapshot => {
            compose_dashboard(curr);
            let bytes = curr.render_plain(&mut |chunk| sos_app::write(chunk));
            putstr("ui snapshot -> ok (80x24, ");
            putdec(bytes);
            putstr(" bytes)\n");
            0
        }
        UiMode::Render => {
            compose_dashboard(curr);
            let bytes = curr.render_ansi(&mut emit_console);
            putstr("ui render -> ok (80x24, ");
            putdec(bytes);
            putstr(" bytes)\n");
            0
        }
        UiMode::Watch(frames) => run_watch(curr, prev, frames),
    }
}
