//! apps/bin/rm —— Task M2（D52）：`rm <path>` = /bin/rm。
//!
//! vfs 客户端：argv[1] = 绝对路径（shell 在 exec 前解析相对路径——命令
//! cwd 无关）。成功 = `rm <path> -> ok`；ENOENT/EISDIR 等结构化可见
//! （N1 不吞错误）。退出走 apps::cmd exit_protocol（协议退出零死亡记录）。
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
use sos_services::vfs_protocol::CMD_RM;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-rm: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    if argc() == 0 {
        putstr("rm: usage: rm <path>\n");
        exit_protocol();
    }
    let path = match arg(0) {
        Some(p) => p,
        None => {
            putstr("rm: usage: rm <path>\n");
            exit_protocol();
        }
    };
    let (err, _, _) = client::vfs_io(CMD_RM, path, 0);
    if err == 0 {
        putstr("rm ");
        putstr(path);
        putstr(" -> ok\n");
    } else {
        putstr("rm ");
        putstr(path);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-rm");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
