//! apps/bin/ps —— Task M2（D52）：`ps` = /bin/ps。
//!
//! pm 客户端：CMD_PS → pm 打印清单（pid/name/state，pm 知识面）并回复
//! 条目数 → `ps -> N entries` 行。退出走 apps::cmd exit_protocol（协议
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
use apps::cmd::exit_protocol;
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::PM_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::CMD_PS;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-ps: boot at VA 0x40000000 (M2 /bin command app, D52)\n");
    }
    client::wait_go();
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("ps: pm send failed err ");
        putdec(serr as usize);
        putstr("\n");
        exit_protocol();
    }
    let reply = client::wait_reply(PM_PID, CMD_PS);
    let err = client::vu32(&reply, 4);
    let count = client::vu64(&reply, 8) as usize;
    if err != 0 {
        putstr("ps: pm error ");
        putdec(err as usize);
        putstr("\n");
        exit_protocol();
    }
    putstr("ps -> ");
    putdec(count);
    putstr(" entries (list printed by service-pm)\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-ps");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
