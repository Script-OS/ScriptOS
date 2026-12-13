//! 原生分页系统与服务命令（`netstat` / `snapshot` / `rollback` / `lore` / `ps` /
//! `caps` / `ws` / `blktest` / `run`）。
//! 所有命令经 `sos_app::entry!` 以 4KiB W^X PIE 装载，按需使用零 HPA `app_vfs::Client`
//! 或显式申请并归还 2MiB 临时数据面区块（`client::alloc_block` / `client::free_block`）。

use crate::client;
use crate::cmd::{
    classify, decode_net_sync_frame, dev_class_label, dev_owner_label, disk_capacity_kib,
    encode_net_sync_frame, format_uname, format_uptime_hms, is_help_flag, is_help_opt,
    launch_target, parse_handoff_src, parse_kill_args, parse_lore_init_mode, parse_lsdev_args,
    parse_pid, parse_shutdown_args, parse_supervised_service, parse_sync_class, parse_uname_args,
    parse_ws_attention, parse_ws_create_args, vfs_err_name, ws_state_name, FreeSummary, KillCmd,
    KillTarget, LsdevCmd, ShellCmd, ShutdownCmd, UnameCmd, ARGC_MAX, CAPS_HELP, DF_HELP,
    DMESG_HELP, FREE_HELP, KILL_HELP, LORE_HELP, LSDEV_HELP, NET_SYNC_FRAME_LEN,
    NET_SYNC_PKT_ACK, NET_SYNC_PKT_DATA, NET_SYNC_PKT_HELLO, NET_SYNC_ROLE_CLIENT,
    NET_SYNC_ROLE_SERVER, PS_HELP, RUN_HELP, SHELL_PATH_MAX, SHUTDOWN_HELP, UNAME_HELP,
    UPTIME_HELP, WHICH_HELP, WS_HELP,
};
use shared::{
    Error, Message, FAULT_ACTION_RESUME, HANDLE_RIGHT_GRANT, HANDLE_RIGHT_SEND,
    USER_STACK_GUARD_VA, WATCH_OP_REGISTER, WS_CREATE_INTERACTIVE, WS_FRAME_MAX,
    WS_OP_CHAN_METRICS, WS_OP_CREATE, WS_OP_DAEMON, WS_OP_DESTROY, WS_OP_FREEZE, WS_OP_GROW,
    WS_OP_KLOG_DUMP, WS_OP_LIST, WS_OP_QUOTA, WS_OP_RESTART, WS_OP_SCHED_INFO, WS_OP_SELF,
    WS_OP_SET_NAME, WS_OP_SET_WEIGHT, WS_OP_SHRINK, WS_OP_STATUS, WS_OP_SWITCH, WS_OP_THAW,
    WS_OP_VCON_DUMP, WS_STATE_DEAD, WS_STATE_DONE, WS_STATE_FROZEN, WS_STATE_RUNNING,
    WS_STATUS_FLAG_DAEMON, WS_STATUS_FLAG_FOREGROUND, WS_STATUS_FLAG_INTERACTIVE,
};
use sos_services::app_vfs::Client;
use sos_services::asm_protocol::CMD_ACTIVE_PACKAGES;
use sos_services::bin_protocol::BIN_APPS;
use sos_services::blk_protocol::{
    BLK_PID, BLOCK_SIZE, CMD_READ as BLK_CMD_READ, CMD_SIZE as BLK_CMD_SIZE,
    CMD_WRITE as BLK_CMD_WRITE, DISK_ID_OFF_SIZE, DISK_VIRTIO,
    ERR_CAP_DENIED as BLK_ERR_CAP_DENIED, ERR_OUT_OF_RANGE as BLK_ERR_OUT_OF_RANGE,
    ERR_SUCCESS as BLK_ERR_SUCCESS,
};
use sos_services::cap_policy::{
    decode_tmpl_get_reply, encode_tmpl_apply_req, encode_tmpl_get_req, encode_tmpl_register_req,
    parse_template, parse_u32_mask, ALL_USER_CAP_MASK, BASE_CAP_MASK, MAX_TEMPLATE_NAME,
};
use sos_services::cap_protocol::{
    CAP_FS_READ, CAP_FS_WRITE, CAP_IPC_USE, CAP_SAFE_ACCESS, CAP_STORE_READ,
    CAP_TARGET_CALLER_SHELL, CAP_TARGET_USER, CMD_CAP_GRANT, CMD_CAP_GRANT_SCOPED,
    CMD_CAP_LIST_GRANTS, CMD_CAP_QUERY_SCOPED, CMD_CAP_REVOKE, CMD_CAP_REVOKE_SCOPED,
    CMD_CAP_TEMPLATE, CMD_PKG_SAFE, CMD_SYSTEM_POLICY, CMD_SYSTEM_REQUEST, CMD_SYSTEM_TICKET,
    PKG_SAFE_GRANT, PKG_SAFE_NAME_MAX, PKG_SAFE_REVOKE, SYS_OP_SET_EXPERIMENTAL,
    SYS_OP_SET_MAX_SAFE_TTL, SYS_OP_SET_USER_CAPS, SYS_OP_SET_WS_QUOTA,
};
use sos_services::chan_frame::{
    encode_frame, frame_count, FrameAssembler, FrameError, CHAN_FRAME_MAGIC, CHAN_FRAME_MAX,
    MSG_ADVERTISE, MSG_DELTA, MSG_WANT,
};
use sos_services::aslr::{EntropyQuality, PIE_ASLR_MAX_VA, PIE_ASLR_MIN_VA};
use sos_services::console::{putdec, puthex, puthex32, puthex8, putstr};
use sos_services::elf::PIE_DEFAULT_BASE;
use sos_services::endpoint::{decode_lookup_reply, encode_lookup_handle_req, BlockLease};
use sos_services::grant::{
    decode_list_entry_reply, decode_list_principal_reply, decode_scoped_query_reply,
    encode_scoped_grant_req, encode_scoped_query_req, encode_scoped_revoke_req, GrantScope,
    QueryScope, ScopedGrantReq, GRANT_MAX_DEPTH, LIST_GRANTS_OP_ENTRY, LIST_GRANTS_OP_PRINCIPAL,
    TARGET_CALLER_SHELL_U16,
};
use sos_services::mm_protocol::{
    decode_mem_info_reply, CMD_MEM_INFO, CMD_MM_COMMIT, COMMIT_OP_ADD, COMMIT_OP_QUERY,
    COMMIT_OP_SET, COMMIT_OP_SUB, PERM_RW,
};
use sos_services::net_protocol::{
    NetIfSnapshot, CHANNEL_VIRTIO, CMD_IFCONFIG as NET_CMD_IFCONFIG,
    CMD_METRICS as NET_CMD_METRICS, CMD_RECV as NET_CMD_RECV, CMD_SEND as NET_CMD_SEND,
    CMD_SWITCH as NET_CMD_SWITCH, ERR_CAP_DENIED as NET_ERR_CAP_DENIED,
    ERR_SUCCESS as NET_ERR_SUCCESS, IFCFG_OP_GET as NET_IFCFG_OP_GET, NET_PID,
};
use sos_services::package_image::ActiveSelection;
use sos_services::pm_protocol::{
    decode_dev_list_entry_reply, decode_dev_list_summary_reply, decode_proc_maps_reply,
    decode_proc_stats_reply, ProcMapInfo, ProcStats, CMD_CHECK_HANDLE, CMD_DEV_LIST,
    CMD_KILL_JOB, CMD_PROC_MAPS, CMD_PROC_STATS, CMD_SUPERVISE_FAULT, CMD_SYSTEM_SHUTDOWN,
    CMD_WS_OP, DEV_LIST_OP_ENTRY, DEV_LIST_OP_SUMMARY, IP_PID, KILL_TARGET_JOB, KILL_TARGET_PID,
    MM_PID, PM_PID,
};
use sos_services::reg_protocol::{CMD_LOOKUP, CMD_QUERY_SCHEMA, KIND_PROC, NAME_PM};
use sos_services::schema::{decode_query_reply, encode_query_req, OpcodeSpec, DRIVER_CONTRACTS};
use sos_services::shell_protocol::{
    APP_CRASH, APP_HELLO, APP_NET, APP_PATH, APP_WASM, CMD_PS, CMD_RUN, SHELL_ARGV_MAX,
    SHELL_ARGV_OFF, SHELL_PID,
};
use sos_services::store_protocol::{
    CMD_BRANCH_TIP, CMD_GC_COMPACT as STORE_CMD_GC_COMPACT,
    CMD_VOLUME_USAGE as STORE_CMD_VOLUME_USAGE, ERR_CAP_DENIED as STORE_ERR_CAP_DENIED, ST_PID,
};
use sos_services::syscall;
use sos_services::vfs_protocol::{ERR_CAP_DENIED as VFS_ERR_CAP_DENIED, NAME_VFS};

/// QEMU virt CLINT 时钟频率：10 MHz => 1 ms = 10_000 ticks。
const TICKS_PER_MS: u64 = 10_000;

/// blktest 块号与块内数据面偏移（与 `client::BLK_BUF_VA` 一致）。
const BLK_TEST_BLOCK: u64 = 42;
const BLK_BUF_OFF: u32 = 0x1_0000;

fn arg_str(index: usize) -> Option<&'static str> {
    core::str::from_utf8(sos_app::arg(index)?).ok()
}

fn arg_count() -> usize {
    (0..).map_while(sos_app::arg).count()
}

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

// ---------------------------------------------------------------------------
// 1. netstat
// ---------------------------------------------------------------------------

pub fn netstat() -> u32 {
    crate::net_ops::netstat()
}

// ---------------------------------------------------------------------------
// 2. snapshot
// ---------------------------------------------------------------------------

pub fn snapshot() -> u32 {
    let Some(name) = arg_str(0).filter(|s| !s.is_empty()) else {
        putstr("snapshot: usage: snapshot <name>\n");
        return 1;
    };
    if is_help_opt(name) && arg_str(1).is_none() {
        putstr(
            "snapshot - Create a Lore CoW snapshot branch of /\n\n\
Usage: snapshot <name>\n\n\
Example: snapshot s1\n",
        );
        return 0;
    }
    match Client::new().snapshot(name.as_bytes()) {
        Ok(seq) => {
            putstr("snapshot ");
            putstr(name);
            putstr(" -> ok (branch created, tip seq ");
            putdec(seq as usize);
            putstr(")\n");
            0
        }
        Err(err) => {
            putstr("snapshot ");
            putstr(name);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 3. rollback
// ---------------------------------------------------------------------------

pub fn rollback() -> u32 {
    let Some(name) = arg_str(0).filter(|s| !s.is_empty()) else {
        putstr("rollback: usage: rollback <branch>\n");
        return 1;
    };
    if is_help_opt(name) && arg_str(1).is_none() {
        putstr(
            "rollback - Switch / back to an existing Lore branch\n\n\
Usage: rollback <branch>\n\n\
Example: rollback main\n",
        );
        return 0;
    }
    match Client::new().rollback(name.as_bytes()) {
        Ok(()) => {
            putstr("rollback ");
            putstr(name);
            putstr(" -> ok (branch switched)\n");
            0
        }
        Err(err) => {
            putstr("rollback ");
            putstr(name);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 4. lore
// ---------------------------------------------------------------------------

fn lore_log(branch: &str) -> u32 {
    let nb = branch.as_bytes();
    if nb.is_empty() || nb.len() > 28 {
        putstr("lore log ");
        putstr(branch);
        putstr(" -> EINVAL\n");
        return 1;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_BRANCH_TIP;
    msg.payload[1] = nb.len() as u8;
    msg.payload[4..4 + nb.len()].copy_from_slice(nb);
    let serr = syscall::ipc_send(ST_PID, msg);
    if serr != Error::Success {
        putstr("lore log ");
        putstr(branch);
        putstr(" -> store unreachable\n");
        return 1;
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
        0
    } else {
        putstr(" -> err ");
        putdec(err as usize);
        putstr("\n");
        1
    }
}

fn lore_list_branches(trashed: bool) -> u32 {
    struct ListBuf(core::cell::UnsafeCell<[u8; 2048]>);
    unsafe impl Sync for ListBuf {}
    static BUF: ListBuf = ListBuf(core::cell::UnsafeCell::new([0; 2048]));

    // SAFETY: 独立单线程命令进程，仅在本函数内独占访问 .bss 缓冲。
    let buf = unsafe { &mut *BUF.0.get() };
    match Client::new().list_branches(trashed, buf) {
        Ok((len, count)) => {
            if len > 0 {
                let _ = sos_app::write(&buf[..len]);
            }
            if trashed {
                putstr("lore trash list -> ");
                putdec(count);
                putstr(" trashed\n");
            } else {
                putstr("lore branches -> ");
                putdec(count);
                putstr(" branches\n");
            }
            0
        }
        Err(err) => {
            putstr(if trashed {
                "lore trash list -> "
            } else {
                "lore branches -> "
            });
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn lore_init() -> u32 {
    let (Some(mode_str), Some(template), Some(target)) = (
        arg_str(1).filter(|s| !s.is_empty()),
        arg_str(2).filter(|s| !s.is_empty()),
        arg_str(3).filter(|s| !s.is_empty()),
    ) else {
        putstr("lore: usage: lore init <full-copy|shared-base|seed-copy> <template> <target> [seed-prefix]\n");
        return 1;
    };
    let Some(mode_id) = parse_lore_init_mode(mode_str) else {
        putstr("lore: usage: lore init <full-copy|shared-base|seed-copy> <template> <target> [seed-prefix]\n");
        return 1;
    };
    let seed = arg_str(4).unwrap_or("");
    match Client::new().init_template(
        mode_id,
        template.as_bytes(),
        target.as_bytes(),
        seed.as_bytes(),
    ) {
        Ok((files, new_blobs)) => {
            putstr("lore init ");
            putstr(mode_str);
            putstr(" ");
            putstr(template);
            putstr(" -> ");
            putstr(target);
            putstr(" ok (files=");
            putdec(files as usize);
            putstr(", new_blobs=");
            putdec(new_blobs as usize);
            putstr(")\n");
            0
        }
        Err(err) => {
            putstr("lore init ");
            putstr(mode_str);
            putstr(" ");
            putstr(template);
            putstr(" -> ");
            putstr(target);
            putstr(" ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn lore_fork() -> u32 {
    let Some(child) = arg_str(1).filter(|s| !s.is_empty()) else {
        putstr("lore: usage: lore fork <child-branch>\n");
        return 1;
    };
    match Client::new().fork_child(child.as_bytes()) {
        Ok((captured, seq)) => {
            putstr("lore fork ");
            putstr(child);
            putstr(" -> ok (captured=");
            putdec(captured as usize);
            putstr(", seq=");
            putdec(seq as usize);
            putstr(")\n");
            0
        }
        Err(err) => {
            putstr("lore fork ");
            putstr(child);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn lore_handoff() -> u32 {
    let (Some(src_spec), Some(dst_path)) = (
        arg_str(1).filter(|s| !s.is_empty()),
        arg_str(2).filter(|s| !s.is_empty()),
    ) else {
        putstr("lore: usage: lore handoff <src-branch>:<src-path> <dst-path>\n");
        return 1;
    };
    let Some((src_branch, src_path)) = parse_handoff_src(src_spec) else {
        putstr("lore: usage: lore handoff <src-branch>:<src-path> <dst-path>\n");
        return 1;
    };
    match Client::new().handoff_file(
        src_branch.as_bytes(),
        src_path.as_bytes(),
        dst_path.as_bytes(),
    ) {
        Ok((bytes, zero_copy)) => {
            putstr("lore handoff ");
            putstr(src_spec);
            putstr(" -> ");
            putstr(dst_path);
            putstr(" ok (");
            putdec(bytes as usize);
            putstr(" bytes, zero-copy=");
            putdec(zero_copy as usize);
            putstr(")\n");
            0
        }
        Err(err) => {
            putstr("lore handoff ");
            putstr(src_spec);
            putstr(" -> ");
            putstr(dst_path);
            putstr(" ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn lore_trash_archive(branch: &str) -> u32 {
    match Client::new().trash_branch(branch.as_bytes()) {
        Ok(()) => {
            putstr("lore trash ");
            putstr(branch);
            putstr(" -> ok (archived to /trash/");
            putstr(branch);
            putstr(")\n");
            0
        }
        Err(err) => {
            putstr("lore trash ");
            putstr(branch);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn lore_trash() -> u32 {
    match arg_str(1) {
        Some("list") => lore_list_branches(true),
        Some("delete") => match arg_str(2).filter(|s| !s.is_empty()) {
            Some(branch) => lore_trash_archive(branch),
            None => {
                putstr("lore: usage: lore trash delete <branch>\n");
                1
            }
        },
        Some("restore") => {
            let Some(name) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore trash restore <name> [dst]\n");
                return 1;
            };
            let dst = arg_str(3).filter(|s| !s.is_empty()).unwrap_or(name);
            match Client::new().restore_trash(name.as_bytes(), dst.as_bytes()) {
                Ok(()) => {
                    putstr("lore trash restore ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(dst);
                    putstr(" ok\n");
                    0
                }
                Err(err) => {
                    putstr("lore trash restore ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(dst);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("purge") => {
            let Some(name) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore trash purge <name>\n");
                return 1;
            };
            match Client::new().purge_trash(name.as_bytes()) {
                Ok(()) => {
                    putstr("lore trash purge ");
                    putstr(name);
                    putstr(" -> ok\n");
                    0
                }
                Err(err) => {
                    putstr("lore trash purge ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some(branch) if !branch.is_empty() => lore_trash_archive(branch),
        _ => {
            putstr("lore: usage: lore trash <list|delete <branch>|restore <name> [dst]|purge <name>>\n");
            1
        }
    }
}

/// 跨 Workspace 32 字节邮箱增量同步缓冲与超时常量（均位于 `.bss`，零栈压力）。
const SYNC_BUF_A_LEN: usize = 32_768;
const SYNC_BUF_B_LEN: usize = 8_192;
const CHAN_SYNC_POLL_TICKS: u64 = 20_000;
const CHAN_SYNC_TIMEOUT_TICKS: u64 = 100_000_000;

const CHAN_ERR_INVALID_ARG: u32 = 1;
const CHAN_ERR_TIMEOUT: u32 = 2;
const CHAN_ERR_FRAME: u32 = 3;
const CHAN_ERR_NO_SPACE: u32 = 4;
const CHAN_ERR_UNEXPECTED_KIND: u32 = 5;
const CHAN_ERR_WS_ERROR: u32 = 6;

fn chan_err_name(code: u32) -> &'static str {
    match code {
        CHAN_ERR_INVALID_ARG => "InvalidArg",
        CHAN_ERR_TIMEOUT => "Timeout",
        CHAN_ERR_FRAME => "BadFrame",
        CHAN_ERR_NO_SPACE => "NoSpace",
        CHAN_ERR_UNEXPECTED_KIND => "UnexpectedMsg",
        _ => "ChanError",
    }
}

const NET_RX_RAW_CAP: usize = 1536;
const NET_SYNC_TX_OFF: u32 = 0x3_0000;
const NET_SYNC_RX_OFF: u32 = 0x3_1000;
const NET_SYNC_POLL_TICKS: u64 = 10_000;
const NET_SYNC_RTX_TICKS: u64 = 300_000;
const NET_SYNC_TIMEOUT_TICKS: u64 = 150_000_000;

struct SyncBuffers {
    buf_a: [u8; SYNC_BUF_A_LEN],
    buf_b: [u8; SYNC_BUF_B_LEN],
    net_rx_raw: [u8; NET_RX_RAW_CAP],
}

struct SyncBuffersCell(core::cell::UnsafeCell<SyncBuffers>);
unsafe impl Sync for SyncBuffersCell {}

fn sync_buffers_mut() -> &'static mut SyncBuffers {
    static BUFS: SyncBuffersCell = SyncBuffersCell(core::cell::UnsafeCell::new(SyncBuffers {
        buf_a: [0; SYNC_BUF_A_LEN],
        buf_b: [0; SYNC_BUF_B_LEN],
        net_rx_raw: [0; NET_RX_RAW_CAP],
    }));
    // SAFETY: `/bin/lore` 为单线程命令进程，仅由 `serve-ws`/`pull-ws`/`serve-net`/`pull-net` 独占访问。
    unsafe { &mut *BUFS.0.get() }
}

fn chan_send_framed(peer_ws: usize, msg_kind: u8, payload: &[u8]) -> Result<usize, u32> {
    let Ok(peer) = u8::try_from(peer_ws) else {
        return Err(CHAN_ERR_INVALID_ARG);
    };
    let total_frames = frame_count(payload.len()).map_err(|e| match e {
        FrameError::MessageTooLarge | FrameError::BufferTooSmall => CHAN_ERR_NO_SPACE,
        _ => CHAN_ERR_INVALID_ARG,
    })?;
    let deadline = syscall::time().saturating_add(CHAN_SYNC_TIMEOUT_TICKS);
    let mut frame = [0u8; CHAN_FRAME_MAX];

    for seq in 0..total_frames {
        let flen = encode_frame(msg_kind, payload, seq, &mut frame).map_err(|_| CHAN_ERR_FRAME)?;
        loop {
            match syscall::ws_send(peer, &frame[..flen]) {
                Ok(()) => break,
                Err(Error::QueueFull) => {
                    if syscall::time() >= deadline {
                        return Err(CHAN_ERR_TIMEOUT);
                    }
                    syscall::yield_wait(CHAN_SYNC_POLL_TICKS);
                }
                Err(Error::InvalidArg) => return Err(CHAN_ERR_INVALID_ARG),
                Err(_) => return Err(CHAN_ERR_WS_ERROR),
            }
        }
    }
    Ok(payload.len())
}

fn chan_recv_framed(peer_ws: usize, expected_kind: u8, out: &mut [u8]) -> Result<usize, u32> {
    let Ok(peer) = u8::try_from(peer_ws) else {
        return Err(CHAN_ERR_INVALID_ARG);
    };
    let mut asm = FrameAssembler::new();
    let mut frame = [0u8; CHAN_FRAME_MAX];
    let deadline = syscall::time().saturating_add(CHAN_SYNC_TIMEOUT_TICKS);

    loop {
        match syscall::ws_recv(&mut frame) {
            Ok((sender_ws, len)) => {
                if sender_ws != peer {
                    if asm.is_idle() {
                        continue;
                    }
                    asm.reset();
                    return Err(CHAN_ERR_FRAME);
                }
                if asm.is_idle() && (len < CHAN_FRAME_MAGIC.len() || &frame[..2] != CHAN_FRAME_MAGIC)
                {
                    continue;
                }
                match asm.push(&frame[..len], out) {
                    Ok(None) => {}
                    Ok(Some((kind, msg_len))) => {
                        if kind != expected_kind {
                            return Err(CHAN_ERR_UNEXPECTED_KIND);
                        }
                        return Ok(msg_len);
                    }
                    Err(FrameError::BufferTooSmall | FrameError::MessageTooLarge) => {
                        return Err(CHAN_ERR_NO_SPACE);
                    }
                    Err(_) => return Err(CHAN_ERR_FRAME),
                }
            }
            Err(Error::NoData) => {
                if syscall::time() >= deadline {
                    return Err(CHAN_ERR_TIMEOUT);
                }
                syscall::yield_wait(CHAN_SYNC_POLL_TICKS);
            }
            Err(Error::InvalidArg) => return Err(CHAN_ERR_INVALID_ARG),
            Err(_) => return Err(CHAN_ERR_WS_ERROR),
        }
    }
}

fn lore_sync_serve_ws() -> u32 {
    let Some(peer_ws) = arg_str(2).and_then(parse_pid) else {
        putstr("lore: usage: lore sync serve-ws <peer-ws> [branch]\n");
        return 1;
    };
    let branch = arg_str(3).filter(|s| !s.is_empty()).unwrap_or("main");
    if arg_str(4).is_some() {
        putstr("lore: usage: lore sync serve-ws <peer-ws> [branch]\n");
        return 1;
    }
    let self_ws = syscall::my_ws_id() as usize;
    if peer_ws >= 8 || peer_ws == self_ws {
        putstr("lore sync serve-ws ");
        putdec(peer_ws);
        putstr(" ");
        putstr(branch);
        putstr(" -> InvalidArg\n");
        return 1;
    }

    let bufs = sync_buffers_mut();
    let mut vfs = Client::new();
    let (adv_len, _) = match vfs.sync_build_adv(branch.as_bytes(), &mut bufs.buf_a) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync serve-ws ");
            putdec(peer_ws);
            putstr(" ");
            putstr(branch);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = chan_send_framed(peer_ws, MSG_ADVERTISE, &bufs.buf_a[..adv_len]) {
        putstr("lore sync serve-ws ");
        putdec(peer_ws);
        putstr(" ");
        putstr(branch);
        putstr(" -> ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let want_len = match chan_recv_framed(peer_ws, MSG_WANT, &mut bufs.buf_b) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync serve-ws ");
            putdec(peer_ws);
            putstr(" ");
            putstr(branch);
            putstr(" -> ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (delta_len, objects) = match vfs.sync_build_delta(
        branch.as_bytes(),
        &bufs.buf_b[..want_len],
        &mut bufs.buf_a,
    ) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync serve-ws ");
            putdec(peer_ws);
            putstr(" ");
            putstr(branch);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = chan_send_framed(peer_ws, MSG_DELTA, &bufs.buf_a[..delta_len]) {
        putstr("lore sync serve-ws ");
        putdec(peer_ws);
        putstr(" ");
        putstr(branch);
        putstr(" -> ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }

    putstr("lore sync serve-ws ");
    putdec(peer_ws);
    putstr(" ");
    putstr(branch);
    putstr(" -> ok (adv=");
    putdec(adv_len);
    putstr("B, delta=");
    putdec(delta_len);
    putstr("B, objects=");
    putdec(objects as usize);
    putstr(")\n");
    0
}

fn lore_sync_pull_ws() -> u32 {
    let (Some(peer_ws), Some(target)) = (
        arg_str(2).and_then(parse_pid),
        arg_str(3).filter(|s| !s.is_empty()),
    ) else {
        putstr("lore: usage: lore sync pull-ws <peer-ws> <target-branch>\n");
        return 1;
    };
    if arg_str(4).is_some() {
        putstr("lore: usage: lore sync pull-ws <peer-ws> <target-branch>\n");
        return 1;
    }
    let self_ws = syscall::my_ws_id() as usize;
    if peer_ws >= 8 || peer_ws == self_ws {
        putstr("lore sync pull-ws ");
        putdec(peer_ws);
        putstr(" -> ");
        putstr(target);
        putstr(" InvalidArg\n");
        return 1;
    }

    let bufs = sync_buffers_mut();
    let mut vfs = Client::new();
    let adv_len = match chan_recv_framed(peer_ws, MSG_ADVERTISE, &mut bufs.buf_a) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync pull-ws ");
            putdec(peer_ws);
            putstr(" -> ");
            putstr(target);
            putstr(" ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (want_len, _) = match vfs.sync_build_want(&bufs.buf_a[..adv_len], &mut bufs.buf_b) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync pull-ws ");
            putdec(peer_ws);
            putstr(" -> ");
            putstr(target);
            putstr(" ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = chan_send_framed(peer_ws, MSG_WANT, &bufs.buf_b[..want_len]) {
        putstr("lore sync pull-ws ");
        putdec(peer_ws);
        putstr(" -> ");
        putstr(target);
        putstr(" ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let delta_len = match chan_recv_framed(peer_ws, MSG_DELTA, &mut bufs.buf_a) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync pull-ws ");
            putdec(peer_ws);
            putstr(" -> ");
            putstr(target);
            putstr(" ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (new_objs, dedup) = match vfs.sync_apply_raw_delta(target.as_bytes(), &bufs.buf_a[..delta_len])
    {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync pull-ws ");
            putdec(peer_ws);
            putstr(" -> ");
            putstr(target);
            putstr(" ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };

    putstr("lore sync pull-ws ");
    putdec(peer_ws);
    putstr(" -> ");
    putstr(target);
    putstr(" ok (new=");
    putdec(new_objs as usize);
    putstr(", dedup=");
    putdec(dedup as usize);
    putstr(", bytes=");
    putdec(delta_len);
    putstr(")\n");
    0
}

fn lore_sync() -> u32 {
    match arg_str(1) {
        Some("mark") => {
            let (Some(path), Some(class_str)) = (
                arg_str(2).filter(|s| !s.is_empty()),
                arg_str(3).filter(|s| !s.is_empty()),
            ) else {
                putstr("lore: usage: lore sync mark <path> <sync|local-only>\n");
                return 1;
            };
            let Some(local_only) = parse_sync_class(class_str) else {
                putstr("lore: usage: lore sync mark <path> <sync|local-only>\n");
                return 1;
            };
            match Client::new().set_sync_class(path.as_bytes(), local_only) {
                Ok(()) => {
                    putstr("lore sync mark ");
                    putstr(path);
                    putstr(" -> ");
                    putstr(class_str);
                    putstr(" ok\n");
                    0
                }
                Err(err) => {
                    putstr("lore sync mark ");
                    putstr(path);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("class") => {
            let Some(path) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore sync class <path>\n");
                return 1;
            };
            match Client::new().get_sync_class(path.as_bytes()) {
                Ok(local_only) => {
                    putstr("lore sync class ");
                    putstr(path);
                    putstr(" -> ");
                    putstr(if local_only { "local-only" } else { "sync" });
                    putstr("\n");
                    0
                }
                Err(err) => {
                    putstr("lore sync class ");
                    putstr(path);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("list") => {
            struct MarkerBuf(core::cell::UnsafeCell<[u8; 2048]>);
            unsafe impl Sync for MarkerBuf {}
            static BUF: MarkerBuf = MarkerBuf(core::cell::UnsafeCell::new([0; 2048]));
            // SAFETY: 独立单线程命令进程，独占访问局部 .bss 缓冲。
            let buf = unsafe { &mut *BUF.0.get() };
            match Client::new().list_sync_markers(buf) {
                Ok((len, count)) => {
                    if len > 0 {
                        sos_app::write(&buf[..len]);
                    }
                    putstr("lore sync list -> ");
                    putdec(count);
                    putstr(" markers\n");
                    0
                }
                Err(err) => {
                    putstr("lore sync list -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("export-delta") => {
            let (Some(src), Some(base), Some(dst)) = (
                arg_str(2).filter(|s| !s.is_empty()),
                arg_str(3).filter(|s| !s.is_empty()),
                arg_str(4).filter(|s| !s.is_empty()),
            ) else {
                putstr("lore: usage: lore sync export-delta <src-branch> <base-branch> <dst-path>\n");
                return 1;
            };
            let base_bytes = if base == "-" { b"" } else { base.as_bytes() };
            match Client::new().sync_export_delta(src.as_bytes(), base_bytes, dst.as_bytes()) {
                Ok((bytes, objects)) => {
                    putstr("lore sync export-delta ");
                    putstr(src);
                    putstr(" (base ");
                    putstr(base);
                    putstr(") -> ");
                    putstr(dst);
                    putstr(" ok (");
                    putdec(bytes as usize);
                    putstr(" bytes, objects=");
                    putdec(objects as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore sync export-delta ");
                    putstr(src);
                    putstr(" (base ");
                    putstr(base);
                    putstr(") -> ");
                    putstr(dst);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("import-delta") => {
            let (Some(src), Some(target)) = (
                arg_str(2).filter(|s| !s.is_empty()),
                arg_str(3).filter(|s| !s.is_empty()),
            ) else {
                putstr("lore: usage: lore sync import-delta <src-path> <target-branch>\n");
                return 1;
            };
            match Client::new().sync_import_delta(src.as_bytes(), target.as_bytes()) {
                Ok((new_objs, dedup)) => {
                    putstr("lore sync import-delta ");
                    putstr(src);
                    putstr(" -> ");
                    putstr(target);
                    putstr(" ok (new=");
                    putdec(new_objs as usize);
                    putstr(", dedup=");
                    putdec(dedup as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore sync import-delta ");
                    putstr(src);
                    putstr(" -> ");
                    putstr(target);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("serve-ws") => lore_sync_serve_ws(),
        Some("pull-ws") => lore_sync_pull_ws(),
        Some("serve-net") => lore_sync_serve_net(),
        Some("pull-net") => lore_sync_pull_net(),
        _ => {
            putstr("lore: usage: lore sync <mark <path> <sync|local-only>|class <path>|list|export-delta <src> <base> <dst>|import-delta <src> <target>|serve-ws <ws> [branch]|pull-ws <ws> <target>|serve-net [branch]|pull-net <target>>\n");
            1
        }
    }
}

fn net_ensure_virtio() -> Result<(), u32> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = NET_CMD_SWITCH;
    msg.payload[4..8].copy_from_slice(&CHANNEL_VIRTIO.to_le_bytes());
    if syscall::ipc_send(NET_PID, msg) != Error::Success {
        return Err(CHAN_ERR_WS_ERROR);
    }
    let rep = client::wait_reply(NET_PID, NET_CMD_SWITCH);
    if client::vu32(&rep, 4) != NET_ERR_SUCCESS {
        return Err(CHAN_ERR_WS_ERROR);
    }
    Ok(())
}

fn net_send_pkt(net_hpa: usize, frame: &[u8; NET_SYNC_FRAME_LEN]) -> Result<(), u32> {
    let tx_va = client::W_VA + NET_SYNC_TX_OFF as usize;
    for (i, &b) in frame.iter().enumerate() {
        unsafe { core::ptr::write_volatile((tx_va + i) as *mut u8, b) };
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = NET_CMD_SEND;
    msg.payload[4..12].copy_from_slice(&(net_hpa as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&NET_SYNC_TX_OFF.to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(NET_SYNC_FRAME_LEN as u32).to_le_bytes());
    if syscall::ipc_send(NET_PID, msg) != Error::Success {
        return Err(CHAN_ERR_WS_ERROR);
    }
    let rep = client::wait_reply(NET_PID, NET_CMD_SEND);
    if client::vu32(&rep, 4) != NET_ERR_SUCCESS {
        return Err(CHAN_ERR_WS_ERROR);
    }
    Ok(())
}

fn net_try_recv_raw(net_hpa: usize, out: &mut [u8; NET_RX_RAW_CAP]) -> Option<usize> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = NET_CMD_RECV;
    msg.payload[4..12].copy_from_slice(&(net_hpa as u64).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&NET_SYNC_RX_OFF.to_le_bytes());
    msg.payload[16..20].copy_from_slice(&(NET_RX_RAW_CAP as u32).to_le_bytes());
    if syscall::ipc_send(NET_PID, msg) != Error::Success {
        return None;
    }
    let rep = client::wait_reply(NET_PID, NET_CMD_RECV);
    if client::vu32(&rep, 4) != NET_ERR_SUCCESS {
        return None;
    }
    let len = (client::vu64(&rep, 8) as usize).min(NET_RX_RAW_CAP);
    if len == 0 {
        return None;
    }
    let rx_va = client::W_VA + NET_SYNC_RX_OFF as usize;
    for (i, slot) in out[..len].iter_mut().enumerate() {
        *slot = unsafe { core::ptr::read_volatile((rx_va + i) as *const u8) };
    }
    Some(len)
}

fn net_drain_rx(net_hpa: usize, rx_raw: &mut [u8; NET_RX_RAW_CAP]) {
    for _ in 0..32 {
        if net_try_recv_raw(net_hpa, rx_raw).is_none() {
            break;
        }
    }
}

fn net_send_ack(
    net_hpa: usize,
    my_role: u8,
    chan_msg_kind: u8,
    seq: u16,
    sid: u16,
) -> Result<(), u32> {
    let mut eth = [0u8; NET_SYNC_FRAME_LEN];
    encode_net_sync_frame(NET_SYNC_PKT_ACK, my_role, chan_msg_kind, seq, sid, &[], &mut eth)
        .ok_or(CHAN_ERR_FRAME)?;
    net_send_pkt(net_hpa, &eth)
}

fn net_wait_hello(net_hpa: usize, rx_raw: &mut [u8; NET_RX_RAW_CAP]) -> Result<u16, u32> {
    let deadline = syscall::time().saturating_add(NET_SYNC_TIMEOUT_TICKS);
    loop {
        while let Some(rlen) = net_try_recv_raw(net_hpa, rx_raw) {
            if let Some(pkt) = decode_net_sync_frame(&rx_raw[..rlen]) {
                if pkt.pkt_kind == NET_SYNC_PKT_HELLO && pkt.sender_role == NET_SYNC_ROLE_CLIENT {
                    return Ok(pkt.session_id);
                }
            }
        }
        if syscall::time() >= deadline {
            return Err(CHAN_ERR_TIMEOUT);
        }
        syscall::yield_wait(NET_SYNC_POLL_TICKS);
    }
}

fn net_send_framed(
    net_hpa: usize,
    sid: u16,
    my_role: u8,
    peer_role: u8,
    msg_kind: u8,
    payload: &[u8],
    rx_raw: &mut [u8; NET_RX_RAW_CAP],
) -> Result<usize, u32> {
    let total_frames = frame_count(payload.len()).map_err(|e| match e {
        FrameError::MessageTooLarge | FrameError::BufferTooSmall => CHAN_ERR_NO_SPACE,
        _ => CHAN_ERR_INVALID_ARG,
    })?;
    let deadline = syscall::time().saturating_add(NET_SYNC_TIMEOUT_TICKS);
    let mut cframe = [0u8; CHAN_FRAME_MAX];
    let mut eth = [0u8; NET_SYNC_FRAME_LEN];

    for seq in 0..total_frames {
        let flen = encode_frame(msg_kind, payload, seq, &mut cframe).map_err(|_| CHAN_ERR_FRAME)?;
        encode_net_sync_frame(
            NET_SYNC_PKT_DATA,
            my_role,
            msg_kind,
            seq,
            sid,
            &cframe[..flen],
            &mut eth,
        )
        .ok_or(CHAN_ERR_FRAME)?;

        loop {
            net_send_pkt(net_hpa, &eth)?;
            let rtx_dl = syscall::time()
                .saturating_add(NET_SYNC_RTX_TICKS)
                .min(deadline);
            let mut acked = false;
            loop {
                while let Some(rlen) = net_try_recv_raw(net_hpa, rx_raw) {
                    let Some(pkt) = decode_net_sync_frame(&rx_raw[..rlen]) else {
                        continue;
                    };
                    if pkt.sender_role != peer_role || pkt.session_id != sid {
                        continue;
                    }
                    if pkt.pkt_kind == NET_SYNC_PKT_ACK
                        && pkt.chan_msg_kind == msg_kind
                        && pkt.seq == seq
                    {
                        acked = true;
                        break;
                    }
                    if pkt.pkt_kind == NET_SYNC_PKT_DATA && pkt.chan_msg_kind != msg_kind {
                        let next_phase = (msg_kind == MSG_ADVERTISE
                            && pkt.chan_msg_kind == MSG_WANT)
                            || (msg_kind == MSG_WANT && pkt.chan_msg_kind == MSG_DELTA);
                        if next_phase && seq + 1 == total_frames {
                            acked = true;
                            break;
                        }
                        let _ = net_send_ack(net_hpa, my_role, pkt.chan_msg_kind, pkt.seq, sid);
                    }
                }
                if acked || syscall::time() >= rtx_dl {
                    break;
                }
                syscall::yield_wait(NET_SYNC_POLL_TICKS);
            }
            if acked {
                break;
            }
            if syscall::time() >= deadline {
                return Err(CHAN_ERR_TIMEOUT);
            }
        }
    }
    Ok(payload.len())
}

fn net_recv_framed(
    net_hpa: usize,
    sid: u16,
    my_role: u8,
    peer_role: u8,
    expected_kind: u8,
    send_hello: bool,
    out: &mut [u8],
    rx_raw: &mut [u8; NET_RX_RAW_CAP],
) -> Result<usize, u32> {
    let mut asm = FrameAssembler::new();
    let mut expected_seq = 0u16;
    let deadline = syscall::time().saturating_add(NET_SYNC_TIMEOUT_TICKS);
    let mut next_hello = 0u64;
    let mut hello_eth = [0u8; NET_SYNC_FRAME_LEN];
    if send_hello {
        encode_net_sync_frame(
            NET_SYNC_PKT_HELLO,
            NET_SYNC_ROLE_CLIENT,
            0,
            0,
            sid,
            &[],
            &mut hello_eth,
        )
        .ok_or(CHAN_ERR_FRAME)?;
    }

    loop {
        let now = syscall::time();
        if send_hello && expected_seq == 0 && now >= next_hello {
            net_send_pkt(net_hpa, &hello_eth)?;
            next_hello = now.saturating_add(NET_SYNC_RTX_TICKS);
        }
        while let Some(rlen) = net_try_recv_raw(net_hpa, rx_raw) {
            let Some(pkt) = decode_net_sync_frame(&rx_raw[..rlen]) else {
                continue;
            };
            if pkt.sender_role != peer_role || pkt.session_id != sid {
                continue;
            }
            if pkt.pkt_kind != NET_SYNC_PKT_DATA {
                continue;
            }
            if pkt.chan_msg_kind != expected_kind {
                let _ = net_send_ack(net_hpa, my_role, pkt.chan_msg_kind, pkt.seq, sid);
                continue;
            }
            if pkt.seq < expected_seq {
                let _ = net_send_ack(net_hpa, my_role, expected_kind, pkt.seq, sid);
                continue;
            }
            if pkt.seq > expected_seq {
                continue;
            }
            match asm.push(&pkt.subframe[..pkt.subframe_len as usize], out) {
                Ok(None) => {
                    net_send_ack(net_hpa, my_role, expected_kind, pkt.seq, sid)?;
                    expected_seq = expected_seq.saturating_add(1);
                }
                Ok(Some((kind, msg_len))) => {
                    if kind != expected_kind {
                        return Err(CHAN_ERR_UNEXPECTED_KIND);
                    }
                    net_send_ack(net_hpa, my_role, expected_kind, pkt.seq, sid)?;
                    let _ = net_send_ack(net_hpa, my_role, expected_kind, pkt.seq, sid);
                    return Ok(msg_len);
                }
                Err(FrameError::BufferTooSmall | FrameError::MessageTooLarge) => {
                    return Err(CHAN_ERR_NO_SPACE);
                }
                Err(_) => return Err(CHAN_ERR_FRAME),
            }
        }
        if syscall::time() >= deadline {
            return Err(CHAN_ERR_TIMEOUT);
        }
        syscall::yield_wait(NET_SYNC_POLL_TICKS);
    }
}

fn lore_sync_serve_net_inner(net_hpa: usize, branch: &str) -> u32 {
    if let Err(err) = net_ensure_virtio() {
        putstr("lore sync serve-net ");
        putstr(branch);
        putstr(" -> ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let bufs = sync_buffers_mut();
    let mut vfs = Client::new();
    let (adv_len, _) = match vfs.sync_build_adv(branch.as_bytes(), &mut bufs.buf_a) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync serve-net ");
            putstr(branch);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    net_drain_rx(net_hpa, &mut bufs.net_rx_raw);
    let sid = match net_wait_hello(net_hpa, &mut bufs.net_rx_raw) {
        Ok(id) => id,
        Err(err) => {
            putstr("lore sync serve-net ");
            putstr(branch);
            putstr(" -> ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = net_send_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_SERVER,
        NET_SYNC_ROLE_CLIENT,
        MSG_ADVERTISE,
        &bufs.buf_a[..adv_len],
        &mut bufs.net_rx_raw,
    ) {
        putstr("lore sync serve-net ");
        putstr(branch);
        putstr(" -> ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let want_len = match net_recv_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_SERVER,
        NET_SYNC_ROLE_CLIENT,
        MSG_WANT,
        false,
        &mut bufs.buf_b,
        &mut bufs.net_rx_raw,
    ) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync serve-net ");
            putstr(branch);
            putstr(" -> ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (delta_len, objects) = match vfs.sync_build_delta(
        branch.as_bytes(),
        &bufs.buf_b[..want_len],
        &mut bufs.buf_a,
    ) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync serve-net ");
            putstr(branch);
            putstr(" -> ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = net_send_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_SERVER,
        NET_SYNC_ROLE_CLIENT,
        MSG_DELTA,
        &bufs.buf_a[..delta_len],
        &mut bufs.net_rx_raw,
    ) {
        putstr("lore sync serve-net ");
        putstr(branch);
        putstr(" -> ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }

    putstr("lore sync serve-net ");
    putstr(branch);
    putstr(" -> ok (adv=");
    putdec(adv_len);
    putstr("B, delta=");
    putdec(delta_len);
    putstr("B, objects=");
    putdec(objects as usize);
    putstr(")\n");
    0
}

fn lore_sync_serve_net() -> u32 {
    let branch = arg_str(2).filter(|s| !s.is_empty()).unwrap_or("main");
    if arg_str(3).is_some() {
        putstr("lore: usage: lore sync serve-net [branch]\n");
        return 1;
    }
    let Some(net_hpa) = client::alloc_block(client::W_VA) else {
        putstr("lore sync serve-net ");
        putstr(branch);
        putstr(" -> NoSpace\n");
        return 1;
    };
    let rc = lore_sync_serve_net_inner(net_hpa, branch);
    client::free_block(net_hpa);
    rc
}

fn lore_sync_pull_net_inner(net_hpa: usize, target: &str) -> u32 {
    if let Err(err) = net_ensure_virtio() {
        putstr("lore sync pull-net -> ");
        putstr(target);
        putstr(" ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let bufs = sync_buffers_mut();
    net_drain_rx(net_hpa, &mut bufs.net_rx_raw);
    let t = syscall::time();
    let sid = (((t ^ (t >> 16)) as u16) & 0xFFFE) | 1;
    let mut vfs = Client::new();

    let adv_len = match net_recv_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_CLIENT,
        NET_SYNC_ROLE_SERVER,
        MSG_ADVERTISE,
        true,
        &mut bufs.buf_a,
        &mut bufs.net_rx_raw,
    ) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync pull-net -> ");
            putstr(target);
            putstr(" ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (want_len, _) = match vfs.sync_build_want(&bufs.buf_a[..adv_len], &mut bufs.buf_b) {
        Ok(res) => res,
        Err(err) => {
            putstr("lore sync pull-net -> ");
            putstr(target);
            putstr(" ");
            putstr(vfs_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    if let Err(err) = net_send_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_CLIENT,
        NET_SYNC_ROLE_SERVER,
        MSG_WANT,
        &bufs.buf_b[..want_len],
        &mut bufs.net_rx_raw,
    ) {
        putstr("lore sync pull-net -> ");
        putstr(target);
        putstr(" ");
        putstr(chan_err_name(err));
        putstr("\n");
        return 1;
    }
    let delta_len = match net_recv_framed(
        net_hpa,
        sid,
        NET_SYNC_ROLE_CLIENT,
        NET_SYNC_ROLE_SERVER,
        MSG_DELTA,
        false,
        &mut bufs.buf_a,
        &mut bufs.net_rx_raw,
    ) {
        Ok(n) => n,
        Err(err) => {
            putstr("lore sync pull-net -> ");
            putstr(target);
            putstr(" ");
            putstr(chan_err_name(err));
            putstr("\n");
            return 1;
        }
    };
    let (new_objs, dedup) =
        match vfs.sync_apply_raw_delta(target.as_bytes(), &bufs.buf_a[..delta_len]) {
            Ok(res) => res,
            Err(err) => {
                putstr("lore sync pull-net -> ");
                putstr(target);
                putstr(" ");
                putstr(vfs_err_name(err));
                putstr("\n");
                return 1;
            }
        };

    putstr("lore sync pull-net -> ");
    putstr(target);
    putstr(" ok (new=");
    putdec(new_objs as usize);
    putstr(", dedup=");
    putdec(dedup as usize);
    putstr(", bytes=");
    putdec(delta_len);
    putstr(")\n");
    0
}

fn lore_sync_pull_net() -> u32 {
    let Some(target) = arg_str(2).filter(|s| !s.is_empty()) else {
        putstr("lore: usage: lore sync pull-net <target-branch>\n");
        return 1;
    };
    if arg_str(3).is_some() {
        putstr("lore: usage: lore sync pull-net <target-branch>\n");
        return 1;
    }
    let Some(net_hpa) = client::alloc_block(client::W_VA) else {
        putstr("lore sync pull-net -> ");
        putstr(target);
        putstr(" NoSpace\n");
        return 1;
    };
    let rc = lore_sync_pull_net_inner(net_hpa, target);
    client::free_block(net_hpa);
    rc
}

fn lore_archive() -> u32 {
    match arg_str(1) {
        Some("export") => {
            let Some(dst) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore archive export <dst-path> [branch]\n");
                return 1;
            };
            let mut client = Client::new();
            let mut branch_buf = [0u8; 32];
            let (branch_arg, branch_display) = match arg_str(3).filter(|s| !s.is_empty()) {
                Some(b) => (b.as_bytes(), b),
                None => match client.overlay_status(&mut branch_buf) {
                    Ok((n, _, _)) => {
                        let s = core::str::from_utf8(&branch_buf[..n]).unwrap_or("main");
                        (&[][..], s)
                    }
                    Err(_) => (&[][..], "main"),
                },
            };
            match client.archive_export(branch_arg, dst.as_bytes()) {
                Ok((bytes, excluded)) => {
                    putstr("lore archive export ");
                    putstr(branch_display);
                    putstr(" -> ");
                    putstr(dst);
                    putstr(" ok (");
                    putdec(bytes as usize);
                    putstr(" bytes, excluded=");
                    putdec(excluded as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore archive export ");
                    putstr(branch_display);
                    putstr(" -> ");
                    putstr(dst);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("import") => {
            let (Some(src), Some(target)) = (
                arg_str(2).filter(|s| !s.is_empty()),
                arg_str(3).filter(|s| !s.is_empty()),
            ) else {
                putstr("lore: usage: lore archive import <src-path> <target-branch>\n");
                return 1;
            };
            match Client::new().archive_import(src.as_bytes(), target.as_bytes()) {
                Ok((new_objs, dedup)) => {
                    putstr("lore archive import ");
                    putstr(src);
                    putstr(" -> ");
                    putstr(target);
                    putstr(" ok (new=");
                    putdec(new_objs as usize);
                    putstr(", dedup=");
                    putdec(dedup as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore archive import ");
                    putstr(src);
                    putstr(" -> ");
                    putstr(target);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        _ => {
            putstr("lore: usage: lore archive <export <dst-path> [branch]|import <src-path> <target-branch>>\n");
            1
        }
    }
}

fn lore_shadow() -> u32 {
    match arg_str(1) {
        Some("list") => {
            struct ShadowBuf(core::cell::UnsafeCell<[u8; 2048]>);
            unsafe impl Sync for ShadowBuf {}
            static BUF: ShadowBuf = ShadowBuf(core::cell::UnsafeCell::new([0; 2048]));
            // SAFETY: 独立单线程命令进程，独占访问局部 .bss 缓冲。
            let buf = unsafe { &mut *BUF.0.get() };
            match Client::new().list_shadows(buf) {
                Ok((len, count)) => {
                    if len > 0 {
                        sos_app::write(&buf[..len]);
                    }
                    putstr("lore shadow list -> ");
                    putdec(count);
                    putstr(" shadows\n");
                    0
                }
                Err(err) => {
                    putstr("lore shadow list -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("mount") => {
            let (Some(src), Some(name)) = (
                arg_str(2).filter(|s| !s.is_empty()),
                arg_str(3).filter(|s| !s.is_empty()),
            ) else {
                putstr("lore: usage: lore shadow mount <src-path> <name>\n");
                return 1;
            };
            let mut target = [0u8; 40];
            let pref = b"shadow/";
            let nb = name.as_bytes();
            if pref.len() + nb.len() > target.len() {
                putstr("lore shadow mount -> ENAMETOOLONG\n");
                return 1;
            }
            target[..pref.len()].copy_from_slice(pref);
            target[pref.len()..pref.len() + nb.len()].copy_from_slice(nb);
            let full = &target[..pref.len() + nb.len()];
            match Client::new().sync_import_delta(src.as_bytes(), full) {
                Ok((new_objs, dedup)) => {
                    putstr("lore shadow mount ");
                    putstr(src);
                    putstr(" -> /shadow/");
                    putstr(name);
                    putstr(" ok (new=");
                    putdec(new_objs as usize);
                    putstr(", dedup=");
                    putdec(dedup as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore shadow mount ");
                    putstr(src);
                    putstr(" -> /shadow/");
                    putstr(name);
                    putstr(" ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        Some("drop") => {
            let Some(name) = arg_str(2).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore shadow drop <name>\n");
                return 1;
            };
            match Client::new().drop_shadow(name.as_bytes()) {
                Ok(()) => {
                    putstr("lore shadow drop ");
                    putstr(name);
                    putstr(" -> ok\n");
                    0
                }
                Err(err) => {
                    putstr("lore shadow drop ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        _ => {
            putstr("lore: usage: lore shadow <list|mount <src-path> <name>|drop <name>>\n");
            1
        }
    }
}

pub fn lore() -> u32 {
    let Some(op) = arg_str(0) else {
        putstr(LORE_HELP);
        return 0;
    };
    if is_help_flag(op) {
        putstr(LORE_HELP);
        return 0;
    }
    match op {
        "status" => {
            let mut vfs = Client::new();
            let mut branch_buf = [0u8; 32];
            match vfs.overlay_status(&mut branch_buf) {
                Ok((blen, dirty, base_prefix)) => {
                    let bname = core::str::from_utf8(&branch_buf[..blen]).unwrap_or("main");
                    putstr("lore status -> branch=");
                    putstr(bname);
                    putstr(" dirty=");
                    putdec(dirty as usize);
                    putstr(" base=");
                    puthex(base_prefix as usize);
                    putstr(" spaces={/bin:ro, /app:ro, /deps:ro, /data:rw, /safe:cap, /tmp:volatile, /mnt:ext, /trash:ro, /shadow:ro}\n");
                    if let Ok(v) = vfs.volume_usage() {
                        putstr("volume: ");
                        putdec((v.used_sectors / 2) as usize);
                        putstr("/");
                        putdec((v.arena_sectors / 2) as usize);
                        putstr(" KiB (total ");
                        putdec((v.total_sectors / 2) as usize);
                        putstr(" KiB, arena ");
                        putdec(v.active_arena as usize);
                        putstr(", live ");
                        putdec(v.live_objects as usize);
                        putstr(" objs)\n");
                    }
                    0
                }
                Err(err) => {
                    putstr("lore status -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        "gc" => match Client::new().gc_compact() {
            Ok(g) => {
                putstr("lore gc -> ok (reclaimed ");
                putdec(g.reclaimed_objects as usize);
                putstr(" objs / ");
                putdec(g.reclaimed_bytes as usize);
                putstr(" bytes, sectors ");
                putdec(g.sectors_before as usize);
                putstr(" -> ");
                putdec(g.sectors_after as usize);
                putstr(", arena ");
                putdec(g.active_arena as usize);
                putstr(")\n");
                0
            }
            Err(err) => {
                putstr("lore gc -> ");
                putstr(vfs_err_name(err));
                putstr("\n");
                1
            }
        },
        "branches" => lore_list_branches(false),
        "init" => lore_init(),
        "fork" => lore_fork(),
        "handoff" => lore_handoff(),
        "trash" => lore_trash(),
        "sync" => lore_sync(),
        "archive" => lore_archive(),
        "shadow" => lore_shadow(),
        "commit" => match Client::new().commit_overlay() {
            Ok((flushed, seq)) => {
                putstr("lore commit -> ok (flushed ");
                putdec(flushed as usize);
                putstr(" dirty entries, tip seq ");
                putdec(seq as usize);
                putstr(")\n");
                0
            }
            Err(err) => {
                putstr("lore commit -> ");
                putstr(vfs_err_name(err));
                putstr("\n");
                1
            }
        },
        "discard" => match Client::new().discard_overlay() {
            Ok(dropped) => {
                putstr("lore discard -> ok (dropped ");
                putdec(dropped as usize);
                putstr(" ephemeral entries)\n");
                0
            }
            Err(err) => {
                putstr("lore discard -> ");
                putstr(vfs_err_name(err));
                putstr("\n");
                1
            }
        },
        "merge" => {
            let Some(name) = arg_str(1).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore merge <branch>\n");
                return 1;
            };
            match Client::new().merge_branch(name.as_bytes()) {
                Ok((conflicts, dirty)) => {
                    putstr("lore merge ");
                    putstr(name);
                    putstr(" -> ok (conflicts=");
                    putdec(conflicts as usize);
                    putstr(", dirty=");
                    putdec(dirty as usize);
                    putstr(")\n");
                    0
                }
                Err(err) => {
                    putstr("lore merge ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        "checkout" => {
            let Some(name) = arg_str(1).filter(|s| !s.is_empty()) else {
                putstr("lore: usage: lore checkout <branch>\n");
                return 1;
            };
            match Client::new().rollback(name.as_bytes()) {
                Ok(()) => {
                    putstr("lore checkout ");
                    putstr(name);
                    putstr(" -> ok (branch switched)\n");
                    0
                }
                Err(err) => {
                    putstr("lore checkout ");
                    putstr(name);
                    putstr(" -> ");
                    putstr(vfs_err_name(err));
                    putstr("\n");
                    1
                }
            }
        }
        "log" => {
            let branch = arg_str(1).unwrap_or("main");
            lore_log(branch)
        }
        _ => {
            putstr(LORE_HELP);
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 5. ps
// ---------------------------------------------------------------------------

fn trim_ascii(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();
    while end > 0 && (bytes[end - 1] == b' ' || bytes[end - 1] == 0) {
        end -= 1;
    }
    &bytes[..end]
}

fn print_spec(spec: &OpcodeSpec) {
    for &b in trim_ascii(&spec.mnem) {
        syscall::putchar(b);
    }
    putstr("(");
    putstr(spec.arg_label());
    putstr("->");
    putstr(spec.ret_label());
    putstr(")[");
    putstr(spec.channel_label());
    putstr("][");
    putstr(spec.ipc_mode_label());
    putstr("]");
    let cm = spec.cap_mask as u32;
    if cm != 0 {
        putstr("[");
        if (cm & CAP_STORE_READ) != 0 {
            putstr("SR");
        }
        if (cm & CAP_IPC_USE) != 0 {
            putstr("IU");
        }
        if (cm & CAP_FS_READ) != 0 {
            putstr("FR");
        }
        if (cm & CAP_FS_WRITE) != 0 {
            putstr("FW");
        }
        if (cm & CAP_SAFE_ACCESS) != 0 {
            putstr("SA");
        }
        putstr("]");
    }
}

fn show_driver_contracts() {
    putstr("drivers:");
    for (idx, d) in DRIVER_CONTRACTS.iter().enumerate() {
        putstr(if idx == 0 { " " } else { ", " });
        putstr(d.name);
        putstr(" v");
        putdec(d.major as usize);
        putstr(".");
        putdec(d.minor as usize);
        putstr(" (mmio=");
        putdec(d.mmio_pages as usize);
        putstr("p");
        if d.ramdisk_blocks > 0 {
            putstr(" ramdisk=");
            putdec(d.ramdisk_blocks as usize);
            putstr("b");
        }
        if d.dma_blocks > 0 {
            putstr(" dma=");
            putdec(d.dma_blocks as usize);
            putstr("b");
        }
        putstr(")");
    }
    putstr("\n");
}

fn show_ipc_schemas() -> u32 {
    let (herr, reg_h) = syscall::handle_mint(IP_PID, HANDLE_RIGHT_SEND);
    if herr != Error::Success {
        putstr("ps ipc: handle_mint failed\n");
        return 1;
    }

    let mut svc_idx = 0u8;
    let mut total_services = 0u8;
    loop {
        let msg = client::send_msg_mut();
        *msg = Message::new();
        encode_query_req(&mut msg.payload, svc_idx, 0);
        if syscall::handle_send(reg_h, msg) != Error::Success {
            putstr("ps ipc: query send failed\n");
            let _ = syscall::handle_drop(reg_h);
            return 1;
        }
        let reply = client::wait_reply(IP_PID, CMD_QUERY_SCHEMA);
        let Some(first_page) = decode_query_reply(&reply.payload) else {
            break;
        };
        if svc_idx == 0 {
            total_services = first_page.total_services;
            putstr("ipc-reg schemas: ");
            putdec(total_services as usize);
            putstr(" services\n");
        }
        if svc_idx >= total_services || first_page.service_tag == 0 {
            break;
        }

        putstr("  ");
        let tag_bytes = first_page.service_tag.to_le_bytes();
        for &b in &tag_bytes {
            syscall::putchar(if b == 0 { b' ' } else { b });
        }
        putstr(" (pid ");
        putdec(first_page.owner_pid as usize);
        putstr(", v");
        putdec(first_page.version as usize);
        putstr("):");

        let mut printed = 0u8;
        for k in 0..first_page.returned_ops as usize {
            putstr(" ");
            print_spec(&first_page.ops[k]);
            printed += 1;
        }
        while printed < first_page.total_ops {
            let req = client::send_msg_mut();
            *req = Message::new();
            encode_query_req(&mut req.payload, svc_idx, printed);
            if syscall::handle_send(reg_h, req) != Error::Success {
                break;
            }
            let r2 = client::wait_reply(IP_PID, CMD_QUERY_SCHEMA);
            let Some(page) = decode_query_reply(&r2.payload) else {
                break;
            };
            if page.returned_ops == 0 {
                break;
            }
            for k in 0..page.returned_ops as usize {
                putstr(" ");
                print_spec(&page.ops[k]);
                printed += 1;
            }
        }
        putstr("\n");
        svc_idx += 1;
    }

    let _ = syscall::handle_drop(reg_h);
    show_driver_contracts();
    0
}

fn pid_display_name(pid: usize) -> &'static str {
    match pid {
        1 => "service-pm",
        2 => "service-mm",
        3 => "service-ipc-reg",
        4 => "service-store",
        5 => "service-blk",
        6 => "service-vfs",
        7 => "service-assembler",
        8 => "service-net",
        9 => "shell",
        10 => "ps",
        _ => "app",
    }
}

fn query_proc_stats(pid: usize) -> Result<ProcStats, Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PROC_STATS;
    msg.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let reply = client::wait_reply(PM_PID, CMD_PROC_STATS);
    decode_proc_stats_reply(&reply.payload)
}

fn print_proc_stats_row(pid: usize, s: &ProcStats) {
    putstr("pid ");
    putdec(pid);
    putstr(" ");
    putstr(pid_display_name(pid));
    putstr(" sys=");
    putdec(s.syscalls as usize);
    putstr(" ipc=");
    putdec(s.ipc_sent as usize);
    putstr("/");
    putdec(s.ipc_recv as usize);
    putstr("(");
    putdec(s.ipc_bytes as usize);
    putstr("B) pf=");
    putdec(s.page_faults as usize);
    putstr(" stk=");
    putdec(s.stack_grows as usize);
    putstr(" pages=");
    putdec(s.mapped_pages as usize);
    putstr(" cap=");
    putdec(s.cap_checks as usize);
    putstr("/");
    putdec(s.cap_denials as usize);
    putstr(" wt=");
    putdec(s.weight as usize);
    putstr("\n");
}

fn show_proc_stats() -> u32 {
    if let Some(pid_arg) = arg_str(1) {
        let Some(pid) = parse_pid(pid_arg).filter(|&p| p > 0 && p < shared::MAX_PROCS) else {
            putstr("ps stats ");
            putstr(pid_arg);
            putstr(" -> InvalidArg\n");
            return 1;
        };
        match query_proc_stats(pid) {
            Ok(s) => {
                print_proc_stats_row(pid, &s);
                putstr("ps stats -> ok\n");
                0
            }
            Err(err) => {
                putstr("ps stats ");
                putdec(pid);
                putstr(" -> ");
                putstr(pm_err_name(err));
                putstr("\n");
                1
            }
        }
    } else {
        let mut count = 0usize;
        for pid in 1..shared::MAX_PROCS {
            if let Ok(s) = query_proc_stats(pid) {
                print_proc_stats_row(pid, &s);
                count += 1;
            }
        }
        putstr("ps stats -> ok (");
        putdec(count);
        putstr(" procs)\n");
        0
    }
}

fn query_proc_maps(pid: usize) -> Result<ProcMapInfo, Error> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PROC_MAPS;
    msg.payload[4..8].copy_from_slice(&(pid as u32).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return Err(serr);
    }
    let reply = client::wait_reply(PM_PID, CMD_PROC_MAPS);
    decode_proc_maps_reply(&reply.payload)
}

fn map_tag_name(pid: usize, tag: u32) -> &'static str {
    match pid {
        1 => "service-pm",
        2 => "service-mm",
        3 => "service-ipc-reg",
        4 => "service-store",
        5 => "service-blk",
        6 => "service-vfs",
        7 => "service-assembler",
        8 => "service-net",
        _ => {
            for app in BIN_APPS {
                if app.tag == tag {
                    return app.name;
                }
            }
            if tag == 0x7761_736D {
                "service-exec"
            } else {
                "app"
            }
        }
    }
}

fn print_proc_maps_row(pid: usize, m: &ProcMapInfo) {
    out_pad_u64_unit(pid as u64, "", 5);
    out_pad_str(map_tag_name(pid, m.tag), 19);
    if m.is_pie && m.pie_base != 0 {
        let mut hb = [0u8; 10];
        hb[0] = b'0';
        hb[1] = b'x';
        for i in 0..8 {
            let nib = ((m.pie_base >> ((7 - i) * 4)) & 0xF) as u8;
            hb[2 + i] = if nib < 10 { b'0' + nib } else { b'a' + nib - 10 };
        }
        out_bytes(&hb);
        out_str("  ");
    } else {
        out_pad_str("0x40000000", 12);
    }
    out_str("0x402f0000..0x40300000  ");
    out_u64(m.mapped_pages as u64);
    out_str("+");
    out_u64(m.reserved_pages as u64);
    out_str("p");
    let used_cols = digits_u64(m.mapped_pages as u64) + 1 + digits_u64(m.reserved_pages as u64) + 1;
    if used_cols < 9 {
        for _ in used_cols..9 {
            out_str(" ");
        }
    } else {
        out_str(" ");
    }
    out_str(EntropyQuality::from_code(m.entropy).label());
    out_str("\n");
}

fn digits_u64(mut v: u64) -> usize {
    let mut d = 1usize;
    while v >= 10 {
        v /= 10;
        d += 1;
    }
    d
}

fn show_proc_maps() -> u32 {
    if let Some(pid_arg) = arg_str(1) {
        let Some(pid) = parse_pid(pid_arg).filter(|&p| p > 0 && p < shared::MAX_PROCS) else {
            putstr("ps maps ");
            putstr(pid_arg);
            putstr(" -> InvalidArg\n");
            return 1;
        };
        match query_proc_maps(pid) {
            Ok(m) => {
                out_str("PID  NAME               PIE_BASE    STACK_VA                MAP+RSV  ENTROPY\n");
                print_proc_maps_row(pid, &m);
                out_str("ps maps -> ok\n");
                0
            }
            Err(err) => {
                putstr("ps maps ");
                putdec(pid);
                putstr(" -> ");
                putstr(pm_err_name(err));
                putstr("\n");
                1
            }
        }
    } else {
        out_str("PID  NAME               PIE_BASE    STACK_VA                MAP+RSV  ENTROPY\n");
        let mut count = 0usize;
        let mut runtime_entropy = EntropyQuality::DegradedNoEntropy;
        for pid in 1..shared::MAX_PROCS {
            if let Ok(m) = query_proc_maps(pid) {
                if pid > 2 && m.entropy != 0 {
                    runtime_entropy = EntropyQuality::from_code(m.entropy);
                }
                print_proc_maps_row(pid, &m);
                count += 1;
            }
        }
        out_str("ps maps -> ok (");
        out_u64(count as u64);
        out_str(" procs, arena=0x44000000..0x4fe00000, entropy=");
        out_str(runtime_entropy.label());
        out_str(")\n");
        0
    }
}

pub fn ps() -> u32 {
    if let Some(sub) = arg_str(0) {
        if is_help_flag(sub) {
            putstr(PS_HELP);
            return 0;
        }
        if matches!(sub, "ipc" | "-i") {
            return show_ipc_schemas();
        }
        if matches!(sub, "stats" | "-s") {
            return show_proc_stats();
        }
        if matches!(sub, "maps" | "-m") {
            return show_proc_maps();
        }
        putstr(PS_HELP);
        return 1;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("ps: pm send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_PS);
    let err = client::vu32(&reply, 4);
    let count = client::vu64(&reply, 8) as usize;
    if err != 0 {
        putstr("ps: pm error ");
        putdec(err as usize);
        putstr("\n");
        return 1;
    }
    putstr("ps -> ");
    putdec(count);
    putstr(" entries (list printed by service-pm)\n");
    0
}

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

fn pm_err_name(err: Error) -> &'static str {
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

    // 1. Raw CMD_SYSTEM_REQUEST without ticket (token_id = 0) -> CapDenied.
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, 0, cur_ttl as u64, 0) != Err(Error::CapDenied) {
        putstr("caps system probe -> failed check 1 (zero token not CapDenied)\n");
        return 1;
    }

    // 2. Forged token_id -> CapDenied.
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, 0xDEAD_BEEF, cur_ttl as u64, 0)
        != Err(Error::CapDenied)
    {
        putstr("caps system probe -> failed check 2 (forged token not CapDenied)\n");
        return 1;
    }

    // 3. Valid ticket submitted with mismatched op -> CapDenied.
    let Ok((tok3, _)) = pm_system_ticket(SYS_OP_SET_MAX_SAFE_TTL) else {
        putstr("caps system probe -> failed check 3 (ticket mint failed)\n");
        return 1;
    };
    if pm_system_request(SYS_OP_SET_USER_CAPS, tok3, BASE_CAP_MASK as u64, 0)
        != Err(Error::CapDenied)
    {
        putstr("caps system probe -> failed check 3 (wrong op not CapDenied)\n");
        return 1;
    }

    // 4. Valid single-use ticket succeeds once, then replay -> CapDenied.
    let Ok((tok4, _)) = pm_system_ticket(SYS_OP_SET_MAX_SAFE_TTL) else {
        putstr("caps system probe -> failed check 4 (ticket mint failed)\n");
        return 1;
    };
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, tok4, cur_ttl as u64, 0).is_err() {
        putstr("caps system probe -> failed check 4 (valid ticket rejected)\n");
        return 1;
    }
    if pm_system_request(SYS_OP_SET_MAX_SAFE_TTL, tok4, cur_ttl as u64, 0) != Err(Error::CapDenied)
    {
        putstr("caps system probe -> failed check 4 (replayed ticket not CapDenied)\n");
        return 1;
    }

    // 5. Valid ticket attempting to add CAP_SAFE_ACCESS into permanent user_caps -> InvalidArg.
    let Ok((tok5, _)) = pm_system_ticket(SYS_OP_SET_USER_CAPS) else {
        putstr("caps system probe -> failed check 5 (ticket mint failed)\n");
        return 1;
    };
    if pm_system_request(SYS_OP_SET_USER_CAPS, tok5, ALL_USER_CAP_MASK as u64, 0)
        != Err(Error::InvalidArg)
    {
        putstr("caps system probe -> failed check 5 (permanent safe_access not InvalidArg)\n");
        return 1;
    }

    // 6. Raw CMD_CAP_GRANT with CAP_TARGET_USER or system PID MUST NOT bypass SYS_OP_SET_USER_CAPS -> CapDenied.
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
            putstr("caps system probe -> failed check 6 (grant send failed)\n");
            return 1;
        }
        let reply = client::wait_reply(PM_PID, CMD_CAP_GRANT);
        if syscall::err_of(client::vu32(&reply, 4) as usize) != Error::CapDenied {
            putstr("caps system probe -> failed check 6 (privileged grant target not CapDenied)\n");
            return 1;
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
// 7. ws
// ---------------------------------------------------------------------------

fn ws_id_arg(i: usize) -> Option<usize> {
    parse_pid(arg_str(i)?)
}

fn resolve_ws_ref(arg: &[u8]) -> Option<usize> {
    if let Ok(s) = core::str::from_utf8(arg) {
        if let Some(id) = parse_pid(s) {
            return Some(id);
        }
    }
    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = (ldata >> 8) & 0xff;
        let mut buf = [0u8; 16];
        for id in 0..8usize {
            if bitmap & (1 << id) == 0 {
                continue;
            }
            let n = syscall::ws_get_name(id, &mut buf);
            if n > 0 && &buf[..n] == arg {
                return Some(id);
            }
        }
    }
    if arg.len() == 3 && arg[0] == b'w' && arg[1] == b's' && (b'0'..=b'7').contains(&arg[2]) {
        return Some((arg[2] - b'0') as usize);
    }
    None
}

fn ws_ref_arg(i: usize) -> Result<usize, Option<&'static str>> {
    let Some(s) = arg_str(i) else {
        return Err(None);
    };
    resolve_ws_ref(s.as_bytes()).ok_or(Some(s))
}

fn ws_display_name(id: usize, buf: &mut [u8; 16]) -> &str {
    let n = syscall::ws_get_name(id, buf);
    if n > 0 && core::str::from_utf8(&buf[..n]).is_ok() {
        return core::str::from_utf8(&buf[..n]).unwrap_or("ws0");
    }
    buf[0] = b'w';
    buf[1] = b's';
    buf[2] = b'0' + (id.min(7) as u8);
    core::str::from_utf8(&buf[..3]).unwrap_or("ws0")
}

fn pm_ws_set_name(id: usize, name: &[u8]) -> Error {
    if name.len() > 16 {
        return Error::InvalidArg;
    }
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_WS_OP;
    msg.payload[4..8].copy_from_slice(&WS_OP_SET_NAME.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(id as u32).to_le_bytes());
    msg.payload[12..12 + name.len()].copy_from_slice(name);
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return serr;
    }
    let reply = client::wait_reply(PM_PID, CMD_WS_OP);
    syscall::err_of(client::vu32(&reply, 4) as usize)
}

fn ws_unknown_err(name: &str) -> u32 {
    putstr("ws: unknown workspace '");
    putstr(name);
    putstr("'\n");
    1
}

struct WsStatusInfo {
    state: u32,
    daemon: bool,
    interactive: bool,
    foreground: bool,
    region: usize,
}

fn ws_status_raw(id: usize) -> Result<WsStatusInfo, Error> {
    let (err, data) = syscall::workspace(WS_OP_STATUS as usize, id, 0);
    if err != Error::Success {
        return Err(err);
    }
    Ok(WsStatusInfo {
        state: (data & 0x0f) as u32,
        daemon: (data & WS_STATUS_FLAG_DAEMON) != 0,
        interactive: (data & WS_STATUS_FLAG_INTERACTIVE) != 0,
        foreground: (data & WS_STATUS_FLAG_FOREGROUND) != 0,
        region: data >> 8,
    })
}

fn ws_err_name(err: Error) -> &'static str {
    match err {
        Error::InvalidArg => "InvalidArg",
        Error::NotFound => "NotFound",
        Error::CapDenied => "CapDenied",
        Error::NoSpace => "NoSpace",
        Error::Io => "Io",
        Error::QueueFull => "QueueFull",
        Error::NoData => "NoData",
        _ => "Error",
    }
}

fn pm_ws_op(op: u32, arg1: usize, arg2: usize) -> (Error, usize) {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_WS_OP;
    msg.payload[4..8].copy_from_slice(&op.to_le_bytes());
    msg.payload[8..16].copy_from_slice(&(arg1 as u64).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&(arg2 as u64).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        return (serr, 0);
    }
    let reply = client::wait_reply(PM_PID, CMD_WS_OP);
    let rerr = syscall::err_of(client::vu32(&reply, 4) as usize);
    let data = client::vu64(&reply, 8) as usize;
    (rerr, data)
}

fn ws_usage() {
    putstr(WS_HELP);
}

fn put_pad(s: &str, width: usize) {
    putstr(s);
    if s.len() < width {
        for _ in s.len()..width {
            syscall::putchar(b' ');
        }
    } else {
        syscall::putchar(b' ');
    }
}

fn put_mem_col(mib: usize) {
    if mib < 10 {
        syscall::putchar(b' ');
    }
    putdec(mib);
    putstr(" MiB  ");
}

fn put_dec_pad(v: usize, width: usize) {
    let mut digits = 1usize;
    let mut n = v;
    while n >= 10 {
        n /= 10;
        digits += 1;
    }
    putdec(v);
    if digits < width {
        for _ in digits..width {
            syscall::putchar(b' ');
        }
    } else {
        syscall::putchar(b' ');
    }
}

fn put_hart_col(hart: Option<usize>) {
    match hart {
        Some(h) => {
            syscall::putchar(b'h');
            put_dec_pad(h, 4);
        }
        None => putstr("-    "),
    }
}

fn ws_sched_info(id: usize) -> Option<(usize, usize, Option<usize>, usize, usize)> {
    let (e0, f0) = syscall::workspace(WS_OP_SCHED_INFO as usize, id, 0);
    if e0 != Error::Success {
        return None;
    }
    let base_w = f0 & 0xffff;
    let eff_w = (f0 >> 16) & 0xffff;
    let raw_hart = (f0 >> 32) & 0xff;
    let last_hart = (raw_hart < 0xff).then_some(raw_hart);
    let (e1, migs) = syscall::workspace(WS_OP_SCHED_INFO as usize, id, 1);
    let (e2, nvcsw) = syscall::workspace(WS_OP_SCHED_INFO as usize, id, 2);
    Some((
        base_w,
        eff_w,
        last_hart,
        if e1 == Error::Success { migs } else { 0 },
        if e2 == Error::Success { nvcsw } else { 0 },
    ))
}

fn ws_print_guest_line(id: usize, st: &WsStatusInfo) {
    putstr("ws: id ");
    putdec(id);
    putstr(": state ");
    match ws_state_name(st.state) {
        Some(n) => putstr(n),
        None => putdec(st.state as usize),
    }
    if st.daemon {
        putstr(" [daemon]");
    }
    putstr(", region ");
    puthex32(st.region);
    putstr(" (");
    putstr(if st.interactive { "interactive" } else { "compute" });
    if st.foreground {
        putstr(", foreground");
    }
    putstr(")\n");

    let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
    let slices = if merr == Error::Success {
        (m2 >> 32) & 0xFFFF
    } else {
        0
    };
    let (base_w, eff_w, last_hart, migs, nvcsw) = ws_sched_info(id).unwrap_or((
        if st.interactive { 100 } else { 50 },
        if st.foreground {
            400
        } else if st.interactive {
            100
        } else {
            50
        },
        None,
        0,
        0,
    ));
    putstr("  sched: wt=");
    putdec(eff_w);
    putstr(" (base ");
    putdec(base_w);
    putstr("), hart=");
    match last_hart {
        Some(h) => putdec(h),
        None => putstr("-"),
    }
    putstr(", mig=");
    putdec(migs);
    putstr(", slices=");
    putdec(slices);
    putstr(", nvcsw=");
    putdec(nvcsw);
    putstr("\n");
}

fn ws_list() {
    let (err, data) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if err != Error::Success {
        putstr("ws: list failed err ");
        putdec(err as usize);
        putstr("\n");
        return;
    }
    let bitmap = (data >> 8) & 0xff;
    let mut fg_id = 0usize;
    for id in 0..8usize {
        if bitmap & (1 << id) != 0 {
            if let Ok(st) = ws_status_raw(id) {
                if st.foreground {
                    fg_id = id;
                    break;
                }
            }
        }
    }
    putstr("Workspaces (foreground: ws ");
    putdec(fg_id);
    putstr("):\n");
    putstr("  ID NAME      TYPE        STATE       WT    HART MIG  MEM     SLICES\n");
    for id in 0..8usize {
        if bitmap & (1 << id) == 0 {
            if id == 1 {
                putstr("  1  ws1       interactive Standby     100   -    0    32 MiB  0\n");
            }
            continue;
        }
        let Ok(st) = ws_status_raw(id) else {
            continue;
        };
        let (merr, m2) = syscall::workspace(WS_OP_CHAN_METRICS as usize, id, 2);
        let slices = if merr == Error::Success {
            (m2 >> 32) & 0xFFFF
        } else {
            0
        };
        let (_, eff_w, last_hart, migs, _) = ws_sched_info(id).unwrap_or((
            if st.interactive { 100 } else { 50 },
            if st.foreground {
                400
            } else if st.interactive {
                100
            } else {
                50
            },
            None,
            0,
            0,
        ));
        let (qerr, qbytes) = pm_ws_op(WS_OP_QUOTA, id, 0);
        let mib = if qerr == Error::Success {
            qbytes >> 20
        } else if st.interactive {
            32
        } else {
            2
        };
        let state_label = if st.foreground {
            if st.daemon { "Fg [daemon]" } else { "Foreground" }
        } else {
            match st.state {
                WS_STATE_RUNNING if st.daemon => "Daemon",
                WS_STATE_RUNNING => "Running",
                WS_STATE_FROZEN => "Frozen",
                WS_STATE_DEAD => "Dead",
                WS_STATE_DONE => "Done",
                _ => "Unknown",
            }
        };
        let mut name_buf = [0u8; 16];
        let name = ws_display_name(id, &mut name_buf);
        putstr("  ");
        putdec(id);
        putstr("  ");
        put_pad(name, 10);
        put_pad(if st.interactive { "interactive" } else { "compute" }, 12);
        put_pad(state_label, 12);
        put_dec_pad(eff_w, 6);
        put_hart_col(last_hart);
        put_dec_pad(migs, 5);
        put_mem_col(mib);
        putdec(slices);
        putstr("\n");
    }
}

fn ws_create() -> u32 {
    if let Some(a1) = arg_str(1) {
        if is_help_flag(a1) {
            ws_usage();
            return 0;
        }
    }
    let Some((mode, name_opt)) = parse_ws_create_args(arg_str(1), arg_str(2), arg_str(3)) else {
        putstr("ws: usage: ws create [--compute] [name]\n");
        return 1;
    };
    if let Some(name) = name_opt {
        if let Some(existing) = resolve_ws_ref(name.as_bytes()) {
            let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
            let occupied = lerr == Error::Success && (((ldata >> 8) & 0xff) & (1 << existing)) != 0;
            if occupied {
                putstr("ws: create -> InvalidArg (name already in use)\n");
                return 1;
            }
        }
    }
    let (err, id) = pm_ws_op(WS_OP_CREATE, mode, 0);
    if err != Error::Success {
        putstr("ws: create -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    if let Some(name) = name_opt {
        let nerr = pm_ws_set_name(id, name.as_bytes());
        if nerr != Error::Success {
            let _ = pm_ws_op(WS_OP_DESTROY, id, 0);
            putstr("ws: create -> ");
            putstr(ws_err_name(nerr));
            putstr("\n");
            return 1;
        }
    }
    if mode == WS_CREATE_INTERACTIVE {
        putstr("ws: created interactive workspace id ");
        putdec(id);
        if let Some(name) = name_opt {
            putstr(" (");
            putstr(name);
            putstr(", 32 MiB, smp) — run 'ws switch ");
            putstr(name);
            putstr("' to enter\n");
        } else {
            putstr(" (32 MiB, smp) — run 'ws switch ");
            putdec(id);
            putstr("' to enter\n");
        }
        return 0;
    }
    match ws_status_raw(id) {
        Ok(st) => {
            putstr("ws: created compute worker id ");
            putdec(id);
            if let Some(name) = name_opt {
                putstr(" (");
                putstr(name);
                putstr(")");
            }
            putstr(", region ");
            puthex32(st.region);
            putstr(" (");
            match ws_state_name(st.state) {
                Some(n) => putstr(n),
                None => putdec(st.state as usize),
            }
            putstr(", smp)\n");
        }
        Err(serr) => {
            putstr("ws: created compute worker id ");
            putdec(id);
            putstr(" (status err ");
            putdec(serr as usize);
            putstr(")\n");
        }
    }
    0
}

fn ws_rename_cmd() -> u32 {
    let id = match ws_ref_arg(1) {
        Ok(id) => id,
        Err(Some(bad)) => return ws_unknown_err(bad),
        Err(None) => {
            putstr("ws: usage: ws rename <id|name> <new-name>\n");
            return 1;
        }
    };
    let (Some(new_name), None) = (arg_str(2), arg_str(3)) else {
        putstr("ws: usage: ws rename <id|name> <new-name>\n");
        return 1;
    };
    let err = pm_ws_set_name(id, new_name.as_bytes());
    if err != Error::Success {
        putstr("ws: rename ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    if new_name.is_empty() {
        putstr("ws: cleared name for workspace ");
        putdec(id);
        putstr("\n");
    } else {
        putstr("ws: renamed workspace ");
        putdec(id);
        putstr(" -> ");
        putstr(new_name);
        putstr("\n");
    }
    0
}

fn ws_attention_cmd(id: usize, wstr: &str) -> u32 {
    let Some(weight) = parse_ws_attention(wstr) else {
        putstr("ws: attention -> InvalidArg (use high|normal|low or 1..10000)\n");
        return 1;
    };
    let (err, _) = pm_ws_op(WS_OP_SET_WEIGHT, id, weight);
    if err != Error::Success {
        putstr("ws: attention id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    let eff = ws_sched_info(id).map(|(_, e, _, _, _)| e).unwrap_or(weight);
    putstr("ws: attention id ");
    putdec(id);
    putstr(" -> ok (base=");
    putdec(weight);
    putstr(", eff=");
    putdec(eff);
    putstr(")\n");
    0
}

fn ws_status_cmd(id: usize) -> u32 {
    match ws_status_raw(id) {
        Ok(st) => {
            ws_print_guest_line(id, &st);
            0
        }
        Err(Error::InvalidArg) if id == 1 => {
            putstr("ws: id 1: state Standby, region 0x87000000 (interactive, 32 MiB)\n");
            putstr("  sched: wt=100 (base 100), hart=-, mig=0, slices=0, nvcsw=0\n");
            0
        }
        Err(err) => {
            putstr("ws: status id ");
            putdec(id);
            putstr(" -> ");
            putstr(ws_err_name(err));
            putstr("\n");
            1
        }
    }
}

fn ws_destroy_cmd(id: usize) -> u32 {
    let (err, _) = pm_ws_op(WS_OP_DESTROY, id, 0);
    if err != Error::Success {
        putstr("ws: destroy id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("ws: destroyed id ");
    putdec(id);
    putstr("\n");
    0
}

fn ws_restart_cmd(id: usize) -> u32 {
    let (err, new_id) = pm_ws_op(WS_OP_RESTART, id, 0);
    if err != Error::Success {
        putstr("ws: restart id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("ws: restarted id ");
    putdec(new_id);
    match ws_status_raw(new_id) {
        Ok(st) => {
            putstr(", region ");
            puthex32(st.region);
            putstr(" (");
            match ws_state_name(st.state) {
                Some(n) => putstr(n),
                None => putdec(st.state as usize),
            }
            putstr(")\n");
        }
        Err(_) => putstr("\n"),
    }
    0
}

fn ws_switch_cmd(id: usize) -> u32 {
    match ws_status_raw(id) {
        Ok(st) => {
            if !st.interactive {
                putstr("ws: cannot switch to id ");
                putdec(id);
                putstr(" (compute worker; only interactive workspaces support shell switching)\n");
                return 1;
            }
            if st.foreground {
                putstr("ws: already in workspace ");
                putdec(id);
                putstr("\n");
                return 0;
            }
            if st.state != WS_STATE_RUNNING && st.state != WS_STATE_FROZEN {
                putstr("ws: cannot switch to id ");
                putdec(id);
                putstr(" (workspace is not live)\n");
                return 1;
            }
        }
        Err(_) if id != 1 => {
            putstr("ws: cannot switch to id ");
            putdec(id);
            putstr(" (workspace does not exist; run 'ws list' to inspect)\n");
            return 1;
        }
        Err(_) => {}
    }
    putstr("ws: switching to workspace ");
    putdec(id);
    putstr("...\n");
    let (err, _) = pm_ws_op(WS_OP_SWITCH, id, 0);
    if err != Error::Success {
        putstr("ws: switch id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    0
}

fn ws_freeze_cmd(id: usize) -> u32 {
    let (err, _) = pm_ws_op(WS_OP_FREEZE, id, 0);
    putstr("ws freeze ");
    putdec(id);
    if err == Error::Success {
        putstr(" -> ok\n");
        0
    } else {
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        1
    }
}

fn ws_thaw_cmd(id: usize) -> u32 {
    let (err, _) = pm_ws_op(WS_OP_THAW, id, 0);
    putstr("ws thaw ");
    putdec(id);
    if err == Error::Success {
        putstr(" -> ok\n");
        0
    } else {
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        1
    }
}

fn ws_daemon_cmd(id: usize, mode: &str) -> u32 {
    let on = match mode {
        "on" => 1usize,
        "off" => 0usize,
        _ => {
            putstr("ws: usage: ws daemon <id> <on|off>\n");
            return 1;
        }
    };
    let (err, _) = pm_ws_op(WS_OP_DAEMON, id, on);
    putstr("ws daemon ");
    putdec(id);
    putstr(" ");
    putstr(mode);
    if err == Error::Success {
        putstr(" -> ok\n");
        0
    } else {
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        1
    }
}

fn ws_logs_cmd(id: usize, clear: bool) -> u32 {
    let (err, n) = pm_ws_op(WS_OP_VCON_DUMP, id, usize::from(clear));
    if err != Error::Success {
        putstr("ws: logs id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    if n == 0 {
        putstr("ws: id ");
        putdec(id);
        putstr(" has no buffered output\n");
    } else {
        putstr("ws: logs id ");
        putdec(id);
        putstr(" -> ");
        putdec(n);
        putstr(" bytes");
        if clear {
            putstr(" (cleared)");
        }
        putstr("\n");
    }
    0
}

fn ws_grow_cmd(id: usize, units: usize) {
    let (err, new_size) = pm_ws_op(WS_OP_GROW, id, units);
    if err != Error::Success {
        putstr("ws: grow id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return;
    }
    putstr("ws: grew id ");
    putdec(id);
    putstr(", size ");
    putdec(new_size >> 20);
    putstr(" MiB\n");
}

fn ws_shrink_cmd(id: usize, units: usize) {
    let (err, new_size) = pm_ws_op(WS_OP_SHRINK, id, units);
    if err != Error::Success {
        putstr("ws: shrink id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return;
    }
    putstr("ws: shrunk id ");
    putdec(id);
    putstr(", size ");
    putdec(new_size >> 20);
    putstr(" MiB\n");
}

fn ws_quota_cmd(id: usize) {
    let (err, size) = pm_ws_op(WS_OP_QUOTA, id, 0);
    if err != Error::Success {
        putstr("ws: quota id ");
        putdec(id);
        putstr(" -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return;
    }
    putstr("ws: id ");
    putdec(id);
    putstr(", size ");
    putdec(size >> 20);
    putstr(" MiB\n");
}

fn ws_send_cmd(dst_ws: usize) -> u32 {
    let mut msg_buf = [0u8; WS_FRAME_MAX];
    let mut total = 0usize;
    for (idx, tok) in (2..).map_while(sos_app::arg).enumerate() {
        if total >= msg_buf.len() {
            break;
        }
        if idx > 0 {
            msg_buf[total] = b' ';
            total += 1;
            if total >= msg_buf.len() {
                break;
            }
        }
        let copy_n = tok.len().min(msg_buf.len() - total);
        msg_buf[total..total + copy_n].copy_from_slice(&tok[..copy_n]);
        total += copy_n;
    }
    if total == 0 {
        ws_usage();
        return 1;
    }
    let result = u8::try_from(dst_ws)
        .map_err(|_| Error::InvalidArg)
        .and_then(|id| syscall::ws_send(id, &msg_buf[..total]));
    if let Err(err) = result {
        putstr("ws: send -> ");
        putstr(ws_err_name(err));
        putstr("\n");
        return 1;
    }
    putstr("ws: sent ");
    putdec(total);
    putstr("B -> ws ");
    putdec(dst_ws);
    putstr("\n");
    0
}

fn ws_recv_cmd() -> u32 {
    let mut buf = [0u8; WS_FRAME_MAX];
    let (src_ws, len) = match syscall::ws_recv(&mut buf) {
        Ok(frame) => frame,
        Err(Error::NoData) => {
            putstr("ws: recv -> NoData (mailbox empty)\n");
            return 0;
        }
        Err(err) => {
            putstr("ws: recv -> ");
            putstr(ws_err_name(err));
            putstr("\n");
            return 1;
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
    0
}

fn ws_chan_cmd(target_opt: Option<usize>) -> u32 {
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
        return 1;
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
    putstr(" hart=");
    putdec(last_hart);
    putstr(" slices=");
    putdec(slices);
    putstr("\n");
    0
}

pub fn ws() -> u32 {
    let Some(sub) = arg_str(0) else {
        ws_usage();
        return 0;
    };
    if is_help_flag(sub) {
        ws_usage();
        return 0;
    }
    match sub {
        "list" => {
            ws_list();
            0
        }
        "create" => ws_create(),
        "rename" => ws_rename_cmd(),
        "blueprint" => ws_blueprint_cmd(),
        "status" => match ws_ref_arg(1) {
            Ok(id) => ws_status_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "destroy" => match ws_ref_arg(1) {
            Ok(id) => ws_destroy_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "restart" => match ws_ref_arg(1) {
            Ok(id) => ws_restart_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "switch" => match ws_ref_arg(1) {
            Ok(id) => ws_switch_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "freeze" => match ws_ref_arg(1) {
            Ok(id) => ws_freeze_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "thaw" => match ws_ref_arg(1) {
            Ok(id) => ws_thaw_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "daemon" => match (ws_ref_arg(1), arg_str(2)) {
            (Ok(id), Some(mode)) => ws_daemon_cmd(id, mode),
            (Err(Some(bad)), _) => ws_unknown_err(bad),
            _ => {
                putstr("ws: usage: ws daemon <id|name> <on|off>\n");
                1
            }
        },
        "attention" => match (ws_ref_arg(1), arg_str(2), arg_str(3)) {
            (Ok(id), Some(wstr), None) => ws_attention_cmd(id, wstr),
            (Err(Some(bad)), _, _) => ws_unknown_err(bad),
            _ => {
                putstr("ws: usage: ws attention <id|name> <high|normal|low|1..10000>\n");
                1
            }
        },
        "logs" => match (ws_ref_arg(1), arg_str(2), arg_str(3)) {
            (Ok(id), None, None) => ws_logs_cmd(id, false),
            (Ok(id), Some("--clear"), None) => ws_logs_cmd(id, true),
            (Err(Some(bad)), _, _) => ws_unknown_err(bad),
            _ => {
                putstr("ws: usage: ws logs <id|name> [--clear]\n");
                1
            }
        },
        "grow" => match (ws_ref_arg(1), ws_id_arg(2)) {
            (Ok(id), Some(units)) => {
                ws_grow_cmd(id, units);
                0
            }
            (Err(Some(bad)), _) => ws_unknown_err(bad),
            _ => {
                ws_usage();
                1
            }
        },
        "quota" => match ws_ref_arg(1) {
            Ok(id) => {
                ws_quota_cmd(id);
                0
            }
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "shrink" => match (ws_ref_arg(1), ws_id_arg(2)) {
            (Ok(id), Some(units)) => {
                ws_shrink_cmd(id, units);
                0
            }
            (Err(Some(bad)), _) => ws_unknown_err(bad),
            _ => {
                ws_usage();
                1
            }
        },
        "send" => match ws_ref_arg(1) {
            Ok(id) => ws_send_cmd(id),
            Err(Some(bad)) => ws_unknown_err(bad),
            Err(None) => {
                ws_usage();
                1
            }
        },
        "recv" => ws_recv_cmd(),
        "chan" => match ws_ref_arg(1) {
            Ok(id) => ws_chan_cmd(Some(id)),
            Err(None) => ws_chan_cmd(None),
            Err(Some(bad)) => ws_unknown_err(bad),
        },
        "irqs" => {
            if arg_str(1).is_some() {
                putstr("ws: usage: ws irqs\n");
                return 1;
            }
            let self_ws = syscall::my_ws_id() as usize;
            let (err, irqs) = syscall::workspace(WS_OP_SCHED_INFO as usize, self_ws, 4);
            if err != Error::Success {
                putstr("ws: irqs -> ");
                putstr(ws_err_name(err));
                putstr("\n");
                return 1;
            }
            out_str("ws: uart0_irqs=");
            out_u64(irqs as u64);
            out_str("\n");
            0
        }
        _ => {
            ws_usage();
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 8. blktest
// ---------------------------------------------------------------------------

#[inline(never)]
fn write_pattern() {
    for i in 0..BLOCK_SIZE {
        let b = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY: BLK_BUF_VA 位于已分配的 W_VA 2MiB 区块内。
        unsafe { core::ptr::write_volatile((client::BLK_BUF_VA + i) as *mut u8, b) };
    }
}

#[inline(never)]
fn corrupt_buffer() {
    for i in 0..BLOCK_SIZE {
        // SAFETY: 同 write_pattern。
        unsafe { core::ptr::write_volatile((client::BLK_BUF_VA + i) as *mut u8, 0xAA) };
    }
}

#[inline(never)]
fn verify_pattern() -> bool {
    for i in 0..BLOCK_SIZE {
        let expect = ((i as u32).wrapping_mul(37).wrapping_add(11) & 0xFF) as u8;
        // SAFETY: 同 write_pattern（volatile 读）。
        let got = unsafe { core::ptr::read_volatile((client::BLK_BUF_VA + i) as *const u8) };
        if got != expect {
            return false;
        }
    }
    true
}

fn blktest_with_hpa(_hpa: usize) -> u32 {
    let lease_gpa = BlockLease::WIRE_GPA_CALLER_LEASE as usize;
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_SIZE;
    let serr = client::send_to_service(2, BLK_PID, msg);
    if serr != Error::Success {
        putstr("blktest size send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(BLK_PID, BLK_CMD_SIZE);
    let block_count = client::vu64(&reply, 8);
    let block_size = client::vu64(&reply, 16);
    if client::vu32(&reply, 4) != BLK_ERR_SUCCESS
        || block_count <= BLK_TEST_BLOCK
        || block_size != BLOCK_SIZE as u64
    {
        putstr("blktest size -> mismatch\n");
        return 1;
    }

    write_pattern();
    let err = client::blk_io(BLK_CMD_WRITE, BLK_TEST_BLOCK, lease_gpa, BLK_BUF_OFF);
    if err != BLK_ERR_SUCCESS {
        putstr("blktest write -> blk error ");
        putdec(err as usize);
        putstr("\n");
        return 1;
    }

    corrupt_buffer();
    let err = client::blk_io(BLK_CMD_READ, BLK_TEST_BLOCK, lease_gpa, BLK_BUF_OFF);
    if err != BLK_ERR_SUCCESS {
        putstr("blktest read -> blk error ");
        putdec(err as usize);
        putstr("\n");
        return 1;
    }
    if !verify_pattern() {
        let m = unsafe { core::ptr::read_volatile(client::BLK_BUF_VA as *const u32) };
        putstr("blktest -> MISMATCH (roundtrip corrupted, buf first4=0x");
        puthex(m as usize);
        putstr(")\n");
        return 1;
    }
    putstr("blktest -> read/write roundtrip byte-exact (block 42, 512B via service-blk shared-block data plane)\n");

    let err = client::blk_io(BLK_CMD_READ, block_count, lease_gpa, BLK_BUF_OFF);
    if err == BLK_ERR_OUT_OF_RANGE {
        putstr("blktest -> out-of-range block ");
        putdec(block_count as usize);
        putstr(" = structured OutOfRange\n");
    } else {
        putstr("blktest -> out-of-range unexpected err ");
        putdec(err as usize);
        putstr("\n");
        return 1;
    }

    putstr("blktest -> size ok (");
    putdec(block_count as usize);
    putstr(" blocks x ");
    putdec(block_size as usize);
    putstr("B)\n");
    0
}

pub fn blktest() -> u32 {
    if arg_str(0).is_some_and(is_help_opt) && arg_str(1).is_none() {
        putstr(
            "blktest - Verify block device shared-memory data plane\n\n\
Usage: blktest\n\n\
Example: blktest\n",
        );
        return 0;
    }
    let Some(hpa) = client::alloc_block(client::W_VA) else {
        putstr("blktest -> failed to allocate scratch block\n");
        return 1;
    };
    let status = blktest_with_hpa(hpa);
    client::free_block(hpa);
    status
}

// ---------------------------------------------------------------------------
// 9. run
// ---------------------------------------------------------------------------

pub fn run() -> u32 {
    let Some(app) = arg_str(0) else {
        putstr(RUN_HELP);
        return 0;
    };
    if is_help_flag(app) {
        putstr(RUN_HELP);
        return 0;
    }
    let Some((tag, path)) = launch_target(app) else {
        putstr("run: unknown target '");
        putstr(app);
        putstr("' (run 'run --help' for supported targets)\n");
        return 127;
    };

    let needs_argv = tag == APP_PATH || tag == APP_HELLO || tag == APP_CRASH;
    let mut argv_len = 0usize;
    let argv_src = if needs_argv {
        let Some(hpa) = client::alloc_block(client::W_VA) else {
            putstr("run: failed to allocate argv block\n");
            return 1;
        };
        let args = path
            .into_iter()
            .map(str::as_bytes)
            .chain((1..).map_while(sos_app::arg));
        for s in args {
            if argv_len + s.len() + 1 > SHELL_ARGV_MAX {
                client::free_block(hpa);
                putstr("run: argv too long\n");
                return 1;
            }
            for (k, &b) in s.iter().enumerate() {
                // SAFETY: FWD_ARGV_VA + argv_len + k 位于已分配的 W_VA 2MiB 区块内。
                unsafe {
                    core::ptr::write_volatile((client::FWD_ARGV_VA + argv_len + k) as *mut u8, b);
                }
            }
            argv_len += s.len();
            unsafe {
                core::ptr::write_volatile((client::FWD_ARGV_VA + argv_len) as *mut u8, 0);
            }
            argv_len += 1;
        }
        hpa
    } else {
        0
    };

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_RUN;
    msg.payload[4..8].copy_from_slice(&tag.to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(argv_len as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(SHELL_ARGV_OFF as u32).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&(argv_src as u64).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        client::free_block(argv_src);
        putstr("run: pm send failed err ");
        putdec(serr as usize);
        putstr("\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_RUN);
    client::free_block(argv_src);
    let err = client::vu32(&reply, 4);
    let pid = client::vu64(&reply, 8) as usize;
    if err != 0 || pid == 0 {
        putstr("run: pm CMD_RUN failed (err ");
        putdec(err as usize);
        putstr(")\n");
        return 126;
    }
    if tag != APP_PATH && tag != APP_WASM && tag != APP_NET {
        client::probe_exit(pid);
    }
    client::vu32(&reply, 16)
}

// ---------------------------------------------------------------------------
// 10. dmesg
// ---------------------------------------------------------------------------

pub fn dmesg() -> u32 {
    let clear = match (arg_str(0), arg_str(1)) {
        (None, None) => false,
        (Some("-c" | "--clear"), None) => true,
        (Some(s), None) if is_help_flag(s) => {
            putstr(DMESG_HELP);
            return 0;
        }
        _ => {
            putstr("dmesg: usage: dmesg [-c|--clear]\n");
            return 1;
        }
    };
    let (err, _) = pm_ws_op(WS_OP_KLOG_DUMP, usize::from(clear), 0);
    if err != Error::Success {
        putstr("dmesg: ");
        putstr(match err {
            Error::CapDenied => "permission denied",
            _ => ws_err_name(err),
        });
        putstr("\n");
        return 1;
    }
    0
}

// ---------------------------------------------------------------------------
// 11. Pipeable stdout helpers & daily OS utilities (df / which / free / uptime / uname)
// ---------------------------------------------------------------------------

fn out_str(s: &str) {
    sos_app::write(s.as_bytes());
}

fn out_bytes(b: &[u8]) {
    sos_app::write(b);
}

fn fmt_u64_dec(mut v: u64, buf: &mut [u8; 20]) -> &[u8] {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &buf[i..]
}

fn out_u64(v: u64) {
    let mut buf = [0u8; 20];
    sos_app::write(fmt_u64_dec(v, &mut buf));
}

fn out_spaces(mut n: usize) {
    const SPACES: [u8; 32] = [b' '; 32];
    while n > 0 {
        let take = n.min(SPACES.len());
        sos_app::write(&SPACES[..take]);
        n -= take;
    }
}

fn out_pad_str(s: &str, width: usize) {
    out_str(s);
    if width > s.len() {
        out_spaces(width - s.len());
    }
}

fn out_pad_u64_unit(v: u64, unit: &str, width: usize) {
    let mut buf = [0u8; 20];
    let digits = fmt_u64_dec(v, &mut buf);
    sos_app::write(digits);
    out_str(unit);
    let used = digits.len() + unit.len();
    if width > used {
        out_spaces(width - used);
    }
}

fn query_disk1_kib() -> Option<u64> {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = BLK_CMD_SIZE;
    msg.payload[DISK_ID_OFF_SIZE..DISK_ID_OFF_SIZE + 4]
        .copy_from_slice(&DISK_VIRTIO.to_le_bytes());
    if syscall::ipc_send(BLK_PID, msg) != Error::Success {
        return None;
    }
    let reply = client::wait_reply(BLK_PID, BLK_CMD_SIZE);
    if client::vu32(&reply, 4) != BLK_ERR_SUCCESS {
        return None;
    }
    disk_capacity_kib(client::vu64(&reply, 8), client::vu64(&reply, 16))
}

fn query_active_pkg_count() -> usize {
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
    ActiveSelection::from_u64(client::vu64(&reply, 8)).len()
}

const WS_BP_VA: usize = 0x5300_0000;

fn ws_blueprint_cmd() -> u32 {
    use sos_services::cap_policy::{
        BP_FLAG_HAS_EXP, BP_FLAG_HAS_MAX_TTL, BP_FLAG_HAS_PACKAGES, BP_FLAG_HAS_USER_CAPS,
    };
    use sos_services::pm_protocol::{
        BLUEPRINT_OP_CLEAR, BLUEPRINT_OP_STAGE, BLUEPRINT_OP_STATUS, CMD_BLUEPRINT, PM_PID,
    };
    use sos_services::vfs_protocol::DATA_OFF;

    let sub = arg_str(1).unwrap_or("status");
    if is_help_opt(sub) {
        putstr("ws: usage: ws blueprint [status | stage [--graph <path>] [--exp <on|off>] [--max-safe-ttl <ms>] [--user-caps <mask>] | clear]\n");
        return 0;
    }
    match sub {
        "status" => {
            if arg_str(2).is_some() {
                putstr("ws: usage: ws blueprint status\n");
                return 1;
            }
            let Some(hpa) = client::alloc_block(WS_BP_VA) else {
                putstr("ws blueprint: out of lease blocks\n");
                return 1;
            };
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_BLUEPRINT;
            msg.payload[1] = BLUEPRINT_OP_STATUS;
            let serr = sos_services::syscall::ipc_send(PM_PID, msg);
            if serr != Error::Success {
                client::free_block(hpa);
                putstr("ws blueprint: status send failed\n");
                return 1;
            }
            let rep = client::wait_reply(PM_PID, CMD_BLUEPRINT);
            let code = client::vu32(&rep, 4);
            let len = (client::vu32(&rep, 8) as usize).min(768);
            if code == 0 {
                for i in 0..len {
                    let b = unsafe {
                        core::ptr::read_volatile((WS_BP_VA + DATA_OFF + i) as *const u8)
                    };
                    sos_services::syscall::putchar(b);
                }
            }
            client::free_block(hpa);
            if code != 0 {
                putstr("ws blueprint: status error ");
                putdec(code as usize);
                putstr("\n");
                return 1;
            }
            0
        }
        "clear" => {
            if arg_str(2).is_some() {
                putstr("ws: usage: ws blueprint clear\n");
                return 1;
            }
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_BLUEPRINT;
            msg.payload[1] = BLUEPRINT_OP_CLEAR;
            if sos_services::syscall::ipc_send(PM_PID, msg) != Error::Success {
                putstr("ws blueprint: clear send failed\n");
                return 1;
            }
            let rep = client::wait_reply(PM_PID, CMD_BLUEPRINT);
            let code = client::vu32(&rep, 4);
            if code != 0 {
                putstr("ws blueprint: clear error ");
                putdec(code as usize);
                putstr("\n");
                return 1;
            }
            putstr("ws: pending next-boot blueprint cleared\n");
            0
        }
        "stage" => {
            let mut flags = 0u8;
            let mut exp_raw = 0u8;
            let mut max_ttl = 0u32;
            let mut ucaps = 0u32;
            let mut graph_buf = [0u8; 513];
            let mut graph_len = 0usize;
            let mut idx = 2usize;
            while let Some(opt) = arg_str(idx) {
                let Some(val) = arg_str(idx + 1) else {
                    putstr("ws blueprint: missing argument for option ");
                    putstr(opt);
                    putstr("\n");
                    return 1;
                };
                match opt {
                    "--graph" => {
                        match sos_app::fs::read(val.as_bytes(), &mut graph_buf) {
                            Ok(n) if n <= 512 => {
                                graph_len = n;
                                flags |= BP_FLAG_HAS_PACKAGES;
                            }
                            Ok(_) => {
                                putstr("ws blueprint: graph exceeds 512 bytes\n");
                                return 1;
                            }
                            Err(e) => {
                                putstr("ws blueprint: cannot read graph (");
                                putstr(vfs_err_name(e));
                                putstr(")\n");
                                return 1;
                            }
                        }
                    }
                    "--exp" => {
                        exp_raw = match val {
                            "on" | "1" | "true" => 1,
                            "off" | "0" | "false" => 0,
                            _ => {
                                putstr("ws blueprint: --exp expects on|off\n");
                                return 1;
                            }
                        };
                        flags |= BP_FLAG_HAS_EXP;
                    }
                    "--max-safe-ttl" => {
                        let Ok(v) = val.parse::<u32>() else {
                            putstr("ws blueprint: invalid --max-safe-ttl\n");
                            return 1;
                        };
                        max_ttl = v;
                        flags |= BP_FLAG_HAS_MAX_TTL;
                    }
                    "--user-caps" => {
                        let Some(m) = parse_u32_mask(val) else {
                            putstr("ws blueprint: invalid --user-caps mask\n");
                            return 1;
                        };
                        ucaps = m;
                        flags |= BP_FLAG_HAS_USER_CAPS;
                    }
                    _ => {
                        putstr("ws blueprint: unknown option ");
                        putstr(opt);
                        putstr("\n");
                        return 1;
                    }
                }
                idx += 2;
            }
            if flags == 0 {
                putstr("ws: usage: ws blueprint stage [--graph <path>] [--exp <on|off>] [--max-safe-ttl <ms>] [--user-caps <mask>]\n");
                return 1;
            }
            let lease_hpa = if (flags & BP_FLAG_HAS_PACKAGES) != 0 && graph_len > 0 {
                let Some(hpa) = client::alloc_block(WS_BP_VA) else {
                    putstr("ws blueprint: out of lease blocks\n");
                    return 1;
                };
                for (i, &b) in graph_buf[..graph_len].iter().enumerate() {
                    unsafe {
                        core::ptr::write_volatile((WS_BP_VA + DATA_OFF + i) as *mut u8, b);
                    }
                }
                hpa
            } else {
                0
            };
            let msg = client::send_msg_mut();
            *msg = Message::new();
            msg.payload[0] = CMD_BLUEPRINT;
            msg.payload[1] = BLUEPRINT_OP_STAGE;
            msg.payload[2] = flags;
            msg.payload[3] = exp_raw;
            msg.payload[4..8].copy_from_slice(&max_ttl.to_le_bytes());
            msg.payload[8..12].copy_from_slice(&ucaps.to_le_bytes());
            msg.payload[12..16].copy_from_slice(&(graph_len as u32).to_le_bytes());
            let serr = sos_services::syscall::ipc_send(PM_PID, msg);
            if serr != Error::Success {
                client::free_block(lease_hpa);
                putstr("ws blueprint: stage send failed\n");
                return 1;
            }
            let rep = client::wait_reply(PM_PID, CMD_BLUEPRINT);
            client::free_block(lease_hpa);
            let code = client::vu32(&rep, 4);
            if code != 0 {
                putstr("ws blueprint: stage rejected (err ");
                putdec(code as usize);
                putstr(")\n");
                return 1;
            }
            let rev = client::vu32(&rep, 8);
            putstr("ws: staged next-boot blueprint rev=");
            putdec(rev as usize);
            putstr(" (effective on next boot / ws restart)\n");
            0
        }
        _ => {
            putstr("ws: usage: ws blueprint [status | stage [--graph <path>] [--exp <on|off>] [--max-safe-ttl <ms>] [--user-caps <mask>] | clear]\n");
            1
        }
    }
}

fn query_action_count() -> u8 {
    use sos_services::action_view::{decode_action_query_reply, encode_action_query_by_index};
    use sos_services::pm_protocol::IP_PID;
    use sos_services::reg_protocol::CMD_ACTION_QUERY;

    let msg = client::send_msg_mut();
    *msg = Message::new();
    encode_action_query_by_index(&mut msg.payload, CMD_ACTION_QUERY, 0);
    if sos_services::syscall::ipc_send(IP_PID, msg) != Error::Success {
        return 0;
    }
    let rep = client::wait_reply(IP_PID, CMD_ACTION_QUERY);
    decode_action_query_reply(&rep.payload, CMD_ACTION_QUERY)
        .map(|(total, _)| total)
        .unwrap_or(0)
}

pub fn df() -> u32 {
    match (arg_str(0), arg_str(1)) {
        (None, None) => {}
        (Some(s), None) if is_help_opt(s) => {
            out_str(DF_HELP);
            return 0;
        }
        _ => {
            putstr("df: usage: df [-h|--help]\n");
            return 1;
        }
    }

    struct DfListBuf(core::cell::UnsafeCell<[u8; 2048]>);
    unsafe impl Sync for DfListBuf {}
    static BUF: DfListBuf = DfListBuf(core::cell::UnsafeCell::new([0; 2048]));

    let mut vfs = Client::new();
    let mut branch_buf = [0u8; 32];
    let data_info = vfs.overlay_status(&mut branch_buf);
    let vol_info = vfs.volume_usage();
    // SAFETY: 独立单线程命令进程，独占访问局部 .bss 缓冲。
    let list_buf = unsafe { &mut *BUF.0.get() };
    let trash_count = vfs.list_branches(true, list_buf).map(|(_, c)| c).unwrap_or(0);
    let shadow_count = vfs
        .list_entries(b"/shadow", list_buf)
        .map(|(_, c)| c)
        .unwrap_or(0);
    let disk_kib = query_disk1_kib();
    let bin_kib = sos_services::system_image::boot_image().map(|img| img.total_bytes() / 1024);
    let pkg_count = query_active_pkg_count();

    out_str("MOUNT      TYPE       ACCESS     DETAIL\n");

    // 1. /data
    out_pad_str("/data", 11);
    out_pad_str("lore", 11);
    out_pad_str("rw", 11);
    match (data_info, vol_info) {
        (Ok((blen, _, _)), Ok(v)) => {
            let bname = core::str::from_utf8(&branch_buf[..blen]).unwrap_or("main");
            out_str("branch=");
            out_str(bname);
            out_str(" ");
            out_u64((v.used_sectors / 2) as u64);
            out_str("/");
            out_u64((v.arena_sectors / 2) as u64);
            out_str(" KiB (vol ");
            out_u64((v.total_sectors / 2) as u64);
            out_str(" KiB, a");
            out_u64(v.active_arena as u64);
            out_str(")\n");
        }
        (Ok((blen, dirty, _)), Err(_)) => {
            let bname = core::str::from_utf8(&branch_buf[..blen]).unwrap_or("main");
            out_str("branch=");
            out_str(bname);
            out_str(" dirty=");
            out_u64(dirty);
            out_str("\n");
        }
        (Err(_), _) => out_str("unavailable\n"),
    }

    // 2. /safe
    out_pad_str("/safe", 11);
    out_pad_str("lore-safe", 11);
    out_pad_str("rw(lease)", 11);
    out_str("per-package timeboxed CAP_SAFE_ACCESS\n");

    // 3. /tmp
    out_pad_str("/tmp", 11);
    out_pad_str("ramfs", 11);
    out_pad_str("rw", 11);
    out_str("ephemeral per-app ramfs\n");

    // 4. /mnt & /mnt/disk
    out_pad_str("/mnt", 11);
    out_pad_str("mntfs", 11);
    out_pad_str("ro(root)", 11);
    out_str("explicit external mount root\n");

    out_pad_str("/mnt/disk", 11);
    out_pad_str("fat32", 11);
    out_pad_str("rw", 11);
    match disk_kib {
        Some(kib) => {
            out_u64(kib);
            out_str(" KiB\n");
        }
        None => out_str("unavailable\n"),
    }

    // 5. /bin
    let act_count = query_action_count();
    out_pad_str("/bin", 11);
    out_pad_str("sysimg", 11);
    out_pad_str("ro", 11);
    out_u64(BIN_APPS.len() as u64);
    out_str(" system PIEs (");
    out_u64(bin_kib.unwrap_or(0) as u64);
    if act_count == 0 {
        out_str(" KiB)\n");
    } else {
        out_str(" KiB) + ");
        out_u64(u64::from(act_count));
        out_str(" actions\n");
    }

    // 6. /app
    out_pad_str("/app", 11);
    out_pad_str("appfs", 11);
    out_pad_str("ro", 11);
    out_str("current package manifest & payload\n");

    // 7. /deps
    out_pad_str("/deps", 11);
    out_pad_str("depsfs", 11);
    out_pad_str("ro", 11);
    out_str("direct-only dependency projection\n");

    // 9. /pkg
    out_pad_str("/pkg", 11);
    out_pad_str("pkgfs", 11);
    out_pad_str("ro", 11);
    out_u64(pkg_count as u64);
    out_str(" active packages\n");

    // 10. /trash
    out_pad_str("/trash", 11);
    out_pad_str("lore-ro", 11);
    out_pad_str("ro", 11);
    out_u64(trash_count as u64);
    out_str(" archived workspaces\n");

    // 11. /shadow
    out_pad_str("/shadow", 11);
    out_pad_str("lore-ro", 11);
    out_pad_str("ro", 11);
    out_u64(shadow_count as u64);
    out_str(" shadow views\n");

    0
}

pub fn which() -> u32 {
    let Some(first) = arg_str(0) else {
        putstr("which: usage: which <command...>\n");
        return 1;
    };
    if is_help_opt(first) && arg_str(1).is_none() {
        out_str(WHICH_HELP);
        return 0;
    }

    let img = sos_services::system_image::boot_image();
    let mut vfs: Option<Client> = None;
    let mut status = 0u32;

    for idx in 0.. {
        let Some(raw) = sos_app::arg(idx) else {
            break;
        };
        let Ok(name) = core::str::from_utf8(raw) else {
            putstr("which: invalid utf-8: not found\n");
            status = 1;
            continue;
        };
        if name.is_empty() {
            putstr("which: : not found\n");
            status = 1;
            continue;
        }
        // 1. Shell builtin (shared single source of truth via apps::cmd::BUILTINS)
        if classify(name.as_bytes()) != ShellCmd::Path {
            out_str(name);
            out_str(": shell builtin\n");
            continue;
        }
        // 2. System PIE in /bin (supports both `ls` and `/bin/ls`)
        let bin_name = name.strip_prefix("/bin/").unwrap_or(name);
        if !bin_name.contains('/') && img.is_some_and(|im| im.find(bin_name).is_some()) {
            out_str("/bin/");
            out_str(bin_name);
            out_str("  (system PIE)\n");
            continue;
        }
        // 2b. Dynamic ActionView command in /bin (ADR-T3)
        if !bin_name.contains('/') {
            let msg = client::send_msg_mut();
            *msg = Message::new();
            if sos_services::action_view::encode_action_query_by_name(
                &mut msg.payload,
                sos_services::reg_protocol::CMD_ACTION_QUERY,
                bin_name.as_bytes(),
            ) && sos_services::syscall::ipc_send(
                sos_services::pm_protocol::IP_PID,
                msg,
            ) == Error::Success
            {
                let rep = client::wait_reply(
                    sos_services::pm_protocol::IP_PID,
                    sos_services::reg_protocol::CMD_ACTION_QUERY,
                );
                if let Ok((_, Some(entry))) = sos_services::action_view::decode_action_query_reply(
                    &rep.payload,
                    sos_services::reg_protocol::CMD_ACTION_QUERY,
                ) {
                    out_str("/bin/");
                    out_str(bin_name);
                    match entry.target {
                        sos_services::action_view::ActionTarget::TypedRpc { iface, op } => {
                            out_str("  (action -> rpc ");
                            out_bytes(iface.as_trimmed());
                            out_str(".");
                            out_bytes(op.as_trimmed());
                            out_str(")\n");
                        }
                        sos_services::action_view::ActionTarget::Package { .. } => {
                            out_str("  (action -> package)\n");
                        }
                    }
                    continue;
                }
            }
        }
        // 3. Explicit /pkg/... path
        if name.starts_with("/pkg/") {
            let client = vfs.get_or_insert_with(Client::new);
            if client.stat(name.as_bytes()).is_ok_and(|st| st.kind == 1) {
                out_str(name);
                out_str("  (package)\n");
                continue;
            }
        } else if !name.starts_with('/') {
            // 4. Lookup /pkg/<name> (official or qualified <source>/<pkg> / @<realm>/...)
            const PREFIX: &[u8] = b"/pkg/";
            let nb = name.as_bytes();
            if PREFIX.len() + nb.len() <= SHELL_PATH_MAX {
                let mut full = [0u8; SHELL_PATH_MAX];
                full[..PREFIX.len()].copy_from_slice(PREFIX);
                full[PREFIX.len()..PREFIX.len() + nb.len()].copy_from_slice(nb);
                let path = &full[..PREFIX.len() + nb.len()];
                let client = vfs.get_or_insert_with(Client::new);
                if client.stat(path).is_ok_and(|st| st.kind == 1) {
                    out_bytes(path);
                    out_str(if name.contains('/') {
                        "  (qualified package)\n"
                    } else {
                        "  (official package)\n"
                    });
                    continue;
                }
            }
        }
        putstr("which: ");
        putstr(name);
        putstr(": not found\n");
        status = 1;
    }

    status
}

fn mm_commit_call(op: u8, target_pid: usize, pages: u32) -> (Error, u64, u32, u32) {
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MM_COMMIT;
    msg.payload[1] = op;
    msg.payload[4..8].copy_from_slice(&(target_pid as u32).to_le_bytes());
    msg.payload[8..12].copy_from_slice(&pages.to_le_bytes());
    let serr = syscall::ipc_send(MM_PID, msg);
    if serr != Error::Success {
        return (serr, 0, 0, 0);
    }
    let reply = client::wait_reply(MM_PID, CMD_MM_COMMIT);
    let err = shared::error_from_code(client::vu32(&reply, 4) as usize);
    let proc_res = client::vu64(&reply, 8);
    let packed = client::vu64(&reply, 16);
    (
        err,
        proc_res,
        (packed & 0xFFFF_FFFF) as u32,
        (packed >> 32) as u32,
    )
}

/// ADR-T7 对抗自检：验证按进程 4KiB PIE 随机装载、`DegradedNoEntropy` 状态以及 `service-mm` 零无担保 Overcommit 账本。
fn check_commit_and_aslr() -> u32 {
    let Ok(pm_map) = query_proc_maps(PM_PID) else {
        putstr("caps: check-commit query_proc_maps(PM) failed\n");
        return 1;
    };
    let Ok(blk_map) = query_proc_maps(BLK_PID) else {
        putstr("caps: check-commit query_proc_maps(BLK) failed\n");
        return 1;
    };
    let Ok(net_map) = query_proc_maps(NET_PID) else {
        putstr("caps: check-commit query_proc_maps(NET) failed\n");
        return 1;
    };
    if pm_map.pie_base != PIE_DEFAULT_BASE
        || EntropyQuality::from_code(pm_map.entropy) != EntropyQuality::FixedBoot
    {
        putstr("caps: check-commit unexpected root PM boot base\n");
        return 1;
    }
    let in_arena = |b: usize| (PIE_ASLR_MIN_VA..PIE_ASLR_MAX_VA).contains(&b) && b % 4096 == 0;
    if !in_arena(blk_map.pie_base)
        || !in_arena(net_map.pie_base)
        || blk_map.pie_base == net_map.pie_base
    {
        putstr("caps: check-commit PIE ASLR arena/distinct check failed\n");
        return 1;
    }
    let entropy = EntropyQuality::from_code(blk_map.entropy);
    if !matches!(
        entropy,
        EntropyQuality::DegradedNoEntropy | EntropyQuality::HardwareSeeded
    ) {
        putstr("caps: check-commit invalid runtime entropy state\n");
        return 1;
    }

    // 校验显式物理承诺账本：
    // 1) 非 PM_PID 伪造 COMMIT_OP_SET 必须被拒绝为 CapDenied；
    // 2) 超出工作区物理页容量的无担保匿名可写承诺必须被拒绝为 NoSpace 且零污染当前保留额；
    // 3) 合法 COMMIT_OP_ADD(+8) 与 COMMIT_OP_SUB(-8) 必须精确推进并归还全局承诺额。
    let (qerr, base_res, base_comm, cap_pages) = mm_commit_call(COMMIT_OP_QUERY, 0, 0);
    if qerr != Error::Success || cap_pages == 0 || base_comm > cap_pages {
        putstr("caps: check-commit baseline COMMIT_OP_QUERY failed\n");
        return 1;
    }
    let (set_err, _, _, _) = mm_commit_call(COMMIT_OP_SET, 0, 4);
    if set_err != Error::CapDenied {
        putstr("caps: check-commit unprivileged COMMIT_OP_SET was not CapDenied\n");
        return 1;
    }
    let (over_err, res_after_over, comm_after_over, _) =
        mm_commit_call(COMMIT_OP_ADD, 0, cap_pages.saturating_add(64));
    if over_err != Error::NoSpace || res_after_over != base_res || comm_after_over != base_comm {
        putstr("caps: check-commit overcommit was not rejected with NoSpace\n");
        return 1;
    }
    let (add_err, res_added, comm_added, _) = mm_commit_call(COMMIT_OP_ADD, 0, 8);
    if add_err != Error::Success || res_added != base_res + 8 || comm_added != base_comm + 8 {
        putstr("caps: check-commit COMMIT_OP_ADD(+8) accounting mismatch\n");
        return 1;
    }
    let (sub_err, res_restored, comm_restored, _) = mm_commit_call(COMMIT_OP_SUB, 0, 8);
    if sub_err != Error::Success || res_restored != base_res || comm_restored != base_comm {
        putstr("caps: check-commit COMMIT_OP_SUB(-8) accounting mismatch\n");
        return 1;
    }

    putstr("caps: adr-t7 verified (aslr=");
    putstr(entropy.label());
    putstr(", distinct-bases=ok, overcommit=NoSpace, commit-ledger=ok)\n");
    0
}

pub fn free() -> u32 {
    let show_commit = match (arg_str(0), arg_str(1)) {
        (None, None) => false,
        (Some("-c" | "--commit"), None) => true,
        (Some(s), None) if is_help_opt(s) => {
            out_str(FREE_HELP);
            return 0;
        }
        _ => {
            putstr("free: usage: free [-c|--commit] [-h|--help]\n");
            return 1;
        }
    };

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_MEM_INFO;
    if syscall::ipc_send(MM_PID, msg) != Error::Success {
        putstr("free: mm: service unavailable\n");
        return 1;
    }
    let reply = client::wait_reply(MM_PID, CMD_MEM_INFO);
    let Ok(info) = decode_mem_info_reply(&reply.payload) else {
        putstr("free: mm: telemetry error\n");
        return 1;
    };
    let sum = FreeSummary::from_mem_info(&info);
    let self_ws = syscall::my_ws_id() as usize;
    let (qerr, qbytes) = pm_ws_op(WS_OP_QUOTA, self_ws, 0);
    let quota_mib = if qerr == Error::Success {
        (qbytes >> 20) as u64
    } else {
        32
    };

    out_str("POOL          TOTAL      USED       FREE       UNIT\n");

    out_pad_str("blocks (2M)", 14);
    out_pad_u64_unit(sum.block_total_mib, " MiB", 11);
    out_pad_u64_unit(sum.block_used_mib, " MiB", 11);
    out_pad_u64_unit(sum.block_free_mib, " MiB", 11);
    out_u64(sum.block_used as u64);
    out_str("/");
    out_u64(sum.block_total as u64);
    out_str(" blocks\n");

    out_pad_str("pages  (4K)", 14);
    out_pad_u64_unit(sum.page_total_kib, " KiB", 11);
    out_pad_u64_unit(sum.page_used_kib, " KiB", 11);
    out_pad_u64_unit(sum.page_free_kib, " KiB", 11);
    out_u64(sum.page_used as u64);
    out_str("/");
    out_u64(sum.page_total as u64);
    out_str(" pages\n");

    if show_commit {
        out_pad_str("commit (4K)", 14);
        out_pad_u64_unit(sum.capacity_kib, " KiB", 11);
        out_pad_u64_unit(sum.committed_kib, " KiB", 11);
        out_pad_u64_unit(sum.avail_commit_kib, " KiB", 11);
        out_u64(sum.committed_pages as u64);
        out_str("/");
        out_u64(sum.capacity_pages as u64);
        out_str(" pages (rsv=");
        out_u64(sum.reserved_pages as u64);
        out_str("p, no-overcommit)\n");
    }

    out_pad_str("ws quota", 14);
    out_pad_u64_unit(quota_mib, " MiB", 11);
    out_str("(workspace ws");
    out_u64(self_ws as u64);
    out_str(")\n");

    0
}

pub fn uptime() -> u32 {
    match (arg_str(0), arg_str(1)) {
        (None, None) => {}
        (Some(s), None) if is_help_opt(s) => {
            out_str(UPTIME_HELP);
            return 0;
        }
        _ => {
            putstr("uptime: usage: uptime [-h|--help]\n");
            return 1;
        }
    }

    let hms = format_uptime_hms(sos_app::monotonic_ticks());
    let mut total_ws = 0usize;
    let mut interactive_ws = 0usize;
    let (lerr, ldata) = syscall::workspace(WS_OP_LIST as usize, 0, 0);
    if lerr == Error::Success {
        let bitmap = (ldata >> 8) & 0xff;
        for id in 0..8usize {
            if bitmap & (1 << id) != 0 {
                total_ws += 1;
                if let Ok(st) = ws_status_raw(id) {
                    if st.interactive {
                        interactive_ws += 1;
                    }
                }
            }
        }
    }

    let mut procs = 0usize;
    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_PS;
    if syscall::ipc_send(PM_PID, msg) == Error::Success {
        let reply = client::wait_reply(PM_PID, CMD_PS);
        if client::vu32(&reply, 4) == 0 {
            procs = client::vu64(&reply, 8) as usize;
        }
    }

    out_str("up ");
    out_bytes(&hms);
    out_str(", ");
    out_u64(total_ws as u64);
    out_str(" workspaces (");
    out_u64(interactive_ws as u64);
    out_str(" interactive), ");
    out_u64(procs as u64);
    out_str(" procs\n");
    0
}

pub fn uname() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    for raw in (0..).map_while(sos_app::arg) {
        if argc >= ARGC_MAX {
            putstr("uname: too many arguments\n");
            return 1;
        }
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("uname: invalid utf-8 argument\n");
            return 1;
        };
        argv[argc] = s;
        argc += 1;
    }

    match parse_uname_args(&argv[..argc]) {
        Ok(UnameCmd::Help) => {
            out_str(UNAME_HELP);
            0
        }
        Ok(UnameCmd::Print(mask)) => {
            let mut out = [0u8; 64];
            let n = format_uname(mask, &mut out);
            out_bytes(&out[..n]);
            0
        }
        Err(bad) => {
            putstr("uname: ");
            putstr(bad);
            putstr(": invalid option\n");
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 16. kill (<pid | %job>)
// ---------------------------------------------------------------------------

pub fn kill() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    while argc < argv.len() {
        let Some(raw) = sos_app::arg(argc) else {
            break;
        };
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("kill: usage: kill <pid | %job_id>\n");
            return 1;
        };
        argv[argc] = s;
        argc += 1;
    }

    let target = match parse_kill_args(&argv[..argc]) {
        Ok(KillCmd::Help) => {
            out_str(KILL_HELP);
            return 0;
        }
        Ok(KillCmd::Kill(t)) => t,
        Err(()) => {
            putstr("kill: usage: kill <pid | %job_id>\n");
            return 1;
        }
    };

    let (kind, id) = match target {
        KillTarget::Pid(pid) => (KILL_TARGET_PID, pid as u32),
        KillTarget::Job(jid) => (KILL_TARGET_JOB, jid),
    };

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_KILL_JOB;
    msg.payload[1] = kind;
    msg.payload[4..8].copy_from_slice(&id.to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("kill: pm send failed\n");
        return 1;
    }
    let reply = client::wait_reply(PM_PID, CMD_KILL_JOB);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    let killed_pid = client::vu32(&reply, 8) as usize;
    match err {
        Error::Success => {
            out_str("kill: terminated pid ");
            out_u64(killed_pid as u64);
            out_str("\n");
            0
        }
        Error::CapDenied => {
            putstr("kill: ");
            putstr(argv[0]);
            putstr(": permission denied (protected system service)\n");
            1
        }
        Error::NotFound => {
            putstr("kill: ");
            putstr(argv[0]);
            putstr(": no such job\n");
            1
        }
        Error::InvalidPid => {
            putstr("kill: ");
            putstr(argv[0]);
            putstr(": no such process\n");
            1
        }
        other => {
            putstr("kill: ");
            putstr(argv[0]);
            putstr(": ");
            putstr(pm_err_name(other));
            putstr("\n");
            1
        }
    }
}

// ---------------------------------------------------------------------------
// 17. shutdown ([now | -h | --help])
// ---------------------------------------------------------------------------

pub fn shutdown() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    while argc < argv.len() {
        let Some(raw) = sos_app::arg(argc) else {
            break;
        };
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("shutdown: usage: shutdown [now | -h | --help]\n");
            return 2;
        };
        argv[argc] = s;
        argc += 1;
    }

    match parse_shutdown_args(&argv[..argc]) {
        Ok(ShutdownCmd::Help) => {
            out_str(SHUTDOWN_HELP);
            return 0;
        }
        Ok(ShutdownCmd::PowerOff) => {}
        Err(()) => {
            putstr("shutdown: usage: shutdown [now | -h | --help]\n");
            return 2;
        }
    }

    let msg = client::send_msg_mut();
    *msg = Message::new();
    msg.payload[0] = CMD_SYSTEM_SHUTDOWN;
    let serr = syscall::ipc_send(PM_PID, msg);
    if serr != Error::Success {
        putstr("shutdown: pm send failed\n");
        return 1;
    }
    // PM 收到 CMD_SYSTEM_SHUTDOWN 后直接中止所有用户进程并启动服务有序关机级联；
    // 若权限被拒则会收到错误回复。
    let reply = client::wait_reply(PM_PID, CMD_SYSTEM_SHUTDOWN);
    let err = syscall::err_of(client::vu32(&reply, 4) as usize);
    if err != Error::Success {
        putstr("shutdown: ");
        putstr(pm_err_name(err));
        putstr("\n");
        return 1;
    }
    0
}

fn lsdev_out_padded(text: &str, width: usize) {
    out_str(text);
    let len = text.len();
    if len < width {
        const SPACES: &[u8; 16] = b"                ";
        let mut rem = width - len;
        while rem > 0 {
            let chunk = rem.min(SPACES.len());
            let s = unsafe { core::str::from_utf8_unchecked(&SPACES[..chunk]) };
            out_str(s);
            rem -= chunk;
        }
    }
}

fn lsdev_fmt_u64(mut val: u64, buf: &mut [u8; 24]) -> &str {
    if val == 0 {
        buf[0] = b'0';
        return unsafe { core::str::from_utf8_unchecked(&buf[..1]) };
    }
    let mut pos = buf.len();
    while val > 0 {
        pos -= 1;
        buf[pos] = b'0' + (val % 10) as u8;
        val /= 10;
    }
    unsafe { core::str::from_utf8_unchecked(&buf[pos..]) }
}

fn lsdev_fmt_hex32(val: u32, buf: &mut [u8; 10]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    buf[0] = b'0';
    buf[1] = b'x';
    for i in 0..8 {
        let nib = ((val >> ((7 - i) * 4)) & 0xf) as usize;
        buf[2 + i] = HEX[nib];
    }
    unsafe { core::str::from_utf8_unchecked(&buf[..10]) }
}

fn lsdev_fmt_size(bytes: u32, buf: &mut [u8; 24]) -> &str {
    let mut dec = [0u8; 24];
    let (num, suffix) = if bytes >= 1024 * 1024 && (bytes % (1024 * 1024)) == 0 {
        ((bytes / (1024 * 1024)) as u64, "MiB")
    } else if bytes >= 1024 && (bytes % 1024) == 0 {
        ((bytes / 1024) as u64, "KiB")
    } else {
        (bytes as u64, "B")
    };
    let ds = lsdev_fmt_u64(num, &mut dec);
    let total = ds.len() + suffix.len();
    buf[..ds.len()].copy_from_slice(ds.as_bytes());
    buf[ds.len()..total].copy_from_slice(suffix.as_bytes());
    unsafe { core::str::from_utf8_unchecked(&buf[..total]) }
}

pub fn lsdev() -> u32 {
    let mut argv = [""; ARGC_MAX];
    let mut argc = 0usize;
    while argc < argv.len() {
        let Some(raw) = sos_app::arg(argc) else {
            break;
        };
        let Ok(s) = core::str::from_utf8(raw) else {
            putstr("lsdev: usage: lsdev [-v | --verbose | -h | --help]\n");
            return 2;
        };
        argv[argc] = s;
        argc += 1;
    }

    let verbose = match parse_lsdev_args(&argv[..argc]) {
        Ok(LsdevCmd::Help) => {
            out_str(LSDEV_HELP);
            return 0;
        }
        Ok(LsdevCmd::List { verbose }) => verbose,
        Err(()) => {
            putstr("lsdev: usage: lsdev [-v | --verbose | -h | --help]\n");
            return 2;
        }
    };

    let req = client::send_msg_mut();
    *req = Message::new();
    req.payload[0] = CMD_DEV_LIST;
    req.payload[1] = DEV_LIST_OP_SUMMARY;
    if syscall::ipc_send(PM_PID, req) != Error::Success {
        putstr("lsdev: pm send failed\n");
        return 1;
    }
    let sum_reply = client::wait_reply(PM_PID, CMD_DEV_LIST);
    let (summary, caller_ws) = match decode_dev_list_summary_reply(&sum_reply.payload) {
        Ok(v) => v,
        Err(err) => {
            putstr("lsdev: ");
            putstr(pm_err_name(err));
            putstr("\n");
            return 1;
        }
    };

    if verbose {
        out_str("IDX CLASS        MMIO        SIZE     IRQ  OWNER       DRIVER        IRQS      VER\n");
    } else {
        out_str("IDX CLASS        MMIO        SIZE     IRQ  OWNER       DRIVER        IRQS\n");
    }

    let mut idx = 0usize;
    while idx < summary.dev_count as usize {
        let req = client::send_msg_mut();
        *req = Message::new();
        req.payload[0] = CMD_DEV_LIST;
        req.payload[1] = DEV_LIST_OP_ENTRY;
        req.payload[4..8].copy_from_slice(&(idx as u32).to_le_bytes());
        if syscall::ipc_send(PM_PID, req) != Error::Success {
            putstr("lsdev: pm entry send failed\n");
            return 1;
        }
        let entry_reply = client::wait_reply(PM_PID, CMD_DEV_LIST);
        let (dev, driver_pid) = match decode_dev_list_entry_reply(&entry_reply.payload) {
            Ok(v) => v,
            Err(err) => {
                putstr("lsdev: ");
                putstr(pm_err_name(err));
                putstr("\n");
                return 1;
            }
        };

        let mut dec_buf = [0u8; 24];
        let mut hex_buf = [0u8; 10];
        let mut size_buf = [0u8; 24];
        let mut owner_buf = [0u8; 16];

        let idx_s = lsdev_fmt_u64(idx as u64, &mut dec_buf);
        lsdev_out_padded(idx_s, 4);
        lsdev_out_padded(dev_class_label(dev.dev_class), 13);
        let mmio_s = lsdev_fmt_hex32(dev.mmio_base, &mut hex_buf);
        lsdev_out_padded(mmio_s, 12);
        let size_s = lsdev_fmt_size(dev.mmio_size, &mut size_buf);
        lsdev_out_padded(size_s, 9);

        let mut irq_buf = [0u8; 24];
        let irq_s = if dev.irq == 0 {
            "-"
        } else {
            lsdev_fmt_u64(dev.irq as u64, &mut irq_buf)
        };
        lsdev_out_padded(irq_s, 5);

        let owner_s = if dev.owner_ws < shared::dev_info::DEV_OWNER_NONE {
            let mut ws_dec = [0u8; 24];
            let ws_s = lsdev_fmt_u64(dev.owner_ws as u64, &mut ws_dec);
            owner_buf[0] = b'w';
            owner_buf[1] = b's';
            owner_buf[2..2 + ws_s.len()].copy_from_slice(ws_s.as_bytes());
            unsafe { core::str::from_utf8_unchecked(&owner_buf[..2 + ws_s.len()]) }
        } else {
            dev_owner_label(dev.owner_ws)
        };
        lsdev_out_padded(owner_s, 12);

        let mut drv_buf = [0u8; 20];
        let driver_s = if dev.owner_ws == shared::dev_info::DEV_OWNER_HS {
            match dev.dev_class {
                shared::dev_info::DEV_CLASS_PLIC => "hs:plic",
                shared::dev_info::DEV_CLASS_UART => "hs:uart",
                _ => "hs",
            }
        } else if driver_pid != 0 {
            let prefix = if driver_pid == BLK_PID as u8 {
                b"blk(pid=" as &[u8]
            } else if driver_pid == NET_PID as u8 {
                b"net(pid=" as &[u8]
            } else {
                b"drv(pid=" as &[u8]
            };
            let mut p_dec = [0u8; 24];
            let ps = lsdev_fmt_u64(driver_pid as u64, &mut p_dec);
            drv_buf[..prefix.len()].copy_from_slice(prefix);
            let mut end = prefix.len();
            drv_buf[end..end + ps.len()].copy_from_slice(ps.as_bytes());
            end += ps.len();
            drv_buf[end] = b')';
            end += 1;
            unsafe { core::str::from_utf8_unchecked(&drv_buf[..end]) }
        } else if dev.owner_ws < shared::dev_info::DEV_OWNER_NONE {
            match dev.dev_class {
                shared::dev_info::DEV_CLASS_VIRTIO_BLK => "blk(other-ws)",
                shared::dev_info::DEV_CLASS_VIRTIO_NET => "net(other-ws)",
                _ => "-",
            }
        } else {
            "-"
        };
        lsdev_out_padded(driver_s, 14);

        let mut irqs_buf = [0u8; 24];
        let irqs_s = lsdev_fmt_u64(dev.irq_count as u64, &mut irqs_buf);
        if verbose {
            lsdev_out_padded(irqs_s, 10);
            if dev.version == 0 {
                out_str("-\n");
            } else {
                out_str("v");
                let mut ver_buf = [0u8; 24];
                out_str(lsdev_fmt_u64(dev.version as u64, &mut ver_buf));
                out_str("\n");
            }
        } else {
            out_str(irqs_s);
            out_str("\n");
        }
        idx += 1;
    }

    let mut b0 = [0u8; 24];
    let mut b1 = [0u8; 24];
    let mut b2 = [0u8; 24];
    let mut b3 = [0u8; 24];
    let mut b4 = [0u8; 24];
    out_str("fdt=");
    out_str(if summary.via_dtb { "dtb" } else { "fallback" });
    out_str(" cpus=");
    out_str(lsdev_fmt_u64(summary.cpu_count as u64, &mut b0));
    out_str(" ram=");
    out_str(lsdev_fmt_u64(summary.ram_mib as u64, &mut b1));
    out_str("MiB timebase=");
    out_str(lsdev_fmt_u64(summary.timebase_hz as u64, &mut b2));
    out_str("Hz ws=");
    out_str(lsdev_fmt_u64(caller_ws as u64, &mut b3));
    out_str(" devs=");
    out_str(lsdev_fmt_u64(summary.dev_count as u64, &mut b4));
    out_str("\n");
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
    match send_scoped_grant(&ScopedGrantReq {
        target_pid,
        rights,
        ttl_ms,
        max_depth,
        delegate: false,
        scope,
    }) {
        Ok(resolved) => {
            putstr("caps grant-path ");
            putstr(prefix);
            putstr(" -> ok (pid=");
            putdec(resolved);
            putstr(", rights=");
            puthex8(rights as usize);
            putstr(", depth=");
            putdec(max_depth as usize);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr("caps grant-path ");
            putstr(prefix);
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
    match send_scoped_revoke(target_pid, rights, &scope, false) {
        Ok(touched) => {
            putstr("caps revoke-path ");
            putstr(prefix);
            putstr(" -> ok (revoked=");
            putdec(touched);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr("caps revoke-path ");
            putstr(prefix);
            putstr(" -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            1
        }
    }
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
    match send_scoped_grant(&ScopedGrantReq {
        target_pid,
        rights,
        ttl_ms,
        max_depth,
        delegate: false,
        scope: GrantScope::ServiceTag(tag4),
    }) {
        Ok(resolved) => {
            putstr("caps grant-svc ");
            putstr(tag_s);
            putstr(" -> ok (pid=");
            putdec(resolved);
            putstr(", rights=");
            puthex8(rights as usize);
            putstr(", depth=");
            putdec(max_depth as usize);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr("caps grant-svc ");
            putstr(tag_s);
            putstr(" -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            1
        }
    }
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
    match send_scoped_revoke(target_pid, rights, &GrantScope::ServiceTag(tag4), false) {
        Ok(touched) => {
            putstr("caps revoke-svc ");
            putstr(tag_s);
            putstr(" -> ok (revoked=");
            putdec(touched);
            putstr(")\n");
            0
        }
        Err(e) => {
            putstr("caps revoke-svc ");
            putstr(tag_s);
            putstr(" -> ");
            putstr(pm_err_name(e));
            putstr("\n");
            1
        }
    }
}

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
fn check_grant_and_lease() -> u32 {
    // 1. ADR-T4: Verify delegated EndpointHandle from service-ipc-reg for NAME_VFS and NAME_PM.
    let mut self_pid = 0u16;
    for &(tag, expect_pid) in &[(NAME_VFS, 6usize), (NAME_PM, PM_PID)] {
        let req = client::send_msg_mut();
        *req = Message::new();
        encode_lookup_handle_req(&mut req.payload, tag);
        if syscall::ipc_send(IP_PID, req) != Error::Success {
            putstr("caps: check-grant lookup send failed\n");
            return 1;
        }
        let rep = client::wait_reply(IP_PID, CMD_LOOKUP);
        if self_pid == 0 {
            self_pid = rep.recver as u16;
        }
        let Ok(binding) = decode_lookup_reply(&rep.payload) else {
            putstr("caps: check-grant lookup decode failed\n");
            return 1;
        };
        let Some(slot) = binding.delegated_slot else {
            putstr("caps: check-grant missing delegated handle slot\n");
            return 1;
        };
        if binding.owner_pid != expect_pid || binding.kind != KIND_PROC {
            let _ = syscall::handle_drop(slot);
            putstr("caps: check-grant unexpected lookup binding\n");
            return 1;
        }
        let _ = syscall::handle_drop(slot);
    }
    if self_pid <= NET_PID as u16 {
        putstr("caps: check-grant invalid self pid\n");
        return 1;
    }

    // 2. ADR-T4: Zero-HPA BlockLease works, while spoofed foreign 2MiB HPA (0x8100_0000) is CapDenied.
    let mut vfs = Client::new();
    let mut branch_buf = [0u8; 32];
    let Ok((branch_len, _, _)) = vfs.overlay_status(&mut branch_buf) else {
        putstr("caps: check-grant overlay_status failed\n");
        return 1;
    };
    if branch_len == 0 || branch_len > branch_buf.len() {
        putstr("caps: check-grant invalid branch name\n");
        return 1;
    }
    let blk_ok = client::blk_io(
        BLK_CMD_READ,
        0,
        BlockLease::WIRE_GPA_CALLER_LEASE as usize,
        BLK_BUF_OFF,
    );
    if blk_ok != BLK_ERR_SUCCESS {
        putstr("caps: check-grant zero-HPA BlockLease blk_io failed\n");
        return 1;
    }
    // 0x8540_0000 位于 MM 物理帧池内且归属 PM_PID/顶层会话，非当前子进程所有；必须触发 CapDenied。
    let spoof_hpa = 0x8540_0000usize;
    if client::blk_io(BLK_CMD_READ, 0, spoof_hpa, 0) != BLK_ERR_CAP_DENIED {
        putstr("caps: check-grant blk foreign HPA spoof was not CapDenied\n");
        return 1;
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
            putstr("caps: check-grant net spoof probe send failed\n");
            return 1;
        };
        let nrep = client::wait_reply(npid, NET_CMD_IFCONFIG);
        if client::vu32(&nrep, 4) != NET_ERR_CAP_DENIED {
            putstr("caps: check-grant net foreign HPA spoof was not CapDenied\n");
            return 1;
        }
    }

    // 3. ADR-T5: PathPrefix VFS enforcement + sibling/traversal/whole-branch confinement.
    let _ = vfs.mkdir(b"/tmp/_cg_ok");
    let _ = vfs.mkdir(b"/tmp/_cg_no");
    if vfs.write(b"/tmp/_cg_ok/a.txt", b"seed-ok").is_err()
        || vfs.write(b"/tmp/_cg_no/b.txt", b"secret").is_err()
    {
        putstr("caps: check-grant tmp seed write failed\n");
        return 1;
    }
    if send_scoped_revoke(
        self_pid,
        CAP_FS_READ | CAP_FS_WRITE,
        &GrantScope::Any,
        false,
    )
    .is_err()
    {
        putstr("caps: check-grant self Any FS revoke failed\n");
        return 1;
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
        putstr("caps: check-grant narrow PathPrefix grant failed\n");
        return 1;
    }
    let mut rbuf = [0u8; 32];
    if vfs.write(b"/tmp/_cg_ok/a.txt", b"scoped-ok").is_err()
        || vfs.read(b"/tmp/_cg_ok/a.txt", &mut rbuf) != Ok(9)
        || &rbuf[..9] != b"scoped-ok"
    {
        putstr("caps: check-grant allowed PathPrefix R/W failed\n");
        return 1;
    }
    if vfs.read(b"/tmp/_cg_no/b.txt", &mut rbuf) != Err(VFS_ERR_CAP_DENIED) {
        putstr("caps: check-grant sibling path was not CapDenied\n");
        return 1;
    }
    if vfs.read(b"/tmp/_cg_ok/../_cg_no/b.txt", &mut rbuf) != Err(VFS_ERR_CAP_DENIED) {
        putstr("caps: check-grant '..' traversal path was not CapDenied\n");
        return 1;
    }
    if vfs.snapshot(b"cg_should_deny") != Err(VFS_ERR_CAP_DENIED) {
        putstr("caps: check-grant whole-branch snapshot under narrow prefix was not CapDenied\n");
        return 1;
    }

    // 4. ADR-T5: Monotonic narrowing delegation (widened scope & non-decreasing depth rejected; strict subset allowed).
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 1,
        delegate: true,
        scope: GrantScope::path_prefix(b"/tmp").unwrap(),
    }) != Err(Error::CapDenied)
    {
        putstr("caps: check-grant widened scope delegation was not CapDenied\n");
        return 1;
    }
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 2,
        delegate: true,
        scope: GrantScope::path_prefix(b"/tmp/_cg_ok/sub").unwrap(),
    }) != Err(Error::CapDenied)
    {
        putstr("caps: check-grant non-decreasing depth delegation was not CapDenied\n");
        return 1;
    }
    if send_scoped_grant(&ScopedGrantReq {
        target_pid: self_pid,
        rights: CAP_FS_READ,
        ttl_ms: 5_000,
        max_depth: 1,
        delegate: true,
        scope: GrantScope::path_prefix(b"/tmp/_cg_ok/sub").unwrap(),
    })
    .is_err()
    {
        putstr("caps: check-grant valid narrowed delegation failed\n");
        return 1;
    }

    // 5. ADR-T5: ServiceTag("net ") cross-service isolation.
    if send_scoped_revoke(self_pid, CAP_IPC_USE, &GrantScope::Any, false).is_err() {
        putstr("caps: check-grant self IPC_USE revoke failed\n");
        return 1;
    }
    if net_metrics_status() != NET_ERR_CAP_DENIED {
        putstr("caps: check-grant net without IPC_USE was not CapDenied\n");
        return 1;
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
    {
        putstr("caps: check-grant ServiceTag(stor) grant failed\n");
        return 1;
    }
    if net_metrics_status() != NET_ERR_CAP_DENIED {
        putstr("caps: check-grant ServiceTag(stor) leaked access to service-net\n");
        return 1;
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
        putstr("caps: check-grant ServiceTag(net) access failed\n");
        return 1;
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
        putstr("caps: check-grant restore self Any FS failed\n");
        return 1;
    }
    let _ = vfs.remove(b"/tmp/_cg_ok/a.txt");
    let _ = vfs.remove(b"/tmp/_cg_no/b.txt");
    let _ = vfs.remove(b"/tmp/_cg_ok");
    let _ = vfs.remove(b"/tmp/_cg_no");

    let orig_branch = &branch_buf[..branch_len];
    if vfs.fork_child(b"cg_rb_base").is_err() || vfs.rollback(b"cg_rb_base").is_err() {
        putstr("caps: check-grant fork cg_rb_base failed\n");
        return 1;
    }
    if vfs.write(b"/data/_cg_rb.txt", b"v1").is_err() || vfs.commit_overlay().is_err() {
        let _ = vfs.rollback(orig_branch);
        putstr("caps: check-grant commit v1 failed\n");
        return 1;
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
        let _ = vfs.rollback(orig_branch);
        putstr("caps: check-grant ephemeral grant failed\n");
        return 1;
    }
    if vfs.fork_child(b"cg_rb_v2").is_err()
        || vfs.rollback(b"cg_rb_v2").is_err()
        || vfs.write(b"/data/_cg_rb.txt", b"v2").is_err()
        || vfs.commit_overlay().is_err()
    {
        let _ = vfs.rollback(orig_branch);
        putstr("caps: check-grant commit v2 failed\n");
        return 1;
    }
    if send_scoped_revoke(self_pid, CAP_SAFE_ACCESS, &eph_scope, true) != Ok(1) {
        let _ = vfs.rollback(orig_branch);
        putstr("caps: check-grant revoke ephemeral grant failed\n");
        return 1;
    }
    if vfs.rollback(b"cg_rb_base").is_err() {
        let _ = vfs.rollback(orig_branch);
        putstr("caps: check-grant rollback cg_rb_base failed\n");
        return 1;
    }
    let rolled_back_v1 =
        vfs.read(b"/data/_cg_rb.txt", &mut rbuf) == Ok(2) && &rbuf[..2] == b"v1";
    let _ = vfs.rollback(orig_branch);
    let _ = vfs.trash_branch(b"cg_rb_v2");
    let _ = vfs.purge_trash(b"cg_rb_v2");
    let _ = vfs.trash_branch(b"cg_rb_base");
    let _ = vfs.purge_trash(b"cg_rb_base");
    if !rolled_back_v1 {
        putstr("caps: check-grant /data file did not roll back to v1\n");
        return 1;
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
            putstr("caps: check-grant post-rollback query send failed\n");
            return 1;
        }
        let qrep = client::wait_reply(PM_PID, CMD_CAP_QUERY_SCOPED);
        if decode_scoped_query_reply(&qrep.payload) != Err(Error::CapDenied) {
            putstr("caps: check-grant revoked grant resurrected after rollback\n");
            return 1;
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
            putstr("caps: check-grant CMD_CREATE probe send failed\n");
            return 1;
        }
        let crep = client::wait_reply(PM_PID, sos_services::protocol::CMD_CREATE);
        if client::vu32(&crep, 4) != Error::CapDenied as u32 {
            putstr("caps: check-grant legacy CMD_CREATE raw-HPA backdoor not blocked\n");
            return 1;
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
            putstr("caps: check-grant reserved-tag register probe send failed\n");
            return 1;
        }
        let rrep = client::wait_reply(
            sos_services::pm_protocol::IP_PID,
            sos_services::reg_protocol::CMD_REGISTER,
        );
        if client::vu32(&rrep, 4) != Error::CapDenied as u32 {
            putstr("caps: check-grant reserved system service tag hijack not blocked\n");
            return 1;
        }
    }

    putstr("caps: grant-ipc verified (handle-delegate=ok, hpa-spoof=CapDenied, path-prefix=ok, narrow-delegate=ok, svc-tag=ok, rollback-immunity=ok)\n");
    0
}
