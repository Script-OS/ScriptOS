//! apps/bin/rollback —— Task M2（D52）：`rollback <branch>` = /bin/rollback。
//!
//! vfs 客户端：argv[1] = 分支名（非路径——shell 不解析）；vfs CMD_ROLLBACK
//! （根挂载分支语义：分支 switch + 整树恢复；需 CAP_FS_WRITE——pm 在
//! exec 时授予）。成功 = `rollback <branch> -> ok (branch switched)`；
//! 结构化错误可见（N1 不吞错误）。退出走 apps::cmd exit_protocol（协议
//! 退出零死亡记录）。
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
use sos_services::vfs_protocol::CMD_ROLLBACK;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-rollback: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    if unsafe { argc() } == 0 {
        putstr("rollback: usage: rollback <branch>\n");
        exit_protocol();
    }
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let name = match unsafe { arg(0) } {
        Some(n) => n,
        None => {
            putstr("rollback: usage: rollback <branch>\n");
            exit_protocol();
        }
    };
    let (err, _, _) = client::vfs_io(CMD_ROLLBACK, name, 0);
    if err == 0 {
        putstr("rollback ");
        putstr(name);
        putstr(" -> ok (branch switched)\n");
    } else {
        putstr("rollback ");
        putstr(name);
        putstr(" -> ");
        putstr(client::vfs_err_name(err));
        putstr(" (structured, not silent)\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-rollback");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
