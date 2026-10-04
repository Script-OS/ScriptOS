//! apps/bin/dd —— Task M8-5：`dd if=<src> of=<dst>` = /bin/dd。
//!
//! 整文件复制（READ → 同块 WRITE）+ `dd if=<src> of=<dst> -> N bytes`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol, exit_protocol_status, parse_dd, DdErr};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, CMD_WRITE, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-dd: boot at VA 0x40000000 (M8-5 /bin command app)\n");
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
    let spec = match parse_dd(&argv[..n]) {
        Ok(s) => s,
        Err(DdErr::Unknown) => {
            putstr("dd: unknown operand (structured, not silent)\n");
            exit_protocol_status(1);
        }
        Err(DdErr::Usage) => {
            putstr("dd: usage: dd if=<src> of=<dst>\n");
            exit_protocol_status(1);
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, spec.iff, 0);
    if err != 0 {
        putstr("dd if=");
        putstr(spec.iff);
        putstr(" of=");
        putstr(spec.of);
        putstr(" -> ");
        if err == ERR_CAP_DENIED {
            putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
        } else {
            putstr(client::vfs_err_name(err));
            putstr(" (structured, not silent)\n");
        }
        exit_protocol_status(1);
    }
    let (werr, _, _) = client::vfs_io(CMD_WRITE, spec.of, len as u32);
    if werr != 0 {
        putstr("dd if=");
        putstr(spec.iff);
        putstr(" of=");
        putstr(spec.of);
        putstr(" -> ");
        if werr == ERR_CAP_DENIED {
            putstr("CapDenied (no CAP_FS_WRITE; D40-3 interception at vfs)\n");
        } else {
            putstr(client::vfs_err_name(werr));
            putstr(" (structured, not silent)\n");
        }
        exit_protocol_status(1);
    }
    putstr("dd if=");
    putstr(spec.iff);
    putstr(" of=");
    putstr(spec.of);
    putstr(" -> ");
    putdec(len as usize);
    putstr(" bytes\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-dd");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
