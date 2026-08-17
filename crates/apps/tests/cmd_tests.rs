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
    // 与 sos-services lib.rs 的 bin_protocol::BIN_APPS 一致性抽查：13 命令
    // （M2 12 + W1 的 ws 第 13 槽）的 tag 唯一、VA 槽对齐（run.sh 打包与
    // 常量表互指的 host 侧锚点）。
    use sos_services::bin_protocol::{BIN_APPS, BIN_CACHE_BASE, BIN_SLOT};
    assert_eq!(BIN_APPS.len(), 13);
    let mut seen = [0u32; 13];
    for (i, a) in BIN_APPS.iter().enumerate() {
        assert_eq!(a.va, BIN_CACHE_BASE + i * BIN_SLOT);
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
