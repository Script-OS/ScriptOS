//! apps/bin/tail —— Task M8-1：`tail [-n N|-c N] <path>` = /bin/tail。
//!
//! 默认 `-n 10`。`-c` = STAT size 后 FS-2 部分读（offset=size−N）。
//! `-n` = 整文件后取后 N 行。证据行 `tail <path> -> N bytes`。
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
    arg, argc, exit_protocol, exit_protocol_status, parse_head_tail, CountKind, HeadTailErr,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, CMD_STAT, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-tail: boot at VA 0x40000000 (M8-1 /bin command app)\n");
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
    let spec = match parse_head_tail(&argv[..n]) {
        Ok(s) => s,
        Err(HeadTailErr::Unknown(ch)) => {
            putstr("tail: unknown option -");
            let buf = [ch];
            if let Ok(s) = core::str::from_utf8(&buf) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            exit_protocol_status(1);
        }
        Err(_) => {
            putstr("tail: usage: tail [-n N|-c N] <path>\n");
            exit_protocol_status(1);
        }
    };
    let path = argv[spec.path_i];
    let (off, rlen) = match spec.kind {
        CountKind::Bytes => {
            let (st_err, _kind, size) = client::vfs_io(CMD_STAT, path, 0);
            if st_err != 0 {
                putstr("tail ");
                putstr(path);
                putstr(" -> ");
                if st_err == ERR_CAP_DENIED {
                    putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
                } else {
                    putstr(client::vfs_err_name(st_err));
                    putstr(" (structured, not silent)\n");
                }
                exit_protocol_status(1);
            }
            let sz = size as u32;
            let n = spec.n;
            let start = if sz > n { sz - n } else { 0 };
            (start, if sz > n { n } else { sz })
        }
        CountKind::Lines => (0u32, 0u32),
    };
    let (err, got, _) = client::vfs_io_at(CMD_READ, path, off, rlen);
    if err != 0 {
        putstr("tail ");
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
    let total = got as usize;
    let (start, out_n) = if spec.kind == CountKind::Lines {
        let want = spec.n as usize;
        let mut counted = 0usize;
        let mut i = total;
        let mut from = 0usize;
        while i > 0 && counted < want {
            i -= 1;
            let b = unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) };
            if b == b'\n' && i + 1 < total {
                counted += 1;
                if counted == want {
                    from = i + 1;
                    break;
                }
            }
        }
        (from, total - from)
    } else {
        (0usize, total)
    };
    for j in 0..out_n {
        let b = unsafe { core::ptr::read_volatile((client::DATA_VA + start + j) as *const u8) };
        client::out_raw(b);
    }
    putstr("tail ");
    putstr(path);
    putstr(" -> ");
    putdec(out_n);
    putstr(" bytes\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-tail");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
