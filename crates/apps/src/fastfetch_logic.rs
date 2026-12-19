//! `/bin/fastfetch` 纯逻辑与零堆排版渲染层（参数解析、两位小数 IEC 容量、人性化 Uptime、ScriptOS 专属双色几何 Logo 与原生架构遥测合成，host 可测）。

use sos_services::bin_protocol::BIN_APPS;

/// `/bin/fastfetch` 80 列对齐帮助文本（每行严格 `<= 78` 列）。
pub const FASTFETCH_HELP: &str = "\
fastfetch - Display ScriptOS logo & live architectural telemetry

Usage: fastfetch [-a] [-l <logo>] [-c <color>] [-p] [-h|--help]
  -a, --all            Show deep modules (Lore Vol, Tier Cache, Net, Caps)
  -l, --logo <name>    ASCII logo: scriptos (default), small, or none
  -c, --color <name>   Accent: cyan (default)|red|green|yellow|blue|magenta
  -p, --pipe           Disable ANSI colors and palette bar (auto when piped)
      --force-color    Force ANSI colors even when stdout is piped
  -h, --help           Show this help message

Examples:
  fastfetch
  fastfetch -a
  fastfetch -l small -c green
  fastfetch -l none | grep Commit
";

/// ScriptOS 专属 ASCII Logo 样式选择。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoStyle {
    /// 17x26 双层六边形棱镜徽标（融合 `S` + `>_` + `OS`、`HS | VS | VU`、`Hive::Lore` 与 `W^X  PIE`，默认）。
    ScriptOs,
    /// 10x26 紧凑 ScriptOS 六边形徽标。
    Small,
    /// 不渲染左侧 ASCII Logo（等同上游 `fastfetch -l none`）。
    None,
}

/// 主题强调色（用于 Logo 几何外框/分隔符与右侧字段键名；默认青色对齐 `[ws0]` 提示符）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentColor {
    Cyan,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
}

impl AccentColor {
    pub const fn ansi_bold(self) -> &'static [u8] {
        match self {
            Self::Cyan => b"\x1b[1;36m",
            Self::Red => b"\x1b[1;31m",
            Self::Green => b"\x1b[1;32m",
            Self::Yellow => b"\x1b[1;33m",
            Self::Blue => b"\x1b[1;34m",
            Self::Magenta => b"\x1b[1;35m",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "cyan" => Some(Self::Cyan),
            "red" => Some(Self::Red),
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
            logo: LogoStyle::ScriptOs,
            accent: AccentColor::Cyan,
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
            }
            "-c" | "--color" => {
                i += 1;
                let Some(&val) = args.get(i) else {
                    return Err(FastfetchArgErr::MissingValue);
                };
                opts.accent = AccentColor::parse(val).ok_or(FastfetchArgErr::InvalidColor)?;
            }
            _ if arg.starts_with("--logo=") => {
                let val = &arg["--logo=".len()..];
                opts.logo = parse_logo_style(val)?;
            }
            _ if arg.starts_with("--color=") => {
                let val = &arg["--color=".len()..];
                opts.accent = AccentColor::parse(val).ok_or(FastfetchArgErr::InvalidColor)?;
            }
            _ => return Err(FastfetchArgErr::UnknownOption),
        }
        i += 1;
    }
    Ok(FastfetchCmd::Run(opts))
}

fn parse_logo_style(s: &str) -> Result<LogoStyle, FastfetchArgErr> {
    match s {
        "scriptos" | "default" | "orb" => Ok(LogoStyle::ScriptOs),
        "small" | "hive" => Ok(LogoStyle::Small),
        "none" | "off" => Ok(LogoStyle::None),
        _ => Err(FastfetchArgErr::InvalidLogo),
    }
}

/// Logo 固定列宽（26 列 + 右侧 3 空格间距 = 左栏 29 列，右栏预算 51 列，总宽严格 `<= 80` 列）。
pub const LOGO_WIDTH: usize = 26;
pub const LOGO_GAP: usize = 3;
pub const RIGHT_COL_BUDGET: usize = 80 - LOGO_WIDTH - LOGO_GAP;

const fn white_span(start: u8, end: u8) -> u32 {
    ((1u32 << end) - 1) ^ ((1u32 << start) - 1)
}

/// 单行双色 ASCII Logo 描述：`white_mask` 中 bit `col` 为 `1` 的列渲染高亮粗体白（`\x1b[1;37m`），其余列渲染主题强调色。
#[derive(Clone, Copy)]
pub struct LogoLine {
    pub text: &'static [u8; LOGO_WIDTH],
    pub white_mask: u32,
}

/// 17x26 ScriptOS 专属双层六边形棱镜徽标：
/// 上腔雕刻立体 `S` + `>_` + `OS` 核心标识，中腔展示 RISC-V H 扩展三态特权栈 `HS | VS | VU`，
/// 下腔铭刻 `Hive::Lore` 底座与 `W^X  PIE` 零信任硬件隔离基因。
pub const LOGO_SCRIPTOS: [LogoLine; 17] = [
    LogoLine {
        text: b"      .============.      ",
        white_mask: 0,
    },
    LogoLine {
        text: b"     / .----------. \\     ",
        white_mask: 0,
    },
    LogoLine {
        text: b"    / /   _____    \\ \\    ",
        white_mask: white_span(10, 15),
    },
    LogoLine {
        text: b"   / /   / ___/ >_  \\ \\   ",
        white_mask: white_span(9, 18),
    },
    LogoLine {
        text: b"  < <    \\__ \\       > >  ",
        white_mask: white_span(9, 14),
    },
    LogoLine {
        text: b"   \\ \\  ___/ /  OS  / /   ",
        white_mask: white_span(8, 18),
    },
    LogoLine {
        text: b"    \\ \\ /____/     / /    ",
        white_mask: white_span(8, 14),
    },
    LogoLine {
        text: b"     \\ `----------' /     ",
        white_mask: 0,
    },
    LogoLine {
        text: b"    / `============' \\    ",
        white_mask: 0,
    },
    LogoLine {
        text: b"   /  .------------.  \\   ",
        white_mask: 0,
    },
    LogoLine {
        text: b"  <    HS | VS | VU    >  ",
        white_mask: white_span(7, 9) | white_span(12, 14) | white_span(17, 19),
    },
    LogoLine {
        text: b"   \\  `------------'  /   ",
        white_mask: 0,
    },
    LogoLine {
        text: b"    \\ .============. /    ",
        white_mask: 0,
    },
    LogoLine {
        text: b"   / /  Hive::Lore  \\ \\   ",
        white_mask: white_span(8, 12) | white_span(14, 18),
    },
    LogoLine {
        text: b"   \\ \\   W^X  PIE   / /   ",
        white_mask: white_span(9, 17),
    },
    LogoLine {
        text: b"    \\ `------------' /    ",
        white_mask: 0,
    },
    LogoLine {
        text: b"     `=============='     ",
        white_mask: 0,
    },
];

/// 10x26 ScriptOS 紧凑六边形双色徽标（`-l small`）。
pub const LOGO_SMALL: [LogoLine; 10] = [
    LogoLine {
        text: b"      .============.      ",
        white_mask: 0,
    },
    LogoLine {
        text: b"     /   _____      \\     ",
        white_mask: white_span(9, 14),
    },
    LogoLine {
        text: b"    /   / ___/  >_   \\    ",
        white_mask: white_span(8, 18),
    },
    LogoLine {
        text: b"   <    \\__ \\         >   ",
        white_mask: white_span(8, 13),
    },
    LogoLine {
        text: b"    \\  ___/ /   OS   /    ",
        white_mask: white_span(7, 18),
    },
    LogoLine {
        text: b"     \\ /____/       /     ",
        white_mask: white_span(7, 13),
    },
    LogoLine {
        text: b"    / `------------' \\    ",
        white_mask: 0,
    },
    LogoLine {
        text: b"   <   HS | VS | VU   >   ",
        white_mask: white_span(7, 9) | white_span(12, 14) | white_span(17, 19),
    },
    LogoLine {
        text: b"    `================'    ",
        white_mask: 0,
    },
    LogoLine {
        text: b"                          ",
        white_mask: 0,
    },
];

/// 当前工作区在 HiveBase 注意力调度器下的运行态标签。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WsRunMode {
    Foreground,
    Daemon,
    Frozen,
    Quarantine,
    Compute,
    Background,
}

impl WsRunMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Foreground => "FG",
            Self::Daemon => "DMN",
            Self::Frozen => "FRZ",
            Self::Quarantine => "QBOX",
            Self::Compute => "CMP",
            Self::Background => "BG",
        }
    }
}

/// 采集自 ScriptOS 微内核、HiveBase 与受监督系统服务的实时架构快照（纯 POD，host 可构造单测）。
#[derive(Clone, Copy, Debug)]
pub struct FastfetchSnapshot {
    pub user: [u8; 16],
    pub user_len: usize,
    pub ws_name: [u8; 16],
    pub ws_name_len: usize,
    pub ws_id: u32,
    pub ws_count: u8,
    pub ws_fg_count: u8,
    pub ws_daemon_count: u8,
    pub ws_frozen_count: u8,
    pub ws_compute_count: u8,
    pub ws_mode: WsRunMode,
    pub ws_eff_weight: u16,
    /// `0..64` 表示当前/最近运行物理 hart 编号，`0xff` 表示尚未绑定（`h-`）。
    pub ws_last_hart: u8,
    pub ws_migrations: u32,
    pub via_dtb: bool,
    pub cpu_count: u8,
    pub host_ram_mib: u32,
    pub timebase_hz: u32,
    pub dev_count: u8,
    pub total_irqs: u64,
    pub uptime_ticks: u64,
    pub shell_override: [u8; 24],
    pub shell_override_len: usize,
    /// ADR-T3 `/bin` 动态 `ActionView` 绑定数。
    pub action_count: u8,
    /// ADR-T1 `/pkg/@env` 三层版本化工作区基线环境变量 CAS 修订号。
    pub env_base_rev: u32,
    /// 当前工作区已用物理内存（字节：2MiB 内核区 + `service-mm` 已分配 2MiB 块与 4KiB 页）。
    pub mem_used_bytes: u64,
    /// 当前工作区内存配额总量（字节：来自 `WS_OP_QUOTA`）。
    pub mem_total_bytes: u64,
    /// ADR-T7 显式零超售 4KiB 物理页承诺账本已承诺字节数。
    pub commit_used_bytes: u64,
    /// ADR-T7 4KiB 物理页池总可承诺字节容量。
    pub commit_total_bytes: u64,
    /// Phase 3 E2 分级可丢弃只读缓存页当前占用（KiB）。
    pub discardable_kib: u64,
    /// Lore CAS 当前活跃区已用字节数。
    pub disk_used_bytes: u64,
    /// Lore CAS 当前活跃区总容量字节数。
    pub disk_total_bytes: u64,
    /// Lore 双区卷总容量字节数（`total_sectors * 512`）。
    pub lore_vol_total_bytes: u64,
    /// Lore CAS 存活不可变对象数。
    pub lore_live_objects: u32,
    pub disk_available: bool,
    pub branch: [u8; 24],
    pub branch_len: usize,
    pub branch_dirty: u32,
    pub active_arena: u8,
    /// 活跃进程数（非 idle）。
    pub proc_count: u16,
    /// 活跃 1:1 内核线程总数（非 idle）。
    pub thread_count: u16,
    /// ADR-T10 异构 `IsaTag` 线程分布计数。
    pub isa_rv64gc: u16,
    pub isa_rv64v: u16,
    pub isa_wasm32: u16,
    pub isa_accel: u16,
    /// 当前激活的 Cordis 包数量与跨 `@realm` 命名空间数量。
    pub active_pkgs: u16,
    pub active_realms: u8,
    /// `-a` / `--all` 深度遥测：E2 分级缓存命中统计、网络微栈与 ADR-T5 能力摘要。
    pub cache_slots_used: u16,
    pub cache_slots_cap: u16,
    pub cache_hits: u32,
    pub cache_misses: u32,
    pub cache_evictions: u32,
    pub net_present: bool,
    pub net_up: bool,
    pub net_virtio: bool,
    pub ipv4: [u8; 4],
    pub prefix_len: u8,
    pub base_caps: u32,
    pub grant_count: u8,
    pub allow_experimental: bool,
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
            ws_fg_count: 1,
            ws_daemon_count: 0,
            ws_frozen_count: 0,
            ws_compute_count: 0,
            ws_mode: WsRunMode::Foreground,
            ws_eff_weight: 400,
            ws_last_hart: 0,
            ws_migrations: 0,
            via_dtb: true,
            cpu_count: 4,
            host_ram_mib: 512,
            timebase_hz: 10_000_000,
            dev_count: 8,
            total_irqs: 0,
            uptime_ticks: 0,
            shell_override: [0; 24],
            shell_override_len: 0,
            action_count: 0,
            env_base_rev: 0,
            mem_used_bytes: 0,
            mem_total_bytes: 32 * 1024 * 1024,
            commit_used_bytes: 0,
            commit_total_bytes: 2 * 1024 * 1024,
            discardable_kib: 0,
            disk_used_bytes: 0,
            disk_total_bytes: 16 * 1024 * 1024,
            lore_vol_total_bytes: 32 * 1024 * 1024,
            lore_live_objects: 0,
            disk_available: true,
            branch: [0; 24],
            branch_len: 0,
            branch_dirty: 0,
            active_arena: 0,
            proc_count: 10,
            thread_count: 10,
            isa_rv64gc: 10,
            isa_rv64v: 0,
            isa_wasm32: 0,
            isa_accel: 0,
            active_pkgs: 0,
            active_realms: 0,
            cache_slots_used: 0,
            cache_slots_cap: 256,
            cache_hits: 0,
            cache_misses: 0,
            cache_evictions: 0,
            net_present: false,
            net_up: false,
            net_virtio: true,
            ipv4: [10, 0, 2, 15],
            prefix_len: 24,
            base_caps: 0x03,
            grant_count: 2,
            allow_experimental: false,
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

    pub fn push_hex_min2(&mut self, mut v: u32) {
        let mut tmp = [0u8; 8];
        let mut n = 0usize;
        while v > 0 || n < 2 {
            let nib = (v & 0x0f) as u8;
            tmp[7 - n] = if nib < 10 {
                b'0' + nib
            } else {
                b'a' + (nib - 10)
            };
            v >>= 4;
            n += 1;
        }
        self.push_bytes(&tmp[8 - n..]);
    }
}

/// 紧凑无符号整数格式化（任意 `u64` 恒定 `<= 4` 可见字符：`0..=9999` 原样，`10k..999k`，`1M..999M`，`1G..999G`，`1T..999T`）。
pub fn push_compact_u64(v: u64, w: &mut BufWriter<'_>) {
    if v < 10_000 {
        w.push_u64(v);
    } else if v < 1_000_000 {
        w.push_u64(v / 1_000);
        w.push_byte(b'k');
    } else if v < 1_000_000_000 {
        w.push_u64(v / 1_000_000);
        w.push_byte(b'M');
    } else if v < 1_000_000_000_000 {
        w.push_u64(v / 1_000_000_000);
        w.push_byte(b'G');
    } else {
        w.push_u64((v / 1_000_000_000_000).min(999));
        w.push_byte(b'T');
    }
}

fn push_host_ram_mib(mib: u32, w: &mut BufWriter<'_>) {
    if mib < 10_000 {
        w.push_u64(u64::from(mib));
        w.push_str(" MiB");
    } else if mib < 1_024_000 {
        w.push_u64(u64::from(mib / 1024));
        w.push_str(" GiB");
    } else {
        w.push_u64(u64::from(mib / (1024 * 1024)));
        w.push_str(" TiB");
    }
}

fn push_compact_kib(kib: u64, w: &mut BufWriter<'_>) {
    if kib < 10_000 {
        w.push_u64(kib);
        w.push_byte(b'K');
    } else if kib < 10_240_000 {
        w.push_u64(kib / 1024);
        w.push_byte(b'M');
    } else {
        w.push_u64((kib / (1024 * 1024)).min(9999));
        w.push_byte(b'G');
    }
}

/// 按 fastfetch 风格将字节容量格式化为两位小数 IEC 单位（`KiB`..`EiB`，四舍五入到百分位，全 `u64` 域恒 `<= 11` 字符）。
pub fn format_bytes_iec_2dec(bytes: u64, w: &mut BufWriter<'_>) {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    const GIB: u64 = 1024 * MIB;
    const TIB: u64 = 1024 * GIB;
    const PIB: u64 = 1024 * TIB;
    const EIB: u64 = 1024 * PIB;

    let (unit_div, suffix) = if bytes >= EIB {
        (EIB, " EiB")
    } else if bytes >= PIB {
        (PIB, " PiB")
    } else if bytes >= TIB {
        (TIB, " TiB")
    } else if bytes >= GIB {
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

/// 剥离 CSI ANSI 转义序列后统计可见 ASCII 列宽。
pub fn visible_columns(bytes: &[u8]) -> usize {
    let mut cols = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
            i += 2;
            while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                i += 1;
            }
            if i < bytes.len() {
                i += 1;
            }
        } else {
            cols += 1;
            i += 1;
        }
    }
    cols
}

const MAX_INFO_ROWS: usize = 24;
const ROW_CAP: usize = 224;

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

fn push_colored_pct(w: &mut BufWriter<'_>, pct: u8, color: bool) {
    if color {
        w.push_bytes(pct_ansi_color(pct));
    }
    w.push_u64(u64::from(pct));
    w.push_byte(b'%');
    if color {
        w.push_bytes(b"\x1b[0m");
    }
}

fn push_usage_pair(w: &mut BufWriter<'_>, used_bytes: u64, total_bytes: u64, color: bool) {
    format_bytes_iec_2dec(used_bytes, w);
    w.push_str(" / ");
    format_bytes_iec_2dec(total_bytes, w);
    let pct = usage_percent(used_bytes, total_bytes);
    w.push_str(" (");
    push_colored_pct(w, pct, color);
    w.push_byte(b')');
}

/// 将 `FastfetchSnapshot` 渲染为完整的终端字节流（并排 ScriptOS 双色 Logo + 原生架构键值面板 + 2x8 调色板）。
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
    let mut fallback_ws = [0u8; 16];
    let ws_name: &[u8] = if snap.ws_name_len > 0 {
        &snap.ws_name[..snap.ws_name_len.min(16)]
    } else {
        let mut fw = BufWriter::new(&mut fallback_ws);
        fw.push_str("ws");
        fw.push_u64(u64::from(snap.ws_id));
        let n = fw.len();
        &fallback_ws[..n]
    };

    let col_budget = if opts.logo == LogoStyle::None {
        80
    } else {
        RIGHT_COL_BUDGET
    };

    let mut info = InfoLines::new();

    // 1. Title: <user>@<ws_name>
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

    // 3. OS: ScriptOS 0.2 riscv64 (M/HS/VS/VU)
    info.add_with(|w| {
        push_key(w, "OS", opts.accent, color);
        w.push_str("ScriptOS 0.2 riscv64 (M/HS/VS/VU)");
    });

    // 4. Host: QEMU Virt FDT (<ram> MiB, <devs> devs, <irqs> IRQs)
    info.add_with(|w| {
        push_key(w, "Host", opts.accent, color);
        w.push_str(if snap.via_dtb {
            "QEMU Virt FDT ("
        } else {
            "QEMU Virt ("
        });
        push_host_ram_mib(snap.host_ram_mib, w);
        w.push_str(", ");
        w.push_u64(u64::from(snap.dev_count));
        w.push_str(" devs, ");
        push_compact_u64(snap.total_irqs, w);
        w.push_str(" IRQs)");
    });

    // 5. Hypervisor: HiveBase hgatp (<n>ws: <fg>fg[/<dmn>dmn][/<frz>frz][/<cmp>c])
    info.add_with(|w| {
        push_key(w, "Hypervisor", opts.accent, color);
        w.push_str("HiveBase hgatp (");
        w.push_u64(u64::from(snap.ws_count.clamp(1, 8)));
        w.push_str("ws: ");
        w.push_u64(u64::from(snap.ws_fg_count.min(8)));
        w.push_str("fg");
        if snap.ws_daemon_count > 0 {
            w.push_byte(b'/');
            w.push_u64(u64::from(snap.ws_daemon_count.min(8)));
            w.push_str("dmn");
        }
        if snap.ws_frozen_count > 0 {
            w.push_byte(b'/');
            w.push_u64(u64::from(snap.ws_frozen_count.min(8)));
            w.push_str("frz");
        }
        if snap.ws_compute_count > 0 {
            w.push_byte(b'/');
            w.push_u64(u64::from(snap.ws_compute_count.min(8)));
            w.push_byte(b'c');
        }
        w.push_byte(b')');
    });

    // 6. Workspace: <ws> [<MODE>] (wt=<eff>, h<0..63|->, mig=<mig>)
    info.add_with(|w| {
        push_key(w, "Workspace", opts.accent, color);
        let ws_short = &ws_name[..ws_name.len().min(7)];
        w.push_bytes(ws_short);
        w.push_str(" [");
        w.push_str(snap.ws_mode.label());
        w.push_str("] (wt=");
        w.push_u64(u64::from(snap.ws_eff_weight));
        w.push_str(", h");
        if snap.ws_last_hart < 64 {
            w.push_u64(u64::from(snap.ws_last_hart));
        } else {
            w.push_byte(b'-');
        }
        w.push_str(", mig=");
        push_compact_u64(u64::from(snap.ws_migrations), w);
        w.push_byte(b')');
    });

    // 7. Kernel: sos-kernel 0.2 (28 syscalls, Sv39 W^X)
    info.add_with(|w| {
        push_key(w, "Kernel", opts.accent, color);
        w.push_str("sos-kernel 0.2 (");
        w.push_u64(u64::from(shared::SYSCALL_FUTEX));
        w.push_str(" syscalls, Sv39 W^X)");
    });

    // 8. Uptime
    info.add_with(|w| {
        push_key(w, "Uptime", opts.accent, color);
        format_fastfetch_uptime(snap.uptime_ticks, snap.timebase_hz, w);
    });

    // 9. Shell: sos-shell 0.2 (56 PIEs, <act> act, env r<rev>)
    info.add_with(|w| {
        push_key(w, "Shell", opts.accent, color);
        if snap.shell_override_len > 0 {
            w.push_bytes(&snap.shell_override[..snap.shell_override_len.min(24)]);
        } else {
            w.push_str("sos-shell 0.2 (");
            w.push_u64(BIN_APPS.len() as u64);
            w.push_str(" PIEs, ");
            push_compact_u64(u64::from(snap.action_count), w);
            w.push_str(" act, env r");
            push_compact_u64(u64::from(snap.env_base_rev), w);
            w.push_byte(b')');
        }
    });

    // 10. CPU: RV64GC (<cores> harts, Attention SMP) @ <mhz> MHz
    info.add_with(|w| {
        push_key(w, "CPU", opts.accent, color);
        let cores = snap.cpu_count.clamp(1, 64);
        w.push_str("RV64GC (");
        w.push_u64(u64::from(cores));
        w.push_str(if cores == 1 {
            " hart, Attention SMP)"
        } else {
            " harts, Attention SMP)"
        });
        let mhz = snap.timebase_hz / 1_000_000;
        if mhz > 0 {
            w.push_str(" @ ");
            push_compact_u64(u64::from(mhz), w);
            w.push_str(" MHz");
        }
    });

    // 11. Memory: <used> / <quota> (<pct>%)
    info.add_with(|w| {
        push_key(w, "Memory", opts.accent, color);
        push_usage_pair(w, snap.mem_used_bytes, snap.mem_total_bytes, color);
    });

    // 12. Commit: <committed> / <capacity> (<pct>%, E2 <disc>K)
    info.add_with(|w| {
        push_key(w, "Commit", opts.accent, color);
        format_bytes_iec_2dec(snap.commit_used_bytes, w);
        w.push_str(" / ");
        format_bytes_iec_2dec(snap.commit_total_bytes, w);
        let pct = usage_percent(snap.commit_used_bytes, snap.commit_total_bytes);
        w.push_str(" (");
        push_colored_pct(w, pct, color);
        w.push_str(", E2 ");
        push_compact_kib(snap.discardable_kib, w);
        w.push_byte(b')');
    });

    // 13. Lore CAS: <used> / <arena> (<pct>%) [<br>@a<0|1> +<dirty>]
    info.add_with(|w| {
        push_key(w, "Lore CAS", opts.accent, color);
        if snap.disk_available && snap.disk_total_bytes > 0 {
            push_usage_pair(w, snap.disk_used_bytes, snap.disk_total_bytes, color);
            let used_cols = visible_columns(w.as_bytes());
            let rem = col_budget.saturating_sub(used_cols);
            let br: &[u8] = if snap.branch_len > 0 {
                &snap.branch[..snap.branch_len.min(24)]
            } else {
                b"main"
            };
            let arena_digit = snap.active_arena.min(9);

            let mut full_tail_buf = [0u8; 20];
            let full_tail_len = {
                let mut tw = BufWriter::new(&mut full_tail_buf);
                tw.push_str("@a");
                tw.push_u64(u64::from(arena_digit));
                tw.push_str(" +");
                push_compact_u64(u64::from(snap.branch_dirty), &mut tw);
                tw.push_byte(b']');
                tw.len()
            };
            if rem > 2 + full_tail_len {
                let take = (rem - 2 - full_tail_len).min(br.len());
                w.push_str(" [");
                w.push_bytes(&br[..take]);
                w.push_bytes(&full_tail_buf[..full_tail_len]);
            } else if rem > 6 {
                let take = (rem - 6).min(br.len());
                w.push_str(" [");
                w.push_bytes(&br[..take]);
                w.push_str("@a");
                w.push_u64(u64::from(arena_digit));
                w.push_byte(b']');
            }
        } else {
            w.push_str("ephemeral overlay [ramfs]");
        }
    });

    // 14. Threads: <procs> procs / <threads> thr (<gc>gc [<v>v] [<w>wasm] [<a>acc])
    info.add_with(|w| {
        push_key(w, "Threads", opts.accent, color);
        push_compact_u64(u64::from(snap.proc_count), w);
        w.push_str(" procs / ");
        push_compact_u64(u64::from(snap.thread_count), w);
        w.push_str(" thr");

        let used_cols = visible_columns(w.as_bytes());
        let rem = col_budget.saturating_sub(used_cols);
        let gc = if snap.isa_rv64gc == 0
            && snap.isa_rv64v == 0
            && snap.isa_wasm32 == 0
            && snap.isa_accel == 0
        {
            snap.thread_count
        } else {
            snap.isa_rv64gc
        };

        let mut isa_buf = [0u8; 40];
        let full_len = {
            let mut iw = BufWriter::new(&mut isa_buf);
            iw.push_str(" (");
            let mut first = true;
            for (cnt, tag) in [
                (gc, "gc"),
                (snap.isa_rv64v, "v"),
                (snap.isa_wasm32, "wasm"),
                (snap.isa_accel, "acc"),
            ] {
                if cnt > 0 {
                    if !first {
                        iw.push_byte(b' ');
                    }
                    first = false;
                    push_compact_u64(u64::from(cnt), &mut iw);
                    iw.push_str(tag);
                }
            }
            iw.push_byte(b')');
            iw.len()
        };
        if full_len <= rem {
            w.push_bytes(&isa_buf[..full_len]);
        } else {
            let short_len = {
                let mut iw = BufWriter::new(&mut isa_buf);
                iw.push_str(" (");
                let mut first = true;
                for (cnt, tag) in [
                    (gc, "g"),
                    (snap.isa_rv64v, "v"),
                    (snap.isa_wasm32, "w"),
                    (snap.isa_accel, "a"),
                ] {
                    if cnt > 0 {
                        if !first {
                            iw.push_byte(b'/');
                        }
                        first = false;
                        push_compact_u64(u64::from(cnt), &mut iw);
                        iw.push_str(tag);
                    }
                }
                iw.push_byte(b')');
                iw.len()
            };
            if short_len <= rem {
                w.push_bytes(&isa_buf[..short_len]);
            }
        }
    });

    // 15. Packages: <active> cordis (<realms> realms), 8 svc, 56 bin
    info.add_with(|w| {
        push_key(w, "Packages", opts.accent, color);
        push_compact_u64(u64::from(snap.active_pkgs), w);
        w.push_str(" cordis (");
        let realms = if snap.active_pkgs == 0 {
            0
        } else {
            snap.active_realms.clamp(1, 16)
        };
        w.push_u64(u64::from(realms));
        w.push_str(if realms == 1 { " realm), " } else { " realms), " });
        w.push_u64(shared::SERVICE_PID_MAX as u64);
        w.push_str(" svc, ");
        w.push_u64(BIN_APPS.len() as u64);
        w.push_str(" bin");
    });

    // Extended ScriptOS deep architectural telemetry (`-a` / `--all`).
    if opts.show_all {
        // 16. Lore Vol: <total> dual-arena (<objs> live CAS)
        info.add_with(|w| {
            push_key(w, "Lore Vol", opts.accent, color);
            if snap.disk_available && snap.lore_vol_total_bytes > 0 {
                format_bytes_iec_2dec(snap.lore_vol_total_bytes, w);
                w.push_str(" dual-arena (");
                push_compact_u64(u64::from(snap.lore_live_objects), w);
                w.push_str(" live CAS)");
            } else {
                w.push_str("ephemeral ramfs (no block volume)");
            }
        });

        // 17. Tier Cache: <used>/<cap>p (hit=<h> miss=<m> ev=<e>)
        info.add_with(|w| {
            push_key(w, "Tier Cache", opts.accent, color);
            push_compact_u64(u64::from(snap.cache_slots_used), w);
            w.push_byte(b'/');
            push_compact_u64(u64::from(snap.cache_slots_cap), w);
            w.push_str("p (hit=");
            push_compact_u64(u64::from(snap.cache_hits), w);
            w.push_str(" miss=");
            push_compact_u64(u64::from(snap.cache_misses), w);
            w.push_str(" ev=");
            push_compact_u64(u64::from(snap.cache_evictions), w);
            w.push_byte(b')');
        });

        // 18. Network: <ip>/<pfx> (eth0 <up|down>, <virtio|sim>)
        info.add_with(|w| {
            push_key(w, "Network", opts.accent, color);
            if snap.net_present {
                for (idx, &oct) in snap.ipv4.iter().enumerate() {
                    if idx > 0 {
                        w.push_byte(b'.');
                    }
                    w.push_u64(u64::from(oct));
                }
                w.push_byte(b'/');
                w.push_u64(u64::from(snap.prefix_len.min(32)));
                w.push_str(if snap.net_up {
                    " (eth0 up, "
                } else {
                    " (eth0 down, "
                });
                w.push_str(if snap.net_virtio { "virtio)" } else { "sim)" });
            } else {
                w.push_str("isolated (no virtual NIC)");
            }
        });

        // 19. Security: W^X ASLR, caps=0x<hex> grants=<n> exp=<on|off>
        info.add_with(|w| {
            push_key(w, "Security", opts.accent, color);
            w.push_str("W^X ASLR, caps=0x");
            w.push_hex_min2(snap.base_caps & 0xffff);
            w.push_str(" grants=");
            w.push_u64(u64::from(snap.grant_count));
            w.push_str(if snap.allow_experimental {
                " exp=on"
            } else {
                " exp=off"
            });
        });
    }

    // Blank row + 2x8 ANSI background color swatches (shown in color mode).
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
        LogoStyle::ScriptOs => &LOGO_SCRIPTOS,
        LogoStyle::Small => &LOGO_SMALL,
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

    // 合并相邻同色列区间（空格继承当前活跃颜色以避免冗余 ANSI 切换，首段按掩码落色）。
    let mut col = 0usize;
    let mut cur_white: Option<bool> = None;
    let mut run_start = 0usize;

    while col < effective_len {
        let ch = line.text[col];
        let want_white = if ch == b' ' {
            cur_white.unwrap_or(((line.white_mask >> col) & 1) != 0)
        } else {
            ((line.white_mask >> col) & 1) != 0
        };
        match cur_white {
            None => {
                cur_white = Some(want_white);
                run_start = col;
            }
            Some(prev) if prev != want_white => {
                w.push_bytes(if prev {
                    b"\x1b[1;37m"
                } else {
                    accent.ansi_bold()
                });
                w.push_bytes(&line.text[run_start..col]);
                cur_white = Some(want_white);
                run_start = col;
            }
            Some(_) => {}
        }
        col += 1;
    }
    if let Some(last_white) = cur_white {
        w.push_bytes(if last_white {
            b"\x1b[1;37m"
        } else {
            accent.ansi_bold()
        });
        w.push_bytes(&line.text[run_start..effective_len]);
        w.push_bytes(b"\x1b[0m");
    }
}
