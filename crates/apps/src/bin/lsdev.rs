#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn main() -> u32 {
    apps::sys_ops::lsdev()
}
