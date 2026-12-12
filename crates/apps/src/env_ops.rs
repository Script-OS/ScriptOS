//! `/bin/env` —— `ADR-T1 (D116/D103)` 轻量三层版本化环境变量工具（4 KiB W^X PIE）。
//!
//! 三层分工：
//! - **Layer 1 (`Workspace Base`)**：存储在受保护分支元数据 `/pkg/@env`（经 `service-vfs`
//!   `CMD_WS_ENV_LOAD` / `CMD_WS_ENV_COMMIT` 单调 `revision: u32` CAS 读写，随 Lore 快照/回滚/冷重启保持一致）；
//! - **Layer 2 (`Session Overlay`)**：Shell 会话内存覆盖集与删除墓碑集（`export` / `unset`）；
//! - **Layer 3 (`Process Read-Only Snapshot`)**：当前进程只读启动页 `startup::NATIVE_VA + ARGV_SIZE`
//!   上的规范化 ASCII 升序快照。
//!
//! 所有标准输出均经 `sos_app::write` 流式写出，原生支持 `env | grep ...` 4 KiB 内核流式管道。

use crate::cmd::{is_help_flag, vfs_err_name, ARGC_MAX, ENV_HELP};
use shared::startup::{env_get, ARGV_SIZE, ENV_SIZE, NATIVE_VA};
use sos_services::app_vfs::Client;
use sos_services::console::{putdec, putstr};
use sos_services::vfs_protocol::ERR_ENV_CONFLICT;
use sos_services::ws_env::{
    canonical_set, canonical_unset, encode_canonical, iter_packed, validate_key,
};

struct EnvScratch {
    base: [u8; ENV_SIZE],
    eff: [u8; ENV_SIZE],
}

struct EnvScratchCell(core::cell::UnsafeCell<EnvScratch>);
unsafe impl Sync for EnvScratchCell {}

static SCRATCH: EnvScratchCell = EnvScratchCell(core::cell::UnsafeCell::new(EnvScratch {
    base: [0; ENV_SIZE],
    eff: [0; ENV_SIZE],
}));

fn out_str(s: &str) {
    sos_app::write(s.as_bytes());
}

fn out_bytes(b: &[u8]) {
    sos_app::write(b);
}

fn out_u32(mut v: u32) {
    let mut buf = [0u8; 12];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    sos_app::write(&buf[i..]);
}

/// 读取本进程只读启动页中的 Layer 3 快照并规范化到 `out`，返回字节长度。
fn load_layer3_snapshot(out: &mut [u8; ENV_SIZE]) -> usize {
    // SAFETY: PM 在启动原生 PIE 前已将只读启动页映射于 `NATIVE_VA`（4 KiB `PAGE_PERM_R`）。
    let raw = unsafe { core::slice::from_raw_parts((NATIVE_VA + ARGV_SIZE) as *const u8, ENV_SIZE) };
    let mut pairs = [(&[][..], &[][..]); sos_services::ws_env::MAX_ENV_VARS];
    let mut n = 0usize;
    for (k, v) in iter_packed(raw) {
        if n < pairs.len() && validate_key(k) {
            pairs[n] = (k, v);
            n += 1;
        }
    }
    encode_canonical(&pairs[..n], out).unwrap_or(4)
}

fn print_packed_lines(packed: &[u8]) {
    for (k, v) in iter_packed(packed) {
        out_bytes(k);
        out_str("=");
        out_bytes(v);
        out_str("\n");
    }
}

fn print_env_err(prefix: &str, code: u32, actual_rev: u32) {
    putstr("env ");
    putstr(prefix);
    putstr(" -> ");
    if code == ERR_ENV_CONFLICT {
        putstr("Conflict (CAS revision mismatch, current rev ");
        putdec(actual_rev as usize);
        putstr(")\n");
    } else {
        putstr(vfs_err_name(code));
        putstr("\n");
    }
}

fn cmd_status(sc: &mut EnvScratch) -> u32 {
    let eff_len = load_layer3_snapshot(&mut sc.eff);
    let mut vfs = Client::new();
    let (base_len, rev) = match vfs.ws_env_load(&mut sc.base) {
        Ok(res) => res,
        Err(err) => {
            print_env_err("status", err, 0);
            return 1;
        }
    };
    let base = &sc.base[..base_len];
    let eff = &sc.eff[..eff_len];

    let mut base_cnt = 0u32;
    let mut tomb_cnt = 0u32;
    for (bk, _) in iter_packed(base) {
        base_cnt += 1;
        if env_get(eff, bk).is_none() {
            tomb_cnt += 1;
        }
    }

    let mut eff_cnt = 0u32;
    let mut over_cnt = 0u32;
    for (ek, ev) in iter_packed(eff) {
        eff_cnt += 1;
        if env_get(base, ek) != Some(ev) {
            over_cnt += 1;
        }
    }

    out_str("env status -> base_rev=");
    out_u32(rev);
    out_str(" base=");
    out_u32(base_cnt);
    out_str(" effective=");
    out_u32(eff_cnt);
    out_str(" overlay=+");
    out_u32(over_cnt);
    out_str("/-");
    out_u32(tomb_cnt);
    out_str("\n");

    for (ek, ev) in iter_packed(eff) {
        out_str("  ");
        out_bytes(ek);
        out_str("=");
        out_bytes(ev);
        if env_get(base, ek) == Some(ev) {
            out_str(" [base]\n");
        } else {
            out_str(" [overlay]\n");
        }
    }
    for (bk, bv) in iter_packed(base) {
        if env_get(eff, bk).is_none() {
            out_str("  ");
            out_bytes(bk);
            out_str(" (unset, base=");
            out_bytes(bv);
            out_str(") [unset]\n");
        }
    }
    0
}

fn cmd_base(sc: &mut EnvScratch) -> u32 {
    match Client::new().ws_env_load(&mut sc.base) {
        Ok((len, _)) => {
            print_packed_lines(&sc.base[..len]);
            0
        }
        Err(err) => {
            print_env_err("base", err, 0);
            1
        }
    }
}

fn cmd_get(args: &[&str]) -> u32 {
    let [key] = args else {
        putstr("env: usage: env get <KEY>\n");
        return 2;
    };
    if let Some(val) = sos_app::var(key.as_bytes()) {
        out_bytes(val);
        out_str("\n");
        0
    } else {
        1
    }
}

fn cmd_set(args: &[&str], sc: &mut EnvScratch) -> u32 {
    if args.is_empty() {
        putstr("env: usage: env set <KEY=VAL...>\n");
        return 2;
    }
    let mut vfs = Client::new();
    let (mut len, rev) = match vfs.ws_env_load(&mut sc.base) {
        Ok(res) => res,
        Err(err) => {
            print_env_err("set", err, 0);
            return 1;
        }
    };
    for &spec in args {
        let Some((k, v)) = spec.split_once('=') else {
            putstr("env set: expected KEY=VAL\n");
            return 2;
        };
        let Ok(new_len) = canonical_set(&mut sc.base, len, k.as_bytes(), v.as_bytes()) else {
            putstr("env set: invalid key or environment full\n");
            return 1;
        };
        len = new_len;
    }
    match vfs.ws_env_commit(rev, &sc.base[..len]) {
        Ok((new_rev, count)) => {
            out_str("env set -> ok (rev ");
            out_u32(new_rev);
            out_str(", ");
            out_u32(count);
            out_str(" vars)\n");
            0
        }
        Err((code, actual)) => {
            print_env_err("set", code, actual);
            1
        }
    }
}

fn cmd_unset(args: &[&str], sc: &mut EnvScratch) -> u32 {
    if args.is_empty() {
        putstr("env: usage: env unset <KEY...>\n");
        return 2;
    }
    let mut vfs = Client::new();
    let (mut len, rev) = match vfs.ws_env_load(&mut sc.base) {
        Ok(res) => res,
        Err(err) => {
            print_env_err("unset", err, 0);
            return 1;
        }
    };
    for &key in args {
        let Ok((new_len, _)) = canonical_unset(&mut sc.base, len, key.as_bytes()) else {
            putstr("env unset: invalid key\n");
            return 2;
        };
        len = new_len;
    }
    match vfs.ws_env_commit(rev, &sc.base[..len]) {
        Ok((new_rev, count)) => {
            out_str("env unset -> ok (rev ");
            out_u32(new_rev);
            out_str(", ");
            out_u32(count);
            out_str(" vars)\n");
            0
        }
        Err((code, actual)) => {
            print_env_err("unset", code, actual);
            1
        }
    }
}

fn cmd_commit(args: &[&str], sc: &mut EnvScratch) -> u32 {
    if !args.is_empty() {
        putstr("env: usage: env commit\n");
        return 2;
    }
    let eff_len = load_layer3_snapshot(&mut sc.eff);
    let mut vfs = Client::new();
    let (_, rev) = match vfs.ws_env_load(&mut sc.base) {
        Ok(res) => res,
        Err(err) => {
            print_env_err("commit", err, 0);
            return 1;
        }
    };
    match vfs.ws_env_commit(rev, &sc.eff[..eff_len]) {
        Ok((new_rev, count)) => {
            out_str("env commit -> ok (rev ");
            out_u32(new_rev);
            out_str(", ");
            out_u32(count);
            out_str(" vars)\n");
            0
        }
        Err((code, actual)) => {
            print_env_err("commit", code, actual);
            1
        }
    }
}

fn cmd_posix_filter(args: &[&str], sc: &mut EnvScratch) -> u32 {
    let mut len = load_layer3_snapshot(&mut sc.eff);
    let mut i = 0usize;
    let mut options = true;
    while i < args.len() {
        let a = args[i];
        if options && (a == "-i" || a == "--ignore-environment") {
            len = encode_canonical(&[], &mut sc.eff).unwrap_or(4);
            i += 1;
            continue;
        }
        if options && a == "-u" {
            let Some(&key) = args.get(i + 1) else {
                putstr("env: option '-u' requires a key\n");
                return 2;
            };
            let Ok((new_len, _)) = canonical_unset(&mut sc.eff, len, key.as_bytes()) else {
                putstr("env: invalid key in -u\n");
                return 2;
            };
            len = new_len;
            i += 2;
            continue;
        }
        if options && a == "--" {
            options = false;
            i += 1;
            continue;
        }
        if let Some((k, v)) = a.split_once('=') {
            options = false;
            let Ok(new_len) = canonical_set(&mut sc.eff, len, k.as_bytes(), v.as_bytes()) else {
                putstr("env: invalid KEY=VAL or environment full\n");
                return 1;
            };
            len = new_len;
            i += 1;
            continue;
        }
        putstr("env: unknown subcommand '");
        putstr(a);
        putstr("' (run 'env --help' for usage)\n");
        return 2;
    }
    print_packed_lines(&sc.eff[..len]);
    0
}

pub fn env_main() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    for raw in (0..).map_while(sos_app::arg) {
        if argc >= ARGC_MAX {
            putstr("env: too many arguments\n");
            return 2;
        }
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("env: invalid utf-8 argument\n");
            return 2;
        };
        argv[argc] = s;
        argc += 1;
    }

    // SAFETY: 单线程命令进程独占访问本模块 `.bss` 暂存区。
    let sc = unsafe { &mut *SCRATCH.0.get() };

    if argc == 0 {
        let len = load_layer3_snapshot(&mut sc.eff);
        print_packed_lines(&sc.eff[..len]);
        return 0;
    }
    if is_help_flag(argv[0]) && argc == 1 {
        out_str(ENV_HELP);
        return 0;
    }
    match argv[0] {
        "status" if argc == 1 => cmd_status(sc),
        "base" if argc == 1 => cmd_base(sc),
        "get" => cmd_get(&argv[1..argc]),
        "set" => cmd_set(&argv[1..argc], sc),
        "unset" => cmd_unset(&argv[1..argc], sc),
        "commit" => cmd_commit(&argv[1..argc], sc),
        _ => cmd_posix_filter(&argv[..argc], sc),
    }
}
