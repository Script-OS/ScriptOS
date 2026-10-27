//! apps/bin/caps —— Task M2（D52）：`caps [pid]` = /bin/caps。
//!
//! pm 客户端：CMD_CAP_QUERY 四位查询（STORE_READ/IPC_USE/FS_READ/
//! FS_WRITE）→ 权限集行。默认目标 = shell pid 10（argv[1] 可覆盖——
//! 纯数字 pid）；策略在 pm、本命令不内嵌权限逻辑（D45）。`caps 10 ->
//! {STORE_READ, IPC_USE, FS_READ, FS_WRITE} (pm cap_query, D45)` 行 =
//! 判定等价迁移（旧 shell 内建行 → app 行；shell pid 10 仍为查询目标）。
//! 退出走 apps::cmd exit_protocol（协议退出零死亡记录）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, argc, exit_protocol, exit_protocol_status, parse_pid};
#[cfg(target_arch = "riscv64")]
use sos_services::cap_protocol::{CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_STORE_READ};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::SHELL_PID;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-caps: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    // 默认目标 = shell pid 10；argv[1] 纯数字 → 覆盖。
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let pid = if unsafe { argc() } >= 1 {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        match unsafe { arg(0) } {
            Some(s) => match parse_pid(s) {
                Some(p) => p,
                None => {
                    putstr("caps: usage: caps [pid]\n");
                    exit_protocol_status(1);
                }
            },
            None => SHELL_PID,
        }
    } else {
        SHELL_PID
    };
    let store_read = client::pm_cap_query(pid, CAP_STORE_READ);
    let ipc_use = client::pm_cap_query(pid, CAP_IPC_USE);
    let fs_read = client::pm_cap_query(pid, CAP_FS_READ);
    let fs_write = client::pm_cap_query(pid, CAP_FS_WRITE);
    putstr("caps ");
    putdec(pid);
    putstr(" -> {");
    let mut first = true;
    if store_read {
        putstr("STORE_READ");
        first = false;
    }
    if ipc_use {
        if !first {
            putstr(", ");
        }
        putstr("IPC_USE");
        first = false;
    }
    if fs_read {
        if !first {
            putstr(", ");
        }
        putstr("FS_READ");
        first = false;
    }
    if fs_write {
        if !first {
            putstr(", ");
        }
        putstr("FS_WRITE");
    }
    putstr("} (pm cap_query, D45)\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-caps");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
