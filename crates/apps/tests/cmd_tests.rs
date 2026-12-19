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

use apps::cmd::{
    arg_at_with, argc_at_with, exit_status_bytes, exit_status_from_payload, VaMem, ARGC_MAX,
    ARGV_MAX, ARGV_OFF,
};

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
    f.write_header(
        1,
        &[((FakeBlock::REGION_VA + ARGV_MAX + 8) & 0xFFFF_FFFF) as u32],
    );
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
    assert!(ARGV_OFF > 0x10000); // 64KiB 镜像上限
    assert!(ARGV_OFF + ARGV_MAX <= 0x2_0000); // 区末端在 app 块 2MiB 内
}

// ---------------------------------------------------------------------------
// Task M2（D52）纯解析 helper：parse_pid（/bin/caps 可选 pid 参数）与
// launch_target（/bin/run 的 app 名 → pm CMD_RUN tag 和可选路径）。host 真实执行——
// 失败判据 = 任一条不绿。
// ---------------------------------------------------------------------------

use apps::cmd::{launch_target, parse_pid};
use sos_services::shell_protocol::{APP_CRASH, APP_HELLO, APP_NET, APP_PATH, APP_WASM};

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
fn launch_target_maps_known_apps_and_rejects_unknown() {
    assert_eq!(launch_target("hello"), Some((APP_HELLO, None)));
    assert_eq!(launch_target("crash"), Some((APP_CRASH, None)));
    assert_eq!(launch_target("echo"), Some((APP_PATH, Some("/bin/echo"))));
    assert_eq!(launch_target("/bin/echo"), launch_target("echo"));
    assert_eq!(launch_target("/tmp/echo"), Some((APP_PATH, Some("/tmp/echo"))));
    assert_eq!(launch_target("wasm"), Some((APP_WASM, None)));
    assert_eq!(launch_target("net"), Some((APP_NET, None)));
    // 负向：未知名 → None（结构化报错不猜测）。
    assert_eq!(launch_target("ls"), None);
    assert_eq!(launch_target(""), None);
    assert_eq!(launch_target("hello "), None);
    assert_eq!(launch_target("Hello"), None);
}

#[test]
fn bin_table_tags_are_unique() {
    use sos_services::bin_protocol::{
        tag_from_name, BIN_APPS, IMAGE_CAP, TAG_CURL, TAG_CUT, TAG_DD, TAG_DF, TAG_DMESG,
        TAG_DNS, TAG_DU, TAG_EDIT, TAG_ENV, TAG_FASTFETCH, TAG_FREE, TAG_IFCONFIG, TAG_KILL,
        TAG_LORE, TAG_LSDEV, TAG_LZ4, TAG_MORE, TAG_MV, TAG_NETSTAT, TAG_PING, TAG_SHELL,
        TAG_SHUTDOWN, TAG_SORT, TAG_STRESS, TAG_TOP, TAG_TR, TAG_UNAME, TAG_UNIQ, TAG_UPTIME,
        TAG_WC, TAG_WHICH,
    };
    assert_eq!(BIN_APPS.len(), 56);
    assert_eq!(BIN_APPS[50].name, "shutdown");
    assert_eq!(BIN_APPS[50].tag, TAG_SHUTDOWN);
    assert_eq!(BIN_APPS[51].name, "lsdev");
    assert_eq!(BIN_APPS[51].tag, TAG_LSDEV);
    assert_eq!(BIN_APPS[52].name, "du");
    assert_eq!(BIN_APPS[52].tag, TAG_DU);
    assert_eq!(BIN_APPS[53].name, "lz4");
    assert_eq!(BIN_APPS[53].tag, TAG_LZ4);
    assert_eq!(BIN_APPS[54].name, "stress");
    assert_eq!(BIN_APPS[54].tag, TAG_STRESS);
    assert_eq!(BIN_APPS[55].name, "fastfetch");
    assert_eq!(BIN_APPS[55].tag, TAG_FASTFETCH);
    assert_eq!(BIN_APPS[13].name, "shell");
    assert_eq!(BIN_APPS[13].tag, TAG_SHELL);
    assert_eq!(BIN_APPS[14].name, "wc");
    assert_eq!(BIN_APPS[14].tag, TAG_WC);
    assert_eq!(BIN_APPS[15].name, "touch");
    assert_eq!(BIN_APPS[23].name, "mv");
    assert_eq!(BIN_APPS[23].tag, TAG_MV);
    assert_eq!(BIN_APPS[24].name, "head");
    assert_eq!(BIN_APPS[25].name, "tail");
    assert_eq!(BIN_APPS[26].name, "grep");
    assert_eq!(BIN_APPS[27].name, "test");
    assert_eq!(BIN_APPS[28].name, "lore");
    assert_eq!(BIN_APPS[28].tag, TAG_LORE);
    assert_eq!(BIN_APPS[29].name, "netstat");
    assert_eq!(BIN_APPS[29].tag, TAG_NETSTAT);
    assert_eq!(BIN_APPS[30].name, "sort");
    assert_eq!(BIN_APPS[30].tag, TAG_SORT);
    assert_eq!(BIN_APPS[31].name, "uniq");
    assert_eq!(BIN_APPS[31].tag, TAG_UNIQ);
    assert_eq!(BIN_APPS[32].name, "dd");
    assert_eq!(BIN_APPS[32].tag, TAG_DD);
    assert_eq!(BIN_APPS[33].name, "tr");
    assert_eq!(BIN_APPS[33].tag, TAG_TR);
    assert_eq!(BIN_APPS[34].name, "cut");
    assert_eq!(BIN_APPS[34].tag, TAG_CUT);
    assert_eq!(BIN_APPS[35].name, "top");
    assert_eq!(BIN_APPS[35].tag, TAG_TOP);
    assert_eq!(BIN_APPS[36].name, "dmesg");
    assert_eq!(BIN_APPS[36].tag, TAG_DMESG);
    assert_eq!(BIN_APPS[37].name, "df");
    assert_eq!(BIN_APPS[37].tag, TAG_DF);
    assert_eq!(BIN_APPS[38].name, "which");
    assert_eq!(BIN_APPS[38].tag, TAG_WHICH);
    assert_eq!(BIN_APPS[39].name, "free");
    assert_eq!(BIN_APPS[39].tag, TAG_FREE);
    assert_eq!(BIN_APPS[40].name, "uptime");
    assert_eq!(BIN_APPS[40].tag, TAG_UPTIME);
    assert_eq!(BIN_APPS[41].name, "uname");
    assert_eq!(BIN_APPS[41].tag, TAG_UNAME);
    assert_eq!(BIN_APPS[42].name, "more");
    assert_eq!(BIN_APPS[42].tag, TAG_MORE);
    assert_eq!(BIN_APPS[43].name, "edit");
    assert_eq!(BIN_APPS[43].tag, TAG_EDIT);
    assert_eq!(BIN_APPS[44].name, "kill");
    assert_eq!(BIN_APPS[44].tag, TAG_KILL);
    assert_eq!(BIN_APPS[45].name, "env");
    assert_eq!(BIN_APPS[45].tag, TAG_ENV);
    assert_eq!(BIN_APPS[46].name, "ifconfig");
    assert_eq!(BIN_APPS[46].tag, TAG_IFCONFIG);
    assert_eq!(BIN_APPS[47].name, "ping");
    assert_eq!(BIN_APPS[47].tag, TAG_PING);
    assert_eq!(BIN_APPS[48].name, "dns");
    assert_eq!(BIN_APPS[48].tag, TAG_DNS);
    assert_eq!(BIN_APPS[49].name, "curl");
    assert_eq!(BIN_APPS[49].tag, TAG_CURL);
    assert_eq!(IMAGE_CAP, 256 * 1024);
    assert!(IMAGE_CAP > sos_services::vfs_protocol::FS_CONTENT_MAX);
    let mut seen = [0u32; BIN_APPS.len()];
    for (i, a) in BIN_APPS.iter().enumerate() {
        assert_eq!(a.tag, tag_from_name(a.name));
        for t in seen.iter() {
            assert_ne!(*t, a.tag, "tag collision at {}", a.name);
        }
        seen[i] = a.tag;
    }
}

#[test]
fn parse_top_args_handles_all_options_and_rejects_invalid_args() {
    use apps::cmd::{
        format_uptime_hms, parse_top_args, TopArgErr, TopCmd, TopOpts, TOP_DEFAULT_INTERVAL_MS,
        TOP_MAX_INTERVAL_MS, TOP_MIN_INTERVAL_MS,
    };

    // Bare `top`: live interactive full-screen mode (default 1000 ms, unlimited frames).
    let live = TopOpts::default_live();
    assert_eq!(parse_top_args(&[]), Ok(TopCmd::Run(live)));
    assert!(!live.batch);
    assert_eq!(live.interval_ms, TOP_DEFAULT_INTERVAL_MS);
    assert_eq!(live.effective_iterations(), None);

    // `-b` / `--batch`: plain snapshot, default 1 frame when `-n` omitted.
    let batch1 = TopOpts {
        batch: true,
        iterations: None,
        interval_ms: TOP_DEFAULT_INTERVAL_MS,
    };
    assert_eq!(parse_top_args(&["-b"]), Ok(TopCmd::Run(batch1)));
    assert_eq!(parse_top_args(&["--batch"]), Ok(TopCmd::Run(batch1)));
    assert_eq!(batch1.effective_iterations(), Some(1));

    // Combined `-b`, `-n`, `-d` in any order, with interval clamping 100..=10000 ms.
    assert_eq!(
        parse_top_args(&["-b", "-n", "2", "-d", "150"]),
        Ok(TopCmd::Run(TopOpts {
            batch: true,
            iterations: Some(2),
            interval_ms: 150,
        }))
    );
    assert_eq!(
        parse_top_args(&["-n", "3", "-d", "50"]),
        Ok(TopCmd::Run(TopOpts {
            batch: false,
            iterations: Some(3),
            interval_ms: TOP_MIN_INTERVAL_MS,
        }))
    );
    assert_eq!(
        parse_top_args(&["-d", "99999"]),
        Ok(TopCmd::Run(TopOpts {
            batch: false,
            iterations: None,
            interval_ms: TOP_MAX_INTERVAL_MS,
        }))
    );

    // Help flags.
    assert_eq!(parse_top_args(&["-h"]), Ok(TopCmd::Help));
    assert_eq!(parse_top_args(&["--help"]), Ok(TopCmd::Help));
    assert_eq!(parse_top_args(&["help"]), Ok(TopCmd::Help));

    // Invalid / missing / legacy ui subcommand arguments are rejected cleanly.
    assert_eq!(parse_top_args(&["-n"]), Err(TopArgErr::MissingValue));
    assert_eq!(parse_top_args(&["-d"]), Err(TopArgErr::MissingValue));
    assert_eq!(parse_top_args(&["-n", "0"]), Err(TopArgErr::InvalidValue));
    assert_eq!(parse_top_args(&["-n", "abc"]), Err(TopArgErr::InvalidValue));
    assert_eq!(parse_top_args(&["-d", "0"]), Err(TopArgErr::InvalidValue));
    assert_eq!(parse_top_args(&["-d", "fast"]), Err(TopArgErr::InvalidValue));
    assert_eq!(parse_top_args(&["-x"]), Err(TopArgErr::UnknownArg));
    assert_eq!(parse_top_args(&["snapshot"]), Err(TopArgErr::UnknownArg));
    assert_eq!(parse_top_args(&["render"]), Err(TopArgErr::UnknownArg));
    assert_eq!(parse_top_args(&["watch"]), Err(TopArgErr::UnknownArg));

    // Uptime formatting from 10 MHz monotonic ticks.
    assert_eq!(&format_uptime_hms(0), b"00:00:00");
    assert_eq!(&format_uptime_hms(3723 * 10_000_000), b"01:02:03");
    assert_eq!(&format_uptime_hms(400_000 * 10_000_000), b"99:06:40");
}

#[test]
fn env_pack_get_set_and_expand() {
    use apps::cmd::{env_get, env_pack, env_set, expand_vars, path_next};
    let mut buf = [0u8; 256];
    let n = env_pack(&[(b"PATH", b"/bin"), (b"FOO", b"hi")], &mut buf).unwrap();
    assert_eq!(env_get(&buf[..n], b"PATH"), Some(b"/bin".as_ref()));
    assert_eq!(env_get(&buf[..n], b"FOO"), Some(b"hi".as_ref()));
    assert_eq!(env_get(&buf[..n], b"NOPE"), None);
    let n = env_set(&mut buf, n, b"FOO", b"bar").unwrap();
    assert_eq!(env_get(&buf[..n], b"FOO"), Some(b"bar".as_ref()));
    let mut out = [0u8; 64];
    let m = expand_vars(b"x$FOO/${PATH}!", &buf[..n], &mut out).unwrap();
    assert_eq!(&out[..m], b"xbar//bin!");
    let (d0, n0) = path_next(b"/bin:/tmp", 0);
    assert_eq!(d0, Some(b"/bin".as_ref()));
    let (d1, n1) = path_next(b"/bin:/tmp", n0);
    assert_eq!(d1, Some(b"/tmp".as_ref()));
    assert_eq!(path_next(b"/bin:/tmp", n1).0, None);
}

#[test]
fn rejected_binding_keeps_previous_values() {
    use apps::cmd::{env_get, env_pack, env_set};
    let mut buf = [0u8; 32];
    let n = env_pack(&[(b"a", b"blk size"), (b"b", b"reg look")], &mut buf).unwrap();
    assert!(env_set(&mut buf, n, b"a", b"binding that exceeds capacity").is_none());
    assert_eq!(env_get(&buf, b"a"), Some(b"blk size".as_slice()));
    assert_eq!(env_get(&buf, b"b"), Some(b"reg look".as_slice()));
}

#[test]
fn parse_stages_redir_and_pipe() {
    use apps::cmd::{parse_stage, split_pipes};
    let mut stages: [&[u8]; 4] = [&b""[..]; 4];
    let n = split_pipes(b"echo hi | wc -l", &mut stages);
    assert_eq!(n, 2);
    assert_eq!(stages[0], b"echo hi");
    assert_eq!(stages[1], b"wc -l");
    let mut args = [0; 16];
    let echo = parse_stage(b"echo hi > /tmp/o", &mut args).unwrap();
    assert_eq!(echo.cmd, b"echo");
    assert_eq!(echo.args, b"hi");
    assert_eq!(echo.io.stdout, Some(b"/tmp/o".as_ref()));
    assert!(!echo.io.append);
    let cat = parse_stage(b"< /tmp/i cat", &mut args).unwrap();
    assert_eq!(cat.cmd, b"cat");
    assert!(cat.args.is_empty());
    assert_eq!(cat.io.stdin, Some(b"/tmp/i".as_ref()));
}

#[test]
fn long_stages_keep_each_word_and_trailing_redirections() {
    use apps::cmd::{encode_exec_argv, parse_stage, ARGC_MAX};

    let mut args = [0u8; 256];
    let mut encoded = [0u8; 256];
    for count in [ARGC_MAX, ARGC_MAX + 1] {
        let words = (1..=count).map(|n| n.to_string()).collect::<Vec<_>>().join(" ");
        let line = format!("app {words} < input >> output");
        let stage = parse_stage(line.as_bytes(), &mut args).unwrap();
        assert_eq!(stage.args, words.as_bytes());
        assert_eq!(stage.io.stdin, Some(b"input".as_ref()));
        assert_eq!(stage.io.stdout, Some(b"output".as_ref()));
        assert!(stage.io.append);
        let n = encode_exec_argv(stage.cmd, stage.args, b"/", &mut encoded).unwrap();
        let expected = words.replace(' ', "\0") + "\0";
        assert_eq!(&encoded[..n], expected.as_bytes());
        // echo 的整段文本只编码为一个实参，词数可以大于启动 ABI 的 argv 槽数。
        let n = encode_exec_argv(b"echo", stage.args, b"/", &mut encoded).unwrap();
        assert_eq!(&encoded[..n - 1], words.as_bytes());
        assert_eq!(encoded[n - 1], 0);
    }
    for malformed in [&b"cmd >"[..], b"cmd <   ", b"cmd >> < file", b"> output"] {
        assert!(parse_stage(malformed, &mut args).is_none(), "{malformed:?}");
    }
}

#[test]
fn conditional_chains_preflight_pipelines_before_execution() {
    use apps::cmd::{conditional_chain, Condition};

    let line = b" first | middle | last || recover&&next ";
    assert_eq!(
        conditional_chain(line).unwrap().collect::<Vec<_>>(),
        vec![
            (Condition::Always, &b"first | middle | last"[..]),
            (Condition::Failure, &b"recover"[..]),
            (Condition::Success, &b"next"[..]),
        ],
    );
    assert_eq!(conditional_chain(b"  \t").unwrap().count(), 0);
    for line in [
        &b"cmd &&"[..], b"|| cmd", b"cmd || && skip", b"cmd ||| next",
        b"cmd &&& next", b"cmd |", b"cmd | | next", b"cmd && | next",
        b"first && one | two | three | four | five",
    ] {
        assert!(conditional_chain(line).is_none(), "{line:?}");
    }

    let mut status = 0;
    let mut executed = Vec::new();
    for (condition, cmd) in conditional_chain(b"fail&&skip||recover||skip&&next").unwrap() {
        if condition.matches(status) {
            executed.push(cmd);
            status = u32::from(cmd == b"fail");
        }
    }
    assert_eq!(executed, [&b"fail"[..], b"recover", b"next"]);
}

#[test]
fn positional_arguments_expand_inside_selected_commands() {
    use apps::cmd::{conditional_chain, env_pack, expand_vars_with_args};

    let mut env = [0; 32];
    let n = env_pack(&[(b"OP", b"&&")], &mut env).unwrap();
    let args = b"  ||   two three four five six seven eight nine ";
    let raw = b"echo $1 $OP $2/$9 $10 && echo $3";
    let commands = conditional_chain(raw).unwrap().collect::<Vec<_>>();
    assert_eq!(commands.len(), 2);
    let mut out = [0; 64];
    let used = expand_vars_with_args(commands[0].1, &env[..n], args, &mut out).unwrap();
    assert_eq!(&out[..used], b"echo || && two/nine ||0");
    assert_eq!(expand_vars_with_args(b"$2", &[], b"only", &mut out), Some(0));
    assert_eq!(expand_vars_with_args(b"$1", &[], b"arg", &mut out[..2]), None);
}

#[test]
fn exit_status_payload_roundtrip() {
    assert_eq!(exit_status_bytes(0), [0, 0, 0, 0]);
    assert_eq!(exit_status_bytes(1), [1, 0, 0, 0]);
    assert_eq!(exit_status_from_payload(&[3, 0, 0, 0, 1, 0, 0, 0]), 1);
    assert_eq!(exit_status_from_payload(&[3]), 0);
    assert_eq!(exit_status_from_payload(&[]), 0);
    assert_eq!(sos_services::shell_protocol::LAST_STATUS_OFF, 0x13FF8);
    assert!(sos_services::shell_protocol::LAST_STATUS_OFF < 0x14000);
}

// ---------------------------------------------------------------------------
// Task W1（D28）纯解析 helper：ws_sub_op（/bin/ws 子命令 → syscall 12 op）
// 与 ws_state_name（状态码 → 显示名）。host 真实执行——失败判据 = 任一条
// 不绿。
// ---------------------------------------------------------------------------

use apps::cmd::{ws_state_name, ws_sub_op};
use shared::{
    WS_OP_CREATE, WS_OP_DAEMON, WS_OP_DESTROY, WS_OP_FREEZE, WS_OP_GROW, WS_OP_LIST, WS_OP_QUOTA,
    WS_OP_RESTART, WS_OP_SHRINK, WS_OP_STATUS, WS_OP_SWITCH, WS_OP_THAW, WS_OP_VCON_DUMP,
    WS_STATE_DEAD, WS_STATE_DONE, WS_STATE_FROZEN, WS_STATE_RUNNING,
};

#[test]
fn ws_sub_op_maps_all_commands_and_rejects_unknown() {
    assert_eq!(ws_sub_op("list"), Some(WS_OP_LIST));
    assert_eq!(ws_sub_op("status"), Some(WS_OP_STATUS));
    assert_eq!(ws_sub_op("create"), Some(WS_OP_CREATE));
    assert_eq!(ws_sub_op("destroy"), Some(WS_OP_DESTROY));
    assert_eq!(ws_sub_op("restart"), Some(WS_OP_RESTART));
    assert_eq!(ws_sub_op("switch"), Some(WS_OP_SWITCH));
    assert_eq!(ws_sub_op("grow"), Some(WS_OP_GROW));
    assert_eq!(ws_sub_op("quota"), Some(WS_OP_QUOTA));
    assert_eq!(ws_sub_op("shrink"), Some(WS_OP_SHRINK));
    assert_eq!(ws_sub_op("freeze"), Some(WS_OP_FREEZE));
    assert_eq!(ws_sub_op("thaw"), Some(WS_OP_THAW));
    assert_eq!(ws_sub_op("daemon"), Some(WS_OP_DAEMON));
    assert_eq!(ws_sub_op("logs"), Some(WS_OP_VCON_DUMP));
    assert_eq!(ws_sub_op("rename"), Some(shared::WS_OP_SET_NAME));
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
    assert_eq!(ws_state_name(WS_STATE_FROZEN), Some("Frozen"));
    // 负向：未知状态码 → None（调用方如实打印码，不吞没）。
    assert_eq!(ws_state_name(4), None);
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
    assert_eq!(tokenize(b"").next(), None);
    assert_eq!(tokenize(b"   ").next(), None);
    assert!(tokenize(b"ls").eq([b"ls".as_slice()]));
    assert!(tokenize(b"  echo   hi  there  ").eq([b"echo".as_slice(), b"hi", b"there"]));
}

#[test]
fn split_cmd_strips_leading_and_keeps_remainder() {
    assert_eq!(split_cmd(b""), (&b""[..], &b""[..]));
    assert_eq!(split_cmd(b"   "), (&b""[..], &b""[..]));
    assert_eq!(split_cmd(b"cd /tmp"), (&b"cd"[..], &b"/tmp"[..]));
    assert_eq!(
        split_cmd(b"  echo   hi  there"),
        (&b"echo"[..], &b"hi  there"[..])
    );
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
    assert_eq!(classify(b"pkg"), ShellCmd::Pkg);
    assert_eq!(classify(b"poweroff"), ShellCmd::Poweroff);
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
    assert_eq!(resolve_path(b"", b"", &mut out), 0);
}

#[test]
fn resolve_path_normalizes_trailing_slashes_dots_and_parents() {
    let mut out = [0u8; SHELL_PATH_MAX];
    let cases: &[(&[u8], &[u8], &[u8])] = &[
        (b"/", b"data/", b"/data"),
        (b"/", b"/safe/", b"/safe"),
        (b"/", b"///", b"/"),
        (b"/data", b"sub/", b"/data/sub"),
        (b"/data/sub", b"..", b"/data"),
        (b"/data", b"..", b"/"),
        (b"/", b"..", b"/"),
        (b"/data", b"./a//b/", b"/data/a/b"),
        (b"/data/sub", b"../..", b"/"),
        (b"/data/sub", b"../../tmp/./x/../y/", b"/tmp/y"),
        (b"/data", b".", b"/data"),
        (b"/", b".", b"/"),
        (b"", b"rel/", b"rel"),
        (b"", b"./a//b/", b"a/b"),
    ];
    for &(cwd, arg, expected) in cases {
        let n = resolve_path(cwd, arg, &mut out);
        assert_eq!(&out[..n], expected, "cwd={cwd:?} arg={arg:?}");
    }
    let mut empty = [];
    assert_eq!(resolve_path(b"/", b"data/", &mut empty), 0);
}

#[test]
fn command_path_and_encode_exec_argv_normalize_paths_including_test() {
    use apps::cmd::command_path;

    let mut path = [0u8; SHELL_PATH_MAX];
    let n = command_path(b"/data", b"", b"../mnt/disk/tool", &mut path).unwrap();
    assert_eq!(&path[..n], b"/mnt/disk/tool");
    let n = command_path(b"/", b"", b"data/", &mut path).unwrap();
    assert_eq!(&path[..n], b"/data");
    let n = command_path(b"/data", b"", b"./a//b/", &mut path).unwrap();
    assert_eq!(&path[..n], b"/data/a/b");

    let mut out = [0u8; 64];
    let n = encode_exec_argv(b"ls", b"data/", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data\0");
    let n = encode_exec_argv(b"ls", b"../data/", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data\0");
    let n = encode_exec_argv(b"cat", b"../note.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"/note.txt\0");
    let n = encode_exec_argv(b"test", b"-d data/", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-d\0/data\0");
    let n = encode_exec_argv(b"test", b"-f data/x", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-f\0/data/x\0");
    let n = encode_exec_argv(b"test", b"-d ../data/", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"-d\0/data\0");
    // Non-path test forms must remain untouched.
    let n = encode_exec_argv(b"test", b"-n data/", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-n\0data/\0");
    let n = encode_exec_argv(b"test", b"-d = -d", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-d\0=\0-d\0");
}

#[test]
fn command_paths_preserve_directory_and_reject_partial_names() {
    use apps::cmd::command_path;

    let mut out = [0; 16];
    for (dir, cmd) in [
        (&b""[..], &b"./tool"[..]),
        (b".", b"tool"),
        (b"/mnt/disk/", b"tool"),
        (b"", b"/mnt/disk/tool"),
    ] {
        let n = command_path(b"/mnt/disk", dir, cmd, &mut out).unwrap();
        assert_eq!(&out[..n], b"/mnt/disk/tool");
    }
    let n = command_path(b"/", b"data/bin", b"tool", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data/bin/tool");
    assert_eq!(command_path(b"/", b"/mnt/disk", b"tool", &mut out[..14]), Some(14));
    assert_eq!(command_path(b"/", b"/mnt/disk", b"toolong", &mut out[..14]), None);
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
fn is_path_cmd_matches_file_ops() {
    assert!(is_path_cmd(b"ls"));
    assert!(is_path_cmd(b"cat"));
    assert!(is_path_cmd(b"wc"));
    assert!(is_path_cmd(b"mkdir"));
    assert!(is_path_cmd(b"rm"));
    assert!(is_path_cmd(b"write"));
    assert!(is_path_cmd(b"touch"));
    assert!(is_path_cmd(b"cp"));
    assert!(is_path_cmd(b"mv"));
    assert!(is_path_cmd(b"find"));
    assert!(is_path_cmd(b"sort"));
    assert!(is_path_cmd(b"uniq"));
    assert!(!is_path_cmd(b"echo"));
    assert!(!is_path_cmd(b"ps"));
    assert!(!is_path_cmd(b"ws"));
    assert!(!is_path_cmd(b"pwd"));
    assert!(!is_path_cmd(b"cmp"));
    assert!(!is_path_cmd(b"blake3sum"));
}

#[test]
fn encode_exec_argv_path_echo_and_tokenize() {
    let mut out = [0u8; 64];
    // 无参 ls → cwd 原样。
    let n = encode_exec_argv(b"ls", b"", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp\0");
    let n = encode_exec_argv(b"ls", b"-l", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"-l\0/tmp\0");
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
    // M6：pwd 注入 cwd。
    let n = encode_exec_argv(b"pwd", b"", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp\0");
    // M6：cp/mv 两个路径。
    let n = encode_exec_argv(b"cp", b"t u", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp/t\0/tmp/u\0");
    let n = encode_exec_argv(b"mv", b"/a /b", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/a\0/b\0");
    // M6：find 仅首参解析，-name pat 原样。
    let n = encode_exec_argv(b"find", b"/tmp -name t", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp\0-name\0t\0");
    // FIND-1：-newer 后一路径按 cwd 解析。
    let n = encode_exec_argv(b"find", b"rd -newer t", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp/rd\0-newer\0/tmp/t\0");
    // M6：rm -r 透传选项后解析路径。
    let n = encode_exec_argv(b"rm", b"-r demo", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"-r\0/tmp/demo\0");
    // M6：touch 首参。
    let n = encode_exec_argv(b"touch", b"t", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp/t\0");
    // wc 同时接受管道交接路径与相对于 cwd 的文件名。
    let n = encode_exec_argv(b"wc", b"-l /tmp/.pipe", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"-l\0/tmp/.pipe\0");
    let n = encode_exec_argv(b"wc", b"-c report", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"-c\0/data/report\0");
    let n = encode_exec_argv(b"wc", b"-- -report", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"--\0/data/-report\0");
    let n = encode_exec_argv(b"wc", b"./report", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data/report\0");
    assert!(encode_exec_argv(b"wc", &[b'x'; SHELL_PATH_MAX], b"/data", &mut out).is_none());
    for cmd in [b"head".as_slice(), b"tail".as_slice()] {
        let n = encode_exec_argv(cmd, b"-n 3 -c 1 ./note", b"/data", &mut out).unwrap();
        assert_eq!(&out[..n], b"-n\x003\x00-c\x001\x00/data/note\0");
        let n = encode_exec_argv(cmd, b"-- -n extra", b"/data", &mut out).unwrap();
        assert_eq!(&out[..n], b"--\0/data/-n\0extra\0");
        let n = encode_exec_argv(cmd, b"-n bad -", b"/data", &mut out).unwrap();
        assert_eq!(&out[..n], b"-n\0bad\0/data/-\0");
        assert!(encode_exec_argv(cmd, &[b'x'; SHELL_PATH_MAX], b"/data", &mut out).is_none());
    }
    let n = encode_exec_argv(b"cat", b"-note", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data/-note\0");
    let n = encode_exec_argv(b"/tmp/head", b"-n 1 ./note", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"-n\x001\0./note\0");
    // M8-5：dd if=/of= 后缀按 cwd 解析。
    let n = encode_exec_argv(b"dd", b"if=note.txt of=d.out", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"if=/tmp/note.txt\0of=/tmp/d.out\0");
    // M8-6：tr/cut 末参按 cwd 解析。
    let n = encode_exec_argv(b"tr", b"ac xz tr.in", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"ac\0xz\0/tmp/tr.in\0");
    let n = encode_exec_argv(b"cut", b"-f 2 cut.in", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"-f\02\0/tmp/cut.in\0");
    // S2：caps template load 按 cwd 解析相对路径，其余子命令原样透传。
    let n = encode_exec_argv(b"caps", b"template load safe.cap", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"template\0load\0/tmp/safe.cap\0");
    let n = encode_exec_argv(b"caps", b"template load /mnt/disk/a.cap", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"template\0load\0/mnt/disk/a.cap\0");
    let n = encode_exec_argv(b"caps", b"template apply readonly 8", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"template\0apply\0readonly\08\0");
    let n = encode_exec_argv(b"caps", b"system status", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..n], b"system\0status\0");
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

#[test]
fn parse_head_tail_default_valued_and_errors() {
    use apps::cmd::{parse_head_tail, parse_head_tail_opt, CountKind, HeadTailErr};
    let p = parse_head_tail(&["note.txt"]).unwrap();
    assert_eq!(p.kind, CountKind::Lines);
    assert_eq!(p.n, 10);
    assert_eq!(p.path_i, 0);
    let p = parse_head_tail(&["-c", "2", "/tmp/note.txt"]).unwrap();
    assert_eq!(p.kind, CountKind::Bytes);
    assert_eq!(p.n, 2);
    assert_eq!(p.path_i, 2);
    let p = parse_head_tail(&["-n", "1", "/tmp/a"]).unwrap();
    assert_eq!(p.kind, CountKind::Lines);
    assert_eq!(p.n, 1);
    assert_eq!(
        parse_head_tail(&["-x", "f"]),
        Err(HeadTailErr::Unknown(b'x'))
    );
    assert_eq!(parse_head_tail(&["-n"]), Err(HeadTailErr::NeedValue));
    assert_eq!(
        parse_head_tail(&["-c", "0", "f"]),
        Err(HeadTailErr::BadValue)
    );
    assert_eq!(parse_head_tail(&[]), Err(HeadTailErr::Usage));
    // Optional-path variant supports stdin fallback when path is omitted.
    assert_eq!(parse_head_tail_opt(&[]), Ok((CountKind::Lines, 10, None)));
    assert_eq!(
        parse_head_tail_opt(&["-c", "4"]),
        Ok((CountKind::Bytes, 4, None))
    );
    assert_eq!(
        parse_head_tail_opt(&["-n", "2", "--"]),
        Ok((CountKind::Lines, 2, None))
    );
    assert_eq!(
        parse_head_tail_opt(&["-n", "2", "a", "b"]),
        Err(HeadTailErr::Usage)
    );
}

#[test]
fn grep_count_and_parse_test() {
    use apps::cmd::{grep_count, parse_test, TestErr, TestKind};
    assert_eq!(grep_count(b"hello", b"ell"), 1);
    assert_eq!(grep_count(b"a\nb\nac\n", b"a"), 2);
    assert_eq!(grep_count(b"zz\n", b"a"), 0);
    let t = parse_test(&["-f", "/tmp/x"]).unwrap();
    assert_eq!(t.kind, TestKind::File);
    assert_eq!(t.a, 1);
    let t = parse_test(&["hello", "=", "hello"]).unwrap();
    assert_eq!(t.kind, TestKind::Eq);
    assert_eq!(parse_test(&[]), Err(TestErr::Usage));
}

#[test]
fn first_and_last_n_lines_slices() {
    use apps::cmd::{first_n_lines, last_n_lines};
    assert_eq!(first_n_lines(b"a\nb\nc\n", 2), b"a\nb\n");
    assert_eq!(first_n_lines(b"hello", 1), b"hello");
    assert_eq!(last_n_lines(b"a\nb\nc", 1), b"c");
    assert_eq!(last_n_lines(b"a\nb\n", 1), b"b\n");
    assert_eq!(last_n_lines(b"hello", 3), b"hello");
}

#[test]
fn sort_and_uniq_line_helpers() {
    use apps::cmd::{line_spans, sort_span_order, uniq_adjacent};
    let data = b"b\na\nb\n";
    let mut spans = [(0, 0); 8];
    let n = line_spans(data, &mut spans);
    assert_eq!(n, 3);
    assert_eq!(&data[spans[0].0..spans[0].1], b"b");
    let mut order = [0usize; 8];
    sort_span_order(data, &spans[..n], &mut order);
    assert_eq!(&data[spans[order[0]].0..spans[order[0]].1], b"a");
    assert_eq!(&data[spans[order[1]].0..spans[order[1]].1], b"b");
    let adj = b"a\na\nb\n";
    let n = line_spans(adj, &mut spans);
    let mut keep = [false; 8];
    assert_eq!(uniq_adjacent(adj, &spans[..n], &mut keep), 2);
    assert!(keep[0] && !keep[1] && keep[2]);
}

#[test]
fn parse_dd_if_of_and_errors() {
    use apps::cmd::{parse_dd, DdErr};
    let p = parse_dd(&["if=/tmp/a", "of=/tmp/b"]).unwrap();
    assert_eq!(p.iff, "/tmp/a");
    assert_eq!(p.of, "/tmp/b");
    let p = parse_dd(&["of=out", "if=in"]).unwrap();
    assert_eq!(p.iff, "in");
    assert_eq!(p.of, "out");
    assert_eq!(parse_dd(&["if=/tmp/a"]), Err(DdErr::Usage));
    assert_eq!(parse_dd(&["if=", "of=x"]), Err(DdErr::Usage));
    assert_eq!(parse_dd(&["if=a", "bs=512"]), Err(DdErr::Unknown));
    assert_eq!(parse_dd(&[]), Err(DdErr::Usage));
}

/// NORMAL 默认 shell 与多子命令工具帮助文案（80 列对齐，每行 <= 78 列，无 legacy 文本）。
#[test]
fn normal_shell_copy_matches_current_surface() {
    use apps::cmd::{
        is_help_flag, parse_ws_create_mode, ABOUT_BODY, ABOUT_TAIL, CAPS_HELP, DMESG_HELP,
        FEAT_LINES, HELP_LINES, LORE_HELP, NORMAL_BANNER, PKG_HELP, PS_HELP, RUN_HELP, TOP_HELP,
        WS_HELP,
    };
    assert!(NORMAL_BANNER.contains("ScriptOS v0.2"));
    assert!(NORMAL_BANNER.contains("HiveBase, 512 MiB"));
    assert!(!NORMAL_BANNER.contains("service-shell:"));
    assert!(!NORMAL_BANNER.contains("demo"));

    assert!(is_help_flag("help"));
    assert!(is_help_flag("-h"));
    assert!(is_help_flag("--help"));
    assert!(!is_help_flag("status"));

    assert_eq!(parse_ws_create_mode(None), Some(shared::WS_CREATE_INTERACTIVE));
    assert_eq!(
        parse_ws_create_mode(Some("--compute")),
        Some(shared::WS_CREATE_COMPUTE)
    );
    assert_eq!(parse_ws_create_mode(Some("--unknown")), None);

    let shell_help: String = HELP_LINES.concat();
    for required in [
        "ScriptOS Shell - Command Reference",
        "Workspaces & Monitor:",
        "Packages & Security:",
        "Storage & Sync (Lore):",
        "Files & Text:",
        "Shell Builtins:",
        "ws <subcmd>",
        "lore <subcmd>",
        "caps [subcmd]",
        "pkg <subcmd>",
        "top [-b|-n|-d]",
        "dmesg [-c]",
        "ls [-l|-1] [path]",
        "ps [ipc|stats]",
        "run <target>",
        "Tip: run '<command> --help' for subcommands and examples.",
    ] {
        assert!(shell_help.contains(required), "shell help missing {required:?}");
    }

    // Verify EVERY line of ALL 9 user-facing help menus fits cleanly inside 78 columns.
    for (name, menu) in [
        ("shell", shell_help.as_str()),
        ("ws", WS_HELP),
        ("dmesg", DMESG_HELP),
        ("lore", LORE_HELP),
        ("caps", CAPS_HELP),
        ("top", TOP_HELP),
        ("ps", PS_HELP),
        ("pkg", PKG_HELP),
        ("run", RUN_HELP),
    ] {
        assert!(!menu.contains("service-shell:"), "{name} help leaked prefix");
        assert!(!menu.contains("demo <feat>"), "{name} help leaked demo");
        for (idx, line) in menu.lines().enumerate() {
            assert!(
                line.len() <= 78,
                "{name} help line {} exceeds 78 cols ({}): {:?}",
                idx + 1,
                line.len(),
                line
            );
        }
    }

    assert!(WS_HELP.contains("create [--compute] [nm]"));
    assert!(WS_HELP.contains("rename <id|name> <new>"));
    assert!(WS_HELP.contains("switch <id|name>"));
    assert!(WS_HELP.contains("logs <id|name> [--clear]"));
    assert!(WS_HELP.contains("Ctrl-] 0..7"));
    assert!(WS_HELP.contains("[dev] / >"));
    assert!(DMESG_HELP.contains("-c | --clear"));
    assert!(LORE_HELP.contains("sync export-delta"));
    assert!(LORE_HELP.contains("sync serve-ws <ws> [br]"));
    assert!(LORE_HELP.contains("sync pull-ws <ws> <br>"));
    assert!(CAPS_HELP.contains("grant-safe"));
    assert!(TOP_HELP.contains("-b | --batch"));
    assert!(TOP_HELP.contains("-n <count>"));
    assert!(TOP_HELP.contains("-d <ms>"));
    assert!(PS_HELP.contains("stats | -s [pid]"));
    assert!(PKG_HELP.contains("apply <graph-file>"));
    assert!(RUN_HELP.contains("</vfs/path>"));

    assert!(!ABOUT_TAIL.contains("demo"));
    for s in [NORMAL_BANNER, ABOUT_BODY, ABOUT_TAIL] {
        assert!(!s.contains("service-shell:"), "{s:?}");
        assert!(!s.contains("demo <feat>"), "{s:?}");
    }
    for line in FEAT_LINES {
        assert!(!line.contains("service-shell:"), "{line:?}");
        assert!(!line.contains("demo <feat>"), "{line:?}");
        assert!(!line.contains("try 'demo"), "{line:?}");
    }
    assert!(FEAT_LINES.iter().any(|l| l.contains("wc")));
    assert!(FEAT_LINES.iter().any(|l| l.contains("blake3sum")));
}

// ---------------------------------------------------------------------------
// Task M6：name_matches / hex_lower / parse_secs / cmp_first_diff /
// parse_ls_entry。
// ---------------------------------------------------------------------------

use apps::cmd::{
    cmp_first_diff, cut_field, hex_lower, mtime_is_newer, name_matches, parse_ls_entry, parse_secs,
    tr_apply,
};

#[test]
fn parse_secs_accepts_valid_and_rejects_invalid() {
    assert_eq!(parse_secs("0"), Some(0));
    assert_eq!(parse_secs("1"), Some(1));
    assert_eq!(parse_secs("999"), Some(999));
    assert_eq!(parse_secs(""), None);
    assert_eq!(parse_secs("1000"), None);
    assert_eq!(parse_secs("1a"), None);
    assert_eq!(parse_secs("-1"), None);
}

#[test]
fn name_matches_is_substring_not_glob() {
    assert!(name_matches(b"note.txt", b"t"));
    assert!(name_matches(b"t", b"t"));
    assert!(name_matches(b"abc", b""));
    assert!(!name_matches(b"demo", b"t"));
    assert!(!name_matches(b"ab", b"*"));
    assert!(!name_matches(b"ab", b"abc"));
}

#[test]
fn mtime_is_newer_requires_both_nonzero_and_strict_gt() {
    assert!(mtime_is_newer(2, 1));
    assert!(!mtime_is_newer(1, 1));
    assert!(!mtime_is_newer(1, 2));
    assert!(!mtime_is_newer(0, 1));
    assert!(!mtime_is_newer(1, 0));
    assert!(!mtime_is_newer(0, 0));
}

#[test]
fn tr_apply_maps_equal_sets_and_rejects_mismatch() {
    let mut out = [0u8; 8];
    assert_eq!(tr_apply(b"abc", b"ac", b"xz", &mut out), Some(3));
    assert_eq!(&out[..3], b"xbz");
    assert_eq!(tr_apply(b"abc", b"a", b"xy", &mut out), None);
    assert_eq!(tr_apply(b"abc", b"", b"", &mut out), None);
}

#[test]
fn cut_field_is_one_based_whitespace() {
    assert_eq!(cut_field(b"a b c", 1), b"a");
    assert_eq!(cut_field(b"a b c", 2), b"b");
    assert_eq!(cut_field(b"a  b  c", 3), b"c");
    assert_eq!(cut_field(b"a b c", 4), b"");
    assert_eq!(cut_field(b"a b c", 0), b"");
}

#[test]
fn hex_lower_encodes_lowercase() {
    let mut out = [0u8; 8];
    assert_eq!(hex_lower(&[0x00, 0xab, 0xff, 0x10], &mut out), Some(8));
    assert_eq!(&out, b"00abff10");
    let mut tiny = [0u8; 3];
    assert!(hex_lower(&[0x00, 0x01], &mut tiny).is_none());
}

#[test]
fn cmp_first_diff_identical_and_offset() {
    assert_eq!(cmp_first_diff(b"hello", b"hello"), None);
    assert_eq!(cmp_first_diff(b"", b""), None);
    assert_eq!(cmp_first_diff(b"ab", b"ac"), Some(1));
    assert_eq!(cmp_first_diff(b"ab", b"abc"), Some(2));
    assert_eq!(cmp_first_diff(b"abc", b"ab"), Some(2));
    assert_eq!(cmp_first_diff(b"x", b"y"), Some(0));
}

#[test]
fn parse_ls_entry_strips_dir_slash() {
    assert_eq!(parse_ls_entry(b""), None);
    assert_eq!(parse_ls_entry(b"/"), None);
    assert_eq!(parse_ls_entry(b"note.txt"), Some((&b"note.txt"[..], false)));
    assert_eq!(parse_ls_entry(b"demo/"), Some((&b"demo"[..], true)));
}

#[test]
fn vfs_err_name_covers_all_protocol_codes() {
    use apps::cmd::vfs_err_name;
    use sos_services::vfs_protocol::{
        ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_NAMETOOLONG,
        ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_ROFS, ERR_STORE,
    };
    assert_eq!(vfs_err_name(ERR_NOENT), "ENOENT");
    assert_eq!(vfs_err_name(ERR_ISDIR), "EISDIR");
    assert_eq!(vfs_err_name(ERR_NOTDIR), "ENOTDIR");
    assert_eq!(vfs_err_name(ERR_EXISTS), "EEXIST");
    assert_eq!(vfs_err_name(ERR_NOSPC), "ENOSPC");
    assert_eq!(vfs_err_name(ERR_BADPATH), "EINVAL");
    assert_eq!(vfs_err_name(ERR_CAP_DENIED), "CapDenied");
    assert_eq!(vfs_err_name(ERR_INVALID_ARG), "InvalidArg");
    assert_eq!(vfs_err_name(ERR_STORE), "Store");
    assert_eq!(vfs_err_name(ERR_NAMETOOLONG), "ENAMETOOLONG");
    assert_eq!(vfs_err_name(ERR_ROFS), "EROFS");
    assert_eq!(vfs_err_name(999), "Error");
}

#[test]
fn lore_init_handoff_parsers_and_argv_encoding() {
    use apps::cmd::{encode_exec_argv, parse_handoff_src, parse_lore_init_mode};
    use sos_services::store_protocol::{
        INIT_MODE_FULL_COPY, INIT_MODE_SEED_COPY, INIT_MODE_SHARED_BASE,
    };

    assert_eq!(parse_lore_init_mode("full-copy"), Some(INIT_MODE_FULL_COPY));
    assert_eq!(
        parse_lore_init_mode("shared-base"),
        Some(INIT_MODE_SHARED_BASE)
    );
    assert_eq!(parse_lore_init_mode("seed-copy"), Some(INIT_MODE_SEED_COPY));
    assert_eq!(parse_lore_init_mode("other"), None);

    assert_eq!(
        parse_handoff_src("ws-child:/data/child-note.txt"),
        Some(("ws-child", "/data/child-note.txt"))
    );
    assert_eq!(
        parse_handoff_src("trash/ws-seed:/data/seed/cfg.txt"),
        Some(("trash/ws-seed", "/data/seed/cfg.txt"))
    );
    assert_eq!(parse_handoff_src(":/data/a"), None);
    assert_eq!(parse_handoff_src("ws-child:rel/path"), None);
    assert_eq!(parse_handoff_src("nocolon"), None);

    let mut out = [0u8; 256];
    let n = encode_exec_argv(
        b"lore",
        b"handoff ws-child:/data/child-note.txt /data/handed.txt",
        b"/",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n],
        b"handoff\0ws-child:/data/child-note.txt\0/data/handed.txt\0"
    );

    let n2 = encode_exec_argv(
        b"lore",
        b"handoff ws-child:/data/child-note.txt handed.txt",
        b"/data",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n2],
        b"handoff\0ws-child:/data/child-note.txt\0/data/handed.txt\0"
    );

    let n3 = encode_exec_argv(
        b"lore",
        b"init seed-copy tpl ws-seed /data/seed",
        b"/",
        &mut out,
    )
    .unwrap();
    assert_eq!(&out[..n3], b"init\0seed-copy\0tpl\0ws-seed\0/data/seed\0");
}

#[test]
fn lore_sync_archive_shadow_parsers_and_argv_encoding() {
    use apps::cmd::{encode_exec_argv, parse_sync_class};

    assert_eq!(parse_sync_class("sync"), Some(false));
    assert_eq!(parse_sync_class("local-only"), Some(true));
    assert_eq!(parse_sync_class("other"), None);

    let mut out = [0u8; 256];
    let n1 = encode_exec_argv(b"lore", b"sync mark cache local-only", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n1], b"sync\0mark\0/data/cache\0local-only\0");

    let n2 = encode_exec_argv(b"lore", b"sync class cache/draft.tmp", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n2], b"sync\0class\0/data/cache/draft.tmp\0");

    let n3 = encode_exec_argv(
        b"lore",
        b"archive export ws-a.sosa main",
        b"/mnt/disk",
        &mut out,
    )
    .unwrap();
    assert_eq!(&out[..n3], b"archive\0export\0/mnt/disk/ws-a.sosa\0main\0");

    let n4 = encode_exec_argv(
        b"lore",
        b"sync export-delta peer-b main peer-b.delta",
        b"/mnt/disk",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n4],
        b"sync\0export-delta\0peer-b\0main\0/mnt/disk/peer-b.delta\0"
    );

    let n5 = encode_exec_argv(
        b"lore",
        b"sync import-delta peer-b.delta shadow/peer-b",
        b"/mnt/disk",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n5],
        b"sync\0import-delta\0/mnt/disk/peer-b.delta\0shadow/peer-b\0"
    );

    let n6 = encode_exec_argv(b"lore", b"shadow mount peer-b.delta peer-b", b"/mnt/disk", &mut out)
        .unwrap();
    assert_eq!(&out[..n6], b"shadow\0mount\0/mnt/disk/peer-b.delta\0peer-b\0");
}

#[test]
fn quoted_arguments_preserve_spaces_operators_and_reject_unclosed() {
    use apps::cmd::{
        conditional_chain, encode_exec_argv, env_pack, expand_vars_with_args, has_unclosed_quote,
        is_help_opt, is_help_opt_bytes, parse_stage, split_pipes, unquote_single, Condition,
    };

    // Unclosed quote detection.
    assert!(has_unclosed_quote(b"echo \"unclosed"));
    assert!(has_unclosed_quote(b"echo 'unclosed"));
    assert!(has_unclosed_quote(b"echo \"ok\" 'bad"));
    assert!(!has_unclosed_quote(b"echo \"hello   world\""));
    assert!(!has_unclosed_quote(b"echo 'a \"b\" c'"));
    assert!(!has_unclosed_quote(b"echo \"a 'b' c\""));
    assert!(conditional_chain(b"echo \"unclosed").is_none());
    assert!(conditional_chain(b"echo 'unclosed").is_none());
    assert_eq!(split_pipes(b"echo 'unclosed", &mut [&b""[..]; 4]), 0);

    // Operators inside quotes stay literal; operators outside quotes still split.
    let chain = conditional_chain(b"echo \"a && b || c\" && echo 'x | y' | wc -c")
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(
        chain,
        vec![
            (Condition::Always, &b"echo \"a && b || c\""[..]),
            (Condition::Success, &b"echo 'x | y' | wc -c"[..]),
        ]
    );
    let mut stages = [&b""[..]; 4];
    let n = split_pipes(chain[1].1, &mut stages);
    assert_eq!(n, 2);
    assert_eq!(stages[0], b"echo 'x | y'");
    assert_eq!(stages[1], b"wc -c");

    // Redirection operators inside quotes are literal arguments, outside quotes are redirs.
    let mut arg_buf = [0u8; 128];
    let st = parse_stage(b"echo \"a > b < c\" > \"/tmp/out.txt\"", &mut arg_buf).unwrap();
    assert_eq!(st.cmd, b"echo");
    assert_eq!(st.args, b"\"a > b < c\"");
    assert_eq!(st.io.stdout, Some(&b"/tmp/out.txt"[..]));
    assert!(!st.io.append);
    assert!(parse_stage(b"echo \"unclosed", &mut arg_buf).is_none());
    assert!(parse_stage(b"echo hi > \"\"", &mut arg_buf).is_none());

    // Variable expansion: double quotes expand, single quotes stay literal.
    let mut env = [0u8; 64];
    let elen = env_pack(&[(b"WHO", b"world")], &mut env).unwrap();
    let mut exp = [0u8; 128];
    let en = expand_vars_with_args(b"echo \"hi $WHO\" '$WHO'", &env[..elen], b"", &mut exp).unwrap();
    assert_eq!(&exp[..en], b"echo \"hi world\" '$WHO'");

    // encode_exec_argv: quoted spaces, empty quotes, write, grep, test -z "".
    let mut out = [0u8; 128];
    let n = encode_exec_argv(b"echo", b"\"hello   world\"", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"hello   world\0");

    let n = encode_exec_argv(b"echo", b"'a | b'", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"a | b\0");

    let n = encode_exec_argv(b"echo", b"\"a b\" 'c d'", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"a b\0c d\0");

    let n = encode_exec_argv(b"echo", b"", b"/", &mut out).unwrap();
    assert_eq!(n, 0);

    let n = encode_exec_argv(b"echo", b"\"\"", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"\0");

    let n = encode_exec_argv(b"write", b"/tmp/q.txt \"hello   world\"", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"/tmp/q.txt\0hello   world\0");

    let n = encode_exec_argv(b"grep", b"\"hello   world\" /tmp/q.txt", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"hello   world\0/tmp/q.txt\0");

    let n = encode_exec_argv(b"test", b"-z \"\"", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-z\0\0");

    let n = encode_exec_argv(b"test", b"\"a b\" = 'a b'", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"a b\0=\0a b\0");

    assert!(encode_exec_argv(b"echo", b"\"unclosed", b"/", &mut out).is_none());

    // Single-token -h/--help must never be turned into paths or get implicit cwd appended.
    assert!(is_help_opt("-h") && is_help_opt("--help") && !is_help_opt("help"));
    assert!(is_help_opt_bytes(b"-h") && is_help_opt_bytes(b"--help") && !is_help_opt_bytes(b"help"));
    for cmd in [
        b"ls".as_slice(),
        b"cat",
        b"pwd",
        b"write",
        b"tr",
        b"cut",
        b"rm",
        b"mkdir",
    ] {
        for flag in [b"-h".as_slice(), b"--help"] {
            let n = encode_exec_argv(cmd, flag, b"/data", &mut out).unwrap();
            let mut expect = flag.to_vec();
            expect.push(0);
            assert_eq!(&out[..n], expect.as_slice(), "cmd={cmd:?} flag={flag:?}");
        }
    }

    // unquote_single for shell builtins.
    let mut ubuf = [0u8; 32];
    let un = unquote_single(b"\"hello   world\"", &mut ubuf).unwrap();
    assert_eq!(&ubuf[..un], b"hello   world");
    assert!(unquote_single(b"\"unclosed", &mut ubuf).is_none());
}

// ---------------------------------------------------------------------------
// Round 2A: $? & $VAR quote-aware expansion, 4-stage pipes, >> append, ; chain,
// history builtin dispatch, and /bin/top sort/key/selection helpers.
// ---------------------------------------------------------------------------

#[test]
fn expand_line_handles_exit_status_vars_quotes_and_lone_dollar() {
    use apps::cmd::{env_pack, expand_line};

    let mut env = [0u8; 128];
    let elen = env_pack(&[(b"GREET", b"hello"), (b"A_1", b"val")], &mut env).unwrap();
    let mut out = [0u8; 128];

    // Double quotes and unquoted expand $VAR, ${VAR}, $?, ${?}, and $1..$9.
    let n = expand_line(b"echo \"$GREET world\" $?", &env[..elen], b"", 0, &mut out).unwrap();
    assert_eq!(&out[..n], b"echo \"hello world\" 0");

    let n = expand_line(b"echo $? ${?} ${GREET}_$A_1 $1", &env[..elen], b"arg1", 127, &mut out)
        .unwrap();
    assert_eq!(&out[..n], b"echo 127 127 hello_val arg1");

    // Single quotes preserve everything literally ($?, $1, $VAR, ${VAR}).
    let n = expand_line(b"echo '$GREET $? $1 ${A_1}'", &env[..elen], b"arg1", 42, &mut out)
        .unwrap();
    assert_eq!(&out[..n], b"echo '$GREET $? $1 ${A_1}'");

    // Unset variable expands to empty string.
    let n = expand_line(b"echo [$MISSING] \"$MISSING\"", &env[..elen], b"", 0, &mut out).unwrap();
    assert_eq!(&out[..n], b"echo [] \"\"");

    // Lone '$' followed by space, end-of-line, quote, digit 0, or punctuation stays literal '$'.
    let n = expand_line(b"echo $ \"$ \" $0 $$ $!", &env[..elen], b"", 9, &mut out).unwrap();
    assert_eq!(&out[..n], b"echo $ \"$ \" $0 $$ $!");

    let n = expand_line(b"echo $", &env[..elen], b"", 9, &mut out).unwrap();
    assert_eq!(&out[..n], b"echo $");

    // Malformed brace expressions return None.
    assert!(expand_line(b"echo ${}", &env[..elen], b"", 0, &mut out).is_none());
    assert!(expand_line(b"echo ${UNCLOSED", &env[..elen], b"", 0, &mut out).is_none());
}

#[test]
fn multi_stage_pipelines_append_redirection_and_semicolon_chaining() {
    use apps::cmd::{
        classify, conditional_chain, parse_stage, split_pipes, Condition, ShellCmd, PIPELINE_MAX,
    };

    assert_eq!(PIPELINE_MAX, 4);
    assert_eq!(classify(b"history"), ShellCmd::History);

    // 3-stage and 4-stage pipelines succeed; 5-stage is rejected.
    let mut stages = [&b""[..]; PIPELINE_MAX];
    let n3 = split_pipes(b"cat /mnt/disk/a | sort | uniq", &mut stages);
    assert_eq!(n3, 3);
    assert_eq!(stages[..3], [b"cat /mnt/disk/a".as_slice(), b"sort", b"uniq"]);

    let n4 = split_pipes(b"cat /mnt/disk/a | grep \"x | y\" | sort | wc -l", &mut stages);
    assert_eq!(n4, 4);
    assert_eq!(
        stages,
        [
            b"cat /mnt/disk/a".as_slice(),
            b"grep \"x | y\"",
            b"sort",
            b"wc -l",
        ]
    );
    assert_eq!(split_pipes(b"a | b | c | d | e", &mut stages), 0);

    // Append redirection (spaced and attached) vs truncate, while quoted '>>' stays literal.
    let mut abuf = [0u8; 128];
    let st = parse_stage(b"echo hi >> /tmp/log.txt", &mut abuf).unwrap();
    assert_eq!(st.cmd, b"echo");
    assert_eq!(st.args, b"hi");
    assert_eq!(st.io.stdout, Some(b"/tmp/log.txt".as_slice()));
    assert!(st.io.append);

    let st = parse_stage(b"echo hi>>/tmp/log.txt", &mut abuf).unwrap();
    assert_eq!(st.cmd, b"echo");
    assert_eq!(st.args, b"hi");
    assert_eq!(st.io.stdout, Some(b"/tmp/log.txt".as_slice()));
    assert!(st.io.append);

    let st = parse_stage(b"cat</tmp/in>>/tmp/out", &mut abuf).unwrap();
    assert_eq!(st.cmd, b"cat");
    assert!(st.args.is_empty());
    assert_eq!(st.io.stdin, Some(b"/tmp/in".as_slice()));
    assert_eq!(st.io.stdout, Some(b"/tmp/out".as_slice()));
    assert!(st.io.append);

    let st = parse_stage(b"echo 'a >> b' > /tmp/trunc.txt", &mut abuf).unwrap();
    assert_eq!(st.cmd, b"echo");
    assert_eq!(st.args, b"'a >> b'");
    assert_eq!(st.io.stdout, Some(b"/tmp/trunc.txt".as_slice()));
    assert!(!st.io.append);

    assert!(parse_stage(b"echo hi >>> /tmp/out", &mut abuf).is_none());

    // Semicolon chaining: unconditional regardless of exit code, respects quotes, mixes with &&/||.
    let chain = conditional_chain(b"echo one ; echo two ; echo 'a ; b' && echo ok || echo fb")
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(
        chain,
        vec![
            (Condition::Always, b"echo one".as_slice()),
            (Condition::Always, b"echo two".as_slice()),
            (Condition::Always, b"echo 'a ; b'".as_slice()),
            (Condition::Success, b"echo ok".as_slice()),
            (Condition::Failure, b"echo fb".as_slice()),
        ]
    );

    // Trailing ';' terminates cleanly; 4-stage pipeline inside ';' chain succeeds.
    let trailing = conditional_chain(b"a | b | c | d ;").unwrap().collect::<Vec<_>>();
    assert_eq!(trailing, vec![(Condition::Always, b"a | b | c | d".as_slice())]);

    // Simulate execution: ';' runs even after a failing command, while '&&' skips.
    let mut status = 0u32;
    let mut ran = Vec::new();
    for (cond, cmd) in conditional_chain(b"fail && skip ; always ; echo $?").unwrap() {
        if cond.matches(status) {
            ran.push(cmd);
            status = u32::from(cmd == b"fail");
        }
    }
    assert_eq!(ran, [b"fail".as_slice(), b"always", b"echo $?"]);

    // Malformed ';' forms are rejected.
    for bad in [
        &b";"[..],
        b"; echo hi",
        b"echo a ;; echo b",
        b"echo a ; ; echo b",
        b"echo a ;;",
        b"echo a ; && echo b",
        b"echo a && ; echo b",
    ] {
        assert!(conditional_chain(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn top_sort_keys_and_workspace_selection_helpers() {
    use apps::cmd::{
        decode_top_key, move_ws_selection, sort_top_procs, TopKey, TopProcKey, TopSort,
    };
    use apps::line_edit::Esc;

    // 4-mode sort cycle (pid -> sys -> ipc -> pages -> pid) and Processes panel titles.
    assert_eq!(TopSort::Pid.next(), TopSort::Syscalls);
    assert_eq!(TopSort::Syscalls.next(), TopSort::Ipc);
    assert_eq!(TopSort::Ipc.next(), TopSort::Pages);
    assert_eq!(TopSort::Pages.next(), TopSort::Pid);
    for (sort, expected_title) in [
        (TopSort::Pid, "Processes [sort: pid]"),
        (TopSort::Syscalls, "Processes [sort: sys]"),
        (TopSort::Ipc, "Processes [sort: ipc]"),
        (TopSort::Pages, "Processes [sort: pages]"),
    ] {
        let title = core::str::from_utf8(sort.panel_title()).unwrap();
        assert_eq!(title, expected_title);
    }

    // Sorting order with deterministic PID ascending tie-breaker across all 4 modes.
    let keys = [
        TopProcKey { pid: 1, syscalls: 50, ipc_total: 20, mapped_pages: 14 },
        TopProcKey { pid: 6, syscalls: 200, ipc_total: 10, mapped_pages: 64 },
        TopProcKey { pid: 8, syscalls: 200, ipc_total: 90, mapped_pages: 22 },
        TopProcKey { pid: 2, syscalls: 10, ipc_total: 90, mapped_pages: 64 },
    ];
    let mut order = [0usize; 4];

    assert_eq!(sort_top_procs(&keys, TopSort::Pid, &mut order), 4);
    assert_eq!(order.map(|i| keys[i].pid), [1, 2, 6, 8]);

    assert_eq!(sort_top_procs(&keys, TopSort::Syscalls, &mut order), 4);
    assert_eq!(order.map(|i| keys[i].pid), [6, 8, 1, 2]);

    assert_eq!(sort_top_procs(&keys, TopSort::Ipc, &mut order), 4);
    assert_eq!(order.map(|i| keys[i].pid), [2, 8, 1, 6]);

    assert_eq!(sort_top_procs(&keys, TopSort::Pages, &mut order), 4);
    assert_eq!(order.map(|i| keys[i].pid), [2, 6, 8, 1]);

    // Interactive hotkey decoding (q/Q/Ctrl-C, r/R, s/S, j/k, ANSI Up/Down, f/F, h/H/?).
    let mut esc = Esc::Idle;
    assert_eq!(decode_top_key(&mut esc, b'q'), Some(TopKey::Quit));
    assert_eq!(decode_top_key(&mut esc, b'Q'), Some(TopKey::Quit));
    assert_eq!(decode_top_key(&mut esc, 0x03), Some(TopKey::Quit));
    assert_eq!(decode_top_key(&mut esc, b'r'), Some(TopKey::Refresh));
    assert_eq!(decode_top_key(&mut esc, b'R'), Some(TopKey::Refresh));
    assert_eq!(decode_top_key(&mut esc, b's'), Some(TopKey::CycleSort));
    assert_eq!(decode_top_key(&mut esc, b'j'), Some(TopKey::SelectNext));
    assert_eq!(decode_top_key(&mut esc, b'k'), Some(TopKey::SelectPrev));
    assert_eq!(decode_top_key(&mut esc, b'f'), Some(TopKey::ToggleFreeze));
    assert_eq!(decode_top_key(&mut esc, b'h'), Some(TopKey::ToggleHelp));
    assert_eq!(decode_top_key(&mut esc, b'H'), Some(TopKey::ToggleHelp));
    assert_eq!(decode_top_key(&mut esc, b'?'), Some(TopKey::ToggleHelp));
    assert_eq!(decode_top_key(&mut esc, 0x1b), None);
    assert_eq!(decode_top_key(&mut esc, b'['), None);
    assert_eq!(decode_top_key(&mut esc, b'B'), Some(TopKey::SelectNext));
    assert_eq!(decode_top_key(&mut esc, 0x1b), None);
    assert_eq!(decode_top_key(&mut esc, b'['), None);
    assert_eq!(decode_top_key(&mut esc, b'A'), Some(TopKey::SelectPrev));
    assert_eq!(esc, Esc::Idle);

    // Workspace selection clamping.
    assert_eq!(move_ws_selection(0, 0, 1), 0);
    assert_eq!(move_ws_selection(0, 3, -1), 0);
    assert_eq!(move_ws_selection(0, 3, 1), 1);
    assert_eq!(move_ws_selection(1, 3, 1), 2);
    assert_eq!(move_ws_selection(2, 3, 1), 2);
    assert_eq!(move_ws_selection(5, 2, 0), 1);
}

// ---------------------------------------------------------------------------
// Batch UX-1: ls multi-column layout + ANSI colors, echo -n argv, clean errors
// ---------------------------------------------------------------------------

#[test]
fn ls_multi_column_grid_and_colors() {
    use apps::cmd::{compute_ls_grid, ls_entry_color, LsGrid, LS_TERM_WIDTH};

    // Empty directory -> 0 rows.
    assert_eq!(
        compute_ls_grid(0, 0, LS_TERM_WIDTH),
        LsGrid {
            col_width: 4,
            cols: 1,
            rows: 0,
        }
    );

    // 37 commands in /bin with longest name "blake3sum" (9 chars):
    // col_width = 11, cols = 80 / 11 = 7, rows = ceil(37 / 7) = 6.
    assert_eq!(
        compute_ls_grid(37, 9, LS_TERM_WIDTH),
        LsGrid {
            col_width: 11,
            cols: 7,
            rows: 6,
        }
    );

    // Very short names clamp col_width to minimum 4; cols capped at entry_count.
    assert_eq!(
        compute_ls_grid(3, 1, LS_TERM_WIDTH),
        LsGrid {
            col_width: 4,
            cols: 3,
            rows: 1,
        }
    );

    // Very long entry falls back to 1 column (plain 1-per-line geometry).
    assert_eq!(
        compute_ls_grid(5, 85, LS_TERM_WIDTH),
        LsGrid {
            col_width: 87,
            cols: 1,
            rows: 5,
        }
    );

    // Color classification: cyan for read-only spaces (trash/, shadow/),
    // bold blue for ordinary directories, green for /bin & /pkg files, default for regular files.
    assert_eq!(ls_entry_color("/", b"trash/", true), Some(&b"\x1b[36m"[..]));
    assert_eq!(ls_entry_color("/", b"shadow/", true), Some(&b"\x1b[36m"[..]));
    assert_eq!(ls_entry_color("/", b"data/", true), Some(&b"\x1b[1;34m"[..]));
    assert_eq!(ls_entry_color("/", b"bin/", true), Some(&b"\x1b[1;34m"[..]));
    assert_eq!(ls_entry_color("/bin", b"dmesg", false), Some(&b"\x1b[32m"[..]));
    assert_eq!(ls_entry_color("/pkg", b"sum", false), Some(&b"\x1b[32m"[..]));
    assert_eq!(ls_entry_color("/pkg/@2", b"sum", false), Some(&b"\x1b[32m"[..]));
    assert_eq!(ls_entry_color("/data", b"note.txt", false), None);
    assert_eq!(ls_entry_color("/tmp", b"file", false), None);
}

#[test]
fn clean_vfs_error_messages_and_echo_dash_n_and_ls_one() {
    use apps::cmd::{encode_exec_argv, is_safe_path, vfs_err_msg};
    use sos_services::vfs_protocol::{
        ERR_BADPATH, ERR_CAP_DENIED, ERR_EXISTS, ERR_INVALID_ARG, ERR_ISDIR, ERR_NAMETOOLONG,
        ERR_NOENT, ERR_NOSPC, ERR_NOTDIR, ERR_ROFS, ERR_STORE,
    };

    assert_eq!(vfs_err_msg(ERR_NOENT), "no such file or directory");
    assert_eq!(vfs_err_msg(ERR_EXISTS), "file exists");
    assert_eq!(vfs_err_msg(ERR_ISDIR), "is a directory");
    assert_eq!(vfs_err_msg(ERR_NOTDIR), "not a directory");
    assert_eq!(vfs_err_msg(ERR_ROFS), "read-only file system");
    assert_eq!(vfs_err_msg(ERR_BADPATH), "invalid path");
    assert_eq!(vfs_err_msg(ERR_CAP_DENIED), "permission denied");
    assert_eq!(vfs_err_msg(ERR_STORE), "I/O error");
    assert_eq!(vfs_err_msg(ERR_NOSPC), "no space left on device");
    assert_eq!(vfs_err_msg(ERR_INVALID_ARG), "invalid argument");
    assert_eq!(vfs_err_msg(ERR_NAMETOOLONG), "name too long");

    assert!(is_safe_path("/safe"));
    assert!(is_safe_path("/safe/key.txt"));
    assert!(!is_safe_path("/safeguard"));
    assert!(!is_safe_path("/data/safe"));

    let mut out = [0u8; 64];
    let n = encode_exec_argv(b"echo", b"-n abc", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-n\0abc\0");
    let n = encode_exec_argv(b"echo", b"-n", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-n\0");
    let n = encode_exec_argv(b"echo", b"-n \"hello world\"", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-n\0hello world\0");
    let n = encode_exec_argv(b"echo", b"-nope", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-nope\0");
    let n = encode_exec_argv(b"ls", b"-1", b"/bin", &mut out).unwrap();
    assert_eq!(&out[..n], b"-1\0/bin\0");
    let n = encode_exec_argv(b"ls", b"-1 /tmp", b"/", &mut out).unwrap();
    assert_eq!(&out[..n], b"-1\0/tmp\0");
}

// ---------------------------------------------------------------------------
// Batch UX-2: df / free / uname / which helpers, cd / cd - (OLDPWD), unalias & help
// ---------------------------------------------------------------------------

#[test]
fn ux2_df_free_uname_and_help_width_helpers() {
    use apps::cmd::{
        classify, disk_capacity_kib, format_uname, parse_uname_args, FreeSummary, ShellCmd,
        UnameCmd, DF_HELP, FREE_HELP, HELP_LINES, UNAME_FLAG_ALL, UNAME_FLAG_M, UNAME_FLAG_R,
        UNAME_FLAG_S, UNAME_HELP, UPTIME_HELP, WHICH_HELP,
    };
    use sos_services::mm_protocol::MemInfo;

    // df disk capacity helper
    assert_eq!(disk_capacity_kib(0, 512), None);
    assert_eq!(disk_capacity_kib(131072, 0), None);
    assert_eq!(disk_capacity_kib(131072, 512), Some(65536));
    assert_eq!(disk_capacity_kib(16384, 512), Some(8192));

    // free memory summary helper
    let info = MemInfo {
        block_total: 9,
        block_used: 4,
        page_total: 512,
        page_used: 39,
        block_bytes_kib: 2048,
        page_bytes_kib: 4,
        reserved_pages: 98,
        committed_pages: 2185,
        capacity_pages: 7680,
    };
    let sum = FreeSummary::from_mem_info(&info);
    assert_eq!(sum.block_total_mib, 18);
    assert_eq!(sum.block_used_mib, 8);
    assert_eq!(sum.block_free_mib, 10);
    assert_eq!(sum.block_free, 5);
    assert_eq!(sum.page_total_kib, 2048);
    assert_eq!(sum.page_used_kib, 156);
    assert_eq!(sum.page_free_kib, 1892);
    assert_eq!(sum.page_free, 473);
    assert_eq!(sum.reserved_pages, 98);
    assert_eq!(sum.committed_pages, 2185);
    assert_eq!(sum.capacity_pages, 7680);
    assert_eq!(sum.avail_commit_pages, 5495);
    assert_eq!(sum.committed_kib, 8740);
    assert_eq!(sum.capacity_kib, 30720);
    assert_eq!(sum.avail_commit_kib, 21980);

    // Zero-slab edge case saturates cleanly
    let empty_mm = MemInfo {
        block_total: 9,
        block_used: 9,
        page_total: 0,
        page_used: 0,
        block_bytes_kib: 2048,
        page_bytes_kib: 4,
        reserved_pages: 0,
        committed_pages: 4608,
        capacity_pages: 4608,
    };
    let empty_sum = FreeSummary::from_mem_info(&empty_mm);
    assert_eq!(empty_sum.block_free_mib, 0);
    assert_eq!(empty_sum.page_free_kib, 0);

    // uname parser + formatter
    assert_eq!(parse_uname_args(&[]), Ok(UnameCmd::Print(UNAME_FLAG_S)));
    assert_eq!(parse_uname_args(&["-s"]), Ok(UnameCmd::Print(UNAME_FLAG_S)));
    assert_eq!(parse_uname_args(&["-r"]), Ok(UnameCmd::Print(UNAME_FLAG_R)));
    assert_eq!(parse_uname_args(&["-m"]), Ok(UnameCmd::Print(UNAME_FLAG_M)));
    assert_eq!(parse_uname_args(&["-a"]), Ok(UnameCmd::Print(UNAME_FLAG_ALL)));
    assert_eq!(
        parse_uname_args(&["-sr"]),
        Ok(UnameCmd::Print(UNAME_FLAG_S | UNAME_FLAG_R))
    );
    assert_eq!(parse_uname_args(&["-h"]), Ok(UnameCmd::Help));
    assert_eq!(parse_uname_args(&["--help"]), Ok(UnameCmd::Help));
    assert_eq!(parse_uname_args(&["-x"]), Err("-x"));
    assert_eq!(parse_uname_args(&["bogus"]), Err("bogus"));

    let mut ubuf = [0u8; 64];
    let n = format_uname(UNAME_FLAG_S, &mut ubuf);
    assert_eq!(&ubuf[..n], b"ScriptOS\n");
    let n = format_uname(UNAME_FLAG_R, &mut ubuf);
    assert_eq!(&ubuf[..n], b"0.2\n");
    let n = format_uname(UNAME_FLAG_M, &mut ubuf);
    assert_eq!(&ubuf[..n], b"riscv64\n");
    let n = format_uname(UNAME_FLAG_ALL, &mut ubuf);
    assert_eq!(&ubuf[..n], b"ScriptOS 0.2 riscv64 HiveBase\n");
    let n = format_uname(UNAME_FLAG_S | UNAME_FLAG_M, &mut ubuf);
    assert_eq!(&ubuf[..n], b"ScriptOS riscv64\n");

    // unalias builtin dispatch + shell help includes all UX-2 commands <= 78 cols
    assert_eq!(classify(b"unalias"), ShellCmd::Unalias);
    let shell_help: String = HELP_LINES.concat();
    for needle in [
        "df / free / uptime",
        "uname [-a|-s|-r|-m]",
        "which <cmd...>",
        "cd [path | -]",
        "alias / unalias",
        "history [-w|-c]",
        "Diagnostics:",
        "blktest",
    ] {
        assert!(shell_help.contains(needle), "shell help missing {needle:?}");
    }
    for (name, menu) in [
        ("df", DF_HELP),
        ("which", WHICH_HELP),
        ("free", FREE_HELP),
        ("uptime", UPTIME_HELP),
        ("uname", UNAME_HELP),
    ] {
        for (idx, line) in menu.lines().enumerate() {
            assert!(
                line.len() <= 78,
                "{name} help line {} exceeds 78 cols ({}): {:?}",
                idx + 1,
                line.len(),
                line
            );
        }
    }
}

#[test]
fn ux2_cd_and_oldpwd_planner_transitions() {
    use apps::cmd::{plan_cd, CdErr, CdPlan, SHELL_PATH_MAX};

    let mut out = [0u8; SHELL_PATH_MAX];

    // Bare `cd` targets `/data` (with runtime fallback to `/` if `/data` missing).
    let (plan, n) = plan_cd(b"/", b"", b"", &mut out).unwrap();
    assert_eq!(plan, CdPlan::DefaultDataOrRoot);
    assert_eq!(&out[..n], b"/data");

    // `cd -` before OLDPWD is set returns OldpwdNotSet.
    assert_eq!(plan_cd(b"/", b"", b"-", &mut out), Err(CdErr::OldpwdNotSet));

    // `cd /tmp` resolves normally.
    let (plan, n) = plan_cd(b"/data", b"/", b"/tmp", &mut out).unwrap();
    assert_eq!(plan, CdPlan::Path);
    assert_eq!(&out[..n], b"/tmp");

    // `cd -` after OLDPWD=/data resolves back to `/data` with Previous plan.
    let (plan, n) = plan_cd(b"/tmp", b"/data", b"-", &mut out).unwrap();
    assert_eq!(plan, CdPlan::Previous);
    assert_eq!(&out[..n], b"/data");

    // `cd -h` / `cd --help` returns Help plan.
    assert_eq!(plan_cd(b"/", b"", b"-h", &mut out), Ok((CdPlan::Help, 0)));
    assert_eq!(plan_cd(b"/", b"", b"--help", &mut out), Ok((CdPlan::Help, 0)));

    // Quoted path argument unquotes cleanly.
    let (plan, n) = plan_cd(b"/", b"", b"\"/data\"", &mut out).unwrap();
    assert_eq!(plan, CdPlan::Path);
    assert_eq!(&out[..n], b"/data");
}

// ---------------------------------------------------------------------------
// Batch UX-3: EditDoc + decode_edit_key, pager helpers, ws naming & 78-col help
// ---------------------------------------------------------------------------

#[test]
fn ux3_edit_doc_editing_navigation_scroll_and_capacity_clamp() {
    use apps::edit_ops::{decode_edit_key, EditDoc, EditKey, EDIT_BUF_CAP};
    use apps::line_edit::Esc;

    let mut doc = EditDoc::zeroed();
    assert_eq!(doc.len(), 0);
    assert!(doc.is_empty());
    assert_eq!(doc.line_count(), 1);
    assert_eq!(doc.cursor_row_col(), (0, 0));
    assert!(!doc.is_dirty());

    // Insert text, newline split, and reject control chars.
    for &b in b"hello" {
        assert!(doc.insert_byte(b));
    }
    assert!(!doc.insert_byte(0x01));
    assert!(!doc.insert_byte(0x7f));
    assert!(doc.insert_byte(b'\n'));
    for &b in b"world!" {
        assert!(doc.insert_byte(b));
    }
    assert!(doc.is_dirty());
    assert_eq!(doc.as_bytes(), b"hello\nworld!");
    assert_eq!(doc.line_count(), 2);
    assert_eq!(doc.cursor_row_col(), (1, 6));

    // Backspace deletes '!'; Home jumps to col 0; Backspace at line start joins lines.
    assert!(doc.backspace());
    assert_eq!(doc.as_bytes(), b"hello\nworld");
    doc.move_home();
    assert_eq!(doc.cursor_row_col(), (1, 0));
    assert!(doc.backspace());
    assert_eq!(doc.as_bytes(), b"helloworld");
    assert_eq!(doc.line_count(), 1);
    assert_eq!(doc.cursor_row_col(), (0, 5));

    // Re-split line, test End, Delete line-join, and arrow navigation across unequal line lengths.
    assert!(doc.insert_byte(b'\n'));
    assert_eq!(doc.as_bytes(), b"hello\nworld");
    assert!(doc.move_up());
    assert_eq!(doc.cursor_row_col(), (0, 0));
    doc.move_end();
    assert_eq!(doc.cursor_row_col(), (0, 5));
    assert!(doc.delete_at_cursor()); // deletes '\n' -> joins lines
    assert_eq!(doc.as_bytes(), b"helloworld");
    assert!(doc.insert_byte(b'\n'));

    // Load multi-line text with varying line lengths, verify Up/Down column clamping and viewport scroll.
    let mut big = Vec::new();
    for i in 0..40 {
        big.extend_from_slice(format!("line-{i:02}-payload\n").as_bytes());
    }
    assert!(doc.load(&big));
    assert!(!doc.is_dirty());
    assert_eq!(doc.cursor_row_col(), (0, 0));
    assert_eq!(doc.line_count(), 41);

    // Move to col 10 on line 0, then move down and page down / page up.
    for _ in 0..10 {
        assert!(doc.move_right());
    }
    assert_eq!(doc.cursor_row_col(), (0, 10));
    assert!(doc.move_down());
    assert_eq!(doc.cursor_row_col(), (1, 10));
    assert!(doc.move_left());
    assert_eq!(doc.cursor_row_col(), (1, 9));

    doc.page_down(22);
    doc.ensure_visible(22);
    assert_eq!(doc.cursor_row_col(), (23, 9));
    assert!(doc.top_line() <= 23 && 23 < doc.top_line() + 22);

    doc.page_up(22);
    doc.ensure_visible(22);
    assert_eq!(doc.cursor_row_col(), (1, 9));
    assert!(doc.top_line() <= 1 && 1 < doc.top_line() + 22);

    // Short line clamping: load "abcdef\nx\nabcdef", move down from col 5 -> col 1 -> col 1.
    assert!(doc.load(b"abcdef\nx\nabcdef"));
    for _ in 0..5 {
        assert!(doc.move_right());
    }
    assert_eq!(doc.cursor_row_col(), (0, 5));
    assert!(doc.move_down());
    assert_eq!(doc.cursor_row_col(), (1, 1));
    assert!(doc.move_down());
    assert_eq!(doc.cursor_row_col(), (2, 1));

    // Capacity clamp: loading > EDIT_BUF_CAP truncates and returns false; further insert returns false without dirtying.
    let oversized = vec![b'A'; EDIT_BUF_CAP + 32];
    assert!(!doc.load(&oversized));
    assert_eq!(doc.len(), EDIT_BUF_CAP);
    assert!(!doc.is_dirty());
    assert!(!doc.insert_byte(b'Z'));
    assert_eq!(doc.len(), EDIT_BUF_CAP);
    assert!(!doc.is_dirty());
    assert!(doc.delete_at_cursor());
    assert!(doc.is_dirty());
    doc.mark_saved();
    assert!(!doc.is_dirty());

    // Key decoder covers Ctrl-S/Q/L/A/E, Enter, Backspace, Tab, arrows, Home/End, Delete, PgUp/PgDn.
    let mut esc = Esc::Idle;
    assert_eq!(decode_edit_key(&mut esc, 0x13), Some(EditKey::Save));
    assert_eq!(decode_edit_key(&mut esc, 0x11), Some(EditKey::Quit));
    assert_eq!(decode_edit_key(&mut esc, 0x0c), Some(EditKey::Redraw));
    assert_eq!(decode_edit_key(&mut esc, 0x01), Some(EditKey::Home));
    assert_eq!(decode_edit_key(&mut esc, 0x05), Some(EditKey::End));
    assert_eq!(decode_edit_key(&mut esc, b'\r'), Some(EditKey::Enter));
    assert_eq!(decode_edit_key(&mut esc, b'\n'), Some(EditKey::Enter));
    assert_eq!(decode_edit_key(&mut esc, 0x7f), Some(EditKey::Backspace));
    assert_eq!(decode_edit_key(&mut esc, 0x09), Some(EditKey::Tab));
    assert_eq!(decode_edit_key(&mut esc, b'x'), Some(EditKey::Char(b'x')));
    for (seq, expected) in [
        (&b"\x1b[A"[..], EditKey::Up),
        (b"\x1b[B", EditKey::Down),
        (b"\x1b[C", EditKey::Right),
        (b"\x1b[D", EditKey::Left),
        (b"\x1b[H", EditKey::Home),
        (b"\x1b[F", EditKey::End),
        (b"\x1b[1~", EditKey::Home),
        (b"\x1b[3~", EditKey::Delete),
        (b"\x1b[4~", EditKey::End),
        (b"\x1b[5~", EditKey::PageUp),
        (b"\x1b[6~", EditKey::PageDown),
    ] {
        let mut got = None;
        for &b in seq {
            got = decode_edit_key(&mut esc, b);
        }
        assert_eq!(got, Some(expected), "seq={seq:?}");
        assert_eq!(esc, Esc::Idle);
    }
}

#[test]
fn ux3_pager_ws_naming_argv_and_help_width_checks() {
    use apps::cmd::{
        encode_exec_argv, pager_line_count, pager_line_slice, parse_ws_create_args,
        validate_ws_name, EDIT_HELP, HELP_LINES, MORE_HELP, WS_HELP,
    };

    // Pager line counting and range slicing.
    assert_eq!(pager_line_count(b""), 0);
    assert_eq!(pager_line_count(b"one"), 1);
    assert_eq!(pager_line_count(b"one\n"), 1);
    assert_eq!(pager_line_count(b"one\ntwo"), 2);
    assert_eq!(pager_line_count(b"one\ntwo\nthree\n"), 3);
    let sample = b"l1\nl2\nl3\nl4";
    assert_eq!(pager_line_slice(sample, 0, 2), (0, 6));
    assert_eq!(&sample[0..6], b"l1\nl2\n");
    assert_eq!(pager_line_slice(sample, 2, 4), (6, 11));
    assert_eq!(&sample[6..11], b"l3\nl4");
    assert_eq!(pager_line_slice(sample, 4, 6), (0, 0));

    // Workspace name validator and ws create argument parser.
    assert!(validate_ws_name("dev"));
    assert!(validate_ws_name("lab_01-a"));
    assert!(validate_ws_name("1234567890abcdef"));
    assert!(!validate_ws_name(""));
    assert!(!validate_ws_name("1234567890abcdefg")); // 17 chars
    assert!(!validate_ws_name("0"));
    assert!(!validate_ws_name("42"));
    assert!(!validate_ws_name("bad space"));
    assert!(!validate_ws_name("bad/slash"));

    assert_eq!(
        parse_ws_create_args(None, None, None),
        Some((shared::WS_CREATE_INTERACTIVE, None))
    );
    assert_eq!(
        parse_ws_create_args(Some("dev"), None, None),
        Some((shared::WS_CREATE_INTERACTIVE, Some("dev")))
    );
    assert_eq!(
        parse_ws_create_args(Some("--compute"), None, None),
        Some((shared::WS_CREATE_COMPUTE, None))
    );
    assert_eq!(
        parse_ws_create_args(Some("--compute"), Some("worker1"), None),
        Some((shared::WS_CREATE_COMPUTE, Some("worker1")))
    );
    assert_eq!(parse_ws_create_args(Some("--unknown"), None, None), None);
    assert_eq!(parse_ws_create_args(Some("123"), None, None), None);
    assert_eq!(parse_ws_create_args(Some("dev"), Some("extra"), None), None);

    // Relative path resolution & --help passthrough for more and edit.
    let mut out = [0u8; 128];
    let n = encode_exec_argv(b"more", b"notes.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data/notes.txt\0");
    let n = encode_exec_argv(b"edit", b"notes.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"/data/notes.txt\0");
    let n = encode_exec_argv(b"more", b"--help", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"--help\0");
    let n = encode_exec_argv(b"edit", b"--help", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"--help\0");

    // Verify all new/updated help texts strictly fit within 78 columns.
    let shell_help: String = HELP_LINES.concat();
    assert!(shell_help.contains("cat / more"));
    assert!(shell_help.contains("edit <path>"));
    assert!(shell_help.contains("Ctrl-] 0..7 / l"));
    assert!(WS_HELP.contains("attention <id|name> <w>"));
    assert!(apps::cmd::LORE_HELP.contains("gc "));
    for (name, menu) in [
        ("shell", shell_help.as_str()),
        ("ws", WS_HELP),
        ("lore", apps::cmd::LORE_HELP),
        ("more", MORE_HELP),
        ("edit", EDIT_HELP),
    ] {
        for (idx, line) in menu.lines().enumerate() {
            assert!(
                line.len() <= 78,
                "{name} help line {} exceeds 78 cols ({}): {:?}",
                idx + 1,
                line.len(),
                line
            );
        }
    }
}

#[test]
fn ws_attention_weight_parsing_and_opcode_mapping() {
    use apps::cmd::{parse_ws_attention, ws_sub_op};

    assert_eq!(parse_ws_attention("high"), Some(400));
    assert_eq!(parse_ws_attention("normal"), Some(100));
    assert_eq!(parse_ws_attention("low"), Some(50));
    assert_eq!(parse_ws_attention("1"), Some(1));
    assert_eq!(parse_ws_attention("150"), Some(150));
    assert_eq!(parse_ws_attention("10000"), Some(10_000));

    assert_eq!(parse_ws_attention(""), None);
    assert_eq!(parse_ws_attention("0"), None);
    assert_eq!(parse_ws_attention("10001"), None);
    assert_eq!(parse_ws_attention("999999"), None);
    assert_eq!(parse_ws_attention("-10"), None);
    assert_eq!(parse_ws_attention("urgent"), None);

    assert_eq!(ws_sub_op("attention"), Some(shared::WS_OP_SET_WEIGHT));
    assert_eq!(ws_sub_op("irqs"), Some(shared::WS_OP_SCHED_INFO));
}

// ---------------------------------------------------------------------------
// Foundation 3: trailing `&` background jobs, `jobs`, `fg`, `/bin/kill`,
// streaming pipeline argv encoding (`tr`/`cut` stdin), and 78-col help checks.
// ---------------------------------------------------------------------------

#[test]
fn foundation3_background_jobs_fg_kill_and_streaming_pipe_parsers() {
    use apps::cmd::{
        classify, conditional_chain, encode_exec_argv, parse_fg_arg, parse_jobs_arg,
        parse_kill_args, split_background, split_pipes, Condition, FgCmd, KillCmd, KillTarget,
        ShellCmd, HELP_LINES, KILL_HELP, PIPELINE_MAX,
    };

    // Builtin classification for `jobs` and `fg`.
    assert_eq!(classify(b"jobs"), ShellCmd::Jobs);
    assert_eq!(classify(b"fg"), ShellCmd::Fg);
    assert_eq!(classify(b"kill"), ShellCmd::Path);

    // Trailing `&` detection (quote-aware, rejects bare `&` / trailing `&&`).
    assert_eq!(split_background(b"sleep 10 &"), Some((&b"sleep 10"[..], true)));
    assert_eq!(split_background(b"sleep 10&"), Some((&b"sleep 10"[..], true)));
    assert_eq!(split_background(b"  sleep 5 &  "), Some((&b"sleep 5"[..], true)));
    assert_eq!(split_background(b"sleep 10"), Some((&b"sleep 10"[..], false)));
    assert_eq!(
        split_background(b"echo \"a &\""),
        Some((&b"echo \"a &\""[..], false))
    );
    assert_eq!(
        split_background(b"echo 'x &'"),
        Some((&b"echo 'x &'"[..], false))
    );
    assert_eq!(split_background(b""), Some((&b""[..], false)));
    assert_eq!(split_background(b"&"), None);
    assert_eq!(split_background(b"sleep 1 &&"), None);
    assert_eq!(split_background(b"sleep 1 & &"), None);

    // `sleep 10 & ; echo next` chains cleanly with conditional_chain.
    let chain = conditional_chain(b"sleep 10 & ; echo next")
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(
        chain,
        vec![
            (Condition::Always, &b"sleep 10 &"[..]),
            (Condition::Always, &b"echo next"[..]),
        ]
    );
    assert_eq!(split_background(chain[0].1), Some((&b"sleep 10"[..], true)));
    assert_eq!(split_background(chain[1].1), Some((&b"echo next"[..], false)));

    // 4-stage streaming pipeline parsing.
    let mut stages = [&b""[..]; PIPELINE_MAX];
    assert_eq!(
        split_pipes(b"cat /mnt/disk/big.txt | grep foo | tr a A | wc -l", &mut stages),
        4
    );

    // `tr` and `cut` 2-arg piped stdin forms must NOT treat 2nd arg as a path!
    let mut out = [0u8; 128];
    let n = encode_exec_argv(b"tr", b"abc ABC", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"abc\0ABC\0");
    let n = encode_exec_argv(b"cut", b"-f 2", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"-f\02\0");
    // 3-arg forms still resolve the 3rd path argument relative to cwd.
    let n = encode_exec_argv(b"tr", b"abc ABC file.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"abc\0ABC\0/data/file.txt\0");
    let n = encode_exec_argv(b"cut", b"-f 2 table.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..n], b"-f\02\0/data/table.txt\0");

    // `jobs` parser.
    assert_eq!(parse_jobs_arg(b""), Ok(false));
    assert_eq!(parse_jobs_arg(b"   "), Ok(false));
    assert_eq!(parse_jobs_arg(b"-h"), Ok(true));
    assert_eq!(parse_jobs_arg(b"--help"), Ok(true));
    assert_eq!(parse_jobs_arg(b"extra"), Err(()));

    // `fg` parser.
    assert_eq!(parse_fg_arg(b""), Ok(FgCmd::Latest));
    assert_eq!(parse_fg_arg(b"-h"), Ok(FgCmd::Help));
    assert_eq!(parse_fg_arg(b"--help"), Ok(FgCmd::Help));
    assert_eq!(parse_fg_arg(b"1"), Ok(FgCmd::Job(1)));
    assert_eq!(parse_fg_arg(b"%2"), Ok(FgCmd::Job(2)));
    assert_eq!(parse_fg_arg(b"0"), Err(()));
    assert_eq!(parse_fg_arg(b"%0"), Err(()));
    assert_eq!(parse_fg_arg(b"%"), Err(()));
    assert_eq!(parse_fg_arg(b"1 2"), Err(()));
    assert_eq!(parse_fg_arg(b"abc"), Err(()));

    // `/bin/kill` parser.
    assert_eq!(parse_kill_args(&["-h"]), Ok(KillCmd::Help));
    assert_eq!(parse_kill_args(&["--help"]), Ok(KillCmd::Help));
    assert_eq!(parse_kill_args(&["10"]), Ok(KillCmd::Kill(KillTarget::Pid(10))));
    assert_eq!(parse_kill_args(&["1"]), Ok(KillCmd::Kill(KillTarget::Pid(1))));
    assert_eq!(parse_kill_args(&["%1"]), Ok(KillCmd::Kill(KillTarget::Job(1))));
    assert_eq!(parse_kill_args(&["%7"]), Ok(KillCmd::Kill(KillTarget::Job(7))));
    assert_eq!(parse_kill_args(&[]), Err(()));
    assert_eq!(parse_kill_args(&["%0"]), Err(()));
    assert_eq!(parse_kill_args(&["%"]), Err(()));
    assert_eq!(parse_kill_args(&["%abc"]), Err(()));
    assert_eq!(parse_kill_args(&["-9", "10"]), Err(()));
    assert_eq!(parse_kill_args(&["10", "11"]), Err(()));

    // Help text presence and strict <= 78 column check.
    let shell_help: String = HELP_LINES.concat();
    for needle in ["kill <pid|%job>", "jobs / fg [job]", "cmd &"] {
        assert!(shell_help.contains(needle), "shell help missing {needle:?}");
    }
    for (name, menu) in [("shell", shell_help.as_str()), ("kill", KILL_HELP)] {
        for (idx, line) in menu.lines().enumerate() {
            assert!(
                line.len() <= 78,
                "{name} help line {} exceeds 78 cols ({}): {:?}",
                idx + 1,
                line.len(),
                line
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Foundation 5 & Cross-QEMU UDP Lore Sync: supervised service parser &
// L2 ETHERTYPE_LORE_SYNC (0x88B6) packet codec + chan_frame roundtrip.
// ---------------------------------------------------------------------------

#[test]
fn f5_supervised_service_parser_and_net_sync_l2_frame_codec() {
    use apps::cmd::{
        decode_net_sync_frame, encode_net_sync_frame, parse_supervised_service, CAPS_HELP,
        KILL_HELP, LORE_HELP, NET_SYNC_ETHERTYPE, NET_SYNC_FRAME_LEN, NET_SYNC_HDR_LEN,
        NET_SYNC_PKT_ACK, NET_SYNC_PKT_DATA, NET_SYNC_PKT_HELLO, NET_SYNC_ROLE_CLIENT,
        NET_SYNC_ROLE_SERVER, PS_HELP, WS_HELP,
    };
    use sos_services::chan_frame::{
        encode_frame, frame_count, FrameAssembler, CHAN_FRAME_MAX, MSG_ADVERTISE, MSG_DELTA,
        MSG_WANT,
    };

    // 1. Supervised service alias -> deterministic PID (3..=8) mapping; roots & shell rejected.
    assert_eq!(parse_supervised_service("reg"), Some((3, "service-ipc-reg")));
    assert_eq!(parse_supervised_service("ipc-reg"), Some((3, "service-ipc-reg")));
    assert_eq!(parse_supervised_service("store"), Some((4, "service-store")));
    assert_eq!(parse_supervised_service("blk"), Some((5, "service-blk")));
    assert_eq!(parse_supervised_service("vfs"), Some((6, "service-vfs")));
    assert_eq!(parse_supervised_service("asm"), Some((7, "service-assembler")));
    assert_eq!(parse_supervised_service("assembler"), Some((7, "service-assembler")));
    assert_eq!(parse_supervised_service("net"), Some((8, "service-net")));
    assert_eq!(parse_supervised_service("service-net"), Some((8, "service-net")));
    for bad in ["", "pm", "mm", "shell", "idle", "exec", "unknown"] {
        assert_eq!(parse_supervised_service(bad), None, "must reject {bad:?}");
    }

    // 2. HELLO & ACK 64B Ethernet frames roundtrip and validate bounds/roles/session_id.
    let mut eth = [0xAAu8; NET_SYNC_FRAME_LEN];
    assert_eq!(
        encode_net_sync_frame(
            NET_SYNC_PKT_HELLO,
            NET_SYNC_ROLE_CLIENT,
            0,
            0,
            0x4321,
            &[],
            &mut eth,
        ),
        Some(NET_SYNC_FRAME_LEN)
    );
    assert_eq!(&eth[0..6], &[0xFF; 6]);
    assert_eq!(u16::from_be_bytes([eth[12], eth[13]]), NET_SYNC_ETHERTYPE);
    let hello = decode_net_sync_frame(&eth).unwrap();
    assert_eq!(hello.pkt_kind, NET_SYNC_PKT_HELLO);
    assert_eq!(hello.sender_role, NET_SYNC_ROLE_CLIENT);
    assert_eq!(hello.session_id, 0x4321);
    assert_eq!(hello.subframe_len, 0);

    assert_eq!(
        encode_net_sync_frame(
            NET_SYNC_PKT_ACK,
            NET_SYNC_ROLE_SERVER,
            MSG_WANT,
            7,
            0x4321,
            &[],
            &mut eth,
        ),
        Some(NET_SYNC_FRAME_LEN)
    );
    let ack = decode_net_sync_frame(&eth).unwrap();
    assert_eq!(ack.pkt_kind, NET_SYNC_PKT_ACK);
    assert_eq!(ack.sender_role, NET_SYNC_ROLE_SERVER);
    assert_eq!(ack.chan_msg_kind, MSG_WANT);
    assert_eq!(ack.seq, 7);
    assert_eq!(ack.session_id, 0x4321);

    // Reject zero session_id, invalid role/kind, DATA with empty/>32B payload, HELLO/ACK with payload.
    assert!(encode_net_sync_frame(NET_SYNC_PKT_HELLO, NET_SYNC_ROLE_CLIENT, 0, 0, 0, &[], &mut eth).is_none());
    assert!(encode_net_sync_frame(99, NET_SYNC_ROLE_CLIENT, 0, 0, 1, &[], &mut eth).is_none());
    assert!(encode_net_sync_frame(NET_SYNC_PKT_HELLO, 99, 0, 0, 1, &[], &mut eth).is_none());
    assert!(encode_net_sync_frame(NET_SYNC_PKT_DATA, NET_SYNC_ROLE_SERVER, MSG_DELTA, 0, 1, &[], &mut eth).is_none());
    assert!(encode_net_sync_frame(NET_SYNC_PKT_DATA, NET_SYNC_ROLE_SERVER, MSG_DELTA, 0, 1, &[0u8; 33], &mut eth).is_none());
    assert!(encode_net_sync_frame(NET_SYNC_PKT_ACK, NET_SYNC_ROLE_CLIENT, MSG_DELTA, 0, 1, &[1], &mut eth).is_none());
    assert!(decode_net_sync_frame(&eth[..NET_SYNC_HDR_LEN - 1]).is_none());
    let mut wrong_etype = eth;
    wrong_etype[12..14].copy_from_slice(&0x88B5u16.to_be_bytes());
    assert!(decode_net_sync_frame(&wrong_etype).is_none());

    // 3. Multi-frame chan_frame payload (e.g. 500-byte SOSDLT delta) over L2 NetSyncPacket stream.
    let mut delta_payload = [0u8; 500];
    for (i, slot) in delta_payload.iter_mut().enumerate() {
        *slot = (i.wrapping_mul(31) ^ 0x5C) as u8;
    }
    let total = frame_count(delta_payload.len()).unwrap();
    let mut asm = FrameAssembler::new();
    let mut reassembled = [0u8; 512];
    let mut cframe = [0u8; CHAN_FRAME_MAX];
    let mut completed = None;
    for seq in 0..total {
        let flen = encode_frame(MSG_DELTA, &delta_payload, seq, &mut cframe).unwrap();
        encode_net_sync_frame(
            NET_SYNC_PKT_DATA,
            NET_SYNC_ROLE_SERVER,
            MSG_DELTA,
            seq,
            0x1357,
            &cframe[..flen],
            &mut eth,
        )
        .unwrap();
        let pkt = decode_net_sync_frame(&eth).unwrap();
        assert_eq!(pkt.pkt_kind, NET_SYNC_PKT_DATA);
        assert_eq!(pkt.chan_msg_kind, MSG_DELTA);
        assert_eq!(pkt.seq, seq);
        completed = asm
            .push(&pkt.subframe[..pkt.subframe_len as usize], &mut reassembled)
            .unwrap();
    }
    let (done_kind, done_len) = completed.expect("delta stream should complete");
    assert_eq!(done_kind, MSG_DELTA);
    assert_eq!(&reassembled[..done_len], &delta_payload[..]);

    // Also verify empty payload (0 bytes) single-frame roundtrip over L2 NetSyncPacket.
    let flen0 = encode_frame(MSG_ADVERTISE, &[], 0, &mut cframe).unwrap();
    encode_net_sync_frame(
        NET_SYNC_PKT_DATA,
        NET_SYNC_ROLE_SERVER,
        MSG_ADVERTISE,
        0,
        0x2468,
        &cframe[..flen0],
        &mut eth,
    )
    .unwrap();
    let pkt0 = decode_net_sync_frame(&eth).unwrap();
    let mut asm0 = FrameAssembler::new();
    assert_eq!(
        asm0.push(&pkt0.subframe[..pkt0.subframe_len as usize], &mut reassembled),
        Ok(Some((MSG_ADVERTISE, 0)))
    );

    // 4. Verify updated help strings include new subcommands and stay <= 78 cols.
    assert!(LORE_HELP.contains("sync serve-net [br]"));
    assert!(LORE_HELP.contains("sync pull-net <br>"));
    assert!(CAPS_HELP.contains("supervise-fault <svc>"));
    assert!(PS_HELP.contains("ps stats 9"));
    assert!(KILL_HELP.contains("protected <= 9"));
    assert!(WS_HELP.contains("Grow workspace RAM by N x 2 MiB blocks"));
}

#[test]
fn adr_t1_and_net_tools_cli_parsers_and_help_widths() {
    use apps::cmd::{
        encode_exec_argv, parse_curl_args, parse_dns_args, parse_http_url, parse_ipv4_addr,
        parse_ipv4_cidr, parse_netstat_args, parse_ping_args, CurlArgErr, CurlCmd, DnsCmd,
        HttpUrlErr, NetstatCmd, ParsedHttpUrl, PingCmd, CURL_HELP, DNS_HELP, ENV_HELP,
        IFCONFIG_HELP, NETSTAT_HELP, PING_HELP,
    };

    // 1. All 6 new/upgraded help menus fit strictly inside <= 78 columns.
    for (name, menu) in [
        ("env", ENV_HELP),
        ("ifconfig", IFCONFIG_HELP),
        ("ping", PING_HELP),
        ("dns", DNS_HELP),
        ("curl", CURL_HELP),
        ("netstat", NETSTAT_HELP),
    ] {
        for (idx, line) in menu.lines().enumerate() {
            assert!(
                line.len() <= 78,
                "{name} help line {} exceeds 78 cols ({}): {:?}",
                idx + 1,
                line.len(),
                line
            );
        }
    }

    // 2. IPv4 literal & CIDR parsing.
    assert_eq!(parse_ipv4_addr("10.0.2.15"), Some([10, 0, 2, 15]));
    assert_eq!(parse_ipv4_addr("0.0.0.0"), Some([0, 0, 0, 0]));
    assert_eq!(parse_ipv4_addr("256.0.0.1"), None);
    assert_eq!(parse_ipv4_addr("10.0.2"), None);
    assert_eq!(parse_ipv4_addr("10.01.2.3"), None);
    assert_eq!(parse_ipv4_cidr("10.0.2.15/24"), Some(([10, 0, 2, 15], 24)));
    assert_eq!(parse_ipv4_cidr("0.0.0.0/24"), None);
    assert_eq!(parse_ipv4_cidr("10.0.2.15/33"), None);

    // 3. HTTP URL & curl CLI parser (including MVP https rejection & relative -o path encoding).
    assert_eq!(
        parse_http_url("http://example.sos:8080/status?x=1"),
        Ok(ParsedHttpUrl {
            host: "example.sos",
            port: 8080,
            path: "/status?x=1",
        })
    );
    assert_eq!(
        parse_http_url("example.sos"),
        Ok(ParsedHttpUrl {
            host: "example.sos",
            port: 80,
            path: "/",
        })
    );
    assert_eq!(
        parse_http_url("https://example.sos/"),
        Err(HttpUrlErr::UnsupportedHttps)
    );
    assert_eq!(
        parse_curl_args(&["-s", "-i", "-o", "/tmp/out.txt", "http://example.sos/"]),
        Ok(CurlCmd::Run(apps::cmd::CurlOpts {
            url: ParsedHttpUrl {
                host: "example.sos",
                port: 80,
                path: "/",
            },
            silent: true,
            include_headers: true,
            head_only: false,
            fail_on_error: false,
            timeout_ms: 3000,
            out_path: Some("/tmp/out.txt"),
        }))
    );
    assert_eq!(
        parse_curl_args(&["https://example.sos/"]),
        Err(CurlArgErr::UnsupportedHttps)
    );

    let mut encoded = [0u8; 256];
    let n = encode_exec_argv(
        b"curl",
        b"-s -o page.txt http://example.sos/",
        b"/tmp",
        &mut encoded,
    )
    .unwrap();
    assert_eq!(
        &encoded[..n],
        b"-s\0-o\0/tmp/page.txt\0http://example.sos/\0"
    );

    // 4. ping / dns / netstat parsers.
    assert_eq!(
        parse_ping_args(&["-c", "2", "-W", "500", "-s", "64", "10.0.2.2"]),
        Ok(PingCmd::Run(apps::cmd::PingOpts {
            target: "10.0.2.2",
            count: 2,
            timeout_ms: 500,
            payload_len: 64,
        }))
    );
    assert!(parse_ping_args(&["-c", "0", "10.0.2.2"]).is_err());
    assert_eq!(
        parse_dns_args(&["api.sos", "@10.0.2.3"]),
        Ok(DnsCmd::Resolve {
            host: "api.sos",
            server: [10, 0, 2, 3],
        })
    );
    assert_eq!(parse_dns_args(&["cache"]), Ok(DnsCmd::Cache));
    assert_eq!(parse_dns_args(&["flush"]), Ok(DnsCmd::Flush));
    assert_eq!(
        parse_dns_args(&["server", "10.0.2.3"]),
        Ok(DnsCmd::ServerSet([10, 0, 2, 3]))
    );
    assert_eq!(parse_netstat_args(&[]), Ok(NetstatCmd::Compact));
    assert_eq!(parse_netstat_args(&["-a"]), Ok(NetstatCmd::Full));
    assert_eq!(parse_netstat_args(&["-i"]), Ok(NetstatCmd::Full));
}

#[test]
fn adr_t6_shell_and_shutdown_cli_parsers_and_help_width() {
    use apps::cmd::{
        parse_shell_args, parse_shutdown_args, ShellArgErr, ShellCliMode, ShutdownCmd, HELP_LINES,
        POWEROFF_HELP, SHELL_HELP, SHUTDOWN_HELP,
    };

    for (label, text) in [
        ("SHELL_HELP", SHELL_HELP),
        ("SHUTDOWN_HELP", SHUTDOWN_HELP),
        ("POWEROFF_HELP", POWEROFF_HELP),
    ] {
        for line in text.lines() {
            assert!(
                line.len() <= 78,
                "{label} line exceeds 78 cols ({}): {line}",
                line.len()
            );
        }
    }
    for block in HELP_LINES {
        for line in block.lines() {
            assert!(
                line.len() <= 78,
                "HELP_LINES exceeds 78 cols ({}): {line}",
                line.len()
            );
        }
    }

    assert_eq!(parse_shell_args(&[]), Ok(ShellCliMode::Interactive));
    assert_eq!(parse_shell_args(&["-i"]), Ok(ShellCliMode::Interactive));
    assert_eq!(parse_shell_args(&["-h"]), Ok(ShellCliMode::Help));
    assert_eq!(parse_shell_args(&["--help"]), Ok(ShellCliMode::Help));
    assert_eq!(
        parse_shell_args(&["-c", "echo a; echo b", "x", "y"]),
        Ok(ShellCliMode::Command {
            script: "echo a; echo b",
            args_start: 2,
        })
    );
    assert_eq!(
        parse_shell_args(&["/tmp/test.sos", "p1"]),
        Ok(ShellCliMode::ScriptFile {
            path: "/tmp/test.sos",
            args_start: 1,
        })
    );
    assert_eq!(
        parse_shell_args(&["-c"]),
        Err(ShellArgErr::MissingCommandString)
    );
    assert_eq!(
        parse_shell_args(&["-z"]),
        Err(ShellArgErr::UnknownOption)
    );

    assert_eq!(parse_shutdown_args(&[]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["now"]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["-P"]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["--poweroff"]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["-P", "now"]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["--poweroff", "now"]), Ok(ShutdownCmd::PowerOff));
    assert_eq!(parse_shutdown_args(&["-h"]), Ok(ShutdownCmd::Help));
    assert_eq!(parse_shutdown_args(&["--help"]), Ok(ShutdownCmd::Help));
    assert_eq!(parse_shutdown_args(&["help"]), Ok(ShutdownCmd::Help));
    assert!(parse_shutdown_args(&["later"]).is_err());
}

#[test]
fn adr_t9_lsdev_cli_parser_labels_and_help_width() {
    use apps::cmd::{dev_class_label, dev_owner_label, parse_lsdev_args, LsdevCmd, LSDEV_HELP};

    for line in LSDEV_HELP.lines() {
        assert!(
            line.chars().count() <= 78,
            "LSDEV_HELP line exceeds 78 columns: {line:?}"
        );
    }
    assert_eq!(parse_lsdev_args(&[]), Ok(LsdevCmd::List { verbose: false }));
    assert_eq!(
        parse_lsdev_args(&["-v"]),
        Ok(LsdevCmd::List { verbose: true })
    );
    assert_eq!(
        parse_lsdev_args(&["--verbose"]),
        Ok(LsdevCmd::List { verbose: true })
    );
    assert_eq!(parse_lsdev_args(&["-h"]), Ok(LsdevCmd::Help));
    assert_eq!(parse_lsdev_args(&["--help"]), Ok(LsdevCmd::Help));
    assert_eq!(parse_lsdev_args(&["help"]), Ok(LsdevCmd::Help));
    assert!(parse_lsdev_args(&["-x"]).is_err());

    assert_eq!(dev_class_label(shared::dev_info::DEV_CLASS_UART), "uart16550");
    assert_eq!(dev_class_label(shared::dev_info::DEV_CLASS_PLIC), "riscv-plic");
    assert_eq!(dev_class_label(shared::dev_info::DEV_CLASS_VIRTIO_NET), "virtio-net");
    assert_eq!(dev_class_label(shared::dev_info::DEV_CLASS_VIRTIO_BLK), "virtio-blk");
    assert_eq!(dev_class_label(shared::dev_info::DEV_CLASS_VIRTIO_OTHER), "virtio-dev");
    assert_eq!(dev_class_label(0xFF), "unknown");

    assert_eq!(dev_owner_label(shared::dev_info::DEV_OWNER_HS), "hs");
    assert_eq!(dev_owner_label(0), "ws");
    assert_eq!(dev_owner_label(shared::dev_info::DEV_OWNER_NONE), "unassigned");
}

#[test]
fn adr_t7_pie_aslr_proc_maps_and_commitment_help_widths() {
    use apps::cmd::{CAPS_HELP, FREE_HELP, PS_HELP};
    use sos_services::aslr::{AslrStream, EntropyQuality, PIE_ASLR_MAX_VA, PIE_ASLR_MIN_VA};
    use sos_services::pm_protocol::{decode_proc_maps_reply, encode_proc_maps_reply, ProcMapInfo};

    for (label, help) in [
        ("FREE_HELP", FREE_HELP),
        ("PS_HELP", PS_HELP),
        ("CAPS_HELP", CAPS_HELP),
    ] {
        for line in help.lines() {
            assert!(
                line.chars().count() <= 78,
                "{label} line exceeds 78 columns: {line:?}"
            );
        }
    }

    let mut stream = AslrStream::init_degraded(0, 999_111, 0x8520_1000);
    let b1 = stream.next_pie_base(0x7368_656C, 10);
    let b2 = stream.next_pie_base(0x7368_656C, 20);
    assert_ne!(b1, b2);
    assert!((PIE_ASLR_MIN_VA..PIE_ASLR_MAX_VA).contains(&b1));
    assert!((PIE_ASLR_MIN_VA..PIE_ASLR_MAX_VA).contains(&b2));

    let info = ProcMapInfo {
        pie_base: b1,
        mapped_pages: 31,
        reserved_pages: 14,
        stack_grows: 2,
        tag: 0x7368_656C,
        entropy: EntropyQuality::DegradedNoEntropy as u8,
        is_pie: true,
    };
    let mut payload = [0u8; 32];
    encode_proc_maps_reply(&mut payload, shared::Error::Success, Some(&info));
    assert_eq!(decode_proc_maps_reply(&payload), Ok(info));
}

#[test]
fn mount_builtins_help_widths_and_lore_oci_argv_path_resolution() {
    use apps::cmd::{
        classify, encode_exec_argv, ShellCmd, HELP_LINES, LORE_HELP, MOUNT_HELP, PKG_HELP,
        UMOUNT_HELP,
    };

    assert_eq!(classify(b"mount"), ShellCmd::Mount);
    assert_eq!(classify(b"umount"), ShellCmd::Umount);

    for (label, help) in [
        ("HELP_LINES[0]", HELP_LINES[0]),
        ("LORE_HELP", LORE_HELP),
        ("PKG_HELP", PKG_HELP),
        ("MOUNT_HELP", MOUNT_HELP),
        ("UMOUNT_HELP", UMOUNT_HELP),
    ] {
        for line in help.lines() {
            assert!(
                line.chars().count() <= 78,
                "{label} line exceeds 78 columns: {line:?}"
            );
        }
    }

    let mut out = [0u8; 512];
    let n1 = encode_exec_argv(
        b"lore",
        b"oci pack-tar l1 out/layer1.tar --symlink bin=usr/bin --whiteout etc/secret.conf",
        b"/tmp/work",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n1],
        b"oci\0pack-tar\0/tmp/work/l1\0/tmp/work/out/layer1.tar\0--symlink\0bin=usr/bin\0--whiteout\0etc/secret.conf\0"
    );

    let n2 = encode_exec_argv(
        b"lore",
        b"oci ingest img.ocim l1.tar sub/l2.tar --inject-etc --fallback-sh",
        b"/data/oci",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n2],
        b"oci\0ingest\0/data/oci/img.ocim\0/data/oci/l1.tar\0/data/oci/sub/l2.tar\0--inject-etc\0--fallback-sh\0"
    );

    let n3 = encode_exec_argv(
        b"lore",
        b"oci inspect img.ocim usr/bin -l",
        b"/data/oci",
        &mut out,
    )
    .unwrap();
    assert_eq!(&out[..n3], b"oci\0inspect\0/data/oci/img.ocim\0usr/bin\0-l\0");

    let n4 = encode_exec_argv(
        b"lore",
        b"oci cat img.ocim etc/sos-oci-release",
        b"/data/oci",
        &mut out,
    )
    .unwrap();
    assert_eq!(
        &out[..n4],
        b"oci\0cat\0/data/oci/img.ocim\0etc/sos-oci-release\0"
    );
}

#[test]
fn mt_linux_apps_cli_parsers_argv_mergesort_and_lz4_codec() {
    use apps::cmd::{encode_exec_argv, SHELL_PATH_MAX};
    use apps::mt_logic::{
        dedup_sorted_indices, derive_lz4_dst_path, format_du_size, grep_line_matches,
        line_spans_u32, lz4_compress_block, lz4_decompress_block, merge_sorted_runs,
        parse_blake3_args, parse_blake3_manifest_line, parse_du_args, parse_grep_args,
        parse_lz4_args, parse_sort_args, parse_stress_args, sort_chunk_indices, Blake3ArgErr,
        Blake3Cmd, DuArgErr, DuCmd, GrepArgErr, GrepCmd, Lz4Cmd, SortCmd, StressCmd,
        StressOpts, BLAKE3SUM_HELP, DU_HELP, GREP_HELP, LZ4_BLOCK_SIZE, LZ4_HASH_SLOTS,
        LZ4_HELP, MT_DEFAULT_JOBS, SORT_HELP, STRESS_HELP,
    };

    // 1. All 6 multi-threaded app help menus fit strictly within <= 78 columns.
    for (label, help) in [
        ("GREP_HELP", GREP_HELP),
        ("BLAKE3SUM_HELP", BLAKE3SUM_HELP),
        ("SORT_HELP", SORT_HELP),
        ("DU_HELP", DU_HELP),
        ("LZ4_HELP", LZ4_HELP),
        ("STRESS_HELP", STRESS_HELP),
    ] {
        for line in help.lines() {
            assert!(
                line.chars().count() <= 78,
                "{label} line exceeds 78 columns ({}): {line:?}",
                line.chars().count()
            );
        }
    }

    // 2. Shell encode_exec_argv path normalization & flag preservation.
    let mut out = [0u8; 256];
    let ng = encode_exec_argv(b"grep", b"-rni -j 4 -e -pat sub a.txt", b"/data", &mut out).unwrap();
    assert_eq!(&out[..ng], b"-rni\0-j\04\0-e\0-pat\0/data/sub\0/data/a.txt\0");

    let nb = encode_exec_argv(b"blake3sum", b"-r -j 4 tree", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..nb], b"-r\0-j\04\0/tmp/tree\0");

    let ns = encode_exec_argv(b"sort", b"-nru -j 4 nums.txt", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..ns], b"-nru\0-j\04\0/tmp/nums.txt\0");

    // `du`: bare `du` & `du -sh` inject cwd; `du -h sub` resolves `sub`; `du --help` does NOT inject cwd!
    let nd0 = encode_exec_argv(b"du", b"", b"/data", &mut out).unwrap();
    assert_eq!(&out[..nd0], b"/data\0");
    let nd1 = encode_exec_argv(b"du", b"-sh -j 4", b"/data", &mut out).unwrap();
    assert_eq!(&out[..nd1], b"-sh\0-j\04\0/data\0");
    let nd2 = encode_exec_argv(b"du", b"-h sub", b"/data", &mut out).unwrap();
    assert_eq!(&out[..nd2], b"-h\0/data/sub\0");
    let ndh = encode_exec_argv(b"du", b"--help", b"/data", &mut out).unwrap();
    assert_eq!(&out[..ndh], b"--help\0");

    let nl = encode_exec_argv(b"lz4", b"-df -j 4 pkg.lz4 pkg.bin", b"/tmp", &mut out).unwrap();
    assert_eq!(&out[..nl], b"-df\0-j\04\0/tmp/pkg.lz4\0/tmp/pkg.bin\0");

    // 3. grep parser & matcher.
    assert_eq!(parse_grep_args(&["--help"]), Ok(GrepCmd::Help));
    assert_eq!(parse_grep_args(&["-h"]), Ok(GrepCmd::Help));
    let GrepCmd::Run(go) = parse_grep_args(&["-rni", "-j", "6", "-e", "-err", "/a", "/b"]).unwrap()
    else {
        panic!("expected GrepCmd::Run");
    };
    assert!(go.recursive && go.line_number && go.ignore_case && !go.count_only && !go.files_with_matches);
    assert_eq!(go.jobs, 6);
    assert_eq!(go.pattern, "-err");
    assert_eq!(&go.paths[..go.path_count], ["/a", "/b"]);
    assert_eq!(parse_grep_args(&["-z", "pat"]), Err(GrepArgErr::UnknownOption(b'z')));
    assert!(grep_line_matches(b"Fatal ERROR\r", b"error", true));
    assert!(!grep_line_matches(b"Fatal ERROR\r", b"error", false));

    // 4. blake3sum parser & manifest line parser.
    let Blake3Cmd::Run(bo) = parse_blake3_args(&["-c", "-j", "3", "/tmp/sums.b3"]).unwrap() else {
        panic!("expected Blake3Cmd::Run");
    };
    assert!(bo.check && !bo.recursive && bo.jobs == 3 && bo.path_count == 1);
    assert_eq!(parse_blake3_args(&["-r", "-c", "/tmp"]), Err(Blake3ArgErr::Usage));
    let sample_hex = b"af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262  /tmp/empty\r";
    let (digest, mpath) = parse_blake3_manifest_line(sample_hex).unwrap().unwrap();
    assert_eq!(digest, *blake3::hash(b"").as_bytes());
    assert_eq!(mpath, b"/tmp/empty");
    assert_eq!(parse_blake3_manifest_line(b"  # comment"), Ok(None));
    assert!(parse_blake3_manifest_line(b"badline").is_err());

    // 5. sort parser + multi-chunk merge sort + deduplication.
    let SortCmd::Run(so) = parse_sort_args(&["-nru", "-j", "4", "/tmp/in"]).unwrap() else {
        panic!("expected SortCmd::Run");
    };
    assert!(so.numeric && so.reverse && so.unique && so.jobs == 4 && so.path == Some("/tmp/in"));
    let raw_lines = b" 42 beta\n-7 neg\n42 beta\n100 top\n0 zero\n7 pos\n-7 neg\n9 mid\n";
    let mut spans = [(0u32, 0u32); 16];
    let line_cnt = line_spans_u32(raw_lines, &mut spans);
    assert_eq!(line_cnt, 8);
    let mut idx_a = [0u16, 1, 2, 3, 4, 5, 6, 7];
    let mut idx_b = [0u16; 8];
    sort_chunk_indices(raw_lines, &spans[..8], &mut idx_a[0..4], &mut idx_b[0..4], true, false);
    sort_chunk_indices(raw_lines, &spans[..8], &mut idx_a[4..8], &mut idx_b[4..8], true, false);
    merge_sorted_runs(
        raw_lines,
        &spans[..8],
        &idx_a[0..4],
        &idx_a[4..8],
        &mut idx_b[0..8],
        true,
        false,
    );
    let uniq_cnt = dedup_sorted_indices(raw_lines, &spans[..8], &mut idx_b[0..8], true);
    let rendered: Vec<&[u8]> = idx_b[..uniq_cnt]
        .iter()
        .map(|&i| &raw_lines[spans[i as usize].0 as usize..spans[i as usize].1 as usize])
        .collect();
    assert_eq!(
        rendered,
        vec![
            &b"-7 neg"[..],
            b"0 zero",
            b"7 pos",
            b"9 mid",
            b" 42 beta",
            b"42 beta",
            b"100 top",
        ]
    );

    // 6. du parser (`-h` human-readable, `--help` help) & size formatting.
    assert_eq!(parse_du_args(&["--help"]), Ok(DuCmd::Help));
    let DuCmd::Run(do_h) = parse_du_args(&["-sh"]).unwrap() else {
        panic!("expected DuCmd::Run");
    };
    assert!(do_h.summarize && do_h.human && !do_h.raw_bytes && do_h.jobs == MT_DEFAULT_JOBS);
    assert_eq!(parse_du_args(&["-sa", "/tmp"]), Err(DuArgErr::Usage));
    let mut sbuf = [0u8; 24];
    assert_eq!(format_du_size(512, false, true, &mut sbuf), b"512");
    assert_eq!(format_du_size(512, false, false, &mut sbuf), b"1");
    assert_eq!(format_du_size(512, true, false, &mut sbuf), b"512B");
    assert_eq!(format_du_size(1536, true, false, &mut sbuf), b"1.5K");
    assert_eq!(format_du_size(2 * 1024 * 1024, true, false, &mut sbuf), b"2.0M");

    // 7. lz4 parser, default path derivation, and zero-heap block LZ4 roundtrip (RLE + mixed + incompressible).
    let Lz4Cmd::Run(lo) = parse_lz4_args(&["-t", "-j", "4", "/tmp/a.lz4"]).unwrap() else {
        panic!("expected Lz4Cmd::Run");
    };
    assert!(lo.decompress && lo.test_only && lo.jobs == 4 && lo.dst.is_none());
    let mut dbuf = [0u8; SHELL_PATH_MAX];
    let clen = derive_lz4_dst_path(b"/tmp/data.bin", false, &mut dbuf).unwrap();
    assert_eq!(&dbuf[..clen], b"/tmp/data.bin.lz4");
    let dlen = derive_lz4_dst_path(b"/tmp/data.bin.lz4", true, &mut dbuf).unwrap();
    assert_eq!(&dbuf[..dlen], b"/tmp/data.bin");
    assert!(derive_lz4_dst_path(b"/tmp/noext", true, &mut dbuf).is_none());

    let mut payload = [0u8; LZ4_BLOCK_SIZE];
    for i in 0..payload.len() {
        // High repetition + RLE runs + varied phrases across full 8 KiB block
        payload[i] = if i % 64 < 40 {
            b'A' + ((i / 64) % 4) as u8
        } else {
            b"ScriptOS-SMP-LZ4-Block!"[i % 23]
        };
    }
    let mut dict = [0u16; LZ4_HASH_SLOTS];
    let mut comp = [0u8; LZ4_BLOCK_SIZE];
    let comp_len = lz4_compress_block(&payload, &mut comp[..LZ4_BLOCK_SIZE - 1], &mut dict)
        .expect("compressible 8 KiB block must compress smaller than raw");
    assert!(comp_len < payload.len() / 2, "comp_len={comp_len}");
    let mut decomp = [0u8; LZ4_BLOCK_SIZE];
    let dec_len = lz4_decompress_block(&comp[..comp_len], &mut decomp).unwrap();
    assert_eq!(dec_len, payload.len());
    assert_eq!(&decomp[..], &payload[..]);

    // High-entropy pseudo-random block returns None when dst is capped to raw_len - 1.
    let mut noisy = [0u8; 512];
    let mut x = 0x1234_5678_9ABC_DEF0u64;
    for b in &mut noisy {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x & 0xFF) as u8;
    }
    let mut tiny_dst = [0u8; 511];
    assert!(lz4_compress_block(&noisy, &mut tiny_dst, &mut dict).is_none());
    // Corrupted offset=0 stream is cleanly rejected.
    assert!(lz4_decompress_block(&[0x11, b'X', 0x00, 0x00], &mut decomp).is_err());

    // 8. stress parser.
    assert_eq!(
        parse_stress_args(&[]),
        Ok(StressCmd::Run(StressOpts {
            cpu_threads: 2,
            mem_threads: 1,
            futex_threads: 2,
            io_threads: 1,
            duration_ms: 400,
            short: false,
        }))
    );
    assert_eq!(
        parse_stress_args(&["-c", "4", "-f", "2", "-t", "1500", "-s"]),
        Ok(StressCmd::Run(StressOpts {
            cpu_threads: 4,
            mem_threads: 0,
            futex_threads: 2,
            io_threads: 0,
            duration_ms: 1500,
            short: true,
        }))
    );
    assert!(parse_stress_args(&["-c", "0", "-m", "0"]).is_err());
    assert!(parse_stress_args(&["-c", "8", "-m", "8"]).is_err());
}

#[test]
fn shell_paste_comments_long_argv_and_tui_csi_absorption() {
    use apps::cmd::{
        conditional_chain, decode_top_key, encode_exec_argv, strip_shell_comment, Condition, TopKey,
    };
    use apps::edit_ops::{decode_edit_key, EditKey};
    use apps::line_edit::{Esc, LINE_CAP};

    // 1. POSIX quote-aware `#` comment stripping (including apostrophes inside comments).
    assert_eq!(strip_shell_comment(b"# don't fail on apostrophe"), b"");
    assert_eq!(strip_shell_comment(b"   # indented comment"), b"   ");
    assert_eq!(
        strip_shell_comment(b"echo \"# keep\" '# also keep' foo#bar # trailing 'quote"),
        b"echo \"# keep\" '# also keep' foo#bar "
    );
    assert_eq!(strip_shell_comment(b"mkdir /tmp/a;#after_semi"), b"mkdir /tmp/a;");

    // `conditional_chain` yields empty iterator for comment-only line even with unmatched `'` in comment.
    let items: Vec<(Condition, &[u8])> = conditional_chain(b"  # don't parse me")
        .expect("comment line with apostrophe must not trigger unclosed quote")
        .collect();
    assert!(items.is_empty());

    let items2: Vec<(Condition, &[u8])> =
        conditional_chain(b"echo \"#1\" && ls /tmp # run after && don't choke")
            .expect("inline comment after pipeline")
            .collect();
    assert_eq!(
        items2,
        vec![
            (Condition::Always, b"echo \"#1\"".as_slice()),
            (Condition::Success, b"ls /tmp".as_slice()),
        ]
    );

    // 2. Long > 300-byte single token argument encodes cleanly in `encode_exec_argv`.
    let payload = "A".repeat(340);
    let arg_str = format!("/tmp/demo/a.txt \"{payload}\"");
    let mut argv_out = [0u8; 1024];
    let total = encode_exec_argv(b"write", arg_str.as_bytes(), b"/", &mut argv_out)
        .expect("340-byte quoted write payload must encode within LINE_CAP=512");
    assert_eq!(&argv_out[..total], format!("/tmp/demo/a.txt\0{payload}\0").as_bytes());
    assert_eq!(LINE_CAP, 512);

    // 3. `edit` and `top` decoders absorb Bracketed Paste & private CSI without leaking letters.
    let mut esc = Esc::Idle;
    let mut edit_keys = Vec::new();
    for &b in b"\x1b[200~hi\x1b[201~\x1bOA" {
        if let Some(k) = decode_edit_key(&mut esc, b) {
            edit_keys.push(k);
        }
    }
    assert_eq!(
        edit_keys,
        vec![EditKey::Char(b'h'), EditKey::Char(b'i'), EditKey::Up]
    );

    let mut top_esc = Esc::Idle;
    let mut top_keys = Vec::new();
    for &b in b"\x1b[?1049h\x1b[200~\x1b[201~\x1bOA\x1b[1;5Bq" {
        if let Some(k) = decode_top_key(&mut top_esc, b) {
            top_keys.push(k);
        }
    }
    assert_eq!(top_keys, vec![TopKey::SelectPrev, TopKey::Quit]);
}

#[test]
fn fastfetch_cli_parser_formatting_dual_color_logo_and_80col_bounds() {
    use apps::fastfetch_logic::{
        format_bytes_iec_2dec, format_fastfetch_uptime, parse_fastfetch_args, pct_ansi_color,
        push_compact_u64, render_fastfetch, usage_percent, visible_columns, AccentColor, BufWriter,
        ColorMode, FastfetchArgErr, FastfetchCmd, FastfetchOpts, FastfetchSnapshot, LogoStyle,
        WsRunMode, FASTFETCH_HELP, LOGO_SCRIPTOS, LOGO_SMALL, LOGO_WIDTH,
    };

    // 1. Help text <= 78 cols & ScriptOS dual-color logo rows strictly 26 cols with valid bitmasks.
    for (idx, line) in FASTFETCH_HELP.lines().enumerate() {
        assert!(
            line.len() <= 78,
            "FASTFETCH_HELP line {} exceeds 78 cols ({}): {:?}",
            idx + 1,
            line.len(),
            line
        );
    }
    assert_eq!(LOGO_WIDTH, 26);
    for line in &LOGO_SCRIPTOS {
        assert_eq!(line.text.len(), LOGO_WIDTH);
        assert!(u64::from(line.white_mask) < (1u64 << LOGO_WIDTH));
    }
    for line in &LOGO_SMALL {
        assert_eq!(line.text.len(), LOGO_WIDTH);
        assert!(u64::from(line.white_mask) < (1u64 << LOGO_WIDTH));
    }
    let logo_joined: String = LOGO_SCRIPTOS
        .iter()
        .map(|l| core::str::from_utf8(l.text).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(logo_joined.contains("HS | VS | VU"));
    assert!(logo_joined.contains("Hive::Lore"));
    assert!(logo_joined.contains("W^X  PIE"));

    // 2. CLI argument parsing (including ScriptOS defaults and backward-compatible aliases).
    assert_eq!(parse_fastfetch_args(&["--help"]), Ok(FastfetchCmd::Help));
    assert_eq!(parse_fastfetch_args(&["-h"]), Ok(FastfetchCmd::Help));
    assert_eq!(
        parse_fastfetch_args(&[]),
        Ok(FastfetchCmd::Run(FastfetchOpts {
            show_all: false,
            logo: LogoStyle::ScriptOs,
            accent: AccentColor::Cyan,
            color_mode: ColorMode::Auto,
        }))
    );
    assert_eq!(
        parse_fastfetch_args(&["-a", "-l", "small"]),
        Ok(FastfetchCmd::Run(FastfetchOpts {
            show_all: true,
            logo: LogoStyle::Small,
            accent: AccentColor::Cyan,
            color_mode: ColorMode::Auto,
        }))
    );
    assert_eq!(
        parse_fastfetch_args(&["-l", "orb", "-c", "red"]),
        Ok(FastfetchCmd::Run(FastfetchOpts {
            show_all: false,
            logo: LogoStyle::ScriptOs,
            accent: AccentColor::Red,
            color_mode: ColorMode::Auto,
        }))
    );
    assert_eq!(
        parse_fastfetch_args(&["-l", "hive"]),
        Ok(FastfetchCmd::Run(FastfetchOpts {
            show_all: false,
            logo: LogoStyle::Small,
            accent: AccentColor::Cyan,
            color_mode: ColorMode::Auto,
        }))
    );
    assert_eq!(
        parse_fastfetch_args(&["--logo=none", "--color=green", "--pipe"]),
        Ok(FastfetchCmd::Run(FastfetchOpts {
            show_all: false,
            logo: LogoStyle::None,
            accent: AccentColor::Green,
            color_mode: ColorMode::Never,
        }))
    );
    assert_eq!(parse_fastfetch_args(&["-l"]), Err(FastfetchArgErr::MissingValue));
    assert_eq!(parse_fastfetch_args(&["-l", "bogus"]), Err(FastfetchArgErr::InvalidLogo));
    assert_eq!(parse_fastfetch_args(&["-c", "orange"]), Err(FastfetchArgErr::InvalidColor));
    assert_eq!(parse_fastfetch_args(&["--nope"]), Err(FastfetchArgErr::UnknownOption));

    // 3. 2-decimal IEC size, compact metric scaling & uptime formatting.
    let mut tmp = [0u8; 64];
    let fmt_sz = |b: u64, buf: &mut [u8; 64]| -> String {
        let mut w = BufWriter::new(buf);
        format_bytes_iec_2dec(b, &mut w);
        core::str::from_utf8(w.as_bytes()).unwrap().to_string()
    };
    assert_eq!(fmt_sz(512 * 297, &mut tmp), "148.50 KiB");
    assert_eq!(fmt_sz(18 * 1024 * 1024 + 512 * 1024, &mut tmp), "18.50 MiB");
    assert_eq!(fmt_sz(16 * 1024 * 1024 * 1024, &mut tmp), "16.00 GiB");
    assert!(fmt_sz(u64::MAX, &mut tmp).len() <= 11);

    let fmt_compact = |v: u64, buf: &mut [u8; 64]| -> String {
        let mut w = BufWriter::new(buf);
        push_compact_u64(v, &mut w);
        core::str::from_utf8(w.as_bytes()).unwrap().to_string()
    };
    assert_eq!(fmt_compact(1_420, &mut tmp), "1420");
    assert_eq!(fmt_compact(25_600, &mut tmp), "25k");
    assert_eq!(fmt_compact(4_200_000, &mut tmp), "4M");
    assert!(fmt_compact(u64::MAX, &mut tmp).len() <= 4);

    assert_eq!(usage_percent(4, 100), 4);
    assert_eq!(usage_percent(39, 100), 39);
    assert_eq!(pct_ansi_color(4), b"\x1b[32m");
    assert_eq!(pct_ansi_color(65), b"\x1b[33m");
    assert_eq!(pct_ansi_color(85), b"\x1b[31m");

    let fmt_up = |secs: u64, buf: &mut [u8; 64]| -> String {
        let mut w = BufWriter::new(buf);
        format_fastfetch_uptime(secs * 10_000_000, 10_000_000, &mut w);
        core::str::from_utf8(w.as_bytes()).unwrap().to_string()
    };
    assert_eq!(fmt_up(14, &mut tmp), "14 secs");
    assert_eq!(fmt_up(120, &mut tmp), "2 mins");
    assert_eq!(fmt_up(135, &mut tmp), "2 mins, 15 secs");
    assert_eq!(fmt_up(3660, &mut tmp), "1 hour, 1 min");

    // 4. Side-by-side ScriptOS dual-color logo & native architectural telemetry <= 80 cols.
    let mut snap = FastfetchSnapshot::empty();
    snap.user[..4].copy_from_slice(b"user");
    snap.user_len = 4;
    snap.ws_name[..3].copy_from_slice(b"ws0");
    snap.ws_name_len = 3;
    snap.ws_count = 3;
    snap.ws_fg_count = 1;
    snap.ws_daemon_count = 1;
    snap.ws_frozen_count = 1;
    snap.ws_compute_count = 1;
    snap.ws_mode = WsRunMode::Foreground;
    snap.ws_eff_weight = 400;
    snap.ws_last_hart = 2;
    snap.ws_migrations = 19;
    snap.dev_count = 11;
    snap.total_irqs = 1_420;
    snap.uptime_ticks = 125 * 10_000_000;
    snap.action_count = 3;
    snap.env_base_rev = 2;
    snap.mem_used_bytes = 18 * 1024 * 1024 + 512 * 1024;
    snap.mem_total_bytes = 32 * 1024 * 1024;
    snap.commit_used_bytes = 4 * 1024 * 1024 + 256 * 1024;
    snap.commit_total_bytes = 60 * 1024 * 1024;
    snap.discardable_kib = 128;
    snap.disk_used_bytes = 297 * 512;
    snap.disk_total_bytes = 16 * 1024 * 1024;
    snap.lore_vol_total_bytes = 32 * 1024 * 1024;
    snap.lore_live_objects = 92;
    snap.branch[..4].copy_from_slice(b"keep");
    snap.branch_len = 4;
    snap.branch_dirty = 2;
    snap.active_arena = 1;
    snap.proc_count = 11;
    snap.thread_count = 17;
    snap.isa_rv64gc = 14;
    snap.isa_rv64v = 2;
    snap.isa_accel = 1;
    snap.active_pkgs = 4;
    snap.active_realms = 3;
    snap.cache_slots_used = 32;
    snap.cache_slots_cap = 256;
    snap.cache_hits = 410;
    snap.cache_misses = 12;
    snap.cache_evictions = 0;
    snap.net_present = true;
    snap.net_up = true;
    snap.net_virtio = true;
    snap.base_caps = 0x03;
    snap.grant_count = 2;
    snap.allow_experimental = true;

    let mut out = [0u8; 6144];
    let opts_color = FastfetchOpts {
        show_all: true,
        logo: LogoStyle::ScriptOs,
        accent: AccentColor::Cyan,
        color_mode: ColorMode::Always,
    };
    let n_col = render_fastfetch(&snap, &opts_color, true, &mut out);
    let col_str = core::str::from_utf8(&out[..n_col]).unwrap();
    // Contains dual-color bright white + cyan ANSI, green percentage, 2x8 background palette blocks.
    assert!(col_str.contains("\x1b[1;37m"));
    assert!(col_str.contains("\x1b[1;36m"));
    assert!(col_str.contains("\x1b[40m   \x1b[41m   "));
    assert!(col_str.contains("\x1b[100m   \x1b[101m   "));

    for (idx, raw_line) in col_str.lines().enumerate() {
        let cols = visible_columns(raw_line.as_bytes());
        assert!(
            cols <= 80,
            "rendered fastfetch line {} exceeds 80 visible cols ({}): {:?}",
            idx + 1,
            cols,
            raw_line
        );
    }

    let strip_ansi = |s: &str| -> String {
        let bytes = s.as_bytes();
        let mut plain = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'[' {
                i += 2;
                while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                    i += 1;
                }
                i += 1;
            } else {
                plain.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(plain).unwrap()
    };
    let plain_from_col = strip_ansi(col_str);
    assert!(plain_from_col.contains("HS | VS | VU"));
    assert!(plain_from_col.contains("Hive::Lore"));
    assert!(plain_from_col.contains("W^X  PIE"));
    assert!(plain_from_col.contains("user@ws0"));
    assert!(plain_from_col.contains("OS: ScriptOS 0.2 riscv64 (M/HS/VS/VU)"));
    assert!(plain_from_col.contains("Host: QEMU Virt FDT (512 MiB, 11 devs, 1420 IRQs)"));
    assert!(plain_from_col.contains("Hypervisor: HiveBase hgatp (3ws: 1fg/1dmn/1frz/1c)"));
    assert!(plain_from_col.contains("Workspace: ws0 [FG] (wt=400, h2, mig=19)"));
    assert!(plain_from_col.contains("Kernel: sos-kernel 0.2 (28 syscalls, Sv39 W^X)"));
    assert!(plain_from_col.contains("Shell: sos-shell 0.2 (56 PIEs, 3 act, env r2)"));
    assert!(plain_from_col.contains("CPU: RV64GC (4 harts, Attention SMP) @ 10 MHz"));
    assert!(plain_from_col.contains("Memory: 18.50 MiB / 32.00 MiB (58%)"));
    assert!(plain_from_col.contains("Commit: 4.25 MiB / 60.00 MiB (7%, E2 128K)"));
    assert!(plain_from_col.contains("Lore CAS: 148.50 KiB / 16.00 MiB (1%) [keep@a1 +2]"));
    assert!(plain_from_col.contains("Threads: 11 procs / 17 thr (14gc 2v 1acc)"));
    assert!(plain_from_col.contains("Packages: 4 cordis (3 realms), 8 svc, 56 bin"));
    assert!(plain_from_col.contains("Lore Vol: 32.00 MiB dual-arena (92 live CAS)"));
    assert!(plain_from_col.contains("Tier Cache: 32/256p (hit=410 miss=12 ev=0)"));
    assert!(plain_from_col.contains("Network: 10.0.2.15/24 (eth0 up, virtio)"));
    assert!(plain_from_col.contains("Security: W^X ASLR, caps=0x03 grants=2 exp=on"));

    // 5. `-l none --pipe` produces zero ANSI escapes and starts directly with user@ws0.
    let opts_none = FastfetchOpts {
        show_all: false,
        logo: LogoStyle::None,
        accent: AccentColor::Cyan,
        color_mode: ColorMode::Never,
    };
    let n_plain = render_fastfetch(&snap, &opts_none, false, &mut out);
    let plain_str = core::str::from_utf8(&out[..n_plain]).unwrap();
    assert!(!plain_str.contains('\x1b'));
    assert!(
        plain_str.starts_with("user@ws0\n--------\nOS: ScriptOS 0.2 riscv64 (M/HS/VS/VU)\n")
    );

    // 6. Extreme numeric / string saturation stress test across all logo styles <= 80 cols.
    let mut max_snap = FastfetchSnapshot::empty();
    max_snap.user = *b"superlongusernam";
    max_snap.user_len = 16;
    max_snap.ws_name = *b"workspace_alpha0";
    max_snap.ws_name_len = 16;
    max_snap.ws_count = 8;
    max_snap.ws_fg_count = 8;
    max_snap.ws_daemon_count = 8;
    max_snap.ws_frozen_count = 8;
    max_snap.ws_compute_count = 8;
    max_snap.ws_mode = WsRunMode::Quarantine;
    max_snap.ws_eff_weight = u16::MAX;
    max_snap.ws_last_hart = 63;
    max_snap.ws_migrations = u32::MAX;
    max_snap.cpu_count = 64;
    max_snap.host_ram_mib = u32::MAX;
    max_snap.timebase_hz = u32::MAX;
    max_snap.dev_count = u8::MAX;
    max_snap.total_irqs = u64::MAX;
    max_snap.uptime_ticks = u64::MAX;
    max_snap.action_count = u8::MAX;
    max_snap.env_base_rev = u32::MAX;
    max_snap.mem_used_bytes = u64::MAX;
    max_snap.mem_total_bytes = u64::MAX;
    max_snap.commit_used_bytes = u64::MAX;
    max_snap.commit_total_bytes = u64::MAX;
    max_snap.discardable_kib = u64::MAX;
    max_snap.disk_used_bytes = u64::MAX;
    max_snap.disk_total_bytes = u64::MAX;
    max_snap.lore_vol_total_bytes = u64::MAX;
    max_snap.lore_live_objects = u32::MAX;
    max_snap.branch = *b"feature-extremely-longbr";
    max_snap.branch_len = 24;
    max_snap.branch_dirty = u32::MAX;
    max_snap.active_arena = 1;
    max_snap.proc_count = u16::MAX;
    max_snap.thread_count = u16::MAX;
    max_snap.isa_rv64gc = u16::MAX;
    max_snap.isa_rv64v = u16::MAX;
    max_snap.isa_wasm32 = u16::MAX;
    max_snap.isa_accel = u16::MAX;
    max_snap.active_pkgs = u16::MAX;
    max_snap.active_realms = 16;
    max_snap.cache_slots_used = u16::MAX;
    max_snap.cache_slots_cap = u16::MAX;
    max_snap.cache_hits = u32::MAX;
    max_snap.cache_misses = u32::MAX;
    max_snap.cache_evictions = u32::MAX;
    max_snap.net_present = true;
    max_snap.net_up = false;
    max_snap.net_virtio = true;
    max_snap.ipv4 = [255, 255, 255, 255];
    max_snap.prefix_len = 32;
    max_snap.base_caps = u32::MAX;
    max_snap.grant_count = u8::MAX;
    max_snap.allow_experimental = false;

    for logo in [LogoStyle::ScriptOs, LogoStyle::Small, LogoStyle::None] {
        let n_max = render_fastfetch(
            &max_snap,
            &FastfetchOpts {
                show_all: true,
                logo,
                accent: AccentColor::Magenta,
                color_mode: ColorMode::Always,
            },
            true,
            &mut out,
        );
        let max_str = core::str::from_utf8(&out[..n_max]).unwrap();
        for (idx, line) in max_str.lines().enumerate() {
            let cols = visible_columns(line.as_bytes());
            assert!(
                cols <= 80,
                "max_snap ({:?}) line {} exceeds 80 visible cols ({}): {:?}",
                logo,
                idx + 1,
                cols,
                strip_ansi(line)
            );
        }
    }
}
