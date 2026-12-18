//! `/bin/fastfetch` 纯逻辑与零堆排版渲染层（参数解析、两位小数 IEC 容量、人性化 Uptime、双色球形 Logo 与并排合成，host 可测）。

use sos_services::bin_protocol::BIN_APPS;

/// `/bin/fastfetch` 80 列对齐帮助文本（每行严格 `<= 78` 列）。
pub const FASTFETCH_HELP: &str = "\
fastfetch - Fetch and display ScriptOS system & hardware summary

Usage: fastfetch [-a] [-l <logo>] [-c <color>] [-p] [-h|--help]
  -a, --all            Show extra modules (Packages, Local IP, Branch, Caps)
  -l, --logo <name>    Select ASCII logo: orb (default), hive, or none
  -c, --color <name>   Accent color: red|cyan|green|yellow|blue|magenta
  -p, --pipe           Disable ANSI colors and palette bar (auto when piped)
      --force-color    Force ANSI colors even when stdout is piped
  -h, --help           Show this help message

Examples:
  fastfetch
  fastfetch -a -c cyan
  fastfetch -l hive
  fastfetch -l none | grep Memory
";

/// Logo 样式选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoStyle {
    /// 模拟经典球形双色高光轮廓的 16x28 ScriptOS Orb 徽标（默认）。
    Orb,
    /// 紧凑 12x28 ScriptOS HiveBase 六边形徽标。
    Hive,
    /// 不渲染左侧 ASCII Logo（等同上游 `fastfetch -l none`）。
    None,
}

/// 主题强调色（用于 Logo 主体与右侧字段键名）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentColor {
    Red,
    Cyan,
    Green,
    Yellow,
    Blue,
    Magenta,
}

impl AccentColor {
    pub const fn ansi_bold(self) -> &'static [u8] {
        match self {
            Self::Red => b"\x1b[1;31m",
            Self::Cyan => b"\x1b[1;36m",
            Self::Green => b"\x1b[1;32m",
            Self::Yellow => b"\x1b[1;33m",
            Self::Blue => b"\x1b[1;34m",
            Self::Magenta => b"\x1b[1;35m",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "red" => Some(Self::Red),
            "cyan" => Some(Self::Cyan),
            "green" => Some(Self::Green),
            "yellow" => Some(Self::Yellow),
            "blue" => Some(Self::Blue),
            "magenta" => Some(Self::Magenta),
            _ => None,
        }
    }
}

/// 颜色输出策略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Auto,
    Never,
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FastfetchOpts {
    pub show_all: bool,
    pub logo: LogoStyle,
    pub accent: AccentColor,
    pub color_mode: ColorMode,
}

impl Default for FastfetchOpts {
    fn default() -> Self {
        Self {
            show_all: false,
            logo: LogoStyle::Orb,
            accent: AccentColor::Red,
            color_mode: ColorMode::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastfetchCmd {
    Help,
    Run(FastfetchOpts),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastfetchArgErr {
    UnknownOption,
    MissingValue,
    InvalidLogo,
    InvalidColor,
}

/// 解析 `fastfetch` CLI 参数（纯函数，host 可测）。
pub fn parse_fastfetch_args(args: &[&str]) -> Result<FastfetchCmd, FastfetchArgErr> {
    if args.len() == 1 && (args[0] == "help" || args[0] == "-h" || args[0] == "--help") {
        return Ok(FastfetchCmd::Help);
    }
    let mut opts = FastfetchOpts::default();
    let mut explicit_color = false;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i];
        match arg {
            "-h" | "--help" => return Ok(FastfetchCmd::Help),
            "-a" | "--all" => opts.show_all = true,
            "-p" | "--pipe" | "--no-color" => opts.color_mode = ColorMode::Never,
            "--force-color" => opts.color_mode = ColorMode::Always,
            "-l" | "--logo" => {
                i += 1;
                let Some(&val) = args.get(i) else {
                    return Err(FastfetchArgErr::MissingValue);
                };
                opts.logo = parse_logo_style(val)?;
                if opts.logo == LogoStyle::Hive && !explicit_color {
                    opts.accent = AccentColor::Cyan;
                }
            }
            "-c" | "--color" => {
                i += 1;
                let Some(&val) = args.get(i) else {
                    return Err(FastfetchArgErr::MissingValue);
                };
                opts.accent = AccentColor::parse(val).ok_or(FastfetchArgErr::InvalidColor)?;
                explicit_color = true;
            }
            _ if arg.starts_with("--logo=") => {
                let val = &arg["--logo=".len()..];
                opts.logo = parse_logo_style(val)?;
                if opts.logo == LogoStyle::Hive && !explicit_color {
                    opts.accent = AccentColor::Cyan;
                }
            }
            _ if arg.starts_with("--color=") => {
                let val = &arg["--color=".len()..];
                opts.accent = AccentColor::parse(val).ok_or(FastfetchArgErr::InvalidColor)?;
                explicit_color = true;
            }
            _ => return Err(FastfetchArgErr::UnknownOption),
        }
        i += 1;
    }
    Ok(FastfetchCmd::Run(opts))
}

fn parse_logo_style(s: &str) -> Result<LogoStyle, FastfetchArgErr> {
    match s {
        "orb" | "scriptos" | "default" => Ok(LogoStyle::Orb),
        "hive" | "small" => Ok(LogoStyle::Hive),
        "none" | "off" => Ok(LogoStyle::None),
        _ => Err(FastfetchArgErr::InvalidLogo),
    }
}

/// Logo 固定列宽（28 列 + 右侧 3 空格间距 = 右栏起始第 31 列，总宽严格 <= 80 列）。
pub const LOGO_WIDTH: usize = 28;
pub const LOGO_GAP: usize = 3;

/// 单行双色 ASCII Logo 描述：前 `white_cols` 列渲染高光亮白，其余渲染主题强调色。
#[derive(Clone, Copy)]
pub struct LogoLine {
    pub text: &'static [u8; LOGO_WIDTH],
    pub white_cols: u8,
}

/// 16x28 双色高光球形徽标（左上亮白高光弧 + 右下主题强调色，底部第 16 行留空对齐双行调色板）。
pub const LOGO_ORB: [LogoLine; 16] = [
    LogoLine { text: b"```                   `     ", white_cols: 12 },
    LogoLine { text: b"  ``....---.....--.``` -/   ", white_cols: 11 },
    LogoLine { text: b"  +s  .--`      /y:`    +.  ", white_cols: 11 },
    LogoLine { text: b"   ys`:.        :s     `+-  ", white_cols: 10 },
    LogoLine { text: b"    y/          -/`  -s/    ", white_cols: 9 },
    LogoLine { text: b"   .-             ::/sy+:.  ", white_cols: 8 },
    LogoLine { text: b"   /                `--  /  ", white_cols: 7 },
    LogoLine { text: b"  `:                    :`  ", white_cols: 6 },
    LogoLine { text: b"  `:                    :`  ", white_cols: 6 },
    LogoLine { text: b"   /                    /   ", white_cols: 6 },
    LogoLine { text: b"   .-                  -.   ", white_cols: 6 },
    LogoLine { text: b"    --                -.    ", white_cols: 7 },
    LogoLine { text: b"     `:`            `:`     ", white_cols: 9 },
    LogoLine { text: b"       .--        `--.      ", white_cols: 0 },
    LogoLine { text: b"         .---....---.       ", white_cols: 0 },
    LogoLine { text: b"                            ", white_cols: 0 },
];

/// 12x28 ScriptOS HiveBase 六边形双色徽标。
pub const LOGO_HIVE: [LogoLine; 12] = [
    LogoLine { text: b"        .----------.        ", white_cols: 14 },
    LogoLine { text: b"       /   ______   \\       ", white_cols: 14 },
    LogoLine { text: b"      /   / ____/    \\      ", white_cols: 15 },
    LogoLine { text: b"     /   / (___       \\     ", white_cols: 15 },
    LogoLine { text: b"    <    \\___  \\       >    ", white_cols: 13 },
    LogoLine { text: b"     \\   ____) /      /     ", white_cols: 9 },
    LogoLine { text: b"      \\ /_____/  OS  /      ", white_cols: 8 },
    LogoLine { text: b"       \\  HiveBase  /       ", white_cols: 8 },
    LogoLine { text: b"        `----------`        ", white_cols: 0 },
    LogoLine { text: b"      [ HS / VS / VU ]      ", white_cols: 0 },
    LogoLine { text: b"                            ", white_cols: 0 },
    LogoLine { text: b"                            ", white_cols: 0 },
];

/// 采集自 ScriptOS 内核、HiveBase 与系统服务的实时快照数据（纯 POD，host 可构造单测）。
#[derive(Clone, Copy, Debug)]
pub struct FastfetchSnapshot {
    pub user: [u8; 16],
    pub user_len: usize,
    pub ws_name: [u8; 16],
    pub ws_name_len: usize,
    pub ws_id: u32,
    pub ws_count: u8,
    pub interactive_ws_count: u8,
    pub via_dtb: bool,
    pub cpu_count: u8,
    pub host_ram_mib: u32,
    pub timebase_hz: u32,
    pub dev_count: u8,
    pub uptime_ticks: u64,
    pub shell_override: [u8; 24],
    pub shell_override_len: usize,
    pub term: [u8; 24],
    pub term_len: usize,
    /// 当前工作区已用物理内存（字节：2MiB 内核区 + `service-mm` 已分配 2MiB 块与 4KiB 页）。
    pub mem_used_bytes: u64,
    /// 当前工作区内存配额总量（字节：来自 `WS_OP_QUOTA`）。
    pub mem_total_bytes: u64,
    /// `/`（Lore CAS 活跃平衡区）已用字节数。
    pub disk_used_bytes: u64,
    /// `/`（Lore CAS 活跃平衡区）总容量字节数。
    pub disk_total_bytes: u64,
    pub disk_available: bool,
    pub branch: [u8; 24],
    pub branch_len: usize,
    pub branch_dirty: u32,
    pub active_arena: u8,
    /// 活跃进程数（非 idle）。
    pub proc_count: u16,
    /// 活跃 1:1 内核线程数（非 idle）。
    pub thread_count: u16,
    /// 当前激活的 Cordis 包数量。
    pub active_pkgs: u16,
    /// 可选网络快照（`-a` / `--all` 时填充）。
    pub net_present: bool,
    pub net_up: bool,
    pub net_virtio: bool,
    pub ipv4: [u8; 4],
    pub prefix_len: u8,
}

impl FastfetchSnapshot {
    pub const fn empty() -> Self {
        Self {
            user: [0; 16],
            user_len: 0,
            ws_name: [0; 16],
            ws_name_len: 0,
            ws_id: 0,
            ws_count: 1,
            interactive_ws_count: 1,
            via_dtb: true,
            cpu_count: 4,
            host_ram_mib: 512,
            timebase_hz: 10_000_000,
            dev_count: 8,
            uptime_ticks: 0,
            shell_override: [0; 24],
            shell_override_len: 0,
            term: [0; 24],
            term_len: 0,
            mem_used_bytes: 0,
            mem_total_bytes: 32 * 1024 * 1024,
            disk_used_bytes: 0,
            disk_total_bytes: 16 * 1024 * 1024,
            disk_available: true,
            branch: [0; 24],
            branch_len: 0,
            branch_dirty: 0,
            active_arena: 0,
            proc_count: 10,
            thread_count: 10,
            active_pkgs: 0,
            net_present: false,
            net_up: false,
            net_virtio: true,
            ipv4: [10, 0, 2, 15],
            prefix_len: 24,
        }
    }
}

/// 零堆固定容量字节缓冲写入器。
pub struct BufWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> BufWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    #[inline]
    pub fn push_byte(&mut self, b: u8) {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        }
    }

    #[inline]
    pub fn push_bytes(&mut self, s: &[u8]) {
        let avail = self.buf.len().saturating_sub(self.len);
        let take = s.len().min(avail);
        self.buf[self.len..self.len + take].copy_from_slice(&s[..take]);
        self.len += take;
    }

    #[inline]
    pub fn push_str(&mut self, s: &str) {
        self.push_bytes(s.as_bytes());
    }

    pub fn push_repeat(&mut self, b: u8, count: usize) {
        for _ in 0..count {
            self.push_byte(b);
        }
    }

    pub fn push_u64(&mut self, mut v: u64) {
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

    pub fn push_2digits(&mut self, v: u64) {
        let tens = ((v / 10) % 10) as u8;
        let ones = (v % 10) as u8;
        self.push_byte(b'0' + tens);
        self.push_byte(b'0' + ones);
    }
}

/// 按 fastfetch 风格将字节容量格式化为两位小数 IEC 单位（`KiB` / `MiB` / `GiB`，四舍五入到百分位）。
pub fn format_bytes_iec_2dec(bytes: u64, w: &mut BufWriter<'_>) {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    const GIB: u64 = 1024 * 1024 * 1024;

    let (unit_div, suffix) = if bytes >= GIB {
        (GIB, " GiB")
    } else if bytes >= MIB {
        (MIB, " MiB")
    } else {
        (KIB, " KiB")
    };
    let scaled_100 = (u128::from(bytes) * 100 + u128::from(unit_div / 2)) / u128::from(unit_div);
    let whole = (scaled_100 / 100) as u64;
    let frac = (scaled_100 % 100) as u64;
    w.push_u64(whole);
    w.push_byte(b'.');
    w.push_2digits(frac);
    w.push_str(suffix);
}

/// 计算使用率整数百分比（四舍五入并钳制于 `0..=100`）。
pub const fn usage_percent(used: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    let pct = ((used as u128) * 100 + ((total / 2) as u128)) / (total as u128);
    if pct > 100 {
        100
    } else {
        pct as u8
    }
}

/// 按 fastfetch 阈值返回百分比数字的 ANSI 颜色（`<50%` 绿，`50..80%` 黄，`>=80%` 红）。
pub const fn pct_ansi_color(pct: u8) -> &'static [u8] {
    if pct < 50 {
        b"\x1b[32m"
    } else if pct < 80 {
        b"\x1b[33m"
    } else {
        b"\x1b[31m"
    }
}

/// 按 fastfetch 人性化英语格式输出系统运行时间（如 `14 secs`、`2 mins`、`1 hour, 5 mins`、`1 day, 2 hours`）。
pub fn format_fastfetch_uptime(ticks: u64, timebase_hz: u32, w: &mut BufWriter<'_>) {
    let hz = if timebase_hz == 0 {
        10_000_000u64
    } else {
        u64::from(timebase_hz)
    };
    let total_secs = ticks / hz;
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    if days > 0 {
        push_unit(w, days, "day", "days");
        if hours > 0 {
            w.push_str(", ");
            push_unit(w, hours, "hour", "hours");
        }
        if mins > 0 && days < 10 {
            w.push_str(", ");
            push_unit(w, mins, "min", "mins");
        }
        return;
    }
    if hours > 0 {
        push_unit(w, hours, "hour", "hours");
        if mins > 0 {
            w.push_str(", ");
            push_unit(w, mins, "min", "mins");
        }
        return;
    }
    if mins > 0 {
        push_unit(w, mins, "min", "mins");
        if secs > 0 {
            w.push_str(", ");
            push_unit(w, secs, "sec", "secs");
        }
        return;
    }
    push_unit(w, secs, "sec", "secs");
}

fn push_unit(w: &mut BufWriter<'_>, val: u64, singular: &str, plural: &str) {
    w.push_u64(val);
    w.push_byte(b' ');
    w.push_str(if val == 1 { singular } else { plural });
}

const MAX_INFO_ROWS: usize = 20;
const ROW_CAP: usize = 192;

struct InfoLines {
    rows: [[u8; ROW_CAP]; MAX_INFO_ROWS],
    lens: [usize; MAX_INFO_ROWS],
    count: usize,
}

impl InfoLines {
    const fn new() -> Self {
        Self {
            rows: [[0; ROW_CAP]; MAX_INFO_ROWS],
            lens: [0; MAX_INFO_ROWS],
            count: 0,
        }
    }

    fn add_with(&mut self, build: impl FnOnce(&mut BufWriter<'_>)) {
        if self.count >= MAX_INFO_ROWS {
            return;
        }
        let idx = self.count;
        let mut w = BufWriter::new(&mut self.rows[idx]);
        build(&mut w);
        self.lens[idx] = w.len();
        self.count += 1;
    }
}

fn push_key(w: &mut BufWriter<'_>, key: &str, accent: AccentColor, color: bool) {
    if color {
        w.push_bytes(accent.ansi_bold());
        w.push_str(key);
        w.push_bytes(b"\x1b[0m: ");
    } else {
        w.push_str(key);
        w.push_str(": ");
    }
}

fn push_usage_pair(
    w: &mut BufWriter<'_>,
    used_bytes: u64,
    total_bytes: u64,
    color: bool,
) {
    format_bytes_iec_2dec(used_bytes, w);
    w.push_str(" / ");
    format_bytes_iec_2dec(total_bytes, w);
    let pct = usage_percent(used_bytes, total_bytes);
    w.push_str(" (");
    if color {
        w.push_bytes(pct_ansi_color(pct));
    }
    w.push_u64(u64::from(pct));
    w.push_byte(b'%');
    if color {
        w.push_bytes(b"\x1b[0m");
    }
    w.push_byte(b')');
}

/// 将 `FastfetchSnapshot` 渲染为完整的终端字节流（并排双色 Logo + 右栏键值面板 + 2x8 调色板）。
pub fn render_fastfetch(
    snap: &FastfetchSnapshot,
    opts: &FastfetchOpts,
    color: bool,
    out: &mut [u8],
) -> usize {
    let user = if snap.user_len > 0 {
        &snap.user[..snap.user_len.min(16)]
    } else {
        b"user"
    };
    let mut fallback_ws = [0u8; 8];
    let ws_name: &[u8] = if snap.ws_name_len > 0 {
        &snap.ws_name[..snap.ws_name_len.min(16)]
    } else {
        let mut fw = BufWriter::new(&mut fallback_ws);
        fw.push_str("ws");
        fw.push_u64(u64::from(snap.ws_id));
        let n = fw.len();
        &fallback_ws[..n]
    };

    let mut info = InfoLines::new();

    // 1. Title: user@ws0
    info.add_with(|w| {
        if color {
            w.push_bytes(opts.accent.ansi_bold());
            w.push_bytes(user);
            w.push_bytes(b"\x1b[0m@");
            w.push_bytes(opts.accent.ansi_bold());
            w.push_bytes(ws_name);
            w.push_bytes(b"\x1b[0m");
        } else {
            w.push_bytes(user);
            w.push_byte(b'@');
            w.push_bytes(ws_name);
        }
    });

    // 2. Separator: --------
    let sep_len = (user.len() + 1 + ws_name.len()).min(36);
    info.add_with(|w| {
        w.push_repeat(b'-', sep_len);
    });

    // 3. OS
    info.add_with(|w| {
        push_key(w, "OS", opts.accent, color);
        w.push_str("ScriptOS 0.2 riscv64");
    });

    // 4. Host
    info.add_with(|w| {
        push_key(w, "Host", opts.accent, color);
        w.push_str(if snap.via_dtb {
            "QEMU Virt FDT ("
        } else {
            "QEMU Virt ("
        });
        w.push_u64(u64::from(snap.host_ram_mib));
        w.push_str(" MiB, ");
        w.push_u64(u64::from(snap.dev_count));
        w.push_str(" devs)");
    });

    // 5. Platform
    info.add_with(|w| {
        push_key(w, "Platform", opts.accent, color);
        w.push_str("HiveBase HS/VS (");
        w.push_bytes(ws_name);
        w.push_str(", ");
        w.push_u64(u64::from(snap.ws_count));
        w.push_str(" ws)");
    });

    // 6. Kernel
    info.add_with(|w| {
        push_key(w, "Kernel", opts.accent, color);
        w.push_str("sos-kernel 0.2 (Sv39 W^X)");
    });

    // 7. Uptime
    info.add_with(|w| {
        push_key(w, "Uptime", opts.accent, color);
        format_fastfetch_uptime(snap.uptime_ticks, snap.timebase_hz, w);
    });

    // 8. Shell
    info.add_with(|w| {
        push_key(w, "Shell", opts.accent, color);
        if snap.shell_override_len > 0 {
            w.push_bytes(&snap.shell_override[..snap.shell_override_len.min(24)]);
        } else {
            w.push_str("sos-shell 0.2 (");
            w.push_u64(BIN_APPS.len() as u64);
            w.push_str(" PIEs)");
        }
    });

    // 9. Terminal
    info.add_with(|w| {
        push_key(w, "Terminal", opts.accent, color);
        if snap.term_len > 0 {
            w.push_bytes(&snap.term[..snap.term_len.min(24)]);
        } else {
            w.push_str("vt100");
        }
    });

    // 10. CPU
    info.add_with(|w| {
        push_key(w, "CPU", opts.accent, color);
        w.push_str("RISC-V RV64GC (");
        w.push_u64(u64::from(snap.cpu_count.max(1)));
        w.push_byte(b')');
        let mhz = snap.timebase_hz / 1_000_000;
        if mhz > 0 {
            w.push_str(" @ ");
            w.push_u64(u64::from(mhz));
            w.push_str(" MHz");
        }
    });

    // 11. Memory
    info.add_with(|w| {
        push_key(w, "Memory", opts.accent, color);
        push_usage_pair(w, snap.mem_used_bytes, snap.mem_total_bytes, color);
    });

    // 12. Disk (/)
    info.add_with(|w| {
        push_key(w, "Disk (/)", opts.accent, color);
        if snap.disk_available && snap.disk_total_bytes > 0 {
            push_usage_pair(w, snap.disk_used_bytes, snap.disk_total_bytes, color);
            w.push_str(" - lore");
        } else {
            w.push_str("ephemeral overlay - lore");
        }
    });

    // 13. Processes
    info.add_with(|w| {
        push_key(w, "Processes", opts.accent, color);
        w.push_u64(u64::from(snap.proc_count));
        w.push_str(" (");
        w.push_u64(u64::from(snap.thread_count));
        w.push_str(if snap.thread_count == 1 {
            " thread)"
        } else {
            " threads)"
        });
    });

    // Extra ScriptOS-native modules when `-a` / `--all` is requested.
    if opts.show_all {
        info.add_with(|w| {
            push_key(w, "Packages", opts.accent, color);
            w.push_u64(u64::from(snap.active_pkgs));
            w.push_str(" (cordis), ");
            w.push_u64(BIN_APPS.len() as u64);
            w.push_str(" (bin)");
        });
        if snap.branch_len > 0 {
            info.add_with(|w| {
                push_key(w, "Branch", opts.accent, color);
                w.push_bytes(&snap.branch[..snap.branch_len.min(20)]);
                w.push_str(" (dirty=");
                w.push_u64(u64::from(snap.branch_dirty));
                w.push_str(", a");
                w.push_u64(u64::from(snap.active_arena));
                w.push_byte(b')');
            });
        }
        if snap.net_present {
            info.add_with(|w| {
                push_key(w, "Local IP", opts.accent, color);
                for (idx, &oct) in snap.ipv4.iter().enumerate() {
                    if idx > 0 {
                        w.push_byte(b'.');
                    }
                    w.push_u64(u64::from(oct));
                }
                w.push_byte(b'/');
                w.push_u64(u64::from(snap.prefix_len));
                if !snap.net_up {
                    w.push_str(" (down)");
                } else if snap.net_virtio {
                    w.push_str(" (virtio)");
                } else {
                    w.push_str(" (sim)");
                }
            });
        }
        info.add_with(|w| {
            push_key(w, "Security", opts.accent, color);
            w.push_str("W^X PIE + ASLR + CapTable");
        });
    }

    // 14..16. Blank row + 2x8 ANSI background color swatches (shown in color mode).
    if color {
        info.add_with(|_| {});
        info.add_with(|w| {
            for code in 40u8..=47u8 {
                w.push_str("\x1b[");
                w.push_u64(u64::from(code));
                w.push_str("m   ");
            }
            w.push_str("\x1b[0m");
        });
        info.add_with(|w| {
            for code in 100u8..=107u8 {
                w.push_str("\x1b[");
                w.push_u64(u64::from(code));
                w.push_str("m   ");
            }
            w.push_str("\x1b[0m");
        });
    }

    let logo_slice: &[LogoLine] = match opts.logo {
        LogoStyle::Orb => &LOGO_ORB,
        LogoStyle::Hive => &LOGO_HIVE,
        LogoStyle::None => &[],
    };

    let total_rows = logo_slice.len().max(info.count);
    let mut w = BufWriter::new(out);

    for row in 0..total_rows {
        let has_info = row < info.count && info.lens[row] > 0;
        if !logo_slice.is_empty() {
            if let Some(line) = logo_slice.get(row) {
                render_logo_line(&mut w, line, opts.accent, color, has_info);
            } else if has_info {
                w.push_repeat(b' ', LOGO_WIDTH);
            }
            if has_info {
                w.push_repeat(b' ', LOGO_GAP);
            }
        }
        if has_info {
            w.push_bytes(&info.rows[row][..info.lens[row]]);
        }
        w.push_byte(b'\n');
    }

    w.len()
}

fn render_logo_line(
    w: &mut BufWriter<'_>,
    line: &LogoLine,
    accent: AccentColor,
    color: bool,
    pad_full_width: bool,
) {
    let effective_len = if pad_full_width {
        LOGO_WIDTH
    } else {
        let mut end = LOGO_WIDTH;
        while end > 0 && line.text[end - 1] == b' ' {
            end -= 1;
        }
        end
    };
    if effective_len == 0 {
        return;
    }
    if !color {
        w.push_bytes(&line.text[..effective_len]);
        return;
    }
    let split = (line.white_cols as usize).min(effective_len);
    if split > 0 {
        w.push_bytes(b"\x1b[1;37m");
        w.push_bytes(&line.text[..split]);
    }
    if split < effective_len {
        w.push_bytes(accent.ansi_bold());
        w.push_bytes(&line.text[split..effective_len]);
    }
    w.push_bytes(b"\x1b[0m");
}
