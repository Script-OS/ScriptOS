//! `/bin/fastfetch` —— 极简零堆 ScriptOS 原生架构与硬件遥测信息卡片（对标 `fastfetch-cli/fastfetch`）。
//!
//! 实时采样全部来自微内核、HiveBase 与受监督系统服务的零副作用只读查询（零 `CapDenied`）：
//! - **HiveBase / Attention SMP**：直接执行非特权 `WS_OP_SELF`、`WS_OP_GET_NAME`、`WS_OP_LIST`、`WS_OP_STATUS`、`WS_OP_QUOTA` 与 `WS_OP_SCHED_INFO`；
//! - **FDT 硬件拓扑与 PLIC 中断汇总（ADR-T9）**：`service-pm` `CMD_DEV_LIST`（`DEV_LIST_OP_SUMMARY` + `DEV_LIST_OP_ENTRY` 累加全设备 `irq_count`）；
//! - **统一物理内存池、零超售承诺账本与 E2 可丢弃缓存（ADR-T7 / Phase 3 E2）**：`service-mm` `CMD_MEM_INFO` 与 `CMD_MM_CACHE(CACHE_OP_STATS)`
//!   （严格在惰性 `app_vfs::Client` 申请 2 MiB 工作块前采样，保持工作区真实基线）；
//! - **Lore 双区 CoW CAS 存储卷与 ADR-T1 版本化环境**：`app_vfs::Client` `overlay_status()`、`volume_usage()` 与 `ws_env_load()`；
//! - **ADR-T10 异构 1:1 抢占式内核线程**：`service-pm` `CMD_THREAD_LIST` 静默分页扫描并按 `IsaTag`（`rv64gc`/`rv64v`/`wasm32`/`accel`）归类；
//! - **Cordis 多 `@realm` 包与 ADR-T3 动态 `ActionView`**：`service-ipc-reg` `CMD_ACTIVE_PACKAGES` 与 `CMD_ACTION_QUERY`；
//! - **深度扩展（`-a` / `--all`）**：`service-net` `CMD_IFCONFIG`、`service-pm` `CMD_CAP_LIST_GRANTS` 与 `CMD_SYSTEM_POLICY`。

use crate::client;
use crate::cmd::ARGC_MAX;
use crate::fastfetch_logic::{
    parse_fastfetch_args, render_fastfetch, ColorMode, FastfetchArgErr, FastfetchCmd,
    FastfetchSnapshot, WsRunMode, FASTFETCH_HELP,
};
use shared::{
    startup, Error, Message, ISA_TAG_ACCEL, ISA_TAG_RV64GC, ISA_TAG_RV64V, ISA_TAG_WASM32,
    WS_OP_LIST, WS_OP_QUOTA, WS_OP_SCHED_INFO, WS_OP_STATUS, WS_STATE_DEAD, WS_STATE_FROZEN,
    WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND, WS_STATUS_FLAG_INTERACTIVE,
    WS_STATUS_FLAG_QUARANTINE,
};
use sos_services::action_view::{decode_action_query_reply, encode_action_query_by_index};
use sos_services::app_vfs::Client;
use sos_services::asm_protocol::CMD_ACTIVE_PACKAGES;
use sos_services::cap_protocol::{CMD_CAP_LIST_GRANTS, CMD_SYSTEM_POLICY};
use sos_services::console::putstr;
use sos_services::endpoint::BlockLease;
use sos_services::grant::{
    decode_list_principal_reply, LIST_GRANTS_OP_PRINCIPAL, TARGET_CALLER_SHELL_U16,
};
use sos_services::mm_protocol::{
    decode_mem_info_reply, decode_tier_stats_reply, CACHE_OP_STATS, CMD_MEM_INFO, CMD_MM_CACHE,
};
use sos_services::net_protocol::{
    NetIfSnapshot, CHANNEL_VIRTIO, CMD_IFCONFIG, ERR_SUCCESS as NET_ERR_SUCCESS, IFCFG_OP_GET,
};
use sos_services::package_image::ActiveSelection;
use sos_services::pm_protocol::{
    decode_dev_list_entry_reply, decode_dev_list_summary_reply, decode_thread_list_reply,
    CMD_DEV_LIST, CMD_THREAD_LIST, DEV_LIST_OP_ENTRY, DEV_LIST_OP_SUMMARY, IP_PID, MM_PID, PM_PID,
};
use sos_services::reg_protocol::CMD_ACTION_QUERY;
use sos_services::syscall;

/// 临时 2 MiB 数据面映射窗口（仅在 `-a` 查询网络快照时瞬时领用并立即归还，与 `app_fs::WORK_VA = 0x4040_0000` 正交隔离）。
const FASTFETCH_DATA_VA: usize = 0x4060_0000;

/// 渲染输出与 ADR-T1 环境快照读取缓冲（驻留 `.bss`，不占初始 8 KiB 弹性栈）。
static mut RENDER_BUF: [u8; 6144] = [0; 6144];
static mut ENV_SCRATCH: [u8; startup::ENV_SIZE] = [0; startup::ENV_SIZE];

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

fn populate_workspaces_and_sched(snap: &mut FastfetchSnapshot, my_ws: usize) {
    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = ((ldata >> 8) & 0xff) as u8;
        let mut total = 0u8;
        let mut fg = 0u8;
        let mut dmn = 0u8;
        let mut frz = 0u8;
        let mut cmp = 0u8;

        for ws in 0..8usize {
            if (bitmap & (1u8 << ws)) == 0 {
                continue;
            }
            let (serr, st) = syscall::workspace(WS_OP_STATUS as usize, ws, 0);
            if serr != Error::Success {
                total = total.saturating_add(1);
                continue;
            }
            let state = (st & 0x0f) as u32;
            if state == WS_STATE_DEAD {
                continue;
            }
            total = total.saturating_add(1);
            let is_fg = (st & WS_STATUS_FLAG_FOREGROUND) != 0;
            let is_inter = (st & WS_STATUS_FLAG_INTERACTIVE) != 0;
            let is_dmn = (st & WS_STATUS_FLAG_DAEMON) != 0;
            let is_qbox = (st & WS_STATUS_FLAG_QUARANTINE) != 0;
            let is_frz = state == WS_STATE_FROZEN;

            if is_fg {
                fg = fg.saturating_add(1);
            }
            if is_dmn {
                dmn = dmn.saturating_add(1);
            }
            if is_frz {
                frz = frz.saturating_add(1);
            }
            if !is_inter && !is_qbox {
                cmp = cmp.saturating_add(1);
            }

            if ws == my_ws {
                snap.ws_mode = if is_fg {
                    WsRunMode::Foreground
                } else if is_qbox {
                    WsRunMode::Quarantine
                } else if is_frz {
                    WsRunMode::Frozen
                } else if is_dmn {
                    WsRunMode::Daemon
                } else if !is_inter {
                    WsRunMode::Compute
                } else {
                    WsRunMode::Background
                };
            }
        }
        if total > 0 {
            snap.ws_count = total;
            snap.ws_fg_count = fg;
            snap.ws_daemon_count = dmn;
            snap.ws_frozen_count = frz;
            snap.ws_compute_count = cmp;
        }
    }

    let (se0, w0) = syscall::workspace(WS_OP_SCHED_INFO as usize, my_ws, 0);
    if se0 == Error::Success {
        snap.ws_eff_weight = ((w0 >> 16) & 0xffff) as u16;
        snap.ws_last_hart = ((w0 >> 32) & 0xff) as u8;
    }
    let (se1, w1) = syscall::workspace(WS_OP_SCHED_INFO as usize, my_ws, 1);
    if se1 == Error::Success {
        snap.ws_migrations = w1 as u32;
    }
}

fn populate_fdt_and_irqs(snap: &mut FastfetchSnapshot) {
    let mut count = 0u8;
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
                count = summary.dev_count;
            }
        }
    }
    let mut total_irqs = 0u64;
    for idx in 0..count {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_DEV_LIST;
        req.payload[1] = DEV_LIST_OP_ENTRY;
        req.payload[4..8].copy_from_slice(&u32::from(idx).to_le_bytes());
        if syscall::ipc_send(PM_PID, req) != Error::Success {
            break;
        }
        let rep = client::wait_reply(PM_PID, CMD_DEV_LIST);
        if let Ok((dev, _)) = decode_dev_list_entry_reply(&rep.payload) {
            total_irqs = total_irqs.saturating_add(u64::from(dev.irq_count));
        }
    }
    snap.total_irqs = total_irqs;
}

/// 静默扫描活跃 1:1 内核线程表，统计非 idle 进程数、总线程数及 ADR-T10 `IsaTag` 异构分布。
fn populate_procs_and_threads(snap: &mut FastfetchSnapshot) {
    let mut seen_pids = [false; shared::MAX_PROCS];
    let mut proc_count = 0u16;
    let mut thread_count = 0u16;
    let mut gc = 0u16;
    let mut rv64v = 0u16;
    let mut wasm = 0u16;
    let mut accel = 0u16;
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
                match entry.snap.isa_tag {
                    ISA_TAG_RV64V => rv64v = rv64v.saturating_add(1),
                    ISA_TAG_WASM32 => wasm = wasm.saturating_add(1),
                    ISA_TAG_ACCEL => accel = accel.saturating_add(1),
                    ISA_TAG_RV64GC | _ => gc = gc.saturating_add(1),
                }
            }
        }
        if next_tid <= cursor || (next_tid as usize) >= shared::MAX_THREADS {
            break;
        }
        cursor = next_tid;
    }

    if proc_count > 0 {
        snap.proc_count = proc_count;
        snap.thread_count = thread_count.max(proc_count);
        snap.isa_rv64gc = gc;
        snap.isa_rv64v = rv64v;
        snap.isa_wasm32 = wasm;
        snap.isa_accel = accel;
    }
}

fn populate_cordis_and_actions(snap: &mut FastfetchSnapshot) {
    {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_ACTIVE_PACKAGES;
        if syscall::ipc_send(IP_PID, msg) == Error::Success {
            let reply = client::wait_reply(IP_PID, CMD_ACTIVE_PACKAGES);
            if client::vu32(&reply, 4) == 0 {
                let sel = ActiveSelection::from_u64(client::vu64(&reply, 8));
                snap.active_pkgs = sel.len() as u16;
                let mut realm_mask = 0u16;
                for (_slot, realm) in sel.iter() {
                    realm_mask |= 1u16 << (realm & 15);
                }
                snap.active_realms = realm_mask.count_ones() as u8;
            }
        }
    }
    {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        encode_action_query_by_index(&mut msg.payload, CMD_ACTION_QUERY, 0);
        if syscall::ipc_send(IP_PID, msg) == Error::Success {
            let reply = client::wait_reply(IP_PID, CMD_ACTION_QUERY);
            if let Ok((total_actions, _)) =
                decode_action_query_reply(&reply.payload, CMD_ACTION_QUERY)
            {
                snap.action_count = total_actions;
            }
        }
    }
}

fn populate_security_info(snap: &mut FastfetchSnapshot) {
    {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_CAP_LIST_GRANTS;
        msg.payload[1] = LIST_GRANTS_OP_PRINCIPAL;
        msg.payload[4..6].copy_from_slice(&TARGET_CALLER_SHELL_U16.to_le_bytes());
        if syscall::ipc_send(PM_PID, msg) == Error::Success {
            let rep = client::wait_reply(PM_PID, CMD_CAP_LIST_GRANTS);
            if let Ok((_principal, base_caps, grant_count)) =
                decode_list_principal_reply(&rep.payload)
            {
                snap.base_caps = base_caps;
                snap.grant_count = grant_count;
            }
        }
    }
    {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        msg.payload[0] = CMD_SYSTEM_POLICY;
        if syscall::ipc_send(PM_PID, msg) == Error::Success {
            let rep = client::wait_reply(PM_PID, CMD_SYSTEM_POLICY);
            if client::vu32(&rep, 4) == Error::Success as u32 {
                snap.allow_experimental = client::vu32(&rep, 16) != 0;
            }
        }
    }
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

    // 1. Environment overrides ($USER, $SHELL)
    if let Some(u) = sos_app::var(b"USER").filter(|v| !v.trim_ascii().is_empty()) {
        snap.user_len = copy_trimmed(&mut snap.user, u);
    }
    if let Some(sh) = sos_app::var(b"SHELL").filter(|v| !v.trim_ascii().is_empty()) {
        snap.shell_override_len = copy_basename(&mut snap.shell_override, sh);
    }

    // 2. Workspace identity, HiveBase states & Attention SMP scheduling telemetry
    let my_ws = syscall::my_ws_id();
    snap.ws_id = my_ws;
    snap.ws_name_len = syscall::ws_get_name(my_ws as usize, &mut snap.ws_name);
    populate_workspaces_and_sched(&mut snap, my_ws as usize);

    // 3. Monotonic uptime ticks, FDT platform topology & summed PLIC IRQ deliveries
    snap.uptime_ticks = sos_app::monotonic_ticks();
    populate_fdt_and_irqs(&mut snap);

    // 4. Memory, ADR-T7 zero-overcommit Commit ledger & E2 discardable cache stats
    //    NOTE: Must sample service-mm BEFORE creating `app_vfs::Client` (which lazily allocates a 2 MiB VFS work block).
    let (qerr, qbytes) = syscall::workspace(WS_OP_QUOTA as usize, my_ws as usize, 0);
    snap.mem_total_bytes = if qerr == Error::Success && qbytes > 0 {
        qbytes as u64
    } else {
        32 * 1024 * 1024
    };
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
                snap.commit_used_bytes = u64::from(info.committed_pages)
                    .saturating_mul(u64::from(info.page_bytes_kib))
                    .saturating_mul(1024);
                snap.commit_total_bytes = u64::from(info.capacity_pages)
                    .saturating_mul(u64::from(info.page_bytes_kib))
                    .saturating_mul(1024);
            }
        }
    }
    {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_MM_CACHE;
        req.payload[1] = CACHE_OP_STATS;
        if syscall::ipc_send(MM_PID, req) == Error::Success {
            let rep = client::wait_reply(MM_PID, CMD_MM_CACHE);
            if let Ok(st) = decode_tier_stats_reply(&rep.payload) {
                snap.discardable_kib = u64::from(st.discardable_pages).saturating_mul(4);
                snap.cache_slots_used = st.cache_slots_used;
                snap.cache_slots_cap = st.cache_slots_cap;
                snap.cache_hits = st.cache_hits;
                snap.cache_misses = st.cache_misses;
                snap.cache_evictions = st.evicted_pages;
            }
        }
    }

    // 5. VFS / Lore CAS dual-arena usage, active branch/dirty & ADR-T1 `/pkg/@env` revision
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
                snap.lore_vol_total_bytes = u64::from(vol.total_sectors).saturating_mul(512);
                snap.lore_live_objects = vol.live_objects;
                snap.active_arena = vol.active_arena as u8;
            }
            _ => {
                snap.disk_available = false;
            }
        }
        // SAFETY: `/bin/fastfetch` 单线程顺序执行，仅在此处独占使用静态 `ENV_SCRATCH`。
        let env_buf = unsafe { &mut *(&raw mut ENV_SCRATCH) };
        if let Ok((_len, rev)) = vfs.ws_env_load(env_buf) {
            snap.env_base_rev = rev;
        }
    }

    // 6. Live non-idle processes, 1:1 kernel threads & IsaTag breakdown (ADR-T10)
    populate_procs_and_threads(&mut snap);

    // 7. Cordis active packages, realms & ADR-T3 ActionView count
    populate_cordis_and_actions(&mut snap);

    // 8. Extended deep telemetry (`-a` / `--all`)
    if show_all {
        populate_security_info(&mut snap);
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
                    putstr("fastfetch: invalid logo (expected 'scriptos', 'small', or 'none')\n");
                }
                FastfetchArgErr::InvalidColor => {
                    putstr(
                        "fastfetch: invalid color (expected cyan, red, green, yellow, blue, or magenta)\n",
                    );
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
