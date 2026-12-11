//! `service-net` —— 常驻受监督网络渠道服务（4 KiB W^X PIE，固定 PID 8）。
//!
//! 职责：
//! - 统一管理双网络渠道驱动并支持零停机热切换（`CMD_SWITCH`）：
//!   - `CHANNEL_VIRTIO`：真实 VirtIO-net legacy MMIO 驱动（QEMU `-netdev socket` TCP 回环或跨实例 UDP 隧道）；
//!   - `CHANNEL_SIMULATED`：确定性内存回环 + `rdtime` 截止时间 + Token Bucket 限速渠道（无 VirtIO-net 的工作区自动回退）；
//! - 帧数据面零拷贝/共享块映射：
//!   - `client_gpa == 0`：直接使用 `PM` 预映射在 `NET_SCRATCH_VA` (`0x40C0_0000`) 的共享块（兼容 `run net` 往返自检）；
//!   - `client_gpa != 0`：按需经 `service-mm` `CMD_MAP` 将调用方 2 MiB 工作块瞬时映射至 `NET_CLIENT_SCRATCH_VA`
//!     (`0x50E0_0000`) 完成 L2 以太网帧（如 `ETHERTYPE_LORE_SYNC = 0x88B6`）搬运并立即解映射；
//! - 支持 F5 服务监督树故障注入与崩溃后确定性恢复。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

#[path = "../net_state.rs"]
mod net_state;

use net::channel::{ChannelError, ChannelMetrics};
use net::simulated::SimulatedChannel;
use net::virtio::VirtioChannel;
use shared::{Error, Message};
use sos_services::console::{klog, putdec, puthex, puthex_bytes, putstr};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::net_protocol::{
    CHANNEL_SIMULATED, CHANNEL_VIRTIO, CMD_METRICS, CMD_RECV, CMD_SEND, CMD_SHUTDOWN, CMD_SWITCH,
    ERR_BAD_CHANNEL, ERR_BUF_TOO_SMALL, ERR_CAP_DENIED, ERR_DEVICE, ERR_INVALID_ARG, ERR_NOT_READY,
    ERR_SUCCESS, GO_MAGIC, NAME_NET, NET_CLIENT_SCRATCH_VA, NET_DMA_VA, NET_MMIO_VA as NET_MMIO,
    NET_PID, NET_SCRATCH_VA,
};
use sos_services::pm_protocol::{CMD_INJECT_FAULT, IP_PID, MM_PID, PM_PID};
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::syscall;

#[cfg(all(target_arch = "riscv64", target_os = "none"))]
#[export_name = "_start"]
pub extern "C" fn __service_entry() -> ! {
    rust_main()
}

// ---- 可写状态块固定 VA 布局（与 net_protocol::NET_W_VA 互指） ----
const RECV_MSG: usize = 0x4040_4100;
const REPLY_MSG: usize = 0x4040_4128;
const FRAME_TMP: usize = 0x4040_4150;
const FRAME_TMP_CAP: usize = 2048;
const VIRTIO_STATE: usize = 0x4042_0000;
const SIM_STATE: usize = 0x4042_1000;
const SIM_BUFS: usize = 0x4042_2000;
const STATE_VIRTIO_READY: usize = 0x4042_6000;
const STATE_SIM_READY: usize = 0x4042_6004;
const STATE_ACTIVE: usize = 0x4042_6008;
const STATE_DMA_HPA: usize = 0x4042_600C;

struct PendingQueue {
    msgs: [Message; 8],
    len: usize,
}

struct InboxCell(UnsafeCell<PendingQueue>);
unsafe impl Sync for InboxCell {}
static INBOX: InboxCell = InboxCell(UnsafeCell::new(PendingQueue {
    msgs: [Message::new(); 8],
    len: 0,
}));

fn inbox_recv(out: &mut Message) -> bool {
    unsafe {
        let q = &mut *INBOX.0.get();
        if q.len > 0 {
            *out = q.msgs[0];
            q.msgs.copy_within(1..q.len, 0);
            q.len -= 1;
            return true;
        }
    }
    syscall::ipc_recv(out) == Error::Success
}

fn wait_peer_reply(peer: usize, cmd: u8) -> Message {
    loop {
        let mut msg = Message::new();
        if syscall::ipc_recv(&mut msg) != Error::Success {
            continue;
        }
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
        let op = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender == peer && op == cmd {
            return msg;
        }
        unsafe {
            let q = &mut *INBOX.0.get();
            if q.len < q.msgs.len() {
                q.msgs[q.len] = msg;
                q.len += 1;
            }
        }
    }
}

fn now_ticks() -> u64 {
    syscall::time()
}

fn virtio_drv() -> &'static mut VirtioChannel {
    unsafe { &mut *(VIRTIO_STATE as *mut VirtioChannel) }
}

fn sim_drv() -> &'static mut SimulatedChannel {
    unsafe { &mut *(SIM_STATE as *mut SimulatedChannel) }
}

fn state_read(addr: usize) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

fn state_write(addr: usize, v: u32) {
    unsafe { core::ptr::write_volatile(addr as *mut u32, v) };
}

fn state_read64(addr: usize) -> u64 {
    (state_read(addr) as u64) | ((state_read(addr + 4) as u64) << 32)
}

/// 尝试构造并初始化 VirtIO-net legacy MMIO 驱动；无设备（如 `ws >= 1`）时安全返回 `false` 以便回退至模拟渠道。
fn virtio_boot_try(dma_hpa: usize) -> bool {
    if !net_state::valid_dma_hpa(dma_hpa) {
        return false;
    }
    unsafe {
        core::ptr::write(
            VIRTIO_STATE as *mut VirtioChannel,
            VirtioChannel::new(NET_MMIO, NET_DMA_VA, dma_hpa, now_ticks),
        );
    }
    if virtio_drv().init().is_err() {
        state_write(STATE_VIRTIO_READY, 0);
        return false;
    }
    let drv = virtio_drv();
    if !quiet() {
        putstr("[sos-services] service-net: virtio mmio ");
        puthex(drv.mmio);
        putstr(" magic 0x74726976, version ");
        putdec(drv.version as usize);
        putstr(", device id ");
        putdec(drv.device_id as usize);
        putstr(", MAC ");
        puthex_bytes(&drv.mac);
        putstr("\n");
    }
    state_write(STATE_VIRTIO_READY, 1);
    true
}

fn simulated_boot() {
    unsafe {
        core::ptr::write(
            SIM_STATE as *mut SimulatedChannel,
            SimulatedChannel::new(SIM_BUFS, now_ticks),
        );
    }
    state_write(STATE_SIM_READY, 1);
}

fn channel_name(ch: u32) -> &'static str {
    match ch {
        CHANNEL_VIRTIO => "virtio",
        CHANNEL_SIMULATED => "simulated",
        _ => "unknown",
    }
}

pub fn rust_main() -> ! {
    let mut msg = Message::new();
    let (own_pid, go_channel, dma_hpa) = loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            let recver = unsafe { core::ptr::read_volatile(&msg.recver as *const u32) } as usize;
            break (recver, payload_u32(&msg, 4), payload_u64(&msg, 8) as usize);
        }
    };

    net_state::initialize_state(dma_hpa as u64, |word, value| {
        state_write(
            STATE_VIRTIO_READY + word * core::mem::size_of::<u32>(),
            value,
        );
    });

    simulated_boot();
    let active_channel = match go_channel {
        CHANNEL_VIRTIO => {
            if virtio_boot_try(dma_hpa) {
                CHANNEL_VIRTIO
            } else {
                klog("[service-net] virtio unavailable, falling back to simulated channel\n");
                CHANNEL_SIMULATED
            }
        }
        CHANNEL_SIMULATED => CHANNEL_SIMULATED,
        _ => CHANNEL_SIMULATED,
    };
    state_write(STATE_ACTIVE, active_channel);

    register_as_provider(own_pid);
    sos_services::schema::publish_schema(NAME_NET, own_pid, sos_services::schema::NET_OPS);
    klog("[service-net] ready (");
    klog(channel_name(active_channel));
    klog(")\n");

    loop {
        let msg = recv_msg_mut();
        if !inbox_recv(msg) {
            continue;
        }
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
        match cmd {
            CMD_INJECT_FAULT if sender == PM_PID => unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            },
            CMD_SEND => handle_send(msg),
            CMD_RECV => handle_recv(msg),
            CMD_METRICS => handle_metrics(msg),
            CMD_SWITCH => handle_switch(msg),
            CMD_SHUTDOWN => {
                if sender != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                    continue;
                }
                let mut req = Message::new();
                req.payload[0] = CMD_EXIT_REQUEST;
                let _ = syscall::ipc_send(PM_PID, &req);
                wait_exit_approval();
            }
            other => {
                if !quiet() {
                    putstr("[sos-services] service-net: unknown command ");
                    putdec(other as usize);
                    putstr(" — ignored\n");
                }
            }
        }
    }
}

fn register_as_provider(own_pid: usize) {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_NET.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(own_pid as u32).to_le_bytes());
    if syscall::ipc_send(IP_PID, &req) != Error::Success {
        putstr("[service-net] provider register send failed\n");
        loop {}
    }
    let reply = wait_peer_reply(IP_PID, CMD_REGISTER);
    if payload_u32(&reply, 4) != 0 {
        putstr("[service-net] provider register rejected\n");
        loop {}
    }
}

fn wait_exit_approval() -> ! {
    loop {
        let msg = recv_msg_mut();
        if !inbox_recv(msg) {
            continue;
        }
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) } as usize;
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender == PM_PID && cmd == CMD_EXIT_REQUEST {
            syscall::process_exit();
        }
        match cmd {
            CMD_SEND => handle_send(msg),
            CMD_RECV => handle_recv(msg),
            CMD_METRICS => handle_metrics(msg),
            CMD_SWITCH => handle_switch(msg),
            CMD_SHUTDOWN => {
                if sender != PM_PID {
                    reply(CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                }
            }
            _ => {}
        }
    }
}

fn mm_map_client(gpa: usize) -> bool {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(gpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(NET_CLIENT_SCRATCH_VA as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(PERM_RW as u64).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return false;
    }
    let rep = wait_peer_reply(MM_PID, CMD_MAP);
    payload_u32(&rep, 4) == 0
}

fn handle_send(msg: &Message) {
    let client_gpa = payload_u64(msg, 4) as usize;
    let offset = payload_u32(msg, 12) as usize;
    let len = payload_u32(msg, 16) as usize;

    if len == 0 || len > FRAME_TMP_CAP || offset + len > 0x20_0000 {
        reply(CMD_SEND, ERR_INVALID_ARG, 0, 0);
        return;
    }

    let base_va = if client_gpa == 0 {
        NET_SCRATCH_VA
    } else if mm_map_client(client_gpa) {
        NET_CLIENT_SCRATCH_VA
    } else {
        reply(CMD_SEND, ERR_INVALID_ARG, 0, 0);
        return;
    };
    copy_bytes(FRAME_TMP, base_va + offset, len);
    if client_gpa != 0 {
        let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);
    }

    let active = state_read(STATE_ACTIVE);
    let frame = unsafe { core::slice::from_raw_parts(FRAME_TMP as *const u8, len) };
    let send_err = match active {
        CHANNEL_VIRTIO => virtio_drv().send(frame),
        CHANNEL_SIMULATED => sim_drv().send(frame),
        _ => Err(ChannelError::DeviceError),
    };
    let code = match send_err {
        Ok(()) => ERR_SUCCESS,
        Err(e) => map_err(e),
    };
    let tx = match active {
        CHANNEL_VIRTIO => virtio_drv().metrics().tx_frames,
        CHANNEL_SIMULATED => sim_drv().metrics().tx_frames,
        _ => 0,
    };
    reply(CMD_SEND, code, tx, 0);
}

fn handle_recv(msg: &Message) {
    let client_gpa = payload_u64(msg, 4) as usize;
    let offset = payload_u32(msg, 12) as usize;
    let max_len = payload_u32(msg, 16) as usize;

    if max_len == 0 || max_len > FRAME_TMP_CAP || offset + max_len > 0x20_0000 {
        reply(CMD_RECV, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let active = state_read(STATE_ACTIVE);
    let frame = unsafe { core::slice::from_raw_parts_mut(FRAME_TMP as *mut u8, max_len) };
    let r = match active {
        CHANNEL_VIRTIO => virtio_drv().recv(frame),
        CHANNEL_SIMULATED => sim_drv().recv(frame),
        _ => Err(ChannelError::DeviceError),
    };
    match r {
        Ok(len) => {
            let base_va = if client_gpa == 0 {
                NET_SCRATCH_VA
            } else if mm_map_client(client_gpa) {
                NET_CLIENT_SCRATCH_VA
            } else {
                reply(CMD_RECV, ERR_INVALID_ARG, 0, 0);
                return;
            };
            copy_bytes(base_va + offset, FRAME_TMP, len);
            if client_gpa != 0 {
                let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);
            }
            reply(CMD_RECV, ERR_SUCCESS, len as u64, 0);
        }
        Err(e) => {
            reply(CMD_RECV, map_err(e), 0, 0);
        }
    }
}

fn handle_metrics(msg: &Message) {
    let active = state_read(STATE_ACTIVE);
    let m = match active {
        CHANNEL_VIRTIO => virtio_drv().metrics(),
        CHANNEL_SIMULATED => sim_drv().metrics(),
        _ => ChannelMetrics::default(),
    };
    let reply = reply_msg_mut();
    *reply = Message::new();
    reply.payload[0] = CMD_METRICS;
    reply.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&m.throughput_bps().to_le_bytes());
    reply.payload[16..24].copy_from_slice(&m.rx_bytes.to_le_bytes());
    reply.payload[24..28].copy_from_slice(&(m.rx_frames as u32).to_le_bytes());
    send_reply(msg, reply);
}

fn handle_switch(msg: &Message) {
    let target = payload_u32(msg, 4);
    let active = state_read(STATE_ACTIVE);
    match target {
        CHANNEL_VIRTIO => {
            if active == CHANNEL_VIRTIO && state_read(STATE_VIRTIO_READY) != 0 {
                reply(CMD_SWITCH, ERR_SUCCESS, 0, 0);
                return;
            }
            if state_read(STATE_VIRTIO_READY) == 0 {
                let dma_hpa = state_read64(STATE_DMA_HPA) as usize;
                if !virtio_boot_try(dma_hpa) {
                    reply(CMD_SWITCH, ERR_DEVICE, 0, 0);
                    return;
                }
            }
            state_write(STATE_ACTIVE, CHANNEL_VIRTIO);
        }
        CHANNEL_SIMULATED => {
            // 每次显式切入 simulated 渠道均重置回环队列与本轮统计，使 `run net` 多轮可重复断言。
            simulated_boot();
            state_write(STATE_ACTIVE, CHANNEL_SIMULATED);
        }
        _ => {
            reply(CMD_SWITCH, ERR_BAD_CHANNEL, 0, 0);
            return;
        }
    }
    reply(CMD_SWITCH, ERR_SUCCESS, 0, 0);
}

fn map_err(e: ChannelError) -> u32 {
    match e {
        ChannelError::NotReady => ERR_NOT_READY,
        ChannelError::BufferTooSmall => ERR_BUF_TOO_SMALL,
        ChannelError::DeviceError => ERR_DEVICE,
    }
}

#[inline(never)]
fn copy_bytes(dst: usize, src: usize, len: usize) {
    for i in 0..len {
        unsafe {
            core::ptr::write_volatile(
                (dst + i) as *mut u8,
                core::ptr::read_volatile((src + i) as *const u8),
            );
        }
    }
}

fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    let sender =
        unsafe { core::ptr::read_volatile(&(*(RECV_MSG as *const Message)).sender as *const u32) }
            as usize;
    let rep = reply_msg_mut();
    *rep = Message::new();
    rep.payload[0] = cmd;
    rep.payload[4..8].copy_from_slice(&code.to_le_bytes());
    rep.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    rep.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    let _ = syscall::ipc_send(sender, rep);
}

fn send_reply(msg: &Message, rep: &Message) {
    let sender = msg.sender as usize;
    let _ = syscall::ipc_send(sender, rep);
}

fn payload_u32(msg: &Message, off: usize) -> u32 {
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

#[inline]
fn recv_msg_mut() -> &'static mut Message {
    unsafe { &mut *(RECV_MSG as *mut Message) }
}

#[inline]
fn reply_msg_mut() -> &'static mut Message {
    unsafe { &mut *(REPLY_MSG as *mut Message) }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[service-net] PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr("\n");
    loop {}
}
