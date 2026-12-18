//! `/bin/fastfetch` —— 极简零堆 ScriptOS 系统与硬件遥测信息卡片（对标 `fastfetch-cli/fastfetch`）。
//!
//! 实时采样全部来自微内核、HiveBase 与受监督系统服务的无副作用查询：
//! - **HiveBase / Workspace**：`my_ws_id`、`ws_get_name`、`WS_OP_LIST`、`WS_OP_QUOTA`；
//! - **FDT 平台硬件拓扑**：`service-pm` `CMD_DEV_LIST`（`DEV_LIST_OP_SUMMARY`：DTB/CPU 核数/物理内存/时钟频率/外设数）；
//! - **统一物理内存池**：`service-mm` `CMD_MEM_INFO`（2 MiB 块池 + 4 KiB 页池 + 2 MiB 内核区 vs 工作区配额）；
//! - **VFS / Lore 存储卷**：`app_vfs::Client` `volume_usage()` 与 `overlay_status()`；
//! - **1:1 抢占式线程与进程（ADR-T10）**：`service-pm` `CMD_THREAD_LIST` 静默分页扫描；
//! - **Cordis 包与网络微栈（`-a` / `--all`）**：`service-ipc-reg` `CMD_ACTIVE_PACKAGES` 与 `service-net` `CMD_IFCONFIG`。

use crate::client;
use crate::cmd::ARGC_MAX;
use crate::fastfetch_logic::{
    parse_fastfetch_args, render_fastfetch, ColorMode, FastfetchArgErr, FastfetchCmd,
    FastfetchSnapshot, FASTFETCH_HELP,
};
use shared::{Error, Message, WS_OP_LIST, WS_OP_QUOTA};
use sos_services::app_vfs::Client;
use sos_services::asm_protocol::CMD_ACTIVE_PACKAGES;
use sos_services::console::putstr;
use sos_services::endpoint::BlockLease;
use sos_services::mm_protocol::{decode_mem_info_reply, CMD_MEM_INFO};
use sos_services::net_protocol::{
    NetIfSnapshot, CHANNEL_VIRTIO, CMD_IFCONFIG, ERR_SUCCESS as NET_ERR_SUCCESS, IFCFG_OP_GET,
};
use sos_services::package_image::ActiveSelection;
use sos_services::pm_protocol::{
    decode_dev_list_summary_reply, decode_thread_list_reply, CMD_DEV_LIST, CMD_THREAD_LIST,
    CMD_WS_OP, DEV_LIST_OP_SUMMARY, IP_PID, MM_PID, PM_PID,
};
use sos_services::syscall;

/// 临时 2 MiB 数据面映射窗口（仅在 `-a` 查询网络快照时瞬时领用并立即归还，与 `app_fs::WORK_VA = 0x4040_0000` 正交隔离）。
const FASTFETCH_DATA_VA: usize = 0x4060_0000;

/// 渲染输出静态缓冲（驻留 `.bss`，不占初始 8 KiB 弹性栈）。
static mut RENDER_BUF: [u8; 4096] = [0; 4096];

fn copy_trimmed(dst: &mut [u8], src: &[u8]) -> usize {
    let trimmed = src.trim_ascii();
    let n = trimmed.len().min(dst.len());
    dst[..n].copy_from_slice(&trimmed[..n]);
    n
}

fn copy_basename(dst: &mut [u8], src: &[u8]) -> usize {
    let trimmed = src.trim_ascii();
    let base = match trimmed.iter().rposition(|&b| b == b'/') {
        Some(idx) if idx + 1 < trimmed.len() => &trimmed[idx + 1..],
        _ => trimmed,
    };
    let n = base.len().min(dst.len());
    dst[..n].copy_from_slice(&base[..n]);
    n
}

fn pm_ws_quota_bytes(ws_id: usize) -> Option<u64> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_WS_OP;
    msg.payload[4..8].copy_from_slice(&WS_OP_QUOTA.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&(ws_id as u64).to_le_bytes());
    if syscall::ipc_send(PM_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(PM_PID, CMD_WS_OP);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err == Error::Success {
        Some(client::vu64(&reply, 8))
    } else {
        None
    }
}

/// 静默扫描活跃 1:1 内核线程表，统计非 idle 进程数与总线程数（零控制台副作用）。
fn query_procs_and_threads() -> (u16, u16) {
    let mut seen_pids = [false; shared::MAX_PROCS];
    let mut proc_count = 0u16;
    let mut thread_count = 0u16;
    let mut cursor = 0u8;

    while (cursor as usize) < shared::MAX_THREADS {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_THREAD_LIST;
        msg.payload[1] = cursor;
        msg.payload[2] = 0;
        if syscall::ipc_send(PM_PID, msg) != Error::Success {
            break;
        }
        let reply = client::wait_reply(PM_PID, CMD_THREAD_LIST);
        let Ok((entries, count, next_tid)) = decode_thread_list_reply(&reply.payload) else {
            break;
        };
        for entry in entries.iter().take(count) {
            let pid = entry.snap.pid as usize;
            if pid > 0 && pid < shared::MAX_PROCS {
                thread_count = thread_count.saturating_add(1);
                if !seen_pids[pid] {
                    seen_pids[pid] = true;
                    proc_count = proc_count.saturating_add(1);
                }
            }
        }
        if next_tid <= cursor || (next_tid as usize) >= shared::MAX_THREADS {
            break;
        }
        cursor = next_tid;
    }
    (proc_count, thread_count)
}

fn query_active_pkgs() -> u16 {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_ACTIVE_PACKAGES;
    if syscall::ipc_send(IP_PID, msg) != Error::Success {
        return 0;
    }
    let reply = client::wait_reply(IP_PID, CMD_ACTIVE_PACKAGES);
    if client::vu32(&reply, 4) != 0 {
        return 0;
    }
    ActiveSelection::from_u64(client::vu64(&reply, 8)).len() as u16
}

fn populate_net_info(snap: &mut FastfetchSnapshot) {
    let Some(hpa) = client::alloc_block(FASTFETCH_DATA_VA) else {
        return;
    };
    let snap_size = core::mem::size_of::<NetIfSnapshot>();
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_IFCONFIG;
    msg.payload[1] = IFCFG_OP_GET;
    msg.payload[4..12].copy_from_slice(&BlockLease::WIRE_GPA_CALLER_LEASE.to_le_bytes());
    msg.payload[20..24].copy_from_slice(&0u32.to_le_bytes());
    msg.payload[24..28].copy_from_slice(&(snap_size as u32).to_le_bytes());
    if let Ok(net_pid) = client::send_to_net(msg) {
        let rep = client::wait_reply(net_pid, CMD_IFCONFIG);
        if client::vu32(&rep, 4) == NET_ERR_SUCCESS {
            let mut raw = [0u8; core::mem::size_of::<NetIfSnapshot>()];
            for (i, slot) in raw.iter_mut().enumerate() {
                *slot = unsafe { core::ptr::read_volatile((FASTFETCH_DATA_VA + i) as *const u8) };
            }
            // SAFETY: `NetIfSnapshot` 为 `#[repr(C)]` 纯标量/字节数组 POD 结构。
            let nif = unsafe { core::ptr::read_unaligned(raw.as_ptr() as *const NetIfSnapshot) };
            snap.net_present = true;
            snap.net_up = nif.link_up != 0;
            snap.net_virtio = nif.active_channel == CHANNEL_VIRTIO;
            snap.ipv4 = nif.ipv4;
            snap.prefix_len = nif.prefix_len;
        }
    }
    client::free_block(hpa);
}

fn collect_snapshot(show_all: bool) -> FastfetchSnapshot {
    let mut snap = FastfetchSnapshot::empty();

    // 1. Environment overrides ($USER, $SHELL, $TERM)
    if let Some(u) = sos_app::var(b"USER").filter(|v| !v.trim_ascii().is_empty()) {
        snap.user_len = copy_trimmed(&mut snap.user, u);
    }
    if let Some(sh) = sos_app::var(b"SHELL").filter(|v| !v.trim_ascii().is_empty()) {
        snap.shell_override_len = copy_basename(&mut snap.shell_override, sh);
    }
    if let Some(t) = sos_app::var(b"TERM").filter(|v| !v.trim_ascii().is_empty()) {
        snap.term_len = copy_trimmed(&mut snap.term, t);
    }

    // 2. Workspace identity & live workspace count
    let my_ws = syscall::my_ws_id();
    snap.ws_id = my_ws;
    snap.ws_name_len = syscall::ws_get_name(my_ws as usize, &mut snap.ws_name);
    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = ((ldata >> 8) & 0xff) as u8;
        let count = bitmap.count_ones() as u8;
        if count > 0 {
            snap.ws_count = count;
        }
    }

    // 3. Monotonic uptime ticks & FDT platform summary
    snap.uptime_ticks = sos_app::monotonic_ticks();
    {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_DEV_LIST;
        req.payload[1] = DEV_LIST_OP_SUMMARY;
        if syscall::ipc_send(PM_PID, req) == Error::Success {
            let rep = client::wait_reply(PM_PID, CMD_DEV_LIST);
            if let Ok((summary, _)) = decode_dev_list_summary_reply(&rep.payload) {
                snap.via_dtb = summary.via_dtb;
                snap.cpu_count = summary.cpu_count;
                snap.host_ram_mib = u32::from(summary.ram_mib);
                snap.timebase_hz = summary.timebase_hz;
                snap.dev_count = summary.dev_count;
            }
        }
    }

    // 4. Memory usage (2 MiB kernel region + service-mm allocated 2 MiB blocks & 4 KiB pages vs WS quota)
    let quota_bytes = pm_ws_quota_bytes(my_ws as usize).unwrap_or(32 * 1024 * 1024);
    snap.mem_total_bytes = quota_bytes;
    {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_MEM_INFO;
        if syscall::ipc_send(MM_PID, req) == Error::Success {
            let rep = client::wait_reply(MM_PID, CMD_MEM_INFO);
            if let Ok(info) = decode_mem_info_reply(&rep.payload) {
                const KERNEL_RESERVED_BYTES: u64 = 2 * 1024 * 1024;
                let block_used_bytes = u64::from(info.block_used)
                    .saturating_mul(u64::from(info.block_bytes_kib))
                    .saturating_mul(1024);
                let page_used_bytes = u64::from(info.page_used)
                    .saturating_mul(u64::from(info.page_bytes_kib))
                    .saturating_mul(1024);
                snap.mem_used_bytes = KERNEL_RESERVED_BYTES
                    .saturating_add(block_used_bytes)
                    .saturating_add(page_used_bytes)
                    .min(snap.mem_total_bytes);
            }
        }
    }

    // 5. VFS / Lore CAS active arena usage
    {
        let mut vfs = Client::new();
        let mut branch_buf = [0u8; 32];
        if let Ok((blen, dirty, _)) = vfs.overlay_status(&mut branch_buf) {
            let take = blen.min(snap.branch.len());
            snap.branch[..take].copy_from_slice(&branch_buf[..take]);
            snap.branch_len = take;
            snap.branch_dirty = dirty as u32;
        }
        match vfs.volume_usage() {
            Ok(vol) if vol.arena_sectors > 0 => {
                snap.disk_available = true;
                snap.disk_used_bytes = u64::from(vol.used_sectors).saturating_mul(512);
                snap.disk_total_bytes = u64::from(vol.arena_sectors).saturating_mul(512);
                snap.active_arena = vol.active_arena as u8;
            }
            _ => {
                snap.disk_available = false;
            }
        }
    }

    // 6. Live non-idle processes & 1:1 kernel threads (ADR-T10)
    let (procs, threads) = query_procs_and_threads();
    if procs > 0 {
        snap.proc_count = procs;
        snap.thread_count = threads.max(procs);
    }

    // 7. Extended modules (`-a` / `--all`)
    if show_all {
        snap.active_pkgs = query_active_pkgs();
        populate_net_info(&mut snap);
    }

    snap
}

pub fn fastfetch() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    for raw in (0..).map_while(sos_app::arg) {
        if argc >= ARGC_MAX {
            putstr("fastfetch: too many arguments\n");
            return 2;
        }
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("fastfetch: invalid utf-8 argument\n");
            return 2;
        };
        argv[argc] = s;
        argc += 1;
    }

    let opts = match parse_fastfetch_args(&argv[..argc]) {
        Ok(FastfetchCmd::Help) => {
            sos_app::write(FASTFETCH_HELP.as_bytes());
            return 0;
        }
        Ok(FastfetchCmd::Run(o)) => o,
        Err(err) => {
            match err {
                FastfetchArgErr::UnknownOption => {
                    putstr("fastfetch: unknown option (run 'fastfetch --help' for usage)\n");
                }
                FastfetchArgErr::MissingValue => {
                    putstr("fastfetch: option requires a value\n");
                }
                FastfetchArgErr::InvalidLogo => {
                    putstr("fastfetch: invalid logo (expected 'orb', 'hive', or 'none')\n");
                }
                FastfetchArgErr::InvalidColor => {
                    putstr("fastfetch: invalid color (expected red, cyan, green, yellow, blue, or magenta)\n");
                }
            }
            return 2;
        }
    };

    let use_color = match opts.color_mode {
        ColorMode::Always => true,
        ColorMode::Never => false,
        ColorMode::Auto => !sos_app::is_stdout_captured(),
    };

    let snap = collect_snapshot(opts.show_all);
    // SAFETY: `/bin/fastfetch` 单线程顺序执行，仅在此处独占写入静态 `RENDER_BUF`。
    let buf = unsafe { &mut *(&raw mut RENDER_BUF) };
    let total = render_fastfetch(&snap, &opts, use_color, buf);
    sos_app::write(&buf[..total]);
    0
}
