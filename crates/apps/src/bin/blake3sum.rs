//! apps/bin/blake3sum —— Task M6：`blake3sum <path>` = /bin/blake3sum。
//!
//! vfs READ 后 blake3 哈希，打印 64 位小写十六进制。证据行
//! `blake3sum <path> -> <64 hex>`（真实哈希，禁止硬编码）。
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
use sos_services::console::{puthex_bytes, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_READ, ERR_CAP_DENIED};

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-blake3sum: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 1 {
        putstr("blake3sum: usage: blake3sum <path>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(0) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("blake3sum: usage: blake3sum <path>\n");
            exit_protocol();
        }
    };
    let (err, len, _) = client::vfs_io(CMD_READ, path, 0);
    if err != 0 {
        putstr("blake3sum ");
        putstr(path);
        putstr(" -> ");
        if err == ERR_CAP_DENIED {
            putstr("CapDenied (no CAP_FS_READ; D40-3 interception at vfs)\n");
        } else {
            putstr(client::vfs_err_name(err));
            putstr(" (structured, not silent)\n");
        }
        exit_protocol();
    }
    let mut hasher = blake3::Hasher::new();
    let mut tmp = [0u8; 256];
    let mut off = 0usize;
    let total = len as usize;
    while off < total {
        let chunk = (total - off).min(tmp.len());
        for j in 0..chunk {
            tmp[j] = unsafe { core::ptr::read_volatile((client::DATA_VA + off + j) as *const u8) };
        }
        hasher.update(&tmp[..chunk]);
        off += chunk;
    }
    let hash = hasher.finalize();
    putstr("blake3sum ");
    putstr(path);
    putstr(" -> ");
    puthex_bytes(hash.as_bytes());
    putstr("\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-blake3sum");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
