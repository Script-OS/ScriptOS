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
use crate::cmd::{
    decode_ui_key, is_help_flag, move_ws_selection, parse_ui_mode, sort_ui_procs, UiKey, UiMode,
    UiProcKey, UiSort, UI_HELP,
};
use crate::line_edit::Esc;
use core::cell::UnsafeCell;
use shared::{
    Error, Message, WS_OP_CHAN_METRICS, WS_OP_FREEZE, WS_OP_LIST, WS_OP_STATUS, WS_OP_THAW,
    WS_STATE_DEAD, WS_STATE_DONE, WS_STATE_FROZEN, WS_STATE_RUNNING, WS_STATUS_FLAG_DAEMON,
};
use sos_services::ansi_fb::{Color, FrameBuffer, Rect, DEFAULT_COLS, DEFAULT_ROWS};
use sos_services::bin_protocol::BIN_APPS;
use sos_services::cap_protocol::CMD_SYSTEM_POLICY;
use sos_services::console::{putdec, putstr};
use sos_services::pm_protocol::{
    decode_proc_stats_reply, ProcStats, CMD_PROC_STATS, CMD_WS_OP, PM_PID,
};
use sos_services::shell_protocol::CMD_PS;
use sos_services::syscall;

/// 交互 watch 模式刷新间隔（200 ms @ 10 MHz CLINT）。
const WATCH_INTERVAL_TICKS: u64 = 2_000_000;
/// 进程采样表最大槽位数（PID 1..16）。
const MAX_PROC_SAMPLES: usize = 15;

struct FbCell(UnsafeCell<FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>>);
unsafe impl Sync for FbCell {}

static CURR_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));
static PREV_FB: FbCell = FbCell(UnsafeCell::new(FrameBuffer::zeroed()));

#[derive(Clone, Copy)]
struct ProcRow {
    pid: usize,
    stats: ProcStats,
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
    },
};

struct ProcRowsCell(UnsafeCell<[ProcRow; MAX_PROC_SAMPLES]>);
unsafe impl Sync for ProcRowsCell {}

static PROC_ROWS: ProcRowsCell =
    ProcRowsCell(UnsafeCell::new([EMPTY_PROC_ROW; MAX_PROC_SAMPLES]));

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

const EMPTY_WS_ROW: WsRow = WsRow {
    id: 0,
    state: 0,
    daemon: false,
    region: 0,
    hart: 0,
    slices: 0,
};

struct WatchState {
    sort: UiSort,
    selected_ws: usize,
    show_cursor: bool,
    ws_rows: [WsRow; 4],
    ws_n: usize,
    my_ws: u32,
    status: LineBuf<48>,
    status_ttl: usize,
}

impl WatchState {
    const fn new(show_cursor: bool) -> Self {
        Self {
            sort: UiSort::Pid,
            selected_ws: 0,
            show_cursor,
            ws_rows: [EMPTY_WS_ROW; 4],
            ws_n: 0,
            my_ws: 0,
            status: LineBuf::new(),
            status_ttl: 0,
        }
    }

    fn set_status_str(&mut self, msg: &str) {
        self.status.clear();
        self.status.push_str(msg);
        self.status_ttl = 10;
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

fn toggle_selected_ws_freeze(state: &mut WatchState) {
    if state.ws_n == 0 || state.selected_ws >= state.ws_n {
        state.set_status_str("no workspace selected");
        return;
    }
    let w = state.ws_rows[state.selected_ws];
    if w.id as u32 == state.my_ws {
        state.status.clear();
        state.status.push_str("ws");
        state.status.push_dec(w.id as u64);
        state.status.push_str(" is foreground (cannot freeze)");
        state.status_ttl = 10;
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
            state.status_ttl = 10;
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
    state.status_ttl = 10;
}

fn compose_dashboard(
    fb: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    state: &mut WatchState,
) {
    fb.clear(Color::Default, Color::Default);

    // 采集实时系统状态。
    let my_ws = syscall::my_ws_id();
    state.my_ws = my_ws;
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

    let mut ws_rows = [EMPTY_WS_ROW; 4];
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
            let ws_state = (sdata & 0x0F) as u32;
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
                state: ws_state,
                daemon,
                region,
                hart,
                slices,
            };
            ws_n += 1;
        }
    }
    state.ws_rows = ws_rows;
    state.ws_n = ws_n;
    state.selected_ws = move_ws_selection(state.selected_ws, ws_n, 0);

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
        let is_sel = state.show_cursor && idx == state.selected_ws;
        if is_sel {
            fb.draw_text(1, y, 1, b">", Color::Yellow, Color::Default, true);
        }

        let mut id_s = LineBuf::<6>::new();
        id_s.push_str("ws");
        id_s.push_dec(w.id as u64);
        fb.draw_text(
            2,
            y,
            4,
            id_s.as_bytes(),
            color,
            Color::Default,
            is_self || is_sel,
        );
        fb.draw_text(
            7,
            y,
            5,
            state_str.as_bytes(),
            color,
            Color::Default,
            is_self || is_sel,
        );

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
        state.sort.panel_title(),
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

    // SAFETY: `/bin/ui` 单线程顺序执行，独占 `.bss` 中 `PROC_ROWS`。
    let proc_rows = unsafe { &mut *PROC_ROWS.0.get() };
    let mut keys = [UiProcKey {
        pid: 0,
        syscalls: 0,
        ipc_total: 0,
    }; MAX_PROC_SAMPLES];
    let mut pn = 0usize;
    for pid in 1..16usize {
        if pn >= MAX_PROC_SAMPLES {
            break;
        }
        let Some(s) = query_proc_stats(pid) else {
            continue;
        };
        proc_rows[pn] = ProcRow { pid, stats: s };
        keys[pn] = UiProcKey {
            pid,
            syscalls: s.syscalls,
            ipc_total: (s.ipc_sent as u64) + (s.ipc_recv as u64),
        };
        pn += 1;
    }
    let mut order = [0usize; MAX_PROC_SAMPLES];
    let ordered_n = sort_ui_procs(&keys[..pn], state.sort, &mut order);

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
    }

    // 4. 底栏提示（行 23，严格 <= 78 列）
    if state.status_ttl > 0 && !state.status.as_bytes().is_empty() {
        let mut foot = LineBuf::<78>::new();
        foot.push_str("[");
        foot.push_bytes(state.status.as_bytes());
        foot.push_str("]  keys: q r s j/k f");
        fb.draw_text(1, 23, 78, foot.as_bytes(), Color::Yellow, Color::Default, false);
    } else {
        fb.draw_text(
            1,
            23,
            78,
            b"keys: [q] quit [r] redraw [s] sort [j/k] ws [f] freeze/thaw",
            Color::Cyan,
            Color::Default,
            false,
        );
    }
}

fn poll_watch_key(esc: &mut Esc) -> Option<UiKey> {
    for _ in 0..16 {
        let (err, ch) = syscall::getchar();
        if err != Error::Success {
            return None;
        }
        if let Some(key) = decode_ui_key(esc, ch) {
            return Some(key);
        }
    }
    None
}

enum WatchAction {
    Continue,
    RefreshNow,
    FullRedraw,
    Quit,
}

fn apply_watch_key(key: UiKey, state: &mut WatchState) -> WatchAction {
    match key {
        UiKey::Quit => WatchAction::Quit,
        UiKey::Redraw => {
            state.set_status_str("redrawn");
            WatchAction::FullRedraw
        }
        UiKey::CycleSort => {
            state.sort = state.sort.next();
            state.status.clear();
            state.status.push_str("sort: ");
            state.status.push_str(state.sort.label());
            state.status_ttl = 10;
            WatchAction::RefreshNow
        }
        UiKey::SelectNext => {
            state.selected_ws = move_ws_selection(state.selected_ws, state.ws_n, 1);
            WatchAction::RefreshNow
        }
        UiKey::SelectPrev => {
            state.selected_ws = move_ws_selection(state.selected_ws, state.ws_n, -1);
            WatchAction::RefreshNow
        }
        UiKey::ToggleFreeze => {
            toggle_selected_ws_freeze(state);
            WatchAction::RefreshNow
        }
    }
}

fn run_watch(
    curr: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    prev: &mut FrameBuffer<DEFAULT_COLS, DEFAULT_ROWS>,
    max_frames: Option<usize>,
) -> u32 {
    let mut state = WatchState::new(true);
    let mut esc = Esc::Idle;

    compose_dashboard(curr, &mut state);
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
        }
        let mut action = WatchAction::Continue;
        if max_frames.is_some() {
            for _ in 0..4 {
                if let Some(key) = poll_watch_key(&mut esc) {
                    action = apply_watch_key(key, &mut state);
                    break;
                }
                syscall::yield_wait(100_000);
            }
        } else {
            let deadline = syscall::time().saturating_add(WATCH_INTERVAL_TICKS);
            while syscall::time() < deadline {
                if let Some(key) = poll_watch_key(&mut esc) {
                    action = apply_watch_key(key, &mut state);
                    break;
                }
                syscall::yield_wait(100_000);
            }
        }
        if matches!(action, WatchAction::Quit) {
            break;
        }
        if matches!(action, WatchAction::Continue) && state.status_ttl > 0 {
            state.status_ttl -= 1;
        }

        compose_dashboard(curr, &mut state);
        if matches!(action, WatchAction::FullRedraw) {
            let bytes = curr.render_ansi(&mut emit_console);
            total_dirty += DEFAULT_COLS * DEFAULT_ROWS;
            total_diff_bytes += bytes;
        } else {
            let (dirty, bytes) = curr.diff_render(prev, &mut emit_console);
            total_dirty += dirty;
            total_diff_bytes += bytes;
        }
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
            let mut state = WatchState::new(false);
            compose_dashboard(curr, &mut state);
            let bytes = curr.render_plain(&mut |chunk| sos_app::write(chunk));
            putstr("ui snapshot -> ok (80x24, ");
            putdec(bytes);
            putstr(" bytes)\n");
            0
        }
        UiMode::Render => {
            let mut state = WatchState::new(false);
            compose_dashboard(curr, &mut state);
            let bytes = curr.render_ansi(&mut emit_console);
            putstr("ui render -> ok (80x24, ");
            putdec(bytes);
            putstr(" bytes)\n");
            0
        }
        UiMode::Watch(frames) => run_watch(curr, prev, frames),
    }
}
