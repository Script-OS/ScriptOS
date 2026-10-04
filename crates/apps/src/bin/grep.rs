//! apps/bin/grep —— Task M8-3：`grep <pat> <file>` = /bin/grep。
//!
//! 子串匹配（非正则）。打印命中行 + `grep <pat> <file> -> N matches`。
//! N=0 或 ENOENT → status 1。管道交接文件作第二参数。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol, exit_protocol_status, name_matches};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-grep: boot at VA 0x40000000 (M8-3 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 2 {
        putstr("grep: usage: grep <pat> <file>\n");
        exit_protocol_status(1);
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let pat = match unsafe { arg(0) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("grep: usage: grep <pat> <file>\n");
            exit_protocol_status(1);
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(1) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("grep: usage: grep <pat> <file>\n");
            exit_protocol_status(1);
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err != 0 {
        putstr("grep ");
        putstr(pat);
        putstr(" ");
        putstr(path);
        putstr(" -> ");
        if err == ERR_CAP_DENIED {
            putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
        } else {
            putstr(client::vfs_err_name(err));
            putstr(" (structured, not silent)\n");
        }
        exit_protocol_status(1);
    }
    let total = len as usize;
    let pb = pat.as_bytes();
    let mut hits = 0usize;
    let mut s = 0usize;
    let mut i = 0usize;
    while i <= total {
        let end = i == total;
        let b = if end {
            b'\n'
        } else {
            unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) }
        };
        if b == b'\n' || end {
            if i > s || (end && s < total) {
                let mut row = [0u8; 256];
                let rn = (i - s).min(256);
                for k in 0..rn {
                    row[k] =
                        unsafe { core::ptr::read_volatile((client::DATA_VA + s + k) as *const u8) };
                }
                if name_matches(&row[..rn], pb) {
                    hits += 1;
                    for k in 0..rn {
                        client::out_raw(row[k]);
                    }
                    client::out_raw(b'\n');
                }
            }
            s = i + 1;
        }
        if end {
            break;
        }
        i += 1;
    }
    putstr("grep ");
    putstr(pat);
    putstr(" ");
    putstr(path);
    putstr(" -> ");
    putdec(hits);
    putstr(" matches\n");
    if hits == 0 {
        exit_protocol_status(1);
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-grep");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
