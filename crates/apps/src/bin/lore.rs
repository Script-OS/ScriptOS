//! `/bin/lore` —— LayerFS 式 WorkspaceOverlay 与内容寻址快照管理工具。
//!
//! 子命令：
//! - `lore status`：查看当前分支、未提交 Overlay 脏条目数、基线快照哈希前缀与三类空间状态；
//! - `lore commit`：显式将当前 WorkspaceOverlay 脏变更刷入共享 CAS Store 并推进分支快照；
//! - `lore discard`：O(1) 丢弃当前未提交的瞬态 Overlay 变更，立即回退至基线快照；
//! - `lore merge <branch>`：将指定分支快照按 `.lww`（Last-Write-Wins）规则并入当前 Overlay；
//! - `lore checkout <branch>`：零拷贝切换到目标分支快照；
//! - `lore log [branch]`：查询指定分支的提交序号。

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
use sos_services::console::{putdec, puthex, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::store_protocol::{CMD_BRANCH_TIP, ST_PID};
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;
#[cfg(target_arch = "riscv64")]
use sos_services::vfs_protocol::{
    CMD_COMMIT_OVERLAY, CMD_DISCARD_OVERLAY, CMD_MERGE_BRANCH, CMD_OVERLAY_STATUS, CMD_ROLLBACK,
};

#[cfg(target_arch = "riscv64")]
fn branch_tag(name: &str) -> u32 {
    let b = name.as_bytes();
    let mut t = [b' '; 4];
    let n = b.len().min(4);
    t[..n].copy_from_slice(&b[..n]);
    u32::from_le_bytes(t)
}

#[cfg(target_arch = "riscv64")]
fn read_branch_from_data() -> ([u8; 32], usize) {
    let mut buf = [0u8; 32];
    let mut n = 0usize;
    while n < buf.len() {
        let b = unsafe { core::ptr::read_volatile((client::DATA_VA + n) as *const u8) };
        if b == 0 {
            break;
        }
        buf[n] = b;
        n += 1;
    }
    (buf, n)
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
    client::wait_go();
    let op = unsafe { arg(0) }.unwrap_or("status");
    match op {
        "status" => {
            let (err, dirty, base_prefix) = client::vfs_io(CMD_OVERLAY_STATUS, "/", 0);
            if err == 0 {
                let (bbuf, blen) = read_branch_from_data();
                let bname = core::str::from_utf8(&bbuf[..blen]).unwrap_or("main");
                putstr("lore status -> branch=");
                putstr(bname);
                putstr(" dirty=");
                putdec(dirty as usize);
                putstr(" base=");
                puthex(base_prefix as usize);
                putstr(" spaces={/bin:ro, /data:rw, /safe:cap, /tmp:volatile, /disk:fat32}\n");
            } else {
                putstr("lore status -> ");
                putstr(client::vfs_err_name(err));
                putstr("\n");
            }
        }
        "commit" => {
            let (err, flushed, seq) = client::vfs_io(CMD_COMMIT_OVERLAY, "/", 0);
            if err == 0 {
                putstr("lore commit -> ok (flushed ");
                putdec(flushed as usize);
                putstr(" dirty entries, tip seq ");
                putdec(seq as usize);
                putstr(")\n");
            } else {
                putstr("lore commit -> ");
                putstr(client::vfs_err_name(err));
                putstr("\n");
            }
        }
        "discard" => {
            let (err, dropped, _) = client::vfs_io(CMD_DISCARD_OVERLAY, "/", 0);
            if err == 0 {
                putstr("lore discard -> ok (dropped ");
                putdec(dropped as usize);
                putstr(" ephemeral entries)\n");
            } else {
                putstr("lore discard -> ");
                putstr(client::vfs_err_name(err));
                putstr("\n");
            }
        }
        "merge" => {
            let Some(name) = (unsafe { arg(1) }).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore merge <branch>\n");
                exit_protocol();
            };
            let (err, conflicts, dirty) = client::vfs_io(CMD_MERGE_BRANCH, name, 0);
            if err == 0 {
                putstr("lore merge ");
                putstr(name);
                putstr(" -> ok (conflicts=");
                putdec(conflicts as usize);
                putstr(", dirty=");
                putdec(dirty as usize);
                putstr(")\n");
            } else {
                putstr("lore merge ");
                putstr(name);
                putstr(" -> ");
                putstr(client::vfs_err_name(err));
                putstr("\n");
            }
        }
        "checkout" => {
            let Some(name) = (unsafe { arg(1) }).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore checkout <branch>\n");
                exit_protocol();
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
        }
        "log" => {
            let branch = unsafe { arg(1) }.unwrap_or("main");
            lore_log(branch);
        }
        _ => {
            putstr("lore: usage: lore <status|commit|discard|merge <branch>|checkout <branch>|log [branch]>\n");
        }
    }
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-lore");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
