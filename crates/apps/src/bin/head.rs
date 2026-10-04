//! apps/bin/head —— Task M8-1：`head [-n N|-c N] <path>` = /bin/head。
//!
//! 默认 `-n 10`。`-c` = FS-2 部分读（offset=0, len=N）。`-n` = 整文件后
//! 取前 N 行。证据行 `head <path> -> N bytes`。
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
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-head: boot at VA 0x40000000 (M8-1 /bin command app)\n");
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
            putstr("head: unknown option -");
            let buf = [ch];
            if let Ok(s) = core::str::from_utf8(&buf) {
                putstr(s);
            }
            putstr(" (structured, not silent)\n");
            exit_protocol_status(1);
        }
        Err(_) => {
            putstr("head: usage: head [-n N|-c N] <path>\n");
            exit_protocol_status(1);
        }
    };
    let path = argv[spec.path_i];
    let (off, rlen) = match spec.kind {
        CountKind::Bytes => (0u32, spec.n),
        CountKind::Lines => (0u32, 0u32),
    };
    let (err, got, _) = client::vfs_io_at(CMD_READ, path, off, rlen);
    if err != 0 {
        putstr("head ");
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
    let out_n = if spec.kind == CountKind::Lines {
        let want = spec.n as usize;
        let mut seen = 0usize;
        let mut end = total;
        let mut j = 0usize;
        while j < total {
            let b = unsafe { core::ptr::read_volatile((client::DATA_VA + j) as *const u8) };
            if b == b'\n' {
                seen += 1;
                if seen == want {
                    end = j + 1;
                    break;
                }
            }
            j += 1;
        }
        end
    } else {
        total
    };
    for j in 0..out_n {
        let b = unsafe { core::ptr::read_volatile((client::DATA_VA + j) as *const u8) };
        client::out_raw(b);
    }
    putstr("head ");
    putstr(path);
    putstr(" -> ");
    putdec(out_n);
    putstr(" bytes\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-head");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
