//! apps/bin/cut —— Task M8-6：`cut -f N <file>` = /bin/cut。
//!
//! 每行第 N 个空白字段打印 + `cut <file> -> N lines`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, cut_field, exit_protocol_status, line_spans, parse_pid};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
const MAX_LINES: usize = 256;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-cut: boot at VA 0x40000000 (M8-6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 3 {
        putstr("cut: usage: cut -f N <file>\n");
        exit_protocol_status(1);
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    match unsafe { arg(0) } {
        Some("-f") => {}
        _ => {
            putstr("cut: usage: cut -f N <file>\n");
            exit_protocol_status(1);
        }
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let field = match unsafe { arg(1) }.and_then(parse_pid) {
        Some(n) if n >= 1 => n,
        _ => {
            putstr("cut: usage: cut -f N <file>\n");
            exit_protocol_status(1);
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(2) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("cut: usage: cut -f N <file>\n");
            exit_protocol_status(1);
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err != 0 {
        putstr("cut ");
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
    let mut spans = [(0usize, 0usize); MAX_LINES];
    let n = line_spans(&raw[..ncopy], &mut spans);
    for i in 0..n {
        let (s, e) = spans[i];
        let f = cut_field(&raw[s..e], field);
        for &b in f {
            let _ = syscall::putchar(b);
        }
        let _ = syscall::putchar(b'\n');
    }
    putstr("cut ");
    putstr(path);
    putstr(" -> ");
    putdec(n);
    putstr(" lines\n");
    exit_protocol_status(0)
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-cut");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
