//! `caps` —— 能力账本查询、声明式权限集模板、时限 `/safe` 租约、系统策略配置凭证与端到端安全隔离对抗自检模块。
//!
//! 从 `sys_ops` 独立拆出以保持职责内聚，所有高频 IPC / VFS 辅助原语显式标记 `#[inline(never)]`
//! 以消除 `lto = "fat"` 跨调用点重复展开导致的代码膨胀。

use super::*;

// ---------------------------------------------------------------------------
// 6. caps
// ---------------------------------------------------------------------------

fn grant_safe(ms: u64) -> u32 {
    let deadline = syscall::time().saturating_add(ms.saturating_mul(TICKS_PER_MS));
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_GRANT;
    msg.payload[4..12].copy_from_slice(&(CAP_TARGET_CALLER_SHELL as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&CAP_SAFE_ACCESS.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&deadline.to_le_bytes());
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        putstr("caps: grant-safe send failed\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_GRANT);
    if client::vu32(&reply, 4) != 0 {
        putstr("caps: grant-safe rejected\n");
        return 1;
    }
    let resolved_pid = client::vu32(&reply, 8) as usize;
    putstr("caps: granted timeboxed SAFE_ACCESS to shell (pid ");
    putdec(if resolved_pid != 0 { resolved_pid } else { SHELL_PID });
    putstr(", ");
    putdec(ms as usize);
    putstr(" ms)\n");
    0
}

fn revoke_safe() -> u32 {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_REVOKE;
    msg.payload[4..12].copy_from_slice(&(CAP_TARGET_CALLER_SHELL as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&CAP_SAFE_ACCESS.to_le_bytes());
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        putstr("caps: revoke-safe send failed\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_REVOKE);
    if client::vu32(&reply, 4) != 0 {
        putstr("caps: revoke-safe rejected\n");
        return 1;
    }
    let resolved_pid = client::vu32(&reply, 8) as usize;
    putstr("caps: revoked SAFE_ACCESS from shell (pid ");
    putdec(if resolved_pid != 0 { resolved_pid } else { SHELL_PID });
    putstr(")\n");
    0
}

fn package_safe(grant: bool, n: usize) -> u32 {
    let Some(name) = arg_str(1).filter(|s| !s.is_empty()) else {
        putstr("caps: package name required\n");
        return 2;
    };
    let ttl_ms = if grant {
        let ms = arg_str(2).and_then(parse_u64);
        let Some(ms) = ms.filter(|&ms| ms > 0 && ms <= u32::MAX as u64 && n == 3) else {
            putstr("usage: caps grant-pkg-safe <name> <positive-ms>\n");
            return 2;
        };
        ms as u32
    } else if n == 2 {
        0
    } else {
        putstr("usage: caps revoke-pkg-safe <name>\n");
        return 2;
    };
    let name_bytes = name.as_bytes();
    if name_bytes.len() > PKG_SAFE_NAME_MAX {
        putstr("caps: package lease ");
        putstr(name);
        putstr(" -> NotFound\n");
        return 1;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PKG_SAFE;
    msg.payload[1] = if grant { PKG_SAFE_GRANT } else { PKG_SAFE_REVOKE };
    msg.payload[2] = name_bytes.len() as u8;
    msg.payload[4..8].copy_from_slice(&ttl_ms.to_le_bytes());
    msg.payload[8..8 + name_bytes.len()].copy_from_slice(name_bytes);
    let serr = syscall::ipc_send(PM_PID, msg);
    let err = if serr != Error::Success {
        serr
    } else {
        let reply = client::wait_reply(PM_PID, CMD_PKG_SAFE);
        syscall::err_of(client::vu32(&reply, 4) as usize)
    };
    if err != Error::Success {
        putstr("caps: package lease ");
        putstr(name);
        putstr(" -> ");
        putstr(pm_err_name(err));
        putstr("\n");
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

fn check_handle_semantics() -> u32 {
    // 1. 普通进程持有的 SEND-only 句柄不可转授（单调权限收窄边界）：
    let (e1, h_send_only) = syscall::handle_mint(PM_PID, HANDLE_RIGHT_SEND);
    if e1 != Error::Success {
        putstr("caps: handle_mint SEND failed\n");
        return 1;
    }
    let (deny_err, _) = syscall::handle_grant(h_send_only, SHELL_PID, HANDLE_RIGHT_SEND);
    let _ = syscall::handle_drop(h_send_only);
    if deny_err != Error::CapDenied {
        putstr("caps: non-grantable handle was not rejected\n");
        return 1;
    }

    // 2. 验证微内核根能力边界：普通进程（kernel_caps == 0）直调特权原语一律返回 CapDenied：
    let mut metrics_buf = [0u64; 5];
    if syscall::handle_mint(PM_PID, HANDLE_RIGHT_SEND | HANDLE_RIGHT_GRANT).0 != Error::CapDenied
        || syscall::process_create(0, 0, 0x4010_0000).0 != Error::CapDenied
        || syscall::watch(PM_PID, WATCH_OP_REGISTER as usize) != Error::CapDenied
        || syscall::map_block(PM_PID, 0x40C0_0000, 0x8540_0000, PERM_RW) != Error::CapDenied
        || syscall::map_page(PM_PID, 0x40C0_0000, 0x8540_0000, PERM_RW) != Error::CapDenied
        || syscall::unmap_block(PM_PID, 0x40C0_0000) != Error::CapDenied
        || syscall::unmap_page(PM_PID, 0x40C0_0000) != Error::CapDenied
        || syscall::workspace(WS_OP_DESTROY as usize, 99, 0).0 != Error::CapDenied
        || syscall::workspace(WS_OP_FREEZE as usize, 1, 0).0 != Error::CapDenied
        || syscall::workspace(WS_OP_THAW as usize, 1, 0).0 != Error::CapDenied
        || syscall::workspace(WS_OP_DAEMON as usize, 1, 1).0 != Error::CapDenied
        || syscall::workspace(WS_OP_VCON_DUMP as usize, 0, 0).0 != Error::CapDenied
        || syscall::workspace(WS_OP_KLOG_DUMP as usize, 0, 0).0 != Error::CapDenied
        || syscall::workspace3(WS_OP_SET_NAME as usize, 0, b'x' as usize, 0).0 != Error::CapDenied
        || syscall::workspace(WS_OP_SET_WEIGHT as usize, 0, 200).0 != Error::CapDenied
        || syscall::workspace(WS_OP_SCHED_INFO as usize, 0, 0).0 != Error::Success
        || syscall::klog(b"probe") != Error::CapDenied
        || syscall::fault_reply(PM_PID, FAULT_ACTION_RESUME as usize) != Error::CapDenied
        || syscall::proc_metrics(PM_PID, metrics_buf.as_mut_ptr()).0 != Error::CapDenied
        || syscall::proc_attention(PM_PID, 0).0 != Error::CapDenied
        || syscall::pipe_create(PM_PID, SHELL_PID).0 != Error::CapDenied
        || syscall::irq_bind(1, SHELL_PID) != Error::CapDenied
        || syscall::irq_wait(1, 0).0 != Error::CapDenied
        || syscall::irq_ack(1) != Error::CapDenied
        || syscall::workspace(shared::WS_OP_DEV_INFO as usize, 0, 0).0 != Error::CapDenied
    {
        putstr("caps: unprivileged kernel syscall was NOT rejected with CapDenied\n");
        return 1;
    }

    // 2b. 确认 service-store 的内部卷维护命令严格限定 VFS_PID，普通进程直调返回 ERR_CAP_DENIED：
    for store_cmd in [STORE_CMD_GC_COMPACT, STORE_CMD_VOLUME_USAGE] {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = store_cmd;
        if syscall::ipc_send(ST_PID, msg) != Error::Success {
            putstr("caps: store probe send failed\n");
            return 1;
        }
        let reply = client::wait_reply(ST_PID, store_cmd);
        if client::vu32(&reply, 4) != STORE_ERR_CAP_DENIED {
            putstr("caps: direct service-store gc/usage was NOT rejected with CapDenied\n");
            return 1;
        }
    }

    // 3. 委托具备根能力的 service-pm 执行特权句柄转授与真实 PID 复用 ABA 探针：
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CHECK_HANDLE;
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        putstr("caps: check-handle pm send failed\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_CHECK_HANDLE);
    let pm_err = syscall::err_of(client::vu32(&reply, 4) as usize);
    let p1 = client::vu32(&reply, 8) as usize;
    if pm_err != Error::Success || p1 == 0 {
        putstr("caps: pm check-handle failed (err ");
        putdec(pm_err as usize);
        putstr(")\n");
        return 1;
    }

    putstr("caps: handle-ipc verified (attenuated grant=ok, non-grant=CapDenied, pid-reuse ABA pid=");
    putdec(p1);
    putstr("->InvalidPid, fresh-gen=ok)\n");
    putstr("caps: kernel-isolation verified (proc/map/watch/mint-grant/ws-mutate=CapDenied)\n");
    0
}

pub(super) fn pm_err_name(err: Error) -> &'static str {
    match err {
        Error::Success => "Success",
        Error::InvalidPid => "InvalidPid",
        Error::QueueFull => "QueueFull",
        Error::NoFreeSlot => "NoFreeSlot",
        Error::InvalidArg => "InvalidArg",
        Error::NotFound => "NotFound",
        Error::CapDenied => "CapDenied",
        Error::CapExpired => "CapExpired",
        Error::NoData => "NoData",
        Error::NoSpace => "NoSpace",
        Error::Io => "Io",
        Error::BrokenPipe => "BrokenPipe",
    }
}

fn put_bytes(bytes: &[u8]) {
    for &b in bytes {
        syscall::putchar(b);
    }
}

#[inline(never)]
fn pm_system_policy() -> Result<(u32, u32, bool), Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_POLICY;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let reply = client::wait_reply(PM_PID, CMD_SYSTEM_POLICY);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err != Error::Success {
        return Err(err);
    }
    Ok((
        client::vu32(&reply, 8),
        client::vu32(&reply, 12),
        client::vu32(&reply, 16) != 0,
    ))
}

#[inline(never)]
fn pm_system_ticket(sys_op: u32) -> Result<(u64, u64), Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_TICKET;
    msg.payload[4..8].copy_from_slice(&sys_op.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let reply = client::wait_reply(PM_PID, CMD_SYSTEM_TICKET);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err != Error::Success {
        return Err(err);
    }
    Ok((client::vu64(&reply, 8), client::vu64(&reply, 16)))
}

#[inline(never)]
fn pm_system_request(
    sys_op: u32,
    token_id: u64,
    arg1: u64,
    arg2: u64,
) -> Result<(u64, u64), Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_REQUEST;
    msg.payload[4..8].copy_from_slice(&sys_op.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&token_id.to_le_bytes());
    msg.payload[16..24].copy_from_slice(&arg1.to_le_bytes());
    msg.payload[24..32].copy_from_slice(&arg2.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let reply = client::wait_reply(PM_PID, CMD_SYSTEM_REQUEST);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err != Error::Success {
        return Err(err);
    }
    Ok((client::vu64(&reply, 16), client::vu64(&reply, 24)))
}

fn caps_template_list() -> u32 {
    let mut idx = 0u8;
    let mut total_seen: u8;
    loop {
        let msg = client::send_msg_mut();
        encode_tmpl_get_req(&mut msg.payload, idx);
        let serr = syscall::ipc_send(PM_PID, msg);
        if serr != Error::Success {
            putstr("caps template list -> ");
            putstr(pm_err_name(serr));
            putstr("\n");
            return 1;
        }
        let reply = client::wait_reply(PM_PID, CMD_CAP_TEMPLATE);
        let Some((status, total, tmpl)) = decode_tmpl_get_reply(&reply.payload) else {
            putstr("caps template list -> InvalidArg\n");
            return 1;
        };
        total_seen = total;
        if status != Error::Success {
            if idx == 0 && status == Error::NotFound && total == 0 {
                break;
            }
            putstr("caps template list -> ");
            putstr(pm_err_name(status));
            putstr("\n");
            return 1;
        }
        put_bytes(tmpl.name_bytes());
        putstr(if tmpl.builtin { " [builtin] caps=" } else { " [custom] caps=" });
        puthex8(tmpl.caps as usize);
        putstr(" ttl_ms=");
        putdec(tmpl.ttl_ms as usize);
        putstr("\n");
        idx = idx.saturating_add(1);
        if idx >= total {
            break;
        }
    }
    putstr("caps template list -> ");
    putdec(total_seen as usize);
    putstr(" templates\n");
    0
}

fn caps_template_load(path: &str) -> u32 {
    struct TmplBuf(core::cell::UnsafeCell<[u8; 2048]>);
    unsafe impl Sync for TmplBuf {}
    static BUF: TmplBuf = TmplBuf(core::cell::UnsafeCell::new([0; 2048]));

    // SAFETY: 独立单线程命令进程，仅在本次调用中独占借用函数局部 .bss 缓冲。
    let buf = unsafe { &mut *BUF.0.get() };
    let n = match Client::new().read(path.as_bytes(), buf) {
        Ok(n) => n,
        Err(err) => {
            putstr("caps template load ");
            putstr(path);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let tmpl = match parse_template(&buf[..n]) {
        Ok(t) => t,
        Err(err) => {
            putstr("caps template load ");
            putstr(path);
            putstr(" -> ");
            putstr(err.label());
            putstr("\n");
            return 1;
        }
    };

    let msg = client::send_msg_mut();
    encode_tmpl_register_req(&mut msg.payload, &tmpl);
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("caps template load ");
        putstr(path);
        putstr(" -> ");
        putstr(pm_err_name(serr));
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_TEMPLATE);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err != Error::Success {
        putstr("caps template load ");
        putstr(path);
        putstr(" -> ");
        putstr(pm_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("caps template load ");
    putstr(path);
    putstr(" -> ok (");
    put_bytes(tmpl.name_bytes());
    putstr(" caps=");
    puthex8(tmpl.caps as usize);
    putstr(" ttl_ms=");
    putdec(tmpl.ttl_ms as usize);
    putstr(")\n");
    0
}

fn caps_template_apply(name: &str, pid: usize) -> u32 {
    if name.is_empty() || name.len() > MAX_TEMPLATE_NAME {
        putstr("caps template apply ");
        putstr(name);
        putstr(" pid ");
        putdec(pid);
        putstr(" -> InvalidArg\n");
        return 1;
    }
    let msg = client::send_msg_mut();
    if !encode_tmpl_apply_req(&mut msg.payload, pid as u32, name.as_bytes()) {
        putstr("caps template apply ");
        putstr(name);
        putstr(" pid ");
        putdec(pid);
        putstr(" -> InvalidArg\n");
        return 1;
    }
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("caps template apply ");
        putstr(name);
        putstr(" pid ");
        putdec(pid);
        putstr(" -> ");
        putstr(pm_err_name(serr));
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_CAP_TEMPLATE);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    let eff_caps = client::vu32(&reply, 8);
    let resolved_pid = client::vu32(&reply, 12) as usize;
    let shown_pid = if resolved_pid != 0 { resolved_pid } else { pid };
    if err != Error::Success {
        putstr("caps template apply ");
        putstr(name);
        putstr(" pid ");
        putdec(shown_pid);
        putstr(" -> ");
        putstr(pm_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("caps template apply ");
    putstr(name);
    putstr(" pid ");
    putdec(shown_pid);
    putstr(" -> ok (caps=");
    puthex8(eff_caps as usize);
    putstr(")\n");
    0
}

fn caps_template() -> u32 {
    match arg_str(1) {
        Some("list") => caps_template_list(),
        Some("load") => match arg_str(2).filter(|s| !s.is_empty()) {
            Some(path) => caps_template_load(path),
            None => {
                putstr("usage: caps template load <path>\n");
                1
            }
        },
        Some("apply") => {
            let Some(name) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("usage: caps template apply <name> [pid]\n");
                return 1;
            };
            let pid = match arg_str(3) {
                Some(s) => match parse_pid(s) {
                    Some(p) => p,
                    None => {
                        putstr("caps template apply: invalid pid\n");
                        return 1;
                    }
                },
                None => CAP_TARGET_CALLER_SHELL as usize,
            };
            caps_template_apply(name, pid)
        }
        _ => {
            putstr("usage: caps template <list | load <path> | apply <name> [pid]>\n");
            1
        }
    }
}

fn caps_system_probe() -> u32 {
    let cur_ttl = match pm_system_policy() {
        Ok((ttl, _, _)) => ttl,
        Err(err) => {
            putstr("caps system probe -> policy query failed (");
            putstr(pm_err_name(err));
            putstr(")\n");
            return 1;
        }
    };

    #[inline(never)]
    fn probe_fail(step: usize) -> u32 {
        putstr("caps system probe -> failed check ");
        putdec(step);
        putstr("\n");
        1
    }
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, 0, cur_ttl as u64, 0) != Err(Error::CapDenied) {
        return probe_fail(1);
    }
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, 0xDEAD_BEEF, cur_ttl as u64, 0)
        != Err(Error::CapDenied)
    {
        return probe_fail(2);
    }
    let Ok((tok3, _)) = pm_system_ticket(SYS_OP_SET_MAX_SAFE_TTL) else {
        return probe_fail(3);
    };
    if pm_system_request(SYS_OP_SET_USER_CAPS, tok3, BASE_CAP_MASK as u64, 0)
        != Err(Error::CapDenied)
    {
        return probe_fail(3);
    }
    let Ok((tok4, _)) = pm_system_ticket(SYS_OP_SET_MAX_SAFE_TTL) else {
        return probe_fail(4);
    };
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, tok4, cur_ttl as u64, 0).is_err()
        || pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, tok4, cur_ttl as u64, 0)
            != Err(Error::CapDenied)
    {
        return probe_fail(4);
    }
    let Ok((tok5, _)) = pm_system_ticket(SYS_OP_SET_USER_CAPS) else {
        return probe_fail(5);
    };
    if pm_system_request(SYS_OP_SET_USER_CAPS, tok5, ALL_USER_CAP_MASK as u64, 0)
        != Err(Error::InvalidArg)
    {
        return probe_fail(5);
    }
    for &(bad_target, bad_cap, bad_dl) in &[
        (CAP_TARGET_USER as u64, CAP_FS_WRITE, 0u64),
        (
            PM_PID as u64,
            CAP_SAFE_ACCESS,
            syscall::time().saturating_add(5_000 * TICKS_PER_MS),
        ),
    ] {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CAP_GRANT;
        msg.payload[4..12].copy_from_slice(&bad_target.to_le_bytes());
        msg.payload[12..16].copy_from_slice(&bad_cap.to_le_bytes());
        msg.payload[16..24].copy_from_slice(&bad_dl.to_le_bytes());
        if syscall::ipc_send(PM_PID, msg) != Error::Success {
            return probe_fail(6);
        }
        let reply = client::wait_reply(PM_PID, CMD_CAP_GRANT);
        if syscall::err_of(client::vu32(&reply, 4) as usize) != Error::CapDenied {
            return probe_fail(6);
        }
    }

    putstr("caps system probe -> ok (6/6 adversarial checks passed)\n");
    0
}

fn caps_system() -> u32 {
    match arg_str(1) {
        Some("status") => match pm_system_policy() {
            Ok((ttl, user_caps, allow_exp)) => {
                putstr("caps system status -> max_safe_ttl_ms=");
                putdec(ttl as usize);
                putstr(" user_caps=");
                puthex8(user_caps as usize);
                putstr(" experimental=");
                putstr(if allow_exp { "on" } else { "off" });
                putstr("\n");
                0
            }
            Err(err) => {
                putstr("caps system status -> ");
                putstr(pm_err_name(err));
                putstr("\n");
                1
            }
        },
        Some("set-experimental") => {
            let Some(mode) = arg_str(2) else {
                putstr("usage: caps system set-experimental <on|off>\n");
                return 1;
            };
            let val = match mode {
                "on" => 1u64,
                "off" => 0u64,
                _ => {
                    putstr("usage: caps system set-experimental <on|off>\n");
                    return 1;
                }
            };
            let tok = match pm_system_ticket(SYS_OP_SET_EXPERIMENTAL) {
                Ok((t, _)) => t,
                Err(err) => {
                    putstr("caps system set-experimental ");
                    putstr(mode);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    return 1;
                }
            };
            match pm_system_request(SYS_OP_SET_EXPERIMENTAL, tok, val, 0) {
                Ok((prev, _)) => {
                    putstr("caps system set-experimental ");
                    putstr(mode);
                    putstr(" -> ok (prev=");
                    putstr(if prev != 0 { "on" } else { "off" });
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("caps system set-experimental ");
                    putstr(mode);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("set-max-safe-ttl") => {
            let Some(ms) = arg_str(2).and_then(parse_u64).filter(|&v| v <= u32::MAX as u64) else {
                putstr("usage: caps system set-max-safe-ttl <ms>\n");
                return 1;
            };
            let tok = match pm_system_ticket(SYS_OP_SET_MAX_SAFE_TTL) {
                Ok((t, _)) => t,
                Err(err) => {
                    putstr("caps system set-max-safe-ttl ");
                    putdec(ms as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    return 1;
                }
            };
            match pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, tok, ms, 0) {
                Ok((prev, _)) => {
                    putstr("caps system set-max-safe-ttl ");
                    putdec(ms as usize);
                    putstr(" -> ok (prev=");
                    putdec(prev as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("caps system set-max-safe-ttl ");
                    putdec(ms as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("set-user-caps") => {
            let Some(new_caps) = arg_str(2).and_then(parse_u32_mask) else {
                putstr("usage: caps system set-user-caps <hex-or-dec>\n");
                return 1;
            };
            let tok = match pm_system_ticket(SYS_OP_SET_USER_CAPS) {
                Ok((t, _)) => t,
                Err(err) => {
                    putstr("caps system set-user-caps ");
                    puthex8(new_caps as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    return 1;
                }
            };
            match pm_system_request(SYS_OP_SET_USER_CAPS, tok, new_caps as u64, 0) {
                Ok((prev, _)) => {
                    putstr("caps system set-user-caps ");
                    puthex8(new_caps as usize);
                    putstr(" -> ok (prev=");
                    puthex8(prev as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("caps system set-user-caps ");
                    puthex8(new_caps as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("set-ws-quota") => {
            let (Some(ws_id), Some(max_blocks)) = (
                arg_str(2).and_then(parse_u64),
                arg_str(3).and_then(parse_u64),
            ) else {
                putstr("usage: caps system set-ws-quota <ws_id> <max_blocks>\n");
                return 1;
            };
            let tok = match pm_system_ticket(SYS_OP_SET_WS_QUOTA) {
                Ok((t, _)) => t,
                Err(err) => {
                    putstr("caps system set-ws-quota ");
                    putdec(ws_id as usize);
                    putstr(" ");
                    putdec(max_blocks as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    return 1;
                }
            };
            match pm_system_request(SYS_OP_SET_WS_QUOTA, tok, ws_id, max_blocks) {
                Ok(_) => {
                    putstr("caps system set-ws-quota ");
                    putdec(ws_id as usize);
                    putstr(" ");
                    putdec(max_blocks as usize);
                    putstr(" -> ok\n");
                    0
                }
                Err(err) => {
                    putstr("caps system set-ws-quota ");
                    putdec(ws_id as usize);
                    putstr(" ");
                    putdec(max_blocks as usize);
                    putstr(" -> ");
                    putstr(pm_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("probe") => caps_system_probe(),
        _ => {
            putstr("usage: caps system <status | set-max-safe-ttl <ms> | set-user-caps <mask> | set-ws-quota <ws_id> <blocks> | set-experimental <on|off> | probe>\n");
            1
        }
    }
}

/// K2 弹性用户栈按需扩容探针：递归 6 层 × 4 KiB 栈帧（共 ~24 KiB，远超初始 8 KiB 栈映射），
/// 逐帧写入确定性字节模式并在回溯阶段逐字节校验，确保透明缺页扩容无损保留寄存器与栈数据。
#[inline(never)]
fn stack_grow_recurse(depth: usize) -> bool {
    let mut frame = [0u8; 4096];
    let seed = (depth as u8).wrapping_mul(37).wrapping_add(0x5A);
    let mut i = 0usize;
    while i < frame.len() {
        let val = seed.wrapping_add((i >> 6) as u8);
        unsafe { core::ptr::write_volatile(frame.as_mut_ptr().add(i), val) };
        i += 64;
    }
    unsafe {
        core::ptr::write_volatile(frame.as_mut_ptr(), seed);
        core::ptr::write_volatile(frame.as_mut_ptr().add(frame.len() - 1), seed ^ 0xFF);
    }
    let child_ok = if depth > 1 {
        stack_grow_recurse(depth - 1)
    } else {
        true
    };
    if !child_ok {
        return false;
    }
    let mut j = 0usize;
    while j < frame.len() {
        let expect = seed.wrapping_add((j >> 6) as u8);
        let got = unsafe { core::ptr::read_volatile(frame.as_ptr().add(j)) };
        if got != expect {
            return false;
        }
        j += 64;
    }
    let first = unsafe { core::ptr::read_volatile(frame.as_ptr()) };
    let last = unsafe { core::ptr::read_volatile(frame.as_ptr().add(frame.len() - 1)) };
    first == seed && last == (seed ^ 0xFF)
}

fn caps_supervise_fault() -> u32 {
    let Some(name) = arg_str(1).filter(|s| !s.is_empty()) else {
        putstr("usage: caps supervise-fault <reg|store|blk|vfs|asm|net>\n");
        return 1;
    };
    if arg_str(2).is_some() {
        putstr("usage: caps supervise-fault <reg|store|blk|vfs|asm|net>\n");
        return 1;
    }
    let Some((target_pid, svc_label)) = parse_supervised_service(name) else {
        putstr("caps supervise-fault ");
        putstr(name);
        putstr(" -> InvalidArg\n");
        return 1;
    };
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SUPERVISE_FAULT;
    msg.payload[1] = target_pid as u8;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("caps supervise-fault ");
        putstr(name);
        putstr(" -> ");
        putstr(pm_err_name(serr));
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_SUPERVISE_FAULT);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    let respawns = client::vu32(&reply, 8);
    let aba_ok = client::vu32(&reply, 12);
    if err != Error::Success || aba_ok == 0 {
        putstr("caps supervise-fault ");
        putstr(name);
        putstr(" -> ");
        putstr(pm_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("caps supervise-fault ");
    putstr(svc_label);
    putstr(" (pid ");
    putdec(target_pid);
    putstr(") -> ok (respawns=");
    putdec(respawns as usize);
    putstr(", stale_handle=InvalidPid)\n");
    0
}

pub fn caps() -> u32 {
    let n = arg_count();
    if let Some(first) = arg_str(0) {
        if is_help_flag(first) {
            putstr(CAPS_HELP);
            return 0;
        }
        match first {
            "grants" => return caps_list_grants(),
            "grant-path" => return caps_grant_path(),
            "revoke-path" => return caps_revoke_path(),
            "grant-svc" => return caps_grant_svc(),
            "revoke-svc" => return caps_revoke_svc(),
            "check-grant" => return check_grant_and_lease(),
            "template" => return caps_template(),
            "system" => return caps_system(),
            "grant-pkg-safe" | "revoke-pkg-safe" => {
                return package_safe(first == "grant-pkg-safe", n);
            }
            "grant-safe" => {
                let ms = arg_str(1).and_then(parse_u64).unwrap_or(10_000);
                return grant_safe(ms);
            }
            "revoke-safe" => return revoke_safe(),
            "check-handle" => return check_handle_semantics(),
            "check-commit" => return check_commit_and_aslr(),
            "check-threads" => return check_threads_and_coro(),
            "supervise-fault" => return caps_supervise_fault(),
            "probe-stack-grow" => {
                if stack_grow_recurse(6) {
                    putstr("caps probe-stack-grow -> ok (depth=6, 24KiB verified)\n");
                    return 0;
                }
                putstr("caps probe-stack-grow -> CORRUPTED\n");
                return 1;
            }
            "probe-stack-overflow" => {
                unsafe {
                    core::ptr::write_volatile(USER_STACK_GUARD_VA as *mut u32, 0xDEAD_BEEF);
                }
                putstr("caps: ERROR guard page writable\n");
                return 0;
            }
            "probe-mmio" => {
                let _ = unsafe { core::ptr::read_volatile(0x1000_0000usize as *const u32) };
                putstr("caps: ERROR mmio readable\n");
                return 0;
            }
            "probe-ramdisk" => {
                let _ = unsafe { core::ptr::read_volatile(0x8A00_0000usize as *const u32) };
                putstr("caps: ERROR ramdisk readable\n");
                return 0;
            }
            "probe-pkg-cache" => {
                let _ = unsafe { core::ptr::read_volatile(0x8960_0000usize as *const u32) };
                putstr("caps: ERROR pkg-cache readable\n");
                return 0;
            }
            _ => {}
        }
    }

    let pid = if let Some(s) = arg_str(0) {
        match parse_pid(s) {
            Some(p) => p,
            None => {
                putstr(CAPS_HELP);
                return 1;
            }
        }
    } else if n >= 1 {
        putstr(CAPS_HELP);
        return 1;
    } else {
        CAP_TARGET_CALLER_SHELL as usize
    };

    let (store_read, shown_pid) = client::pm_cap_query_target(pid, CAP_STORE_READ);
    let ipc_use = client::pm_cap_query(shown_pid, CAP_IPC_USE);
    let fs_read = client::pm_cap_query(shown_pid, CAP_FS_READ);
    let fs_write = client::pm_cap_query(shown_pid, CAP_FS_WRITE);
    let safe_access = client::pm_cap_query(shown_pid, CAP_SAFE_ACCESS);

    putstr("caps ");
    putdec(shown_pid);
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
    0
}


// ---------------------------------------------------------------------------
// 11. ADR-T4 / ADR-T5 Scoped Grant CLI & Adversarial Verification
// ---------------------------------------------------------------------------

fn parse_fs_rights_arg(s: &str) -> Option<u32> {
    match s {
        "r" | "R" | "read" | "FS_READ" => Some(CAP_FS_READ),
        "w" | "W" | "write" | "FS_WRITE" => Some(CAP_FS_WRITE),
        "rw" | "RW" => Some(CAP_FS_READ | CAP_FS_WRITE),
        "s" | "S" | "safe" | "SAFE_ACCESS" => Some(CAP_SAFE_ACCESS),
        "rs" | "RS" => Some(CAP_FS_READ | CAP_SAFE_ACCESS),
        "rws" | "RWS" => Some(CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS),
        _ => parse_u32_mask(s).filter(|&m| m != 0 && (m & !ALL_USER_CAP_MASK) == 0),
    }
}

fn parse_svc_rights_arg(s: &str) -> Option<u32> {
    match s {
        "ipc" | "IPC_USE" => Some(CAP_IPC_USE),
        "store" | "STORE_READ" => Some(CAP_STORE_READ),
        _ => parse_u32_mask(s).filter(|&m| m != 0 && (m & !ALL_USER_CAP_MASK) == 0),
    }
}

fn parse_tag4_padded(s: &str) -> Option<[u8; 4]> {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 4 || b.contains(&0) {
        return None;
    }
    let mut out = [b' '; 4];
    out[..b.len()].copy_from_slice(b);
    Some(out)
}

#[inline(never)]
fn send_scoped_grant(req: &ScopedGrantReq) -> Result<usize, Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    encode_scoped_grant_req(&mut msg.payload, req);
    let serr = client::send_to_service(0, PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let rep = client::wait_reply(PM_PID, CMD_CAP_GRANT_SCOPED);
    let status = syscall::err_of(client::vu32(&rep, 4) as usize);
    if status == Error::Success {
        Ok(client::vu32(&rep, 8) as usize)
    } else {
        Err(status)
    }
}

#[inline(never)]
fn send_scoped_revoke(
    target_pid: u16,
    rights: u32,
    scope: &GrantScope,
    exact_scope: bool,
) -> Result<usize, Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    encode_scoped_revoke_req(&mut msg.payload, target_pid, rights, scope, exact_scope);
    let serr = client::send_to_service(0, PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let rep = client::wait_reply(PM_PID, CMD_CAP_REVOKE_SCOPED);
    let status = syscall::err_of(client::vu32(&rep, 4) as usize);
    if status == Error::Success {
        Ok(client::vu32(&rep, 8) as usize)
    } else {
        Err(status)
    }
}

fn caps_list_grants() -> u32 {
    let target_in = match arg_str(1) {
        Some(s) => match parse_pid(s).filter(|&p| p > 0 && p <= u16::MAX as usize) {
            Some(p) => p as u16,
            None => {
                putstr("caps grants: invalid pid\n");
                return 2;
            }
        },
        None => TARGET_CALLER_SHELL_U16,
    };
    if arg_str(2).is_some() {
        putstr("usage: caps grants [pid]\n");
        return 2;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_CAP_LIST_GRANTS;
    msg.payload[1] = LIST_GRANTS_OP_PRINCIPAL;
    msg.payload[4..6].copy_from_slice(&target_in.to_le_bytes());
    if client::send_to_service(0, PM_PID, msg) != Error::Success {
        putstr("caps grants: pm send failed\n");
        return 1;
    }
    let rep = client::wait_reply(PM_PID, CMD_CAP_LIST_GRANTS);
    let (principal, base_caps, count) = match decode_list_principal_reply(&rep.payload) {
        Ok(v) => v,
        Err(e) => {
            putstr("caps grants -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            return 1;
        }
    };
    putstr("caps grants pid ");
    putdec(principal.pid as usize);
    putstr(" -> principal=(uid=");
    puthex32(principal.user_id as usize);
    putstr(", ws=");
    putdec(principal.ws_id as usize);
    putstr(", pkg=");
    putdec(principal.pkg_id as usize);
    putstr(", pid=");
    putdec(principal.pid as usize);
    putstr(") base=");
    puthex8(base_caps as usize);
    putstr(" active=");
    putdec(count as usize);
    putstr("\n");

    for i in 0..(count as usize) {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_CAP_LIST_GRANTS;
        req.payload[1] = LIST_GRANTS_OP_ENTRY;
        req.payload[2] = i as u8;
        req.payload[4..6].copy_from_slice(&principal.pid.to_le_bytes());
        if client::send_to_service(0, PM_PID, req) != Error::Success {
            break;
        }
        let er = client::wait_reply(PM_PID, CMD_CAP_LIST_GRANTS);
        let Ok(info) = decode_list_entry_reply(&er.payload) else {
            break;
        };
        putstr("  [");
        putdec(i);
        putstr("] scope=");
        match &info.scope {
            GrantScope::Any => putstr("any"),
            GrantScope::PathPrefix { len, bytes } => {
                putstr("path:");
                if let Ok(s) = core::str::from_utf8(&bytes[..(*len as usize)]) {
                    putstr(s);
                }
            }
            GrantScope::ServiceTag(tag) => {
                putstr("svc:");
                for &b in trim_ascii(tag) {
                    let _ = syscall::putchar(b);
                }
            }
        }
        putstr(" rights=");
        puthex8(info.rights as usize);
        putstr(" depth=");
        putdec(info.max_depth as usize);
        putstr(" ttl=");
        if info.rem_ttl_ms == u32::MAX {
            putstr("inf\n");
        } else {
            putdec(info.rem_ttl_ms as usize);
            putstr("ms\n");
        }
    }
    0
}

fn caps_grant_path() -> u32 {
    let (Some(prefix), Some(rights_s)) = (arg_str(1), arg_str(2)) else {
        putstr("usage: caps grant-path <prefix> <r|w|rw|s|rws> [ttl_ms] [depth] [pid]\n");
        return 2;
    };
    let Ok(scope) = GrantScope::path_prefix(prefix.as_bytes()) else {
        putstr("caps grant-path -> InvalidArg\n");
        return 1;
    };
    let Some(rights) = parse_fs_rights_arg(rights_s) else {
        putstr("caps grant-path -> InvalidArg\n");
        return 2;
    };
    let default_ttl = if (rights & CAP_SAFE_ACCESS) != 0 { 10_000 } else { 0 };
    let ttl_ms = match arg_str(3) {
        Some(s) => match parse_u64(s).filter(|&v| v <= u32::MAX as u64) {
            Some(v) => v as u32,
            None => {
                putstr("caps grant-path -> InvalidArg\n");
                return 2;
            }
        },
        None => default_ttl,
    };
    let max_depth = match arg_str(4) {
        Some(s) => match parse_u64(s).filter(|&v| v <= GRANT_MAX_DEPTH as u64) {
            Some(v) => v as u8,
            None => {
                putstr("caps grant-path -> InvalidArg\n");
                return 2;
            }
        },
        None => GRANT_MAX_DEPTH,
    };
    let target_pid = match arg_str(5) {
        Some(s) => match parse_pid(s).filter(|&p| p > 0 && p <= u16::MAX as usize) {
            Some(p) => p as u16,
            None => {
                putstr("caps grant-path -> InvalidPid\n");
                return 2;
            }
        },
        None => TARGET_CALLER_SHELL_U16,
    };
    finish_scoped_grant(
        "caps grant-path ",
        prefix,
        &ScopedGrantReq {
            target_pid,
            rights,
            ttl_ms,
            max_depth,
            delegate: false,
            scope,
        },
    )
}

#[inline(never)]
fn finish_scoped_grant(label: &str, subject: &str, req: &ScopedGrantReq) -> u32 {
    putstr(label);
    putstr(subject);
    match send_scoped_grant(req) {
        Ok(resolved) => {
            putstr(" -> ok (pid=");
            putdec(resolved);
            putstr(", rights=");
            puthex8(req.rights as usize);
            putstr(", depth=");
            putdec(req.max_depth as usize);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr(" -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            1
        }
    }
}

#[inline(never)]
fn finish_scoped_revoke(
    label: &str,
    subject: &str,
    target_pid: u16,
    rights: u32,
    scope: &GrantScope,
) -> u32 {
    putstr(label);
    putstr(subject);
    match send_scoped_revoke(target_pid, rights, scope, false) {
        Ok(touched) => {
            putstr(" -> ok (revoked=");
            putdec(touched);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr(" -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            1
        }
    }
}

fn caps_revoke_path() -> u32 {
    let Some(prefix) = arg_str(1) else {
        putstr("usage: caps revoke-path <prefix> [r|w|rw|s|rws] [pid]\n");
        return 2;
    };
    let Ok(scope) = GrantScope::path_prefix(prefix.as_bytes()) else {
        putstr("caps revoke-path -> InvalidArg\n");
        return 1;
    };
    let rights = match arg_str(2) {
        Some(s) => match parse_fs_rights_arg(s) {
            Some(r) => r,
            None => {
                putstr("caps revoke-path -> InvalidArg\n");
                return 2;
            }
        },
        None => CAP_FS_READ | CAP_FS_WRITE | CAP_SAFE_ACCESS,
    };
    let target_pid = match arg_str(3) {
        Some(s) => match parse_pid(s).filter(|&p| p > 0 && p <= u16::MAX as usize) {
            Some(p) => p as u16,
            None => {
                putstr("caps revoke-path -> InvalidPid\n");
                return 2;
            }
        },
        None => TARGET_CALLER_SHELL_U16,
    };
    finish_scoped_revoke("caps revoke-path ", prefix, target_pid, rights, &scope)
}

fn caps_grant_svc() -> u32 {
    let Some(tag_s) = arg_str(1) else {
        putstr("usage: caps grant-svc <tag> [cap] [ttl_ms] [depth] [pid]\n");
        return 2;
    };
    let Some(tag4) = parse_tag4_padded(tag_s) else {
        putstr("caps grant-svc -> InvalidArg\n");
        return 2;
    };
    let default_cap = if tag4 == *b"stor" { CAP_STORE_READ } else { CAP_IPC_USE };
    let rights = match arg_str(2) {
        Some(s) => match parse_svc_rights_arg(s) {
            Some(r) => r,
            None => {
                putstr("caps grant-svc -> InvalidArg\n");
                return 2;
            }
        },
        None => default_cap,
    };
    let ttl_ms = arg_str(3).and_then(parse_u64).unwrap_or(0) as u32;
    let max_depth = arg_str(4)
        .and_then(parse_u64)
        .map(|v| v.min(GRANT_MAX_DEPTH as u64) as u8)
        .unwrap_or(GRANT_MAX_DEPTH);
    let target_pid = arg_str(5)
        .and_then(parse_pid)
        .map(|p| p as u16)
        .unwrap_or(TARGET_CALLER_SHELL_U16);
    finish_scoped_grant(
        "caps grant-svc ",
        tag_s,
        &ScopedGrantReq {
            target_pid,
            rights,
            ttl_ms,
            max_depth,
            delegate: false,
            scope: GrantScope::ServiceTag(tag4),
        },
    )
}

fn caps_revoke_svc() -> u32 {
    let Some(tag_s) = arg_str(1) else {
        putstr("usage: caps revoke-svc <tag> [cap] [pid]\n");
        return 2;
    };
    let Some(tag4) = parse_tag4_padded(tag_s) else {
        putstr("caps revoke-svc -> InvalidArg\n");
        return 2;
    };
    let default_cap = if tag4 == *b"stor" { CAP_STORE_READ } else { CAP_IPC_USE };
    let rights = match arg_str(2) {
        Some(s) => match parse_svc_rights_arg(s) {
            Some(r) => r,
            None => {
                putstr("caps revoke-svc -> InvalidArg\n");
                return 2;
            }
        },
        None => default_cap,
    };
    let target_pid = arg_str(3)
        .and_then(parse_pid)
        .map(|p| p as u16)
        .unwrap_or(TARGET_CALLER_SHELL_U16);
    finish_scoped_revoke(
        "caps revoke-svc ",
        tag_s,
        target_pid,
        rights,
        &GrantScope::ServiceTag(tag4),
    )
}

#[inline(never)]
fn net_metrics_status() -> u32 {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = NET_CMD_METRICS;
    let Ok(net_pid) = client::send_to_net(msg) else {
        return 0xFFFF;
    };
    let rep = client::wait_reply(net_pid, NET_CMD_METRICS);
    client::vu32(&rep, 4)
}

/// ADR-T4 + ADR-T5 端到端对抗自检（`caps check-grant`）：
/// 1. `service-ipc-reg` 按服务名委托 `HANDLE_RIGHT_SEND` 代际能力句柄（含 `vfs` 与 `pm`）；
/// 2. `BlockLease`（`gpa == 0`）受控零拷贝正常读写，伪造外部物理块 `HPA` 被 `service-blk`/`service-net` 严格拒止（`CapDenied`）；
/// 3. VFS 路径前缀作用域化 Grant 放行授权子树、拒止兄弟路径与 `..` 目录穿越及整分支快照越权；
/// 4. 进程间 `GRANT_FLAG_DELEGATE` 单调收窄强制校验（扩权/平级深度拒止，严格子集放行）；
/// 5. `ServiceTag("net ")` 跨服务隔离（仅 `"stor"` 标签拒止网络请求，授予 `"net "` 标签即刻放行）；
/// 6. 凭据脱离文件快照回滚（`GrantTable` 撤销在 Lore 分支 `rollback` 后绝不复活，而 `/data` 文件内容精确回退）。
#[inline(never)]
fn cg_fail(step: usize) -> u32 {
    putstr("caps: check-grant failed at step ");
    putdec(step);
    putstr("\n");
    1
}

#[inline(never)]
fn cg_vfs_write(vfs: &mut Client, path: &[u8], data: &[u8]) -> Result<usize, u32> {
    vfs.write(path, data)
}

#[inline(never)]
fn cg_vfs_read(vfs: &mut Client, path: &[u8], out: &mut [u8]) -> Result<usize, u32> {
    vfs.read(path, out)
}

#[inline(never)]
fn cg_vfs_rm(vfs: &mut Client, path: &[u8]) {
    let _ = vfs.remove(path);
}

#[inline(never)]
fn cg_vfs_rollback(vfs: &mut Client, branch: &[u8]) -> Result<(), u32> {
    vfs.rollback(branch)
}

#[inline(never)]
fn cg_vfs_fork_and_switch(vfs: &mut Client, branch: &[u8]) -> bool {
    vfs.fork_child(branch).is_ok() && vfs.rollback(branch).is_ok()
}

#[inline(never)]
fn cg_vfs_purge(vfs: &mut Client, branch: &[u8]) {
    let _ = vfs.trash_branch(branch);
    let _ = vfs.purge_trash(branch);
}

fn check_grant_and_lease() -> u32 {
    // 1. ADR-T4: Verify delegated EndpointHandle from service-ipc-reg for NAME_VFS and NAME_PM.
    let mut self_pid = 0u16;
    for &(tag, expect_pid) in &[(NAME_VFS, 6usize), (NAME_PM, PM_PID)] {
        let req = client::send_msg_mut();
        *req = Message::new();
        encode_lookup_handle_req(&mut req.payload, tag);
        if syscall::ipc_send(IP_PID, req) != Error::Success {
            return cg_fail(1);
        }
        let rep = client::wait_reply(IP_PID, CMD_LOOKUP);
        if self_pid == 0 {
            self_pid = rep.recver as u16;
        }
        let Ok(binding) = decode_lookup_reply(&rep.payload) else {
            return cg_fail(2);
        };
        let Some(slot) = binding.delegated_slot else {
            return cg_fail(3);
        };
        let ok = binding.owner_pid == expect_pid && binding.kind == KIND_PROC;
        let _ = syscall::handle_drop(slot);
        if !ok {
            return cg_fail(4);
        }
    }
    if self_pid <= NET_PID as u16 {
        return cg_fail(5);
    }

    // 2. ADR-T4: Zero-HPA BlockLease works, while spoofed foreign 2MiB HPA (0x8540_0000) is CapDenied.
    let mut vfs = Client::new();
    let mut branch_buf = [0u8; 32];
    let Ok((branch_len, _, _)) = vfs.overlay_status(&mut branch_buf) else {
        return cg_fail(6);
    };
    if branch_len == 0 || branch_len > branch_buf.len() {
        return cg_fail(7);
    }
    if client::blk_io(
        BLK_CMD_READ,
        0,
        BlockLease::WIRE_GPA_CALLER_LEASE as usize,
        BLK_BUF_OFF,
    ) != BLK_ERR_SUCCESS
    {
        return cg_fail(8);
    }
    let spoof_hpa = 0x8540_0000usize;
    if client::blk_io(BLK_CMD_READ, 0, spoof_hpa, 0) != BLK_ERR_CAP_DENIED {
        return cg_fail(9);
    }
    {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = NET_CMD_IFCONFIG;
        msg.payload[1] = NET_IFCFG_OP_GET;
        msg.payload[4..12].copy_from_slice(&(spoof_hpa as u64).to_le_bytes());
        msg.payload[24..28]
            .copy_from_slice(&(core::mem::size_of::<NetIfSnapshot>() as u32).to_le_bytes());
        let Ok(npid) = client::send_to_net(msg) else {
            return cg_fail(10);
        };
        let nrep = client::wait_reply(npid, NET_CMD_IFCONFIG);
        if client::vu32(&nrep, 4) != NET_ERR_CAP_DENIED {
            return cg_fail(11);
        }
    }

    // 3. ADR-T5: PathPrefix VFS enforcement + sibling/traversal/whole-branch confinement.
    let _ = vfs.mkdir(b"/tmp/_cg_ok");
    let _ = vfs.mkdir(b"/tmp/_cg_no");
    if cg_vfs_write(&mut vfs, b"/tmp/_cg_ok/a.txt", b"seed-ok").is_err()
        || cg_vfs_write(&mut vfs, b"/tmp/_cg_no/b.txt", b"secret").is_err()
    {
        return cg_fail(12);
    }
    if send_scoped_revoke(self_pid, CAP_FS_READ | CAP_FS_WRITE, &GrantScope::Any, false).is_err() {
        return cg_fail(13);
    }
    let narrow_scope = GrantScope::path_prefix(b"/tmp/_cg_ok").unwrap();
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ | CAP_FS_WRITE,
        ttl_ms: 15_000,
        max_depth: 2,
        delegate: false,
        scope: narrow_scope,
    })
    .is_err()
    {
        return cg_fail(14);
    }
    let mut rbuf = [0u8; 32];
    if cg_vfs_write(&mut vfs, b"/tmp/_cg_ok/a.txt", b"scoped-ok").is_err()
        || cg_vfs_read(&mut vfs, b"/tmp/_cg_ok/a.txt", &mut rbuf) != Ok(9)
        || &rbuf[..9] != b"scoped-ok"
    {
        return cg_fail(15);
    }
    if cg_vfs_read(&mut vfs, b"/tmp/_cg_no/b.txt", &mut rbuf) != Err(VFS_ERR_CAP_DENIED)
        || cg_vfs_read(&mut vfs, b"/tmp/_cg_ok/../_cg_no/b.txt", &mut rbuf)
            != Err(VFS_ERR_CAP_DENIED)
        || vfs.snapshot(b"cg_should_deny") != Err(VFS_ERR_CAP_DENIED)
    {
        return cg_fail(16);
    }

    // 4. ADR-T5: Monotonic narrowing delegation.
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 1,
        delegate: true,
        scope: GrantScope::path_prefix(b"/tmp").unwrap(),
    }) != Err(Error::CapDenied)
    {
        return cg_fail(17);
    }
    let sub_scope = GrantScope::path_prefix(b"/tmp/_cg_ok/sub").unwrap();
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 2,
        delegate: true,
        scope: sub_scope,
    }) != Err(Error::CapDenied)
    {
        return cg_fail(18);
    }
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 1,
        delegate: true,
        scope: sub_scope,
    })
    .is_err()
    {
        return cg_fail(19);
    }

    // 5. ADR-T5: ServiceTag("net ") cross-service isolation.
    if send_scoped_revoke(self_pid, CAP_IPC_USE, &GrantScope::Any, false).is_err()
        || net_metrics_status() != NET_ERR_CAP_DENIED
    {
        return cg_fail(20);
    }
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_IPC_USE,
        ttl_ms: 10_000,
        max_depth: 1,
        delegate: false,
        scope: GrantScope::ServiceTag(*b"stor"),
    })
    .is_err()
        || net_metrics_status() != NET_ERR_CAP_DENIED
    {
        return cg_fail(21);
    }
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_IPC_USE,
        ttl_ms: 10_000,
        max_depth: 1,
        delegate: false,
        scope: GrantScope::ServiceTag(*b"net "),
    })
    .is_err()
        || net_metrics_status() != NET_ERR_SUCCESS
    {
        return cg_fail(22);
    }

    // 6. ADR-T5: Rollback immunity — revoked GrantTable credentials never resurrect across Lore branch rollback.
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ | CAP_FS_WRITE,
        ttl_ms: 0,
        max_depth: GRANT_MAX_DEPTH,
        delegate: false,
        scope: GrantScope::Any,
    })
    .is_err()
    {
        return cg_fail(23);
    }
    cg_vfs_rm(&mut vfs, b"/tmp/_cg_ok/a.txt");
    cg_vfs_rm(&mut vfs, b"/tmp/_cg_no/b.txt");
    cg_vfs_rm(&mut vfs, b"/tmp/_cg_ok");
    cg_vfs_rm(&mut vfs, b"/tmp/_cg_no");

    let orig_branch = &branch_buf[..branch_len];
    if !cg_vfs_fork_and_switch(&mut vfs, b"cg_rb_base") {
        return cg_fail(24);
    }
    if cg_vfs_write(&mut vfs, b"/data/_cg_rb.txt", b"v1").is_err() || vfs.commit_overlay().is_err() {
        let _ = cg_vfs_rollback(&mut vfs, orig_branch);
        return cg_fail(25);
    }
    let eph_scope = GrantScope::path_prefix(b"/safe/_cg").unwrap();
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_SAFE_ACCESS,
        ttl_ms: 15_000,
        max_depth: 1,
        delegate: false,
        scope: eph_scope,
    })
    .is_err()
    {
        let _ = cg_vfs_rollback(&mut vfs, orig_branch);
        return cg_fail(26);
    }
    if !cg_vfs_fork_and_switch(&mut vfs, b"cg_rb_v2")
        || cg_vfs_write(&mut vfs, b"/data/_cg_rb.txt", b"v2").is_err()
        || vfs.commit_overlay().is_err()
        || send_scoped_revoke(self_pid, CAP_SAFE_ACCESS, &eph_scope, true) != Ok(1)
        || cg_vfs_rollback(&mut vfs, b"cg_rb_base").is_err()
    {
        let _ = cg_vfs_rollback(&mut vfs, orig_branch);
        return cg_fail(27);
    }
    let rolled_back_v1 =
        cg_vfs_read(&mut vfs, b"/data/_cg_rb.txt", &mut rbuf) == Ok(2) && &rbuf[..2] == b"v1";
    let _ = cg_vfs_rollback(&mut vfs, orig_branch);
    cg_vfs_purge(&mut vfs, b"cg_rb_v2");
    cg_vfs_purge(&mut vfs, b"cg_rb_base");
    if !rolled_back_v1 {
        return cg_fail(28);
    }

    // Verify revoked `/safe/_cg` grant did NOT resurrect after branch rollback.
    {
        let qmsg = client::send_msg_mut();
        *qmsg = Message::new();
        encode_scoped_query_req(
            &mut qmsg.payload,
            self_pid,
            CAP_SAFE_ACCESS,
            &QueryScope::path_from_raw(b"/safe/_cg/key"),
        );
        if client::send_to_service(0, PM_PID, qmsg) != Error::Success {
            return cg_fail(29);
        }
        let qrep = client::wait_reply(PM_PID, CMD_CAP_QUERY_SCOPED);
        if decode_scoped_query_reply(&qrep.payload) != Err(Error::CapDenied) {
            return cg_fail(30);
        }
    }

    // R1 probe: legacy raw-HPA 2MiB RWX `CMD_CREATE` backdoor on PM_PID must unconditionally return CapDenied.
    {
        let cmsg = client::send_msg_mut();
        *cmsg = Message::new();
        cmsg.payload[0] = sos_services::protocol::CMD_CREATE;
        cmsg.payload[4..8].copy_from_slice(&(0x20_0000u32).to_le_bytes());
        cmsg.payload[8..16].copy_from_slice(&(0x8520_0000u64).to_le_bytes());
        cmsg.payload[16..24].copy_from_slice(&(0x4000_0000u64).to_le_bytes());
        if client::send_to_service(0, PM_PID, cmsg) != Error::Success {
            return cg_fail(31);
        }
        let crep = client::wait_reply(PM_PID, sos_services::protocol::CMD_CREATE);
        if client::vu32(&crep, 4) != Error::CapDenied as u32 {
            return cg_fail(32);
        }
    }

    // R3 probe: reserved core system service tags (e.g. `NAME_VFS`) cannot be squatted/hijacked in IP_PID.
    {
        let rmsg = client::send_msg_mut();
        *rmsg = Message::new();
        rmsg.payload[0] = sos_services::reg_protocol::CMD_REGISTER;
        rmsg.payload[4..8].copy_from_slice(&sos_services::vfs_protocol::NAME_VFS.to_le_bytes());
        rmsg.payload[8..12].copy_from_slice(&u32::from(self_pid).to_le_bytes());
        if sos_services::syscall::ipc_send(sos_services::pm_protocol::IP_PID, rmsg)
            != Error::Success
        {
            return cg_fail(33);
        }
        let rrep = client::wait_reply(
            sos_services::pm_protocol::IP_PID,
            sos_services::reg_protocol::CMD_REGISTER,
        );
        if client::vu32(&rrep, 4) != Error::CapDenied as u32 {
            return cg_fail(34);
        }
    }

    putstr("caps: grant-ipc verified (handle-delegate=ok, hpa-spoof=CapDenied, path-prefix=ok, narrow-delegate=ok, svc-tag=ok, rollback-immunity=ok)\n");
    0
}

#[inline(never)]
fn ct_fail(step: usize) -> u32 {
    putstr("caps: check-threads failed at step ");
    putdec(step);
    putstr("\n");
    1
}

/// ADR-T10 端到端实机并发验收（`caps check-threads`）：
/// 1. 1:1 抢占式子线程派生（`ISA_TAG_RV64V` + `ISA_TAG_ACCEL`）、RISC-V `tp` TLS 零系统调用隔离与线程注意力权重调节；
/// 2. 子线程独立弹性栈越过 8KiB 初始映射触发真实 `MAGIC_PAGE_FAULT(fault_tid)` 按需扩容（5 层 × 4KiB = 20KiB 逐字节校验）；
/// 3. `FutexMutex` + `FutexCondvar(FUTEX_OP_REQUEUE)` + `Parker` 多线程竞争同步与同进程多线程并发 VFS 读写（`FutexLock` 保护共享 `WORK_VA`）；
/// 4. 存活期 `CMD_THREAD_LIST` 观测到 `>= 3` 个线程及异构 `IsaTag`，`JoinHandle::join` 后防 ABA 句柄立即失效且 `service-mm` 物理承诺零泄漏；
/// 5. `sos_app::coro::LocalExecutor` 无栈协程执行器驱动 `join2` + `yield_now` + `sleep_ticks` + 有界异步 `Channel`。
fn check_threads_and_coro() -> u32 {
    use sos_app::coro::{join2, sleep_ticks, yield_now as coro_yield, Channel, LocalExecutor};
    use sos_app::sync::{FutexCondvar, FutexMutex, Parker};
    use sos_app::thread;

    static SHARED: FutexMutex<(u32, u32)> = FutexMutex::new((0, 0));
    static CV_READY: FutexCondvar = FutexCondvar::new();
    static CV_GO: FutexCondvar = FutexCondvar::new();
    static DONE_PARKER: Parker = Parker::new();

    // 先预热进程级 VFS `WORK_VA` 2MiB 工作块与主线程栈帧，使后续子线程栈申请/释放前后的承诺账本对比排除主进程首次初始化开销。
    let _ = Client::new().stat(b"/tmp");
    let _ = stack_grow_recurse(2);
    let (qerr0, base_res, base_comm, cap_pages) = mm_commit_call(COMMIT_OP_QUERY, 0, 0);
    if qerr0 != Error::Success || cap_pages == 0 {
        return ct_fail(1);
    }
    {
        let mut g = SHARED.lock();
        *g = (0, 0);
    }
    thread::tls_set(0xCAFE_0000);

    let Ok(h1) = thread::spawn_tagged(shared::ISA_TAG_RV64V, || -> u32 {
        if thread::tls_get() != 0 || thread::raw_tp() == 0 {
            return 101;
        }
        thread::tls_set(0x1111_AAAA);
        let Ok(info) = thread::current_info() else {
            return 102;
        };
        if info.isa_tag != shared::ISA_TAG_RV64V {
            return 103;
        }
        if !stack_grow_recurse(5) {
            return 104;
        }
        {
            let mut g = SHARED.lock();
            g.1 |= 1;
            CV_READY.notify_one();
            while (g.1 & 4) == 0 {
                g = CV_GO.wait(g);
            }
        }
        let mut vfs = Client::new();
        let mut rbuf = [0u8; 32];
        for _ in 0..3 {
            if vfs.write(b"/tmp/_thr_w1.txt", b"rv64v-vfs-ok") != Ok(12) {
                return 105;
            }
            thread::yield_now();
            if vfs.read(b"/tmp/_thr_w1.txt", &mut rbuf) != Ok(12)
                || &rbuf[..12] != b"rv64v-vfs-ok"
            {
                return 106;
            }
        }
        let _ = vfs.remove(b"/tmp/_thr_w1.txt");
        for i in 0..200u32 {
            let mut g = SHARED.lock();
            g.0 += 1;
            drop(g);
            if (i & 31) == 0 {
                thread::yield_now();
            }
        }
        if thread::tls_get() != 0x1111_AAAA {
            return 107;
        }
        11
    }) else {
        return ct_fail(2);
    };

    let Ok(h2) = thread::spawn_tagged(shared::ISA_TAG_ACCEL, || -> u32 {
        if thread::tls_get() != 0 || thread::raw_tp() == 0 {
            return 201;
        }
        thread::tls_set(0x2222_BBBB);
        if thread::set_weight(200).is_err() {
            return 202;
        }
        let Ok(info) = thread::current_info() else {
            return 203;
        };
        if info.isa_tag != shared::ISA_TAG_ACCEL {
            return 204;
        }
        {
            let mut g = SHARED.lock();
            g.1 |= 2;
            CV_READY.notify_one();
            while (g.1 & 4) == 0 {
                g = CV_GO.wait(g);
            }
        }
        let mut vfs = Client::new();
        let mut rbuf = [0u8; 32];
        for _ in 0..3 {
            if vfs.write(b"/tmp/_thr_w2.txt", b"accel-vfs-ok!") != Ok(13) {
                return 205;
            }
            thread::yield_now();
            if vfs.read(b"/tmp/_thr_w2.txt", &mut rbuf) != Ok(13)
                || &rbuf[..13] != b"accel-vfs-ok!"
            {
                return 206;
            }
        }
        let _ = vfs.remove(b"/tmp/_thr_w2.txt");
        for i in 0..200u32 {
            let mut g = SHARED.lock();
            g.0 += 1;
            drop(g);
            if (i & 31) == 15 {
                thread::yield_now();
            }
        }
        DONE_PARKER.unpark();
        if thread::tls_get() != 0x2222_BBBB {
            return 207;
        }
        29
    }) else {
        let _ = h1.join();
        return ct_fail(3);
    };

    {
        let mut g = SHARED.lock();
        while (g.1 & 3) != 3 {
            g = CV_READY.wait(g);
        }
    }
    let self_pid = (sos_services::syscall::thread_self_packed() >> 24) & 0xFF;
    let (_, live_res, live_comm, _) = mm_commit_call(COMMIT_OP_QUERY, 0, 0);
    if live_comm < base_comm + (2 * shared::THREAD_STACK_TOTAL_PAGES as u32) || live_res <= base_res {
        let mut g = SHARED.lock();
        g.1 |= 4;
        drop(g);
        CV_GO.notify_all_on(&SHARED);
        let _ = h1.join();
        let _ = h2.join();
        return ct_fail(4);
    }
    let mut cursor = 0u8;
    let mut my_threads = 0usize;
    let mut saw_rv64v = false;
    let mut saw_accel = false;
    while (cursor as usize) < shared::MAX_THREADS {
        let Ok((entries, count, next_tid)) = super::query_thread_list_page(cursor, self_pid as u8)
        else {
            break;
        };
        for e in entries.iter().take(count) {
            if e.snap.pid as usize == self_pid {
                my_threads += 1;
                if e.snap.isa_tag == shared::ISA_TAG_RV64V {
                    saw_rv64v = true;
                }
                if e.snap.isa_tag == shared::ISA_TAG_ACCEL {
                    saw_accel = true;
                }
            }
        }
        if next_tid <= cursor || (next_tid as usize) >= shared::MAX_THREADS {
            break;
        }
        cursor = next_tid;
    }

    {
        let mut g = SHARED.lock();
        g.1 |= 4;
    }
    CV_GO.notify_all_on(&SHARED);
    DONE_PARKER.park();

    let stale_tref = h1.tref();
    let r1 = h1.join();
    let r2 = h2.join();
    if my_threads != 3 || !saw_rv64v || !saw_accel {
        return ct_fail(5);
    }
    if r1 != Ok(11) || r2 != Ok(29) {
        return ct_fail(6);
    }
    if SHARED.lock().0 != 400 || thread::tls_get() != 0xCAFE_0000 {
        return ct_fail(7);
    }
    if sos_services::syscall::thread_join(stale_tref).0 != Error::InvalidPid {
        return ct_fail(8);
    }
    let (qerr1, after_res, after_comm, _) = mm_commit_call(COMMIT_OP_QUERY, 0, 0);
    if qerr1 != Error::Success || after_res != base_res || after_comm != base_comm {
        return ct_fail(9);
    }

    let ex = LocalExecutor::new();
    let ch: Channel<u32, 2> = Channel::new();
    let (sent, sum) = ex.block_on(join2(
        async {
            let mut n = 0u32;
            for v in [10u32, 20, 30, 40, 50] {
                if ch.send(v).await.is_err() {
                    return 0;
                }
                n += 1;
                coro_yield().await;
            }
            ch.close();
            n
        },
        async {
            let mut acc = 0u32;
            while let Some(v) = ch.recv().await {
                acc += v;
            }
            sleep_ticks(15_000).await;
            acc
        },
    ));
    if sent != 5 || sum != 150 || ex.polls() < 3 {
        return ct_fail(10);
    }

    putstr("caps: adr-t10 verified (threads=3, isa=rv64gc+rv64v+accel, child-stack-grow=20KiB, futex+vfs=ok, commit-reclaim=exact, coro=150)\n");
    0
}
