//! `/bin/caps` —— Capability 权限集查询、`/safe` 时限租约与内核防 ABA 能力句柄自检工具。
//!
//! 用法：
//! - `caps [pid]`：查询指定进程（默认 `SHELL_PID`）的有效权限集；
//! - `caps grant-safe [ms]`：向当前 Shell 授予带单调时钟截止期的 `CAP_SAFE_ACCESS` 租约（默认 10000 ms）；
//! - `caps revoke-safe`：立即撤销当前 Shell 的 `CAP_SAFE_ACCESS` 租约；
//! - `caps grant-pkg-safe <包名> <ms>` / `caps revoke-pkg-safe <包名>`：按包管理敏感目录的时限租约；
//! - `caps check-handle`：实机验证微内核能力句柄铸造、单调权限收窄转授（防放大）与 PID 复用 ABA 拦截。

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
use shared::{Error, Message, HANDLE_RIGHT_GRANT, HANDLE_RIGHT_SEND};
#[cfg(target_arch = "riscv64")]
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ, CMD_CAP_GRANT,
    CMD_CAP_REVOKE, CMD_PKG_SAFE,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::package_image::boot_catalog;
#[cfg(target_arch = "riscv64")]
use sos_services::pm_protocol::PM_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::shell_protocol::SHELL_PID;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

/// QEMU virt CLINT 时钟频率：10 MHz => 1 ms = 10_000 ticks。
#[cfg(target_arch = "riscv64")]
const TICKS_PER_MS: u64 = 10_000;

#[cfg(target_arch = "riscv64")]
fn parse_u64(s: &str) -> Option<u64> {
    if s.is_empty() {
        return None;
    }
    let mut acc = 0u64;
    for b in s.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add((b - b'0') as u64)?;
    }
    Some(acc)
}

#[cfg(target_arch = "riscv64")]
fn grant_safe(ms: u64) {
    let deadline = syscall::time().saturating_add(ms.saturating_mul(TICKS_PER_MS));
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_GRANT;
    msg.payload[4..12].copy_from_slice(&(SHELL_PID as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&CAP_SAFE_ACCESS.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&deadline.to_le_bytes());
    if client::send_to_service(0, PM_PID, msg) != Error::Success {
        putstr("caps: grant-safe send failed\n");
        exit_protocol_status(1);
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_GRANT);
    if client::vu32(&reply, 4) != 0 {
        putstr("caps: grant-safe rejected\n");
        exit_protocol_status(1);
    }
    putstr("caps: granted timeboxed SAFE_ACCESS to shell (pid ");
    putdec(SHELL_PID);
    putstr(", ");
    putdec(ms as usize);
    putstr(" ms)\n");
}

#[cfg(target_arch = "riscv64")]
fn revoke_safe() {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_REVOKE;
    msg.payload[4..12].copy_from_slice(&(SHELL_PID as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&CAP_SAFE_ACCESS.to_le_bytes());
    if client::send_to_service(0, PM_PID, msg) != Error::Success {
        putstr("caps: revoke-safe send failed\n");
        exit_protocol_status(1);
    }
    let _ = client::wait_reply(PM_PID, CMD_CAP_REVOKE);
    putstr("caps: revoked SAFE_ACCESS from shell (pid ");
    putdec(SHELL_PID);
    putstr(")\n");
}

#[cfg(target_arch = "riscv64")]
fn package_safe(grant: bool, n: usize) -> u32 {
    let Some(name) = (unsafe { arg(1) }) else {
        putstr("caps: package name required\n");
        return 2;
    };
    let deadline = if grant {
        let ms = unsafe { arg(2) }.and_then(parse_u64);
        let Some(deadline) = ms
            .filter(|&ms| ms > 0 && n == 3)
            .and_then(|ms| ms.checked_mul(TICKS_PER_MS))
            .and_then(|ticks| syscall::time().checked_add(ticks))
        else {
            putstr("usage: caps grant-pkg-safe <name> <positive-ms>\n");
            return 2;
        };
        deadline
    } else if n == 2 {
        0
    } else {
        putstr("usage: caps revoke-pkg-safe <name>\n");
        return 2;
    };
    let Some(id) = boot_catalog().and_then(|catalog| catalog.stable_name_id(name)) else {
        putstr("caps: unknown package ");
        putstr(name);
        putstr("\n");
        return 1;
    };
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PKG_SAFE;
    msg.payload[4..8].copy_from_slice(&id.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&deadline.to_le_bytes());
    if client::send_to_service(0, PM_PID, msg) != Error::Success
        || client::vu32(&client::wait_reply(PM_PID, CMD_PKG_SAFE), 4) != 0
    {
        putstr("caps: package lease request failed\n");
        return 1;
    }
    putstr(if grant {
        "caps: granted SAFE_ACCESS to "
    } else {
        "caps: revoked SAFE_ACCESS from "
    });
    putstr(name);
    putstr("\n");
    0
}

#[cfg(target_arch = "riscv64")]
fn check_handle_semantics() {
    // 1. 单调收窄与无 GRANT 权拒绝：
    let (e1, h_send_only) = syscall::handle_mint(PM_PID, HANDLE_RIGHT_SEND);
    if e1 != Error::Success {
        putstr("caps: handle_mint SEND failed\n");
        exit_protocol_status(1);
    }
    let (deny_err, _) = syscall::handle_grant(h_send_only, SHELL_PID, HANDLE_RIGHT_SEND);
    if deny_err != Error::CapDenied {
        putstr("caps: non-grantable handle was not rejected\n");
        exit_protocol_status(1);
    }
    let (e2, h_delegable) = syscall::handle_mint(PM_PID, HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT);
    if e2 != Error::Success {
        putstr("caps: handle_mint SEND|GRANT failed\n");
        exit_protocol_status(1);
    }
    let (ok_grant, _) = syscall::handle_grant(h_delegable, SHELL_PID, HANDLE_RIGHT_SEND);
    if ok_grant != Error::Success {
        putstr("caps: attenuated handle_grant failed\n");
        exit_protocol_status(1);
    }
    let _ = syscall::handle_drop(h_send_only);
    let _ = syscall::handle_drop(h_delegable);

    // 2. 真实 PID 槽位复用 ABA 防护：
    let (ce1, p1) = syscall::process_create(0, 0, 0x4010_0000);
    if ce1 != Error::Success || p1 == 0 {
        putstr("caps: ABA probe process_create #1 failed\n");
        exit_protocol_status(1);
    }
    let (me1, stale_h) = syscall::handle_mint(p1, HANDLE_RIGHT_SEND);
    if me1 != Error::Success {
        putstr("caps: ABA handle_mint #1 failed\n");
        exit_protocol_status(1);
    }
    // 启动空白进程使其触发缺页退出以释放槽位 `p1`
    let _ = syscall::process_start(p1, 0x4010_0000, 0);
    while syscall::handle_send(stale_h, core::ptr::null()) != Error::InvalidPid {
        syscall::yield_now();
    }

    // 立即再次申请进程槽：复用同一 PID 编号 `p2 == p1`，但内核代数已递增 `gen + 1`
    let (ce2, p2) = syscall::process_create(0, 0, 0x4010_0000);
    if ce2 != Error::Success || p2 != p1 {
        putstr("caps: expected PID slot reuse for ABA test\n");
        exit_protocol_status(1);
    }
    let probe_msg = client::send_msg_mut();
    *probe_msg = Message::new();
    let aba_err = syscall::handle_send(stale_h, probe_msg);
    if aba_err != Error::InvalidPid {
        putstr("caps: stale ABA handle was NOT rejected!\n");
        exit_protocol_status(1);
    }
    let (me2, fresh_h) = syscall::handle_mint(p2, HANDLE_RIGHT_SEND);
    if me2 != Error::Success || syscall::handle_send(fresh_h, probe_msg) != Error::Success {
        putstr("caps: fresh generation handle send failed\n");
        exit_protocol_status(1);
    }
    let _ = syscall::handle_drop(fresh_h);
    let _ = syscall::process_start(p2, 0x4010_0000, 0);
    client::probe_exit(p2);

    putstr("caps: handle-ipc verified (attenuated grant=ok, non-grant=CapDenied, pid-reuse ABA pid=");
    putdec(p1);
    putstr("->InvalidPid, fresh-gen=ok)\n");
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    client::wait_go();
    let n = unsafe { argc() };
    if n >= 1 {
        if let Some(first) = unsafe { arg(0) } {
            if matches!(first, "grant-pkg-safe" | "revoke-pkg-safe") {
                exit_protocol_status(package_safe(first == "grant-pkg-safe", n));
            }
            if first == "grant-safe" {
                let ms = unsafe { arg(1) }.and_then(parse_u64).unwrap_or(10_000);
                grant_safe(ms);
                exit_protocol();
            }
            if first == "revoke-safe" {
                revoke_safe();
                exit_protocol();
            }
            if first == "check-handle" {
                check_handle_semantics();
                exit_protocol();
            }
        }
    }

    let pid = if n >= 1 {
        match unsafe { arg(0) } {
            Some(s) => match parse_pid(s) {
                Some(p) => p,
                None => {
                    putstr("usage: caps [pid | grant-safe [ms] | revoke-safe | grant-pkg-safe <name> <ms> | revoke-pkg-safe <name> | check-handle]\n");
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
    let safe_access = client::pm_cap_query(pid, CAP_SAFE_ACCESS);

    putstr("caps ");
    putdec(pid);
    putstr(" -> {");
    let mut first = true;
    for (enabled, label) in [
        (store_read, "STORE_READ"),
        (ipc_use, "IPC_USE"),
        (fs_read, "FS_READ"),
        (fs_write, "FS_WRITE"),
        (safe_access, "SAFE_ACCESS"),
    ] {
        if enabled {
            if !first {
                putstr(", ");
            }
            putstr(label);
            first = false;
        }
    }
    putstr("} (pm cap_query, D45)\n");
    exit_protocol()
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-caps");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
