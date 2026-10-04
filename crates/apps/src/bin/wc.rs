//! apps/bin/wc —— Task M5（D55）：`wc [-c|-l] <path>` = /bin/wc。
//!
//! ScriptOS 独有语义（非 GNU）：至多一个选项；均无则默认 `-l`。
//! `-c` = 协议返回字节数；`-l` = 数 `'\n'`。证据行
//! `wc <path> -> N lines/bytes` 由真实计数产生。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{
    arg, argc, count_lines, exit_protocol, exit_protocol_status, parse_opts, ParseOptsErr,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
const OPT_C: u32 = 1 << 0;
#[cfg(target_arch = "riscv64")]
const OPT_L: u32 = 1 << 1;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-wc: boot at VA 0x40000000 (M5 /bin command app, D55)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let n = unsafe { argc() };
    let mut argv = [""; 16];
    let mut i = 0usize;
    while i < n && i < 16 {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        argv[i] = unsafe { arg(i) }.unwrap_or("");
        i += 1;
    }
    let parsed = match parse_opts(&argv[..n], b"cl") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("wc: unknown option -");
            let buf = [ch];
            if let Ok(s) = core::str::from_utf8(&buf) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            exit_protocol_status(1);
        }
        Err(ParseOptsErr::Combined) => {
            putstr("wc: usage: wc [-c|-l] <path> (structured, not silent)\n");
            exit_protocol_status(1);
        }
    };
    let want_c = parsed.bits & OPT_C != 0;
    let want_l = parsed.bits & OPT_L != 0;
    if want_c && want_l {
        putstr("wc: usage: wc [-c|-l] <path> (structured, not silent)\n");
        exit_protocol_status(1);
    }
    let bytes_mode = want_c;
    if parsed.pos >= n || n - parsed.pos != 1 {
        putstr("wc: usage: wc [-c|-l] <path>\n");
        exit_protocol_status(1);
    }
    let path = argv[parsed.pos];
    if path.is_empty() {
        putstr("wc: usage: wc [-c|-l] <path>\n");
        exit_protocol_status(1);
    }
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err != 0 {
        if err == ERR_CAP_DENIED {
            putstr("wc ");
            putstr(path);
            putstr(" -> CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
        } else {
            putstr("wc ");
            putstr(path);
            putstr(" -> ");
            putstr(client::vfs_err_name(err));
            putstr(" (structured, not silent)\n");
        }
        exit_protocol_status(1);
    }
    let nval = if bytes_mode {
        len as usize
    } else {
        // 与 count_lines 同语义：逐字节 volatile 读 DATA 区数 '\n'。
        let mut tmp = [0u8; 256];
        let mut lines = 0usize;
        let mut off = 0usize;
        let total = len as usize;
        while off < total {
            let chunk = (total - off).min(tmp.len());
            for j in 0..chunk {
                tmp[j] =
                    unsafe { core::ptr::read_volatile((client::DATA_VA + off + j) as *const u8) };
            }
            lines += count_lines(&tmp[..chunk]);
            off += chunk;
        }
        lines
    };
    putstr("wc ");
    putstr(path);
    putstr(" -> ");
    putdec(nval);
    if bytes_mode {
        putstr(" bytes\n");
    } else {
        putstr(" lines\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-wc");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
