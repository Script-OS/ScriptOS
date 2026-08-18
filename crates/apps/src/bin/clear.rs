//! apps/bin/clear —— Task M6：`clear` = /bin/clear。
//!
//! 写 ANSI `\x1b[2J\x1b[H`；证据行 `clear -> ok`（ANSI 在日志中不可见）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::exit_protocol;
#[cfg(target_arch = "riscv64")]
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-clear: boot at VA 0x40000000 (M6 /bin command app)\n");
    }
    client::wait_go();
    putstr("\x1b[2J\x1b[H");
    putstr("clear -> ok\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-clear");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
