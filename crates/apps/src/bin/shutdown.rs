//! `/bin/shutdown` —— ADR-T6 独立显式整机有序关机工具（第 51 个 `/bin` 4 KiB W^X PIE）。
#![cfg_attr(all(target_arch = "riscv64", target_os = "none"), no_std)]
#![cfg_attr(all(target_arch = "riscv64", target_os = "none"), no_main)]

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
sos_app::entry!(apps::sys_ops::shutdown);

#[cfg(not(all(target_arch = "riscv64", target_os = "none")))]
fn main() {}
