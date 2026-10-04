//! apps/bin/sleep —— Task M6：`sleep <secs>` = /bin/sleep。
//!
//! 十进制秒（1–3 位，同 parse_pid）。syscall 10（rdtime）忙等 + yield。
//! 0 秒立即成功。QEMU virt CLINT = 10MHz。证据行 `sleep <n> -> ok`。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol, parse_secs};
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

/// QEMU virt CLINT mtime = 10MHz（与 sos-kernel TIME_SLICE 注释互指）。
#[cfg(target_arch = "riscv64")]
const RD_TIME_HZ: u64 = 10_000_000;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-sleep: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } != 1 {
        putstr("sleep: usage: sleep <secs>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let raw = match unsafe { arg(0) } {
        Some(s) => s,
        None => {
            putstr("sleep: usage: sleep <secs>\n");
            exit_protocol();
        }
    };
    let secs = match parse_secs(raw) {
        Some(v) => v,
        None => {
            putstr("sleep: invalid seconds (structured, not silent)\n");
            exit_protocol();
        }
    };
    if secs > 0 {
        let start = syscall::time();
        let deadline = start.saturating_add((secs as u64).saturating_mul(RD_TIME_HZ));
        while syscall::time() < deadline {
            syscall::yield_now();
        }
    }
    putstr("sleep ");
    putstr(raw);
    putstr(" -> ok\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-sleep");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
