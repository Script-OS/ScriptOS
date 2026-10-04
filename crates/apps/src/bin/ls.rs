//! apps/bin/ls —— Task M2 + M8-2：`ls [-l] [path]` = /bin/ls。
//!
//! 无 `-l`：newline 分隔名字 + `ls -> N entries`（既有锚点）。
//! `-l`：每条 STAT（kind/size/mtime）+ `f|d <size> <name>` +
//! `ls -l <path> -> N entries`。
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
    arg, argc, exit_protocol, exit_protocol_status, parse_ls_entry, parse_opts, ParseOptsErr,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::CMD_LS;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-ls: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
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
    let parsed = match parse_opts(&argv[..n], b"l") {
        Ok(p) => p,
        Err(ParseOptsErr::Unknown(ch)) => {
            putstr("ls: unknown option -");
            let buf = [ch];
            if let Ok(s) = core::str::from_utf8(&buf) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            exit_protocol_status(1);
        }
        Err(_) => {
            putstr("ls: usage: ls [-l] [path]\n");
            exit_protocol_status(1);
        }
    };
    let long = parsed.bits & 1 != 0;
    if parsed.pos >= n {
        putstr("ls: usage: ls [-l] [path]\n");
        exit_protocol_status(1);
    }
    let path = argv[parsed.pos];
    let (err, len, count) = client::vfs_io(CMD_LS, path, 0);
    if err != 0 {
        putstr("ls ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
        exit_protocol_status(1);
    }
    if !long {
        client::print_data(len as usize);
        putstr("ls -> ");
        putdec(count as usize);
        putstr(" entries\n");
        exit_protocol();
    }
    let total = len as usize;
    let mut line_s = 0usize;
    let mut j = 0usize;
    while j <= total {
        let at_end = j == total;
        let b = if at_end {
            b'\n'
        } else {
            unsafe { core::ptr::read_volatile((client::DATA_VA + j) as *const u8) }
        };
        if b == b'\n' || at_end {
            if j > line_s {
                let mut row = [0u8; 64];
                let rn = (j - line_s).min(64);
                for k in 0..rn {
                    row[k] = unsafe {
                        core::ptr::read_volatile((client::DATA_VA + line_s + k) as *const u8)
                    };
                }
                if let Some((name, is_dir)) = parse_ls_entry(&row[..rn]) {
                    let mut full = [0u8; 128];
                    let mut fnlen = 0usize;
                    for &c in path.as_bytes() {
                        if fnlen + 1 < 128 {
                            full[fnlen] = c;
                            fnlen += 1;
                        }
                    }
                    if fnlen > 0 && full[fnlen - 1] != b'/' && fnlen + 1 < 128 {
                        full[fnlen] = b'/';
                        fnlen += 1;
                    }
                    for &c in name {
                        if fnlen + 1 < 128 {
                            full[fnlen] = c;
                            fnlen += 1;
                        }
                    }
                    let joined = core::str::from_utf8(&full[..fnlen]).unwrap_or("");
                    let (st, kind, size, mtime) = client::vfs_stat(joined);
                    if st == 0 {
                        if is_dir || kind == 2 {
                            putstr("d ");
                        } else {
                            putstr("f ");
                        }
                        putdec(size as usize);
                        putstr(" ");
                        if let Ok(ns) = core::str::from_utf8(name) {
                            putstr(ns);
                        }
                        putstr(" @");
                        putdec(mtime as usize);
                        putstr("\n");
                    }
                }
            }
            line_s = j + 1;
        }
        if at_end {
            break;
        }
        j += 1;
    }
    putstr("ls -l ");
    putstr(path);
    putstr(" -> ");
    putdec(count as usize);
    putstr(" entries\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-ls");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
