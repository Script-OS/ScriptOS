//! apps/bin/mv —— Task M6：`mv <src> <dst>` = /bin/mv。
//!
//! READ src → WRITE dst → RM src。证据行 `mv <src> <dst> -> ok`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol};
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, CMD_RM, CMD_WRITE};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-mv: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 2 {
        putstr("mv: usage: mv <src> <dst>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let src = match unsafe { arg(0) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("mv: usage: mv <src> <dst>\n");
            exit_protocol();
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let dst = match unsafe { arg(1) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("mv: usage: mv <src> <dst>\n");
            exit_protocol();
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, src, 0);
    if err != 0 {
        putstr("mv ");
        putstr(src);
        putstr(" ");
        putstr(dst);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
        exit_protocol();
    }
    let (werr, _, _) = client::vfs_io(CMD_WRITE, dst, len as u32);
    if werr != 0 {
        putstr("mv ");
        putstr(src);
        putstr(" ");
        putstr(dst);
        putstr(" -> ");
        putstr(client::vfs_err_name(werr));
        putstr(" (structured, not silent)\n");
        exit_protocol();
    }
    let (rerr, _, _) = client::vfs_io(CMD_RM, src, 0);
    if rerr == 0 {
        putstr("mv ");
        putstr(src);
        putstr(" ");
        putstr(dst);
        putstr(" -> ok\n");
    } else {
        putstr("mv ");
        putstr(src);
        putstr(" ");
        putstr(dst);
        putstr(" -> ");
        putstr(client::vfs_err_name(rerr));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-mv");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
