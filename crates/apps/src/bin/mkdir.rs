//! apps/bin/mkdir —— Task M2（D52）：`mkdir <path>` = /bin/mkdir。
//!
//! vfs 客户端：argv[1] = 绝对路径（shell 在 exec 前解析相对路径——命令
//! cwd 无关）。成功 = `mkdir <path> -> ok`；EEXIST 等结构化可见（N1 不吞
//! 错误）。退出走 apps::cmd exit_protocol（协议退出零死亡记录）。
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
use sos_services::console::putstr;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::CMD_MKDIR;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-mkdir: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("mkdir: usage: mkdir <path>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let path = match unsafe { arg(0) } {
        Some(p) => p,
        None => {
            putstr("mkdir: usage: mkdir <path>\n");
            exit_protocol();
        }
    };
    let (err, _, _) = client::vfs_io(CMD_MKDIR, path, 0);
    if err == 0 {
        putstr("mkdir ");
        putstr(path);
        putstr(" -> ok\n");
    } else {
        putstr("mkdir ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-mkdir");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
