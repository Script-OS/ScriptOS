//! apps/bin/cmp —— Task M6：`cmp <a> <b>` = /bin/cmp。
//!
//! 双 vfs READ（offset 切片）逐字节比较。证据行
//! `cmp <a> <b> -> identical` 或 `cmp <a> <b> -> differ at byte N`（N = 0 起）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, cmp_first_diff, exit_protocol};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::CMD_READ;

#[cfg(target_arch = "riscv64")]
const CHUNK: usize = 256;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-cmp: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 2 {
        putstr("cmp: usage: cmp <a> <b>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let a = match unsafe { arg(0) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("cmp: usage: cmp <a> <b>\n");
            exit_protocol();
        }
    };
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let b = match unsafe { arg(1) } {
        Some(p) if !p.is_empty() => p,
        _ => {
            putstr("cmp: usage: cmp <a> <b>\n");
            exit_protocol();
        }
    };
    let mut off = 0u32;
    loop {
        let (ea, la, _) = client::vfs_io_at(CMD_READ, a, off, CHUNK as u32);
        if ea != 0 {
            putstr("cmp ");
            putstr(a);
            putstr(" ");
            putstr(b);
            putstr(" -> ");
            putstr(client::vfs_err_name(ea));
            putstr(" (structured, not silent)\n");
            exit_protocol();
        }
        let na = (la as usize).min(CHUNK);
        let mut ba = [0u8; CHUNK];
        for i in 0..na {
            ba[i] = unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) };
        }
        let (eb, lb, _) = client::vfs_io_at(CMD_READ, b, off, CHUNK as u32);
        if eb != 0 {
            putstr("cmp ");
            putstr(a);
            putstr(" ");
            putstr(b);
            putstr(" -> ");
            putstr(client::vfs_err_name(eb));
            putstr(" (structured, not silent)\n");
            exit_protocol();
        }
        let nb = (lb as usize).min(CHUNK);
        let mut bb = [0u8; CHUNK];
        for i in 0..nb {
            bb[i] = unsafe { core::ptr::read_volatile((client::DATA_VA + i) as *const u8) };
        }
        match cmp_first_diff(&ba[..na], &bb[..nb]) {
            Some(i) => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> differ at byte ");
                putdec(off as usize + i);
                putstr("\n");
                exit_protocol();
            }
            None if na == 0 && nb == 0 => {
                putstr("cmp ");
                putstr(a);
                putstr(" ");
                putstr(b);
                putstr(" -> identical\n");
                exit_protocol();
            }
            None => {
                off = off.saturating_add(na as u32);
            }
        }
    }
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-cmp");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
