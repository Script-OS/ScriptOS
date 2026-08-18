//! apps/bin/netstat —— Task M7：渠道指标。net CMD_METRICS；服务不在则
//! `not running`。零新协议。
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
use sos_services::net_protocol::{CMD_METRICS, NET_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-netstat: boot at VA 0x40000000 (M7 /bin command app)\n");
    }
    client::wait_go();
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_METRICS;
    let serr = syscall::ipc_send(NET_PID, msg);
    if serr != Error::Success {
        putstr("netstat -> not running\n");
        exit_protocol();
    }
    let reply = client::wait_reply(NET_PID, CMD_METRICS);
    let err = client::vu32(&reply, 4);
    let bps = client::vu64(&reply, 8);
    if err == 0 {
        putstr("netstat -> throughput ");
        putdec(bps as usize);
        putstr(" bps\n");
    } else {
        putstr("netstat -> err ");
        putdec(err as usize);
        putstr("\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-netstat");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
