//! apps::cmd argv 块解析 host 单测（Task M1，D52；Tier 2——正常路径 +
//! 边界/负向）。
//!
//! 协议布局（与 sos_services::shell_protocol 的 ARGV_* 互指）：
//! |argc u32 LE|argv[0..argc] 指针（绝对 VA）u32 LE|字符串区 NUL 分隔|。
//! 本测试以「可参数化 VA + 假块」验证解析核心：假块（栈上 4KiB）模拟
//! **VA 域**——base 取 0，argv 区 = [ARGV_OFF, ARGV_OFF + ARGV_MAX)，即
//! 真实 app 块的区偏移几何（真实基址 0x40000000 平移而来，指针值全部
//! 落在 u32 域内）。内存访问经 [`VaMem`] 注入映射到假块切片——与目标
//! 直读同一解析语义（边界/NUL/UTF-8 全部真实执行，含成功 deref 路径；
//! macOS 禁止 sub-4GiB 映射，真实内存无法承载 u32 VA 域）。
//!
//! 覆盖（失败判据 = 任一条不绿）：
//! - 正常：argc 读取、逐参数 roundtrip、空参数（"" 段）；
//! - 边界：argc > 16 钳制、指针越区拒绝（区外/头内）、未终止字符串拒绝、
//!   非 UTF-8 拒绝；
//! - 负向：i ≥ argc → None、argc=0 → arg(0)=None、坏指针不 panic。

use apps::cmd::{arg_at_with, argc_at_with, VaMem, ARGC_MAX, ARGV_MAX, ARGV_OFF};

/// 假块（4KiB，承载 argv 区 [ARGV_OFF, ARGV_OFF+ARGV_MAX) 的 VA 域内容）。
struct FakeBlock([u8; 4096]);

impl FakeBlock {
    fn new() -> Self {
        FakeBlock([0; 4096])
    }

    /// VA 域基址（= base + ARGV_OFF；base = 0 → 区起始 VA = ARGV_OFF，
    /// 与真实 app 块的区偏移几何一致；指针值全部落在 u32 域内）。
    const REGION_VA: usize = ARGV_OFF;

    /// 写头 + 指针数组（指针 = 区基址 VA + 头长 + 累计 offset——与 pm
    /// 填充方式同构）。
    fn write_header(&mut self, argc: u32, ptrs: &[u32]) {
        self.0[0..4].copy_from_slice(&argc.to_le_bytes());
        for (i, p) in ptrs.iter().enumerate() {
            self.0[4 + 4 * i..8 + 4 * i].copy_from_slice(&p.to_le_bytes());
        }
    }

    /// 字符串区写入（相对 argv 区 offset）。
    fn write_strings(&mut self, off: usize, bytes: &[u8]) {
        self.0[off..off + bytes.len()].copy_from_slice(bytes);
    }
}

/// 假块的内存注入实现（va 域 → 假块字节；解析层保证 va ∈ 区内）。
impl VaMem for FakeBlock {
    fn read_u8(&self, va: usize) -> u8 {
        self.0[va - Self::REGION_VA]
    }

    fn read_bytes<'a>(&'a self, va: usize, len: usize) -> Option<&'a [u8]> {
        let off = va - Self::REGION_VA;
        if off.checked_add(len).map_or(true, |e| e > self.0.len()) {
            return None;
        }
        Some(&self.0[off..off + len])
    }
}

/// 标准三参数块："hello"、"world"、"ok"。
fn fake_three_args() -> FakeBlock {
    let mut f = FakeBlock::new();
    let header_len = 4 + 4 * 3;
    // 指针 = 区基址 + 头长 + 累计 offset（argv[0] 累计 0、argv[1] 累计 6、
    // argv[2] 累计 12）——绝对 VA 语义（base=0 域）。物理布局与逻辑布局
    // 一致：字符串区紧跟头（假块 offset = header_len 起）。
    f.write_header(
        3,
        &[
            (FakeBlock::REGION_VA + header_len + 0) as u32,
            (FakeBlock::REGION_VA + header_len + 6) as u32,
            (FakeBlock::REGION_VA + header_len + 12) as u32,
        ],
    );
    f.write_strings(header_len, b"hello\0world\0ok\0");
    f
}

#[test]
fn argc_reads_header() {
    let f = fake_three_args();
    assert_eq!(argc_at_with(0, &f), 3);
}

#[test]
fn args_roundtrip_byte_exact() {
    let f = fake_three_args();
    assert_eq!(arg_at_with(0, 0, &f), Some("hello"));
    assert_eq!(arg_at_with(0, 1, &f), Some("world"));
    assert_eq!(arg_at_with(0, 2, &f), Some("ok"));
}

#[test]
fn arg_index_beyond_argc_returns_none() {
    let f = fake_three_args();
    assert_eq!(arg_at_with(0, 3, &f), None);
    assert_eq!(arg_at_with(0, 16, &f), None);
}

#[test]
fn zero_argc_returns_none_for_all_args() {
    let mut f = FakeBlock::new();
    f.write_header(0, &[]);
    assert_eq!(argc_at_with(0, &f), 0);
    assert_eq!(arg_at_with(0, 0, &f), None);
}

#[test]
fn argc_above_max_is_clamped() {
    // 坏块：argc = 999 → 钳制 ARGC_MAX（读取侧防御，不 panic）。
    let mut f = FakeBlock::new();
    f.write_header(999, &[]);
    assert_eq!(argc_at_with(0, &f), ARGC_MAX);
    // 钳制后 arg 越界 → None（不触碰指针字段）。
    assert_eq!(arg_at_with(0, ARGC_MAX, &f), None);
}

#[test]
fn pointer_outside_region_returns_none() {
    // 指针指向 argv 区之外（区末端 + 大偏移）→ None。
    let mut f = FakeBlock::new();
    f.write_header(1, &[((FakeBlock::REGION_VA + ARGV_MAX + 8) & 0xFFFF_FFFF) as u32]);
    assert_eq!(arg_at_with(0, 0, &f), None);

    // 指针落在头内（伪造指针 < header_end）→ None。
    f.write_header(1, &[0x1000u32]);
    assert_eq!(arg_at_with(0, 0, &f), None);
}

#[test]
fn unterminated_string_returns_none() {
    // 指针合法但字符串区无 NUL（自头末端起填满非零直到区末端）→ None
    // （有界扫描）。
    let mut f = FakeBlock::new();
    let header_len = 8; // argc=1
    let ptr = (FakeBlock::REGION_VA + header_len + 0) as u32;
    f.write_header(1, &[ptr]);
    for i in header_len..ARGV_MAX {
        f.0[i] = b'x';
    }
    assert_eq!(arg_at_with(0, 0, &f), None);
}

#[test]
fn invalid_utf8_returns_none() {
    let mut f = FakeBlock::new();
    let header_len = 8; // argc=1
    let ptr = (FakeBlock::REGION_VA + header_len + 0) as u32;
    f.write_header(1, &[ptr]);
    // 0xFF 后跟 NUL：UTF-8 非法 → None（不 panic）。
    f.write_strings(header_len, &[0xFF, 0]);
    assert_eq!(arg_at_with(0, 0, &f), None);
}

#[test]
fn empty_string_arg_roundtrips() {
    // argc=2、argv[0]=""（指针直指字符串区首）、argv[1]="x"。
    let mut f = FakeBlock::new();
    let header_len = 4 + 4 * 2;
    f.write_header(
        2,
        &[
            (FakeBlock::REGION_VA + header_len + 0) as u32,
            (FakeBlock::REGION_VA + header_len + 1) as u32,
        ],
    );
    f.write_strings(header_len, b"\0x\0");
    assert_eq!(arg_at_with(0, 0, &f), Some(""));
    assert_eq!(arg_at_with(0, 1, &f), Some("x"));
}

#[test]
fn argv_region_geometry_matches_real_app_block() {
    // 几何回归：真实 app 块（VA 0x40000000）的 argv 区 = [0x4001F000,
    // 0x4001F400)——与 checkout 区 [0, 64KiB) 不重叠（不变量 ⑤）。
    assert_eq!(ARGV_OFF, 0x1F000);
    assert!(ARGV_OFF > 0x10000); // > ECHO_LEN（64KiB checkout 上限）
    assert!(ARGV_OFF + ARGV_MAX <= 0x2_0000); // 区末端在 app 块 2MiB 内
}

// ---------------------------------------------------------------------------
// Task M2（D52）纯解析 helper：parse_pid（/bin/caps 可选 pid 参数）与
// launch_tag（/bin/run 的 app 名 → pm CMD_RUN tag）。host 真实执行——
// 失败判据 = 任一条不绿。
// ---------------------------------------------------------------------------

use apps::cmd::{launch_tag, parse_pid};
use sos_services::shell_protocol::{APP_CRASH, APP_ECHO, APP_HELLO};

#[test]
fn parse_pid_accepts_valid_and_rejects_invalid() {
    assert_eq!(parse_pid("10"), Some(10));
    assert_eq!(parse_pid("0"), Some(0));
    assert_eq!(parse_pid("999"), Some(999));
    assert_eq!(parse_pid("001"), Some(1));
    // 负向：空/超 3 位/非数字/负号 → None（不 panic）。
    assert_eq!(parse_pid(""), None);
    assert_eq!(parse_pid("1000"), None);
    assert_eq!(parse_pid("1a"), None);
    assert_eq!(parse_pid("abc"), None);
    assert_eq!(parse_pid(" 1"), None);
    assert_eq!(parse_pid("-1"), None);
}

#[test]
fn launch_tag_maps_known_apps_and_rejects_unknown() {
    assert_eq!(launch_tag("hello"), Some(APP_HELLO));
    assert_eq!(launch_tag("crash"), Some(APP_CRASH));
    assert_eq!(launch_tag("echo"), Some(APP_ECHO));
    // 负向：未知名 → None（结构化报错不猜测）。
    assert_eq!(launch_tag("ls"), None);
    assert_eq!(launch_tag(""), None);
    assert_eq!(launch_tag("hello "), None);
    assert_eq!(launch_tag("Hello"), None);
}

#[test]
fn bin_table_tags_are_unique_and_slot_aligned() {
    use sos_services::bin_protocol::{
        tag_from_name, BIN_APPS, BIN_CACHE_BASE, BIN_HEADER_LEN, BIN_SLOT, IMAGE_CAP, TAG_SHELL,
        TAG_WC,
    };
    assert_eq!(BIN_APPS.len(), 15);
    assert_eq!(BIN_APPS[13].name, "shell");
    assert_eq!(BIN_APPS[13].tag, TAG_SHELL);
    assert_eq!(BIN_APPS[14].name, "wc");
    assert_eq!(BIN_APPS[14].tag, TAG_WC);
    assert_eq!(BIN_HEADER_LEN, 8);
    assert_eq!(IMAGE_CAP, 15864);
    let mut seen = [0u32; 15];
    for (i, a) in BIN_APPS.iter().enumerate() {
        assert_eq!(a.va, BIN_CACHE_BASE + i * BIN_SLOT);
        assert_eq!(a.tag, tag_from_name(a.name));
        for t in seen.iter() {
            assert_ne!(*t, a.tag, "tag collision at {}", a.name);
        }
        seen[i] = a.tag;
    }
}

// ---------------------------------------------------------------------------
// Task W1（D28）纯解析 helper：ws_sub_op（/bin/ws 子命令 → syscall 12 op）
// 与 ws_state_name（状态码 → 显示名）。host 真实执行——失败判据 = 任一条
// 不绿。
// ---------------------------------------------------------------------------

use apps::cmd::{ws_state_name, ws_sub_op};
use shared::{WS_OP_CREATE, WS_OP_DESTROY, WS_OP_LIST, WS_OP_RESTART, WS_OP_STATUS,
             WS_OP_SWITCH, WS_STATE_DEAD, WS_STATE_DONE, WS_STATE_RUNNING};

#[test]
fn ws_sub_op_maps_all_commands_and_rejects_unknown() {
    assert_eq!(ws_sub_op("list"), Some(WS_OP_LIST));
    assert_eq!(ws_sub_op("status"), Some(WS_OP_STATUS));
    assert_eq!(ws_sub_op("create"), Some(WS_OP_CREATE));
    assert_eq!(ws_sub_op("destroy"), Some(WS_OP_DESTROY));
    assert_eq!(ws_sub_op("restart"), Some(WS_OP_RESTART));
    assert_eq!(ws_sub_op("switch"), Some(WS_OP_SWITCH));
    // 负向：未知/空/前缀空白 → None（结构化 usage，不猜测）。
    assert_eq!(ws_sub_op(""), None);
    assert_eq!(ws_sub_op("lis"), None);
    assert_eq!(ws_sub_op(" list"), None);
    assert_eq!(ws_sub_op("destroy2"), None);
    assert_eq!(ws_sub_op("switc"), None);
}

#[test]
fn ws_state_name_maps_all_states_and_rejects_unknown() {
    assert_eq!(ws_state_name(WS_STATE_RUNNING), Some("Running"));
    assert_eq!(ws_state_name(WS_STATE_DEAD), Some("Dead"));
    assert_eq!(ws_state_name(WS_STATE_DONE), Some("Done"));
    // 负向：未知状态码 → None（调用方如实打印码，不吞没）。
    assert_eq!(ws_state_name(3), None);
    assert_eq!(ws_state_name(255), None);
}

#[test]
fn ws_parse_pid_covers_id_space() {
    // /bin/ws 的 id 参数经 parse_pid（0..7 ws id 空间 + 负向）。
    assert_eq!(parse_pid("0"), Some(0));
    assert_eq!(parse_pid("2"), Some(2));
    assert_eq!(parse_pid("7"), Some(7));
    assert_eq!(parse_pid("8"), Some(8)); // 8 = 越界 id——由 HS 侧拒绝（InvalidArg）
    assert_eq!(parse_pid(""), None);
    assert_eq!(parse_pid("x"), None);
    assert_eq!(parse_pid("9999"), None);
}

// ---------------------------------------------------------------------------
// Task Shell-app（D54）纯逻辑：tokenize / classify / resolve_path /
// encode_exec_argv。失败判据 = 任一条不绿。
// ---------------------------------------------------------------------------

use apps::cmd::{
    classify, encode_exec_argv, is_path_cmd, resolve_path, split_cmd, tokenize, ShellCmd,
    SHELL_PATH_MAX,
};

#[test]
fn tokenize_splits_on_spaces_and_skips_empty() {
    let mut out = [&[][..]; 8];
    assert_eq!(tokenize(b"", &mut out), 0);
    assert_eq!(tokenize(b"   ", &mut out), 0);
    assert_eq!(tokenize(b"ls", &mut out), 1);
    assert_eq!(out[0], b"ls");
    assert_eq!(tokenize(b"  echo   hi  there  ", &mut out), 3);
    assert_eq!(out[0], b"echo");
    assert_eq!(out[1], b"hi");
    assert_eq!(out[2], b"there");
    // 容量钳制。
    let mut tiny = [&[][..]; 1];
    assert_eq!(tokenize(b"a b c", &mut tiny), 1);
    assert_eq!(tiny[0], b"a");
}

#[test]
fn split_cmd_strips_leading_and_keeps_remainder() {
    assert_eq!(split_cmd(b""), (&b""[..], &b""[..]));
    assert_eq!(split_cmd(b"   "), (&b""[..], &b""[..]));
    assert_eq!(split_cmd(b"cd /tmp"), (&b"cd"[..], &b"/tmp"[..]));
    assert_eq!(split_cmd(b"  echo   hi  there"), (&b"echo"[..], &b"hi  there"[..]));
    assert_eq!(split_cmd(b"exit"), (&b"exit"[..], &b""[..]));
}

#[test]
fn classify_builtins_vs_path() {
    assert_eq!(classify(b""), ShellCmd::Empty);
    assert_eq!(classify(b"cd"), ShellCmd::Cd);
    assert_eq!(classify(b"exit"), ShellCmd::Exit);
    assert_eq!(classify(b"help"), ShellCmd::Help);
    assert_eq!(classify(b"about"), ShellCmd::About);
    assert_eq!(classify(b"feat"), ShellCmd::Feat);
    // v1 不实现 demo：走 PATH（ENOENT → unknown command）。
    assert_eq!(classify(b"demo"), ShellCmd::Path);
    assert_eq!(classify(b"ls"), ShellCmd::Path);
    assert_eq!(classify(b"shell"), ShellCmd::Path);
    assert_eq!(classify(b"CD"), ShellCmd::Path);
}

#[test]
fn resolve_path_empty_relative_absolute() {
    let mut out = [0u8; SHELL_PATH_MAX];
    // 空 arg → cwd 原样（无尾 `/`）。
    assert_eq!(resolve_path(b"/", b"", &mut out), 1);
    assert_eq!(&out[..1], b"/");
    assert_eq!(resolve_path(b"/tmp", b"", &mut out), 4);
    assert_eq!(&out[..4], b"/tmp");
    // 相对：根目录不加额外分隔符。
    assert_eq!(resolve_path(b"/", b"foo", &mut out), 4);
    assert_eq!(&out[..4], b"/foo");
    assert_eq!(resolve_path(b"/tmp", b"bar", &mut out), 8);
    assert_eq!(&out[..8], b"/tmp/bar");
    // 绝对原样。
    assert_eq!(resolve_path(b"/tmp", b"/abs", &mut out), 4);
    assert_eq!(&out[..4], b"/abs");
    // cwd 空 + 相对 → 原样拷贝。
    assert_eq!(resolve_path(b"", b"rel", &mut out), 3);
    assert_eq!(&out[..3], b"rel");
}

#[test]
fn resolve_path_truncates_to_cap() {
    let mut tiny = [0u8; 8];
    assert_eq!(resolve_path(b"/tmp/dir", b"abcdef", &mut tiny), 8);
    assert_eq!(&tiny, b"/tmp/dir");
    let mut abs = [0u8; 4];
    assert_eq!(resolve_path(b"/tmp", b"/abcdefgh", &mut abs), 4);
    assert_eq!(&abs, b"/abc");
}

#[test]
fn is_path_cmd_matches_five_file_ops() {
    assert!(is_path_cmd(b"ls"));
    assert!(is_path_cmd(b"cat"));
    assert!(is_path_cmd(b"mkdir"));
    assert!(is_path_cmd(b"rm"));
    assert!(is_path_cmd(b"write"));
    assert!(!is_path_cmd(b"echo"));
    assert!(!is_path_cmd(b"ps"));
    assert!(!is_path_cmd(b"ws"));
}

#[test]
fn encode_exec_argv_path_echo_and_tokenize() {
    let mut out = [0u8; 64];
    // 无参 ls → cwd 原样。
    let n = encode_exec_argv(b"ls", b"", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp\0");
    // 相对 ls。
    let n = encode_exec_argv(b"ls", b"foo", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp/foo\0");
    // 无参 cat → 零元素（app 打印 usage）。
    let n = encode_exec_argv(b"cat", b"", b"/tmp", &mut out).unwrap();
    assert_eq!(n, 0);
    // write 路径 + 余段空格保留。
    let n = encode_exec_argv(b"write", b"x hello  world", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"/x\0hello  world\0");
    // echo 余段原样一段。
    let n = encode_exec_argv(b"echo", b"hi  there", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"hi  there\0");
    // 其余 tokenize。
    let n = encode_exec_argv(b"ws", b"status 2", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"status\02\0");
}

#[test]
fn encode_exec_argv_rejects_overflow() {
    let mut tiny = [0u8; 3];
    assert!(encode_exec_argv(b"echo", b"toolong", b"/", &mut tiny).is_none());
}

// ---------------------------------------------------------------------------
// Task M5（D55）：parse_opts + count_lines。
// ---------------------------------------------------------------------------

use apps::cmd::{count_lines, parse_opts, ParseOptsErr};

#[test]
fn parse_opts_normal_unknown_double_dash_and_empty() {
    let p = parse_opts(&["-l", "note.txt"], b"cl").unwrap();
    assert_eq!(p.bits, 1 << 1);
    assert_eq!(p.pos, 1);
    let p = parse_opts(&["-c", "/tmp/a"], b"cl").unwrap();
    assert_eq!(p.bits, 1 << 0);
    assert_eq!(p.pos, 1);
    let p = parse_opts(&["note.txt"], b"cl").unwrap();
    assert_eq!(p.bits, 0);
    assert_eq!(p.pos, 0);
    let p = parse_opts(&["--", "-l"], b"cl").unwrap();
    assert_eq!(p.bits, 0);
    assert_eq!(p.pos, 1);
    let p = parse_opts(&[], b"cl").unwrap();
    assert_eq!(p.bits, 0);
    assert_eq!(p.pos, 0);
    assert_eq!(parse_opts(&["-x"], b"cl"), Err(ParseOptsErr::Unknown(b'x')));
    assert_eq!(parse_opts(&["-cl"], b"cl"), Err(ParseOptsErr::Combined));
    assert_eq!(parse_opts(&["--lines"], b"cl"), Err(ParseOptsErr::Combined));
}

#[test]
fn count_lines_counts_newlines_only() {
    assert_eq!(count_lines(b""), 0);
    assert_eq!(count_lines(b"hello"), 0);
    assert_eq!(count_lines(b"a\nb\n"), 2);
    assert_eq!(count_lines(b"\n"), 1);
}

/// NORMAL 默认 shell 用户可见文案（apps-shell 实际 putstr 的同一常量）。
#[test]
fn normal_shell_copy_matches_current_surface() {
    use apps::cmd::{
        ABOUT_BODY, ABOUT_TAIL, FEAT_LINES, HELP_BUILTIN_LINE, HELP_FEAT_LINE, HELP_FILE_LINE,
        HELP_SYS_LINE, NORMAL_BANNER,
    };
    assert!(NORMAL_BANNER.contains("ScriptOS v0.1-alpha"));
    assert!(NORMAL_BANNER.contains("net-on-demand; try 'help'"));
    assert!(!NORMAL_BANNER.contains("service-shell:"));
    assert!(!NORMAL_BANNER.contains("demo"));
    assert!(HELP_FILE_LINE.contains("wc [-c|-l] <path>"));
    assert!(!HELP_FEAT_LINE.contains("demo"));
    assert!(!ABOUT_TAIL.contains("demo"));
    let surfaces = [
        NORMAL_BANNER,
        HELP_FILE_LINE,
        HELP_SYS_LINE,
        HELP_BUILTIN_LINE,
        HELP_FEAT_LINE,
        ABOUT_BODY,
        ABOUT_TAIL,
    ];
    for s in surfaces {
        assert!(!s.contains("service-shell:"), "{s:?}");
        assert!(!s.contains("demo <feat>"), "{s:?}");
    }
    for line in FEAT_LINES {
        assert!(!line.contains("service-shell:"), "{line:?}");
        assert!(!line.contains("demo <feat>"), "{line:?}");
        assert!(!line.contains("try 'demo"), "{line:?}");
    }
    assert!(FEAT_LINES.iter().any(|l| l.contains("wc")));
}
