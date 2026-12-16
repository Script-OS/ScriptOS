//! `/bin/top` —— Linux 风格 4KiB W^X PIE 实时系统与 Workspace 监控器。
//!
//! 帧缓冲 `CURR_FB` / `PREV_FB`（各 7,680 字节）、进程采样表 `PROC_ROWS` 与上一帧快照
//! `PREV_SNAP` 全部驻留 `.bss` 静态单元（零初始化），不占用 8 KiB 初始弹性用户栈，也不膨胀
//! 磁盘 ELF `.data`。
//!
//! 支持模式：
//! - 裸 `top`：立即进入全屏备用屏幕（`\x1b[?1049h\x1b[?25l`）实时自动刷新模式（默认 1000 ms），
//!   首帧全屏无滚屏定位渲染，后续帧经 `diff_render` 仅刷新脏格区间，退出时恢复主屏与光标；
//! - `top -b` / `--batch`：纯文本 80×24 帧输出至 `sos_app::write`（默认 1 帧，可管道至 `wc -l`/`grep`）；
//! - `top -n <count>`：渲染 `<count>` 帧（`>= 1`）后干净退出；
//! - `top -d <ms>`：设置刷新间隔（钳制于 `100..=10000` 毫秒）。

use crate::client;
use crate::cmd::{
    decode_top_key, format_uptime_hms, move_ws_selection, parse_top_args, sort_top_procs,
    TopArgErr, TopCmd, TopKey, TopOpts, TopProcKey, TopSort, ARGC_MAX, TOP_HELP,
};
use crate::line_edit::Esc;
use core::cell::UnsafeCell;
use shared::{
    Error, Message, WS_OP_CHAN_METRICS, WS_OP_FREEZE, WS_OP_LIST, WS_OP_SCHED_INFO, WS_OP_STATUS,
    WS_OP_THAW, WS_STATE_DEAD, WS_STATE_DONE, WS_STATE_FROZEN, WS_STATE_RUNNING,
    WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND, WS_STATUS_FLAG_INTERACTIVE,
};
use sos_services::ansi_fb::{Color, FrameBuffer, Rect, DEFAULT_COLS, DEFAULT_ROWS};
use sos_services::bin_protocol::BIN_APPS;
use sos_services::cap_protocol::CMD_SYSTEM_POLICY;
use sos_services::console::putstr;
use sos_services::pm_protocol::{
    decode_proc_maps_reply, decode_proc_stats_reply, ProcStats, CMD_PROC_MAPS, CMD_PROC_STATS,
    CMD_WS_OP, PM_PID,
};
use sos_services::shell_protocol::CMD_PS;
use sos_services::syscall;

/// 10 MHz CLINT 单调时钟：每毫秒 10,000 ticks。
const TICKS_PER_MS: u64 = 10_000;
/// 交互等待轮询步长（10 ms @ 10 MHz；交由内核 `wfi` 休眠，保证低空闲 CPU 与瞬时按键响应）。
const POLL_STEP_TICKS: u64 = 100_000;
/// 进程采样表最大槽位数（PID 1..MAX_PROCS）。
const MAX_PROC_SAMPLES: usize = shared::MAX_PROCS - 1;
/// Workspace 最大槽位数（ws 0..8）。
const MAX_WS_SAMPLES: usize = 8;
/// Workspaces 面板可见行数（rows 5..=8）。
const WS_VISIBLE_ROWS: usize = 4;

const ALT_SCREEN_ENTER: &str = "\x1b[?1049h\x1b[?25l";
const ALT_SCREEN_EXIT: &str = "\x1b[?25h\x1b[?1049l\x1b[0m";

struct FbCell(UnsafeCell<FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>>);
unsafe impl Sync for FbCell {}

static CURR_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));
static PREV_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));

#[derive(Clone, Copy)]
struct ProcRow {
    pid: usize,
    stats: ProcStats,
    delta_sys: u32,
}

const EMPTY_PROC_ROW: ProcRow = ProcRow {
    pid: 0,
    stats: ProcStats {
        syscalls: 0,
        ipc_sent: 0,
        ipc_recv: 0,
        ipc_bytes: 0,
        page_faults: 0,
        stack_grows: 0,
        cap_checks: 0,
        cap_denials: 0,
        mapped_pages: 0,
        state: 0,
        weight: 0,
    },
    delta_sys: 0,
};

struct ProcRowsCell(UnsafeCell<[ProcRow; MAX_PROC_SAMPLES]>);
unsafe impl Sync for ProcRowsCell {}

static PROC_ROWS: ProcRowsCell =
    ProcRowsCell(UnsafeCell::new([EMPTY_PROC_ROW; MAX_PROC_SAMPLES]));

#[derive(Clone, Copy)]
struct PrevSnapshot {
    initialized: bool,
    prev_ticks: u64,
    prev_ws_slices: [u64; MAX_WS_SAMPLES],
    prev_ws_seen: [bool; MAX_WS_SAMPLES],
    prev_proc_sys: [u32; shared::MAX_PROCS],
    prev_proc_ipc: [u32; shared::MAX_PROCS],
    prev_proc_seen: [bool; shared::MAX_PROCS],
}

impl PrevSnapshot {
    const ZEROED: Self = Self {
        initialized: false,
        prev_ticks: 0,
        prev_ws_slices: [0; MAX_WS_SAMPLES],
        prev_ws_seen: [false; MAX_WS_SAMPLES],
        prev_proc_sys: [0; shared::MAX_PROCS],
        prev_proc_ipc: [0; shared::MAX_PROCS],
        prev_proc_seen: [false; shared::MAX_PROCS],
    };
}

struct PrevSnapCell(UnsafeCell<PrevSnapshot>);
unsafe impl Sync for PrevSnapCell {}

static PREV_SNAP: PrevSnapCell = PrevSnapCell(UnsafeCell::new(PrevSnapshot::ZEROED));

fn emit_console(bytes: &[u8]) {
    for &b in bytes {
        syscall::putchar(b);
    }
}

/// 轻量无堆格式化缓冲（拼装面板文本行，避免引入 `core::fmt` 膨胀 PIE 体积）。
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

    fn clear(&mut self) {
        self.len = 0;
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

    fn push_compact(&mut self, v: u64) {
        if v >= 1_000_000 {
            self.push_dec(v / 1_000_000);
            self.push_str("M");
        } else if v >= 10_000 {
            self.push_dec(v / 1_000);
            self.push_str("k");
        } else {
            self.push_dec(v);
        }
    }

    fn push_interval_ms(&mut self, ms: u32) {
        let secs = ms / 1000;
        let rem = ms % 1000;
        self.push_dec(secs as u64);
        self.push_str(".");
        if rem % 100 == 0 {
            self.push_dec((rem / 100) as u64);
        } else if rem % 10 == 0 {
            let c = rem / 10;
            if c < 10 {
                self.push_str("0");
            }
            self.push_dec(c as u64);
        } else {
            if rem < 100 {
                self.push_str("0");
            }
            if rem < 10 {
                self.push_str("0");
            }
            self.push_dec(rem as u64);
        }
        self.push_str("s");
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

fn query_proc_tag(pid: usize) -> Option<u32> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PROC_MAPS;
    msg.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(PM_PID, CMD_PROC_MAPS);
    decode_proc_maps_reply(&reply.payload).ok().map(|m| m.tag)
}

fn tag_name(tag: u32) -> &'static str {
    for app in BIN_APPS {
        if app.tag == tag {
            return app.name;
        }
    }
    if tag == 0x7761_736D {
        "service-exec"
    } else {
        "app"
    }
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
        8 => "service-net",
        9 => "shell",
        p if p == e_pid && e_pid != 0 => tag_name(e_tag),
        p if p == j_pid && j_pid != 0 => tag_name(j_tag),
        p => query_proc_tag(p).map_or("app", tag_name),
    }
}

#[derive(Clone, Copy)]
struct WsRow {
    id: usize,
    name: [u8; 16],
    name_len: usize,
    state: u32,
    daemon: bool,
    interactive: bool,
    foreground: bool,
    eff_weight: u32,
    hart: Option<usize>,
    slices: u64,
    delta_slices: u64,
}

const EMPTY_WS_ROW: WsRow = WsRow {
    id: 0,
    name: [0; 16],
    name_len: 0,
    state: 0,
    daemon: false,
    interactive: false,
    foreground: false,
    eff_weight: 0,
    hart: None,
    slices: 0,
    delta_slices: 0,
};

struct TopState {
    sort: TopSort,
    selected_ws: usize,
    show_cursor: bool,
    show_help: bool,
    interval_ms: u32,
    ws_rows: [WsRow; MAX_WS_SAMPLES],
    ws_n: usize,
    my_ws: u32,
    status: LineBuf<44>,
    status_ttl: usize,
}

impl TopState {
    const fn new(show_cursor: bool, interval_ms: u32) -> Self {
        Self {
            sort: TopSort::Pid,
            selected_ws: 0,
            show_cursor,
            show_help: false,
            interval_ms,
            ws_rows: [EMPTY_WS_ROW; MAX_WS_SAMPLES],
            ws_n: 0,
            my_ws: 0,
            status: LineBuf::new(),
            status_ttl: 0,
        }
    }

    fn set_status_str(&mut self, msg: &str) {
        self.status.clear();
        self.status.push_str(msg);
        self.status_ttl = 6;
    }
}

fn pm_ws_op(op: u32, arg1: usize, arg2: usize) -> (Error, usize) {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_WS_OP;
    msg.payload[4..8].copy_from_slice(&op.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&(arg1 as u64).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&(arg2 as u64).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return (serr, 0);
    }
    let reply = client::wait_reply(PM_PID, CMD_WS_OP);
    let rerr = syscall::err_of(client::vu32(&reply, 4) as usize);
    let data = client::vu64(&reply, 8) as usize;
    (rerr, data)
}

fn toggle_selected_ws_freeze(state: &mut TopState) {
    if state.ws_n == 0 || state.selected_ws >= state.ws_n {
        state.set_status_str("no workspace selected");
        return;
    }
    let w = state.ws_rows[state.selected_ws];
    if w.foreground || w.id as u32 == state.my_ws {
        state.status.clear();
        state.status.push_str("ws");
        state.status.push_dec(w.id as u64);
        state.status.push_str(" is foreground (cannot freeze)");
        state.status_ttl = 6;
        return;
    }
    let (op, action, done_verb) = match w.state {
        WS_STATE_RUNNING => (WS_OP_FREEZE, "freeze", "froze"),
        WS_STATE_FROZEN => (WS_OP_THAW, "thaw", "thawed"),
        _ => {
            state.status.clear();
            state.status.push_str("ws");
            state.status.push_dec(w.id as u64);
            state.status.push_str(" is not live");
            state.status_ttl = 6;
            return;
        }
    };
    let (err, _) = pm_ws_op(op, w.id, 0);
    state.status.clear();
    match err {
        Error::Success => {
            state.status.push_str(done_verb);
            state.status.push_str(" ws");
            state.status.push_dec(w.id as u64);
        }
        Error::CapDenied => {
            state.status.push_str(action);
            state.status.push_str(" ws");
            state.status.push_dec(w.id as u64);
            state.status.push_str(": CapDenied");
        }
        _ => {
            state.status.push_str(action);
            state.status.push_str(" ws");
            state.status.push_dec(w.id as u64);
            state.status.push_str(": failed");
        }
    }
    state.status_ttl = 6;
}

fn compose_dashboard(
    fb: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    state: &mut TopState,
    snap: &mut PrevSnapshot,
) {
    fb.clear(Color::Default, Color::Default);

    // 采集实时系统、工作区与进程遥测。
    let my_ws = syscall::my_ws_id();
    state.my_ws = my_ws;
    let ticks = sos_app::monotonic_ticks();
    let (proc_count, e_pid, e_tag, j_pid, j_tag) = query_ps_summary();
    let policy = query_system_policy();

    let mut ws_rows = [EMPTY_WS_ROW; MAX_WS_SAMPLES];
    let mut ws_n = 0usize;
    let mut max_slices = 1u64;
    let mut max_delta_slices = 0u64;
    let mut ws_seen_now = [false; MAX_WS_SAMPLES];

    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = (ldata >> 8) & 0xFF;
        for id in 0..MAX_WS_SAMPLES {
            if bitmap & (1 << id) == 0 || ws_n >= ws_rows.len() {
                continue;
            }
            let (serr, sdata) = syscall::workspace(WS_OP_STATUS as usize, id, 0);
            if serr != Error::Success {
                continue;
            }
            let ws_state = (sdata & 0x0F) as u32;
            let daemon = (sdata & WS_STATUS_FLAG_DAEMON) != 0;
            let interactive = (sdata & WS_STATUS_FLAG_INTERACTIVE) != 0;
            let foreground = (sdata & WS_STATUS_FLAG_FOREGROUND) != 0;
            let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
            let slices = if merr == Error::Success {
                ((m2 >> 32) & 0xFFFF) as u64
            } else {
                0
            };
            let (ierr, sinfo) = syscall::workspace(WS_OP_SCHED_INFO as usize, id, 0);
            let (eff_weight, hart) = if ierr == Error::Success {
                let eff = ((sinfo >> 16) & 0xffff) as u32;
                let raw_h = (sinfo >> 32) & 0xff;
                (eff, (raw_h < 0xff).then_some(raw_h))
            } else {
                (
                    if foreground {
                        400
                    } else if interactive {
                        100
                    } else {
                        50
                    },
                    None,
                )
            };
            let delta_slices = if snap.initialized && snap.prev_ws_seen[id] {
                if slices >= snap.prev_ws_slices[id] {
                    slices - snap.prev_ws_slices[id]
                } else {
                    slices
                }
            } else {
                0
            };
            if slices > max_slices {
                max_slices = slices;
            }
            if delta_slices > max_delta_slices {
                max_delta_slices = delta_slices;
            }
            ws_seen_now[id] = true;
            snap.prev_ws_slices[id] = slices;
            let mut name = [0u8; 16];
            let name_len = syscall::ws_get_name(id, &mut name);
            ws_rows[ws_n] = WsRow {
                id,
                name,
                name_len,
                state: ws_state,
                daemon,
                interactive,
                foreground,
                eff_weight,
                hart,
                slices,
                delta_slices,
            };
            ws_n += 1;
        }
    }
    snap.prev_ws_seen = ws_seen_now;
    state.ws_rows = ws_rows;
    state.ws_n = ws_n;
    state.selected_ws = move_ws_selection(state.selected_ws, ws_n, 0);

    // 1. 顶部总览面板（行 0..=2）
    fb.draw_box(
        Rect {
            x: 0,
            y: 0,
            w: DEFAULT_COLS,
            h: 3,
        },
        b"ScriptOS top - Live System & Workspace Monitor",
        Color::Cyan,
        Color::Default,
    );
    let mut hdr = LineBuf::<76>::new();
    let uptime = format_uptime_hms(ticks);
    let mut self_name = [0u8; 16];
    let self_name_len = syscall::ws_get_name(my_ws as usize, &mut self_name);
    hdr.push_str("up ");
    hdr.push_bytes(&uptime);
    hdr.push_str(" | ");
    if self_name_len > 0 {
        hdr.push_bytes(&self_name[..self_name_len.min(8)]);
    } else {
        hdr.push_str("ws");
        hdr.push_dec(my_ws as u64);
    }
    hdr.push_str(" (");
    hdr.push_dec(ws_n as u64);
    hdr.push_str(" ws) | ");
    hdr.push_dec(proc_count as u64);
    hdr.push_str(" procs | ");
    hdr.push_interval_ms(state.interval_ms);
    if let Some((max_ttl, _user_caps, exp)) = policy {
        hdr.push_str(" | ttl=");
        if max_ttl % 1000 == 0 {
            hdr.push_dec((max_ttl / 1000) as u64);
            hdr.push_str("s");
        } else {
            hdr.push_dec(max_ttl as u64);
            hdr.push_str("ms");
        }
        hdr.push_str(" exp=");
        hdr.push_str(if exp { "on" } else { "off" });
    }

    // 2. Workspaces 面板（行 3..=9）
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
        b"WS       TYPE  STATE WT    H  SLICES  +SLICE  ACTIVITY",
        Color::Yellow,
        Color::Default,
        true,
    );

    let win_start = if state.selected_ws >= WS_VISIBLE_ROWS {
        state.selected_ws + 1 - WS_VISIBLE_ROWS
    } else {
        0
    };
    let win_end = (win_start + WS_VISIBLE_ROWS).min(ws_n);
    for (row_offset, idx) in (win_start..win_end).enumerate() {
        let w = ws_rows[idx];
        let y = 5 + row_offset;
        let (state_str, color) = if w.foreground {
            ("FG", Color::Green)
        } else {
            match w.state {
                WS_STATE_RUNNING if w.daemon => ("DMN", Color::Cyan),
                WS_STATE_RUNNING => ("RUN", Color::Green),
                WS_STATE_FROZEN => ("FRZ", Color::Yellow),
                WS_STATE_DEAD => ("DED", Color::Red),
                WS_STATE_DONE => ("DON", Color::Magenta),
                _ => ("UNK", Color::Default),
            }
        };
        let is_self = w.foreground || w.id as u32 == my_ws;
        let is_sel = state.show_cursor && idx == state.selected_ws;
        if is_sel {
            fb.draw_text(1, y, 1, b">", Color::Yellow, Color::Default, true);
        }

        let mut id_s = LineBuf::<8>::new();
        if w.name_len > 0 {
            id_s.push_bytes(&w.name[..w.name_len.min(8)]);
        } else {
            id_s.push_str("ws");
            id_s.push_dec(w.id as u64);
        }
        fb.draw_text(2, y, 8, id_s.as_bytes(), color, Color::Default, is_self || is_sel);

        let kind_str = if w.interactive { "inter" } else { "comp" };
        fb.draw_text(11, y, 5, kind_str.as_bytes(), Color::Default, Color::Default, false);

        fb.draw_text(
            17,
            y,
            5,
            state_str.as_bytes(),
            color,
            Color::Default,
            is_self || is_sel,
        );

        let mut wt_s = LineBuf::<6>::new();
        wt_s.push_dec(w.eff_weight as u64);
        fb.draw_text(
            23,
            y,
            5,
            wt_s.as_bytes(),
            if w.foreground { Color::Cyan } else { Color::White },
            Color::Default,
            w.foreground,
        );

        let mut hart_s = LineBuf::<4>::new();
        match w.hart {
            Some(h) => {
                hart_s.push_str("h");
                hart_s.push_dec(h as u64);
            }
            None => hart_s.push_str("-"),
        }
        fb.draw_text(29, y, 2, hart_s.as_bytes(), Color::White, Color::Default, false);

        let mut sl_s = LineBuf::<8>::new();
        sl_s.push_dec(w.slices);
        fb.draw_text(32, y, 7, sl_s.as_bytes(), Color::White, Color::Default, false);

        let mut ds_s = LineBuf::<8>::new();
        ds_s.push_str("+");
        ds_s.push_dec(w.delta_slices);
        let ds_active = w.delta_slices > 0;
        fb.draw_text(
            40,
            y,
            7,
            ds_s.as_bytes(),
            if ds_active { Color::Green } else { Color::Default },
            Color::Default,
            ds_active,
        );

        let (bar_val, bar_max) = if snap.initialized && max_delta_slices > 0 {
            (w.delta_slices as usize, max_delta_slices as usize)
        } else {
            (w.slices as usize, max_slices as usize)
        };
        fb.draw_bar(48, y, 29, bar_val, bar_max, color, Color::Default);
    }

    // 3. 进程 S3 遥测面板（行 10..=22）
    fb.draw_box(
        Rect {
            x: 0,
            y: 10,
            w: DEFAULT_COLS,
            h: 13,
        },
        state.sort.panel_title(),
        Color::Green,
        Color::Default,
    );
    fb.draw_text(
        2,
        11,
        76,
        b"PID NAME              SYS    +SYS  IPC(T/R)  PAGES STK CAP(C/D) MEM",
        Color::Green,
        Color::Default,
        true,
    );

    // SAFETY: `/bin/top` 单线程顺序执行，独占 `.bss` 中 `PROC_ROWS`。
    let proc_rows = unsafe { &mut *PROC_ROWS.0.get() };
    let mut keys = [TopProcKey {
        pid: 0,
        syscalls: 0,
        ipc_total: 0,
        mapped_pages: 0,
    }; MAX_PROC_SAMPLES];
    let mut pn = 0usize;
    let mut total_threads = 0usize;
    let mut max_pages = 32usize;
    let mut proc_seen_now = [false; shared::MAX_PROCS];

    for pid in 1..shared::MAX_PROCS {
        if pn >= MAX_PROC_SAMPLES {
            break;
        }
        let Some(s) = query_proc_stats(pid) else {
            continue;
        };
        total_threads += ((s.state >> 8) as usize).max(1);
        let delta_sys = if snap.initialized && snap.prev_proc_seen[pid] {
            if s.syscalls >= snap.prev_proc_sys[pid] {
                s.syscalls - snap.prev_proc_sys[pid]
            } else {
                s.syscalls
            }
        } else {
            0
        };
        let ipc_total = (s.ipc_sent as u64) + (s.ipc_recv as u64);
        let ipc_u32 = s.ipc_sent.saturating_add(s.ipc_recv);
        proc_seen_now[pid] = true;
        snap.prev_proc_sys[pid] = s.syscalls;
        snap.prev_proc_ipc[pid] = ipc_u32;
        if (s.mapped_pages as usize) > max_pages {
            max_pages = s.mapped_pages as usize;
        }

        proc_rows[pn] = ProcRow {
            pid,
            stats: s,
            delta_sys,
        };
        keys[pn] = TopProcKey {
            pid,
            syscalls: s.syscalls,
            ipc_total,
            mapped_pages: s.mapped_pages,
        };
        pn += 1;
    }
    hdr.push_str(" | ");
    hdr.push_dec(total_threads.max(proc_count) as u64);
    hdr.push_str(" thr");
    fb.draw_text(2, 1, 76, hdr.as_bytes(), Color::White, Color::Default, true);
    snap.prev_proc_seen = proc_seen_now;
    snap.prev_ticks = ticks;
    snap.initialized = true;

    let mut order = [0usize; MAX_PROC_SAMPLES];
    let ordered_n = sort_top_procs(&keys[..pn], state.sort, &mut order);

    for (row_idx, &slot_idx) in order[..ordered_n.min(10)].iter().enumerate() {
        let row = proc_rows[slot_idx];
        let pid = row.pid;
        let s = row.stats;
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
        if s.syscalls >= 1_000_000 {
            sys_s.push_compact(s.syscalls as u64);
        } else {
            sys_s.push_dec(s.syscalls as u64);
        }
        fb.draw_text(24, y, 6, sys_s.as_bytes(), Color::Default, Color::Default, false);

        let mut dsys_s = LineBuf::<8>::new();
        dsys_s.push_str("+");
        dsys_s.push_compact(row.delta_sys as u64);
        let dsys_active = row.delta_sys > 0;
        fb.draw_text(
            31,
            y,
            5,
            dsys_s.as_bytes(),
            if dsys_active { Color::Green } else { Color::Default },
            Color::Default,
            dsys_active,
        );

        let mut ipc_s = LineBuf::<12>::new();
        ipc_s.push_compact(s.ipc_sent as u64);
        ipc_s.push_str("/");
        ipc_s.push_compact(s.ipc_recv as u64);
        fb.draw_text(37, y, 9, ipc_s.as_bytes(), Color::Default, Color::Default, false);

        let mut pgs_s = LineBuf::<6>::new();
        pgs_s.push_dec(s.mapped_pages as u64);
        fb.draw_text(47, y, 5, pgs_s.as_bytes(), Color::Cyan, Color::Default, false);

        let mut stk_s = LineBuf::<4>::new();
        stk_s.push_dec(s.stack_grows as u64);
        fb.draw_text(53, y, 3, stk_s.as_bytes(), Color::Default, Color::Default, false);

        let mut cap_s = LineBuf::<10>::new();
        cap_s.push_dec(s.cap_checks as u64);
        cap_s.push_str("/");
        cap_s.push_dec(s.cap_denials as u64);
        let cap_color = if s.cap_denials > 0 {
            Color::Red
        } else {
            Color::Default
        };
        fb.draw_text(57, y, 8, cap_s.as_bytes(), cap_color, Color::Default, false);

        fb.draw_bar(
            66,
            y,
            12,
            s.mapped_pages as usize,
            max_pages,
            Color::Cyan,
            Color::Default,
        );
    }

    // 4. 底栏状态 / 快捷键提示（行 23，严格 <= 78 列）
    if state.status_ttl > 0 && !state.status.as_bytes().is_empty() {
        let mut foot = LineBuf::<78>::new();
        foot.push_str("[");
        foot.push_bytes(state.status.as_bytes());
        foot.push_str("]  q:quit s:sort j/k:ws f:frz r:ref h:help");
        fb.draw_text(1, 23, 78, foot.as_bytes(), Color::Yellow, Color::Default, false);
    } else if state.show_help {
        fb.draw_text(
            1,
            23,
            78,
            b"Keys: q/Ctrl-C quit | s sort(pid/sys/ipc/pages) | j/k ws | f frz/thaw | r|h",
            Color::Yellow,
            Color::Default,
            false,
        );
    } else {
        fb.draw_text(
            1,
            23,
            78,
            b"q:quit  s:sort  j/k:select ws  f:freeze/thaw  r:refresh  h:help",
            Color::Cyan,
            Color::Default,
            false,
        );
    }
}

fn poll_top_key(esc: &mut Esc) -> Option<TopKey> {
    for _ in 0..16 {
        let (err, ch) = syscall::getchar();
        if err != Error::Success {
            return None;
        }
        if let Some(key) = decode_top_key(esc, ch) {
            return Some(key);
        }
    }
    None
}

enum LiveAction {
    Continue,
    RefreshNow,
    FullRedraw,
    Quit,
}

fn apply_top_key(key: TopKey, state: &mut TopState) -> LiveAction {
    match key {
        TopKey::Quit => LiveAction::Quit,
        TopKey::Refresh => {
            state.set_status_str("refreshed");
            LiveAction::FullRedraw
        }
        TopKey::CycleSort => {
            state.sort = state.sort.next();
            state.status.clear();
            state.status.push_str("sort: ");
            state.status.push_str(state.sort.label());
            state.status_ttl = 6;
            LiveAction::RefreshNow
        }
        TopKey::SelectNext => {
            state.selected_ws = move_ws_selection(state.selected_ws, state.ws_n, 1);
            LiveAction::RefreshNow
        }
        TopKey::SelectPrev => {
            state.selected_ws = move_ws_selection(state.selected_ws, state.ws_n, -1);
            LiveAction::RefreshNow
        }
        TopKey::ToggleFreeze => {
            toggle_selected_ws_freeze(state);
            LiveAction::RefreshNow
        }
        TopKey::ToggleHelp => {
            state.show_help = !state.show_help;
            state.status_ttl = 0;
            LiveAction::RefreshNow
        }
    }
}

fn sleep_interval(interval_ms: u32) {
    let deadline = sos_app::monotonic_ticks().saturating_add((interval_ms as u64) * TICKS_PER_MS);
    loop {
        let now = sos_app::monotonic_ticks();
        if now >= deadline {
            break;
        }
        let rem = deadline - now;
        syscall::yield_wait(rem.min(POLL_STEP_TICKS));
    }
}

fn run_batch(
    curr: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    snap: &mut PrevSnapshot,
    opts: TopOpts,
) -> u32 {
    *snap = PrevSnapshot::ZEROED;
    let mut state = TopState::new(false, opts.interval_ms);
    let total = opts.effective_iterations().unwrap_or(1);
    let mut frame = 0usize;
    while frame < total {
        compose_dashboard(curr, &mut state, snap);
        curr.render_plain(&mut |chunk| sos_app::write(chunk));
        frame += 1;
        if frame < total {
            sleep_interval(opts.interval_ms);
        }
    }
    0
}

fn run_live(
    curr: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    prev: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    snap: &mut PrevSnapshot,
    opts: TopOpts,
) -> u32 {
    *snap = PrevSnapshot::ZEROED;
    let mut state = TopState::new(true, opts.interval_ms);
    let mut esc = Esc::Idle;
    let max_frames = opts.effective_iterations();
    let interval_ticks = (opts.interval_ms as u64) * TICKS_PER_MS;

    putstr(ALT_SCREEN_ENTER);

    compose_dashboard(curr, &mut state, snap);
    curr.render_ansi_fullscreen(&mut emit_console);
    prev.copy_from(curr);

    let mut rendered = 1usize;

    loop {
        if let Some(limit) = max_frames {
            if rendered >= limit {
                break;
            }
        }
        let mut action = LiveAction::Continue;
        let deadline = sos_app::monotonic_ticks().saturating_add(interval_ticks);
        loop {
            if let Some(key) = poll_top_key(&mut esc) {
                action = apply_top_key(key, &mut state);
                break;
            }
            let now = sos_app::monotonic_ticks();
            if now >= deadline {
                break;
            }
            let rem = deadline - now;
            syscall::yield_wait(rem.min(POLL_STEP_TICKS));
        }
        if matches!(action, LiveAction::Quit) {
            break;
        }
        if matches!(action, LiveAction::Continue) && state.status_ttl > 0 {
            state.status_ttl -= 1;
        }

        compose_dashboard(curr, &mut state, snap);
        if matches!(action, LiveAction::FullRedraw) {
            curr.render_ansi_fullscreen(&mut emit_console);
        } else {
            let _ = curr.diff_render(prev, &mut emit_console);
        }
        prev.copy_from(curr);
        rendered += 1;
    }

    putstr(ALT_SCREEN_EXIT);
    0
}

pub fn top() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    while argc < argv.len() {
        let Some(raw) = sos_app::arg(argc) else {
            break;
        };
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("top: invalid argument (try 'top --help')\n");
            return 1;
        };
        argv[argc] = s;
        argc += 1;
    }

    let opts = match parse_top_args(&argv[..argc]) {
        Ok(TopCmd::Help) => {
            putstr(TOP_HELP);
            return 0;
        }
        Ok(TopCmd::Run(opts)) => opts,
        Err(TopArgErr::MissingValue) => {
            putstr("top: option requires an argument (try 'top --help')\n");
            return 1;
        }
        Err(TopArgErr::InvalidValue) => {
            putstr("top: invalid numeric option value (try 'top --help')\n");
            return 1;
        }
        Err(TopArgErr::UnknownArg) => {
            putstr("top: unknown argument (try 'top --help')\n");
            return 1;
        }
    };

    // SAFETY: `/bin/top` 为单线程独立进程，独占 `.bss` 中的双帧缓冲与快照状态。
    let curr = unsafe { &mut *CURR_FB.0.get() };
    let prev = unsafe { &mut *PREV_FB.0.get() };
    let snap = unsafe { &mut *PREV_SNAP.0.get() };

    if opts.batch {
        run_batch(curr, snap, opts)
    } else {
        run_live(curr, prev, snap, opts)
    }
}
