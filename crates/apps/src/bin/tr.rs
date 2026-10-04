//! apps/bin/tr —— Task M8-6：`tr <from> <to> <file>` = /bin/tr。
//!
//! 等长字节集 1:1 映射后打印 + `tr <from> <to> <file> -> N bytes`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol_status, tr_apply};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-tr: boot at VA 0x40000000 (M8-6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 3 {
        putstr("tr: usage: tr <from> <to> <file>\n");
        exit_protocol_status(1);
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let from = match unsafe { arg(0) } {
        Some(s) if !s.is_empty() => s.as_bytes(),
        _ => {
            putstr("tr: usage: tr <from> <to> <file>\n");
            exit_protocol_status(1);
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let to = match unsafe { arg(1) } {
        Some(s) if !s.is_empty() => s.as_bytes(),
        _ => {
            putstr("tr: usage: tr <from> <to> <file>\n");
            exit_protocol_status(1);
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(2) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("tr: usage: tr <from> <to> <file>\n");
            exit_protocol_status(1);
        }
    };
    if from.len() != to.len() {
        putstr("tr: from/to length mismatch (structured, not silent)\n");
        exit_protocol_status(1);
    }
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err != 0 {
        putstr("tr ");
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
    let mut raw = [0u8; 4096];
    let ncopy = total.min(4096);
    for i in 0..ncopy {
        raw[i] = unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) };
    }
    let mut mapped = [0u8; 4096];
    let n = match tr_apply(&raw[..ncopy], from, to, &mut mapped) {
        Some(n) => n,
        None => {
            putstr("tr: from/to length mismatch (structured, not silent)\n");
            exit_protocol_status(1);
        }
    };
    for i in 0..n {
        let _ = syscall::putchar(mapped[i]);
    }
    putstr("tr ");
    putstr(core::str::from_utf8(from).unwrap_or("?"));
    putstr(" ");
    putstr(core::str::from_utf8(to).unwrap_or("?"));
    putstr(" ");
    putstr(path);
    putstr(" -> ");
    putdec(n);
    putstr(" bytes\n");
    exit_protocol_status(0)
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-tr");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
