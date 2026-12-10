#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
sos_app::entry!(apps::file_ops::blake3sum);

#[cfg(not(target_os = "none"))]
fn main() {}
