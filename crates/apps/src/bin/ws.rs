//! apps/bin/ws —— Task W1（D28）：`ws` = /bin/ws（workspace 管理命令）。
//!
//! 全部经 syscall 12 直调（shared SYSCALL_WORKSPACE 契约：内核只校验
//! op/a2 并 ecall 转发 HS——guest 表/区域/轮转语义在 HiveBase，内核不
//! 承载 workspace 语义）：
//! - `ws list`：guest 数 + 在位位图 + 每 guest 一行 id/state/region；
//! - `ws status <id>`：单 guest 状态 + region（十进制 id，0..7）；
//! - `ws create`：新动态 guest（→ 新 id + region 证据行）；
//! - `ws destroy <id>` / `ws restart <id>`：真实回收 / 同区重建；
//! - `ws switch <id>`（W2，2026-08-16）：控制台前台切换（op 5——前台
//!   guest 独占 getchar，后台 NoData）。
//! - `ws grow <id> <n>`（MEM-1）：向高地址扩 n 个 2MiB（op 7；id 0/1
//!   不可；create 默认仍 2MiB）。
//! - 结构化错误打印（InvalidArg/NoSpace，N1 不吞错误）。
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
use apps::cmd::{arg, argc, exit_protocol, exit_protocol_status, parse_pid, ws_state_name};
#[cfg(target_arch = "riscv64")]
use shared::{
    Error, WS_FRAME_MAX, WS_OP_CHAN_METRICS, WS_OP_CREATE, WS_OP_DESTROY,
    WS_OP_GROW, WS_OP_LIST, WS_OP_QUOTA, WS_OP_RESTART, WS_OP_SELF, WS_OP_SHRINK, WS_OP_STATUS,
    WS_OP_SWITCH,
};
#[cfg(target_arch = "riscv64")]
use sos_services::console::{putdec, puthex32, puthex8, putstr};
#[cfg(target_arch = "riscv64")]
use sos_services::quiet;
#[cfg(target_arch = "riscv64")]
use sos_services::syscall;

/// 状态码 → 显示名；未知值 → None（调用方以 putdec 如实打印码，不吞没）。
#[cfg(target_arch = "riscv64")]
fn ws_state_str(state: u32) -> Option<&'static str> {
    ws_state_name(state)
}

/// 十进制 id 解析（argv[i]；空/非数字/超 3 位 → None → usage 行）。
/// # Safety
///
/// 仅能在 `client::wait_go()` 之后、argv 映射保持存活且内容不再修改时调用。
#[cfg(target_arch = "riscv64")]
unsafe fn ws_id_arg(i: usize) -> Option<usize> {
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    match unsafe { arg(i) } {
        Some(s) => parse_pid(s),
        None => None,
    }
}

/// status 单次调用 → (state, region)。
#[cfg(target_arch = "riscv64")]
fn ws_status_raw(id: usize) -> (Error, u32, usize) {
    let (err, data) = syscall::workspace(WS_OP_STATUS as usize, id, 0);
    (err, (data & 0xff) as u32, data >> 8)
}

/// 单 guest 一行：`ws: id I: state S, region 0x...`。
#[cfg(target_arch = "riscv64")]
fn ws_print_guest(id: usize) {
    let (err, state, region) = ws_status_raw(id);
    if err != Error::Success {
        putstr("ws: id ");
        putdec(id);
        putstr(": status failed err ");
        putdec(err as usize);
        putstr("\n");
        return;
    }
    putstr("ws: id ");
    putdec(id);
    putstr(": state ");
    let name = ws_state_name(state);
    match name {
        Some(n) => putstr(n),
        None => {
            putdec(state as usize);
        }
    }
    putstr(", region ");
    puthex32(region);
    let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
    if merr == Error::Success {
        let slices = (m2 >> 32) & 0xFFFF;
        let last_hart = (m2 >> 48) & 0xFF;
        if slices > 0 {
            putstr(" (parallel hart ");
            putdec(last_hart);
            putstr(", slices ");
            putdec(slices);
            putstr(")");
        }
    }
    putstr("\n");
}

/// `ws list`：guest 数 + 位图 + 每 guest 一行。
#[cfg(target_arch = "riscv64")]
fn ws_list() {
    let (err, data) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if err != Error::Success {
        putstr("ws: list failed err ");
        putdec(err as usize);
        putstr(" (structured, not silent)\n");
        return;
    }
    let count = data & 0xff;
    let bitmap = (data >> 8) & 0xff;
    putstr("ws: ");
    putdec(count);
    putstr(" guests, bitmap ");
    puthex8(bitmap);
    putstr("\n");
    for id in 0..8usize {
        if bitmap & (1 << id) != 0 {
            ws_print_guest(id);
        }
    }
}

/// `ws create`：新动态 guest + region 证据行。
#[cfg(target_arch = "riscv64")]
fn ws_create() {
    let (err, id) = syscall::workspace(WS_OP_CREATE as usize, 0, 0);
    if err != Error::Success {
        putstr("ws: create -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    let (serr, state, region) = ws_status_raw(id);
    if serr != Error::Success {
        putstr("ws: created id ");
        putdec(id);
        putstr(" (region status failed err ");
        putdec(serr as usize);
        putstr(")\n");
        return;
    }
    putstr("ws: created id ");
    putdec(id);
    putstr(", region ");
    puthex32(region);
    putstr(" (");
    match ws_state_str(state) {
        Some(n) => putstr(n),
        None => {
            putdec(state as usize);
        }
    }
    putstr(")\n");
}

/// `ws status <id>`。
#[cfg(target_arch = "riscv64")]
fn ws_status_cmd(id: usize) {
    let (err, state, region) = ws_status_raw(id);
    if err != Error::Success {
        putstr("ws: status id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    putstr("ws: id ");
    putdec(id);
    putstr(": state ");
    match ws_state_str(state) {
        Some(n) => putstr(n),
        None => {
            putdec(state as usize);
        }
    }
    putstr(", region ");
    puthex32(region);
    let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
    if merr == Error::Success {
        let slices = (m2 >> 32) & 0xFFFF;
        let last_hart = (m2 >> 48) & 0xFF;
        if slices > 0 {
            putstr(" (parallel hart ");
            putdec(last_hart);
            putstr(", slices ");
            putdec(slices);
            putstr(")");
        }
    }
    putstr("\n");
}

/// `ws destroy <id>` / `ws restart <id>`。
#[cfg(target_arch = "riscv64")]
fn ws_destroy_cmd(id: usize) {
    let (err, _) = syscall::workspace(WS_OP_DESTROY as usize, id, 0);
    if err != Error::Success {
        putstr("ws: destroy id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    putstr("ws: destroyed id ");
    putdec(id);
    putstr("\n");
}

#[cfg(target_arch = "riscv64")]
fn ws_restart_cmd(id: usize) {
    let (err, new_id) = syscall::workspace(WS_OP_RESTART as usize, id, 0);
    if err != Error::Success {
        putstr("ws: restart id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    let (serr, state, region) = ws_status_raw(new_id);
    putstr("ws: restarted id ");
    putdec(new_id);
    putstr(", region ");
    if serr == Error::Success {
        puthex32(region);
    } else {
        putstr("?");
    }
    putstr(" (");
    if serr == Error::Success {
        match ws_state_str(state) {
            Some(n) => putstr(n),
            None => {
                putdec(state as usize);
            }
        }
    } else {
        putstr("?");
    }
    putstr(")\n");
}

/// `ws switch <id>`（W2，2026-08-16）：控制台前台切换——syscall 12 op 5
/// （真实通路：内核只校验/转发 → HS hivebase 设前台；前台 guest 独占
/// getchar 真实字符，后台一律 NoData）。成功后由目标 Shell 显示提示符。
/// **W2-FIX（2026-08-17）**：
/// InvalidArg = 目标不可切换（非交互探针 / 非 Running / 不在位——HS 侧
/// 结构化诊断行逐项区分）且**前台不变**——app 映射为用户可读形态。
/// 文案从简：本镜像受 /bin 槽位字节预算约束（BIN_APPS len 在授权面外）。
#[cfg(target_arch = "riscv64")]
fn ws_switch_cmd(id: usize) {
    let (err, _) = syscall::workspace(WS_OP_SWITCH as usize, id, 0);
    if err != Error::Success {
        putstr("ws: switch id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(": not switchable (probe/not running/not occupied); foreground remains unchanged\n");
    }
}

/// `ws grow <id> <n>`（MEM-1）：syscall 12 op 7，a2 = n 个 2MiB。
/// 成功行含新 size（MiB）——HS 侧原子行才是计数锚点。
#[cfg(target_arch = "riscv64")]
fn ws_grow_cmd(id: usize, units: usize) {
    let (err, new_size) = syscall::workspace(WS_OP_GROW as usize, id, units);
    if err != Error::Success {
        putstr("ws: grow id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    putstr("ws: grew id ");
    putdec(id);
    putstr(", size ");
    putdec(new_size >> 20);
    putstr(" MiB\n");
}

/// `ws shrink <id> <n>`（MEM-6）：syscall 12 op 9，a2 = n 个 2MiB。
#[cfg(target_arch = "riscv64")]
fn ws_shrink_cmd(id: usize, units: usize) {
    let (err, new_size) = syscall::workspace(WS_OP_SHRINK as usize, id, units);
    if err != Error::Success {
        putstr("ws: shrink id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    putstr("ws: shrunk id ");
    putdec(id);
    putstr(", size ");
    putdec(new_size >> 20);
    putstr(" MiB\n");
}

/// `ws quota <id>`（MEM-5）：syscall 12 op 8，回复 size 字节。
#[cfg(target_arch = "riscv64")]
fn ws_quota_cmd(id: usize) {
    let (err, size) = syscall::workspace(WS_OP_QUOTA as usize, id, 0);
    if err != Error::Success {
        putstr("ws: quota id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr(" (structured, not silent)\n");
        return;
    }
    putstr("ws: id ");
    putdec(id);
    putstr(", size ");
    putdec(size >> 20);
    putstr(" MiB\n");
}

#[cfg(target_arch = "riscv64")]
fn ws_err_name(err: Error) -> &'static str {
    match err {
        Error::InvalidArg => "InvalidArg",
        Error::NoSpace => "NoSpace",
        Error::Io => "Io",
        Error::QueueFull => "QueueFull",
        Error::NoData => "NoData",
        _ => "Error",
    }
}

#[cfg(target_arch = "riscv64")]
fn ws_send_cmd(dst_ws: usize) {
    let n = unsafe { argc() };
    let mut msg_buf = [0u8; WS_FRAME_MAX];
    let mut total = 0usize;
    let mut i = 2usize;
    while i < n && total < msg_buf.len() {
        let Some(tok) = (unsafe { arg(i) }) else {
            break;
        };
        if i > 2 && total < msg_buf.len() {
            msg_buf[total] = b' ';
            total += 1;
        }
        let copy_n = tok.len().min(msg_buf.len() - total);
        msg_buf[total..total + copy_n].copy_from_slice(&tok.as_bytes()[..copy_n]);
        total += copy_n;
        i += 1;
    }
    if total == 0 {
        ws_usage();
        exit_protocol_status(1);
    }

    let result = u8::try_from(dst_ws)
        .map_err(|_| Error::InvalidArg)
        .and_then(|id| syscall::ws_send(id, &msg_buf[..total]));
    if let Err(err) = result {
        putstr("ws: send -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        exit_protocol_status(1);
    }
    putstr("ws: sent ");
    putdec(total);
    putstr("B -> ws ");
    putdec(dst_ws);
    putstr("\n");
}

#[cfg(target_arch = "riscv64")]
fn ws_recv_cmd() {
    let mut buf = [0u8; WS_FRAME_MAX];
    let (src_ws, len) = match syscall::ws_recv(&mut buf) {
        Ok(frame) => frame,
        Err(Error::NoData) => {
            putstr("ws: recv -> NoData (mailbox empty)\n");
            return;
        }
        Err(err) => {
            putstr("ws: recv -> ");
            putstr(ws_err_name(err));
            putstr("\n");
            exit_protocol_status(1);
        }
    };
    putstr("ws: recv <- ws ");
    putdec(usize::from(src_ws));
    putstr(" (");
    putdec(len);
    putstr("B): ");
    for &b in &buf[..len] {
        if b != 0 {
            syscall::putchar(b);
        }
    }
    putstr("\n");
}

#[cfg(target_arch = "riscv64")]
fn ws_chan_cmd(target_opt: Option<usize>) {
    let id = match target_opt {
        Some(v) => v,
        None => {
            let (err, data) = syscall::workspace(WS_OP_SELF as usize, 0, 0);
            if err != Error::Success {
                0
            } else {
                data & 0xFF
            }
        }
    };
    let (e0, m0) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 0);
    let (e1, m1) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 1);
    let (e2, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
    if e0 != Error::Success || e1 != Error::Success || e2 != Error::Success {
        putstr("ws: chan id ");
        putdec(id);
        putstr(" -> InvalidArg\n");
        exit_protocol_status(1);
    }
    let tx_frames = m0 & 0xFFFF_FFFF;
    let rx_frames = m0 >> 32;
    let tx_bytes = m1 & 0xFFFF_FFFF;
    let rx_bytes = m1 >> 32;
    let lat_ticks = m2 & 0xFFFF_FFFF;
    let slices = (m2 >> 32) & 0xFFFF;
    let last_hart = (m2 >> 48) & 0xFF;
    let drops = (m2 >> 56) & 0xFF;

    putstr("ws: chan id ");
    putdec(id);
    putstr(": tx=");
    putdec(tx_frames);
    putstr("f/");
    putdec(tx_bytes);
    putstr("B rx=");
    putdec(rx_frames);
    putstr("f/");
    putdec(rx_bytes);
    putstr("B lat=");
    putdec(lat_ticks);
    putstr("t drops=");
    putdec(drops);
    if slices > 0 {
        putstr(" hart=");
        putdec(last_hart);
        putstr(" slices=");
        putdec(slices);
    }
    putstr("\n");
}

#[cfg(target_arch = "riscv64")]
fn ws_usage() {
    putstr("ws: usage: ws <list|status <id>|create|destroy <id>|restart <id>|switch <id>|grow <id> <n>|quota <id>|shrink <id> <n>|send <id> <msg>|recv|chan [id]>\n");
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    if !quiet() {
        putstr("[sos-services] apps-ws: boot (W1 /bin ws command, D28)\n");
    }
    client::wait_go();
    // SAFETY: PM initialized argv before GO and does not modify it afterward; its mapping stays live until this process exits.
    let sub = match unsafe { arg(0) } {
        Some(s) => s,
        None => {
            ws_usage();
            exit_protocol();
        }
    };
    // SAFETY: this dispatch follows wait_go; PM initialized argv before GO and does not
    // modify it afterward, and the mapping remains live until this process exits.
    match sub {
        "list" => {
            ws_list();
            exit_protocol();
        }
        "create" => {
            ws_create();
            exit_protocol();
        }
        "status" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_status_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol();
            }
        },
        "destroy" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_destroy_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol();
            }
        },
        "restart" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_restart_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol();
            }
        },
        "switch" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_switch_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol();
            }
        },
        "grow" => match (unsafe { ws_id_arg(1) }, unsafe { ws_id_arg(2) }) {
            (Some(id), Some(units)) => {
                ws_grow_cmd(id, units);
                exit_protocol();
            }
            _ => {
                ws_usage();
                exit_protocol();
            }
        },
        "quota" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_quota_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol();
            }
        },
        "shrink" => match (unsafe { ws_id_arg(1) }, unsafe { ws_id_arg(2) }) {
            (Some(id), Some(units)) => {
                ws_shrink_cmd(id, units);
                exit_protocol();
            }
            _ => {
                ws_usage();
                exit_protocol();
            }
        },
        "send" => match unsafe { ws_id_arg(1) } {
            Some(id) => {
                ws_send_cmd(id);
                exit_protocol();
            }
            None => {
                ws_usage();
                exit_protocol_status(1);
            }
        },
        "recv" => {
            ws_recv_cmd();
            exit_protocol();
        }
        "chan" => {
            ws_chan_cmd(unsafe { ws_id_arg(1) });
            exit_protocol();
        }
        _ => {
            // 未知子命令 → usage（结构化，不猜测）。
            ws_usage();
            exit_protocol();
        }
    }
}

#[cfg(target_arch = "riscv64")]
apps::app_panic_handler!("apps-ws");

#[cfg(not(target_arch = "riscv64"))]
fn main() {}
