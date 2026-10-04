//! apps/bin/lore —— Task M7：`lore status|log [branch]|checkout <branch>`。
//!
//! 内容版本用户面。零新协议：status = vfs CMD_MOUNTS；checkout = vfs
//! CMD_ROLLBACK；log = store CMD_BRANCH_TIP（默认 main）。
#![cfg_attr(target_arch = "riscv64", no_std)]
#![cfg_attr(target_arch = "riscv64", no_main)]

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("../../entry.S"));

#[cfg(target_arch = "riscv64")]
use apps::client;
#[cfg(target_arch = "riscv64")]
use apps::cmd::{arg, exit_protocol};
#[cfg(target_arch = "riscv64")]
use shared::{Error, Message};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::store_protocol::{CMD_BRANCH_TIP, ST_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{CMD_MOUNTS, CMD_ROLLBACK};

#[cfg(target_arch = "riscv64")]
fn branch_tag(name: &str) -> u32 {
    let b = name.as_bytes();
    let mut t = [b' '; 4];
    let n = b.len().min(4);
    t[..n].copy_from_slice(&b[..n]);
    u32::from_le_bytes(t)
}

#[cfg(target_arch = "riscv64")]
fn lore_log(branch: &str) {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[4..8].copy_from_slice(&branch_tag(branch).to_le_bytes());
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("lore log ");
        putstr(branch);
        putstr(" -> store unreachable\n");
        return;
    }
    let reply = client::wait_reply(ST_PID, CMD_BRANCH_TIP);
    let err = client::vu32(&reply, 4);
    let seq = client::vu64(&reply, 8);
    putstr("lore log ");
    putstr(branch);
    if err == 0 {
        putstr(" -> tip seq ");
        putdec(seq as usize);
        putstr("\n");
    } else {
        putstr(" -> err ");
        putdec(err as usize);
        putstr("\n");
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-lore: boot at VA 0x40000000 (M7 /bin command app)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let op = unsafe { arg(0) }.unwrap_or("");
    if op == "status" {
        let (err, n, _) = client::vfs_io(CMD_MOUNTS, "/", 0);
        if err == 0 {
            putstr("lore status -> / = lorefs, /tmp = tmpfs, /disk = fatfs (");
            putdec(n as usize);
            putstr(" mounts)\n");
        } else {
            putstr("lore status -> ");
            putstr(client::vfs_err_name(err));
            putstr("\n");
        }
    } else if op == "checkout" {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        let name = match unsafe { arg(1) } {
            Some(n) if !n.is_empty() => n,
            _ => {
                putstr("lore: usage: lore checkout <branch>\n");
                exit_protocol();
            }
        };
        let (err, _, _) = client::vfs_io(CMD_ROLLBACK, name, 0);
        if err == 0 {
            putstr("lore checkout ");
            putstr(name);
            putstr(" -> ok (branch switched)\n");
        } else {
            putstr("lore checkout ");
            putstr(name);
            putstr(" -> ");
            putstr(client::vfs_err_name(err));
            putstr("\n");
        }
    } else if op == "log" {
        // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
        let branch = unsafe { arg(1) }.unwrap_or("main");
        lore_log(branch);
    } else {
        putstr("lore: usage: lore status | lore log [branch] | lore checkout <branch>\n");
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-lore");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
