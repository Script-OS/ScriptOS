//! `service-net` —— 常驻受监督网络渠道与用户态微协议栈服务（4 KiB W^X PIE，固定 PID 8）。
//!
//! 架构职责（契合 ScriptOS 设计哲学）：
//! - **零内核膨胀**：完整在 VU 用户态运行 L2 以太网渠道与 L3/L4/L7 微协议栈（ARP / IPv4 / ICMP /
//!   UDP-DNS / 单流 TCP + HTTP/1.x），`sos-kernel` 保持 25 个 syscall 零改动；
//! - **控制面与数据面严格分离**：40B IPC `Message` 仅传递操作码、偏移量与标量统计；帧载荷、网卡快照、
//!   DNS 域名与 HTTP 响应头/正文一律通过 2 MiB 共享工作块（`NET_CLIENT_SCRATCH_VA`）零拷贝传递；
//! - **双渠道透明切换（`Channel` 抽象）**：
//!   - `CHANNEL_VIRTIO`：真实 VirtIO-net legacy MMIO DMA 环驱动；
//!   - `CHANNEL_SIMULATED`：原始 L2 帧走 `rdtime` + Token Bucket 确定性限速回环（保持 `run net` 吞吐断言），
//!     ARP/IPv4 帧自动路由至内置零堆 `VirtualPeer` 虚拟网关/DNS/HTTP 对端；
//! - **能力门控与故障自愈**：非 `PM_PID` 调用方经 `service-pm` 校验 `CAP_IPC_USE` 租约（包进程禁止篡改全局网卡/IP/渠道配置）；
//!   支持 `caps supervise-fault net` 崩溃注入与监督树确定性重拉起自愈。

#![no_std]
#![no_main]

use core::cell::UnsafeCell;
use core::panic::PanicInfo;

#[path = "../net_state.rs"]
mod net_state;

use net::channel::{ChannelError, ChannelMetrics, TICKS_PER_SEC};
use net::proto::{
    FrameIo, NetEngine, StackError, ARP_CACHE_CAP, DNS_CACHE_CAP, DNS_NAME_MAX,
};
use net::simulated::SimulatedChannel;
use net::virtio::VirtioChannel;
use shared::{Error, Message};
use sos_services::cap_protocol::{CAP_IPC_USE, CMD_CAP_QUERY_SCOPED};
use sos_services::grant::{decode_scoped_query_reply, encode_scoped_query_req, QueryScope};
use sos_services::console::{klog, klog_dec, putdec, puthex, puthex_bytes, putstr};
use sos_services::mm_protocol::{CMD_MAP, PERM_RW};
use sos_services::net_protocol::{
    ArpSnapshotEntry, DnsSnapshotEntry, NetIfSnapshot, ARP_SNAPSHOT_CAP, CHANNEL_SIMULATED,
    CHANNEL_VIRTIO, CMD_DNS, CMD_HTTP, CMD_IFCONFIG, CMD_METRICS, CMD_PING, CMD_RECV, CMD_SEND,
    CMD_SHUTDOWN, CMD_SWITCH, DNS_NAME_SNAPSHOT_MAX, DNS_OP_RESOLVE, DNS_SNAPSHOT_CAP,
    ERR_BAD_CHANNEL, ERR_BUF_TOO_SMALL, ERR_CAP_DENIED, ERR_CONN_REFUSED, ERR_DEVICE,
    ERR_DNS_NXDOMAIN, ERR_INVALID_ARG, ERR_NET_DOWN, ERR_NOT_READY, ERR_PROTOCOL, ERR_SUCCESS,
    ERR_TIMEOUT, ERR_UNREACHABLE, GO_MAGIC, HTTP_METHOD_GET, HTTP_METHOD_HEAD, IFCFG_OP_FLUSH_ARP,
    IFCFG_OP_FLUSH_DNS, IFCFG_OP_GET, IFCFG_OP_SET_DNS, IFCFG_OP_SET_GW, IFCFG_OP_SET_IPV4,
    IFCFG_OP_SET_LINK, NAME_NET, NET_CLIENT_SCRATCH_VA, NET_DMA_VA, NET_MMIO_VA as NET_MMIO,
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

// ---- 可写状态块固定 VA 布局（位于 `NET_W_VA = 0x4040_0000..0x4060_0000` 2MiB 私有块内） ----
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
const STATE_VIRTIO_IRQ: usize = 0x4042_6014;
const ENGINE_STATE: usize = 0x4043_0000;
const HTTP_SCRATCH: usize = 0x4044_0000;
const HTTP_SCRATCH_CAP: usize = 0x4_0000; // 256 KiB 零堆 HTTP 组装暂存窗

const _: () = {
    assert!(core::mem::size_of::<VirtioChannel>() <= 0x1000);
    assert!(core::mem::size_of::<SimulatedChannel>() <= 0x1000);
    assert!(core::mem::size_of::<NetEngine>() <= 0x4000);
    assert!(HTTP_SCRATCH + HTTP_SCRATCH_CAP <= 0x4060_0000);
    assert!(ARP_CACHE_CAP == ARP_SNAPSHOT_CAP);
    assert!(DNS_CACHE_CAP == DNS_SNAPSHOT_CAP);
    assert!(DNS_NAME_MAX == DNS_NAME_SNAPSHOT_MAX);
};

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

#[inline]
fn ticks_from_ms(ms: u32, default_ms: u32) -> u64 {
    let clamped = if ms == 0 {
        default_ms
    } else {
        ms.clamp(50, 15_000)
    };
    u64::from(clamped) * (TICKS_PER_SEC / 1000)
}

fn virtio_drv() -> &'static mut VirtioChannel {
    unsafe { &mut *(VIRTIO_STATE as *mut VirtioChannel) }
}

fn sim_drv() -> &'static mut SimulatedChannel {
    unsafe { &mut *(SIM_STATE as *mut SimulatedChannel) }
}

fn net_engine() -> &'static mut NetEngine {
    unsafe { &mut *(ENGINE_STATE as *mut NetEngine) }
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

fn active_mac(channel: u32) -> [u8; 6] {
    match channel {
        CHANNEL_VIRTIO if state_read(STATE_VIRTIO_READY) != 0 => virtio_drv().mac_address(),
        _ => sim_drv().mac_address(),
    }
}

fn active_metrics(channel: u32) -> ChannelMetrics {
    match channel {
        CHANNEL_VIRTIO => virtio_drv().metrics(),
        CHANNEL_SIMULATED => sim_drv().metrics(),
        _ => ChannelMetrics::default(),
    }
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

fn engine_boot(channel: u32) {
    let mac = active_mac(channel);
    unsafe {
        core::ptr::write(ENGINE_STATE as *mut NetEngine, NetEngine::new());
    }
    net_engine().init(mac);
}

fn channel_name(ch: u32) -> &'static str {
    match ch {
        CHANNEL_VIRTIO => "virtio",
        CHANNEL_SIMULATED => "simulated",
        _ => "unknown",
    }
}

/// ADR-T5：向 `service-pm` 校验请求者是否持有覆盖 `ServiceTag("net ")` 的 `CAP_IPC_USE` 作用域化 Grant，
/// 并依据正交四元组 `Principal` 禁止包实例上下文（`pkg_id != 0`）篡改全局网卡配置。
fn check_net_cap(sender: usize, forbid_package: bool) -> bool {
    if sender == PM_PID {
        return true;
    }
    let mut req = Message::new();
    encode_scoped_query_req(
        &mut req.payload,
        sender as u16,
        CAP_IPC_USE,
        &QueryScope::ServiceTag(NAME_NET.to_le_bytes()),
    );
    if syscall::ipc_send(PM_PID, &req) != Error::Success {
        return false;
    }
    let rep = wait_peer_reply(PM_PID, CMD_CAP_QUERY_SCOPED);
    let Ok(qr) = decode_scoped_query_reply(&rep.payload) else {
        klog("[service-net] CapDenied: pid ");
        klog_dec(sender);
        klog(" lacks CAP_IPC_USE\n");
        return false;
    };
    if forbid_package && qr.principal.is_package_context() {
        klog("[service-net] CapDenied: package pid ");
        klog_dec(sender);
        klog(" cannot mutate NIC configuration\n");
        return false;
    }
    true
}

#[inline]
fn virtio_irq() -> usize {
    state_read(STATE_VIRTIO_IRQ) as usize
}

#[inline]
fn drain_virtio_irq(drv: &VirtioChannel, irq: usize) {
    if irq != 0 && drv.ack_interrupt() != 0 {
        let _ = syscall::irq_ack(irq);
    }
}

fn virtio_send_irq_aware(frame: &[u8]) -> Result<(), ChannelError> {
    let irq = virtio_irq();
    let drv = virtio_drv();
    if irq == 0 {
        return drv.send(frame);
    }
    let mut waits = 0usize;
    let res = drv.send_with_wait(frame, |d| {
        if d.ack_interrupt() != 0 {
            let _ = syscall::irq_ack(irq);
            return true;
        }
        if waits >= 4 {
            return false;
        }
        waits += 1;
        let (err, _) = syscall::irq_wait(irq, 200_000);
        let st = d.ack_interrupt();
        if err == Error::Success || st != 0 {
            let _ = syscall::irq_ack(irq);
        }
        true
    });
    drain_virtio_irq(drv, irq);
    res
}

fn virtio_recv_irq_aware(buf: &mut [u8]) -> Result<usize, ChannelError> {
    let irq = virtio_irq();
    let drv = virtio_drv();
    drain_virtio_irq(drv, irq);
    let res = drv.recv(buf);
    drain_virtio_irq(drv, irq);
    res
}

struct ActiveChannelIo {
    active: u32,
}

impl FrameIo for ActiveChannelIo {
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), StackError> {
        let res = match self.active {
            CHANNEL_VIRTIO => virtio_send_irq_aware(frame),
            CHANNEL_SIMULATED => sim_drv().send(frame),
            _ => Err(ChannelError::DeviceError),
        };
        res.map_err(map_stack_channel_err)
    }

    fn recv_frame(&mut self, buf: &mut [u8]) -> Result<Option<usize>, StackError> {
        let res = match self.active {
            CHANNEL_VIRTIO => virtio_recv_irq_aware(buf),
            CHANNEL_SIMULATED => sim_drv().recv(buf),
            _ => Err(ChannelError::DeviceError),
        };
        match res {
            Ok(n) => Ok(Some(n)),
            Err(ChannelError::NotReady) => Ok(None),
            Err(ChannelError::BufferTooSmall) => Err(StackError::BufferTooSmall),
            Err(ChannelError::DeviceError) => Err(StackError::DeviceError),
        }
    }

    fn wait_step(&mut self) {
        let irq = virtio_irq();
        if self.active == CHANNEL_VIRTIO && irq != 0 {
            let drv = virtio_drv();
            if drv.ack_interrupt() != 0 {
                let _ = syscall::irq_ack(irq);
                return;
            }
            let (err, _) = syscall::irq_wait(irq, 10_000);
            let st = drv.ack_interrupt();
            if err == Error::Success || st != 0 {
                let _ = syscall::irq_ack(irq);
            }
        } else {
            // 低功耗休眠 1ms（10,000 ticks @ 10MHz），避免轮询空转吃满宿主 CPU
            syscall::yield_wait(10_000);
        }
    }
}

fn map_stack_channel_err(e: ChannelError) -> StackError {
    match e {
        ChannelError::NotReady => StackError::Timeout,
        ChannelError::BufferTooSmall => StackError::BufferTooSmall,
        ChannelError::DeviceError => StackError::DeviceError,
    }
}

fn map_stack_err(e: StackError) -> u32 {
    match e {
        StackError::InvalidArg => ERR_INVALID_ARG,
        StackError::DeviceError => ERR_DEVICE,
        StackError::BufferTooSmall => ERR_BUF_TOO_SMALL,
        StackError::NetDown => ERR_NET_DOWN,
        StackError::Timeout => ERR_TIMEOUT,
        StackError::Unreachable => ERR_UNREACHABLE,
        StackError::DnsNxDomain => ERR_DNS_NXDOMAIN,
        StackError::ConnRefused => ERR_CONN_REFUSED,
        StackError::Protocol => ERR_PROTOCOL,
    }
}

pub fn rust_main() -> ! {
    let mut msg = Message::new();
    let (own_pid, go_channel, dma_hpa, net_irq) = loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            let recver = unsafe { core::ptr::read_volatile(&msg.recver as *const u32) } as usize;
            break (
                recver,
                payload_u32(&msg, 4),
                payload_u64(&msg, 8) as usize,
                payload_u32(&msg, 16),
            );
        }
    };

    net_state::initialize_state(dma_hpa as u64, |word, value| {
        state_write(
            STATE_VIRTIO_READY + word * core::mem::size_of::<u32>(),
            value,
        );
    });
    state_write(STATE_VIRTIO_IRQ, net_irq);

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
    engine_boot(active_channel);

    register_as_provider(own_pid);
    sos_services::schema::publish_schema(NAME_NET, own_pid, sos_services::schema::NET_OPS);
    klog("[service-net] ready (");
    klog(channel_name(active_channel));
    klog(", stack=eth/arp/ipv4/icmp/udp-dns/tcp-http)\n");

    loop {
        let msg = recv_msg_mut();
        if !inbox_recv(msg) {
            continue;
        }
        let mut owned = Message::new();
        owned.sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        owned.recver = unsafe { core::ptr::read_volatile(&msg.recver as *const u32) };
        for i in 0..32 {
            owned.payload[i] = unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(i)) };
        }
        let cmd = owned.payload[0];
        let sender = owned.sender as usize;
        match cmd {
            CMD_INJECT_FAULT if sender == PM_PID => unsafe {
                let _ = core::ptr::read_volatile(shared::USER_STACK_GUARD_VA as *const u8);
            },
            CMD_SEND => handle_send(&owned),
            CMD_RECV => handle_recv(&owned),
            CMD_METRICS => handle_metrics(&owned),
            CMD_SWITCH => handle_switch(&owned),
            CMD_IFCONFIG => handle_ifconfig(&owned),
            CMD_PING => handle_ping(&owned),
            CMD_DNS => handle_dns(&owned),
            CMD_HTTP => handle_http(&owned),
            CMD_SHUTDOWN => {
                if sender != PM_PID {
                    reply_to(sender, CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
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
        let mut owned = Message::new();
        owned.sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        owned.recver = unsafe { core::ptr::read_volatile(&msg.recver as *const u32) };
        for i in 0..32 {
            owned.payload[i] = unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(i)) };
        }
        let sender = owned.sender as usize;
        let cmd = owned.payload[0];
        if sender == PM_PID && cmd == CMD_EXIT_REQUEST {
            if state_read(STATE_VIRTIO_READY) != 0 {
                virtio_drv().quiesce();
                state_write(STATE_VIRTIO_READY, 0);
                klog("[service-net] graceful poweroff: virtio-net DMA quiesced\n");
            }
            syscall::process_exit();
        }
        match cmd {
            CMD_SEND => handle_send(&owned),
            CMD_RECV => handle_recv(&owned),
            CMD_METRICS => handle_metrics(&owned),
            CMD_SWITCH => handle_switch(&owned),
            CMD_IFCONFIG => handle_ifconfig(&owned),
            CMD_PING | CMD_DNS | CMD_HTTP => reply_to(sender, cmd, ERR_NET_DOWN, 0, 0),
            CMD_SHUTDOWN => {
                if sender != PM_PID {
                    reply_to(sender, CMD_SHUTDOWN, ERR_CAP_DENIED, 0, 0);
                }
            }
            _ => {}
        }
    }
}

/// ADR-T4：按真实发送者 `expected_owner` 映射客户端工作块；支持 `gpa == 0`（调用方 `BlockLease` 自动解析）。
fn mm_map_client(gpa: usize, expected_owner: usize) -> Result<(), u32> {
    let mut req = Message::new();
    req.payload[0] = CMD_MAP;
    req.payload[4..12].copy_from_slice(&(gpa as u64).to_le_bytes());
    req.payload[12..20].copy_from_slice(&(NET_CLIENT_SCRATCH_VA as u64).to_le_bytes());
    req.payload[20..28].copy_from_slice(&(PERM_RW as u64).to_le_bytes());
    req.payload[28..32].copy_from_slice(&(expected_owner as u32).to_le_bytes());
    if syscall::ipc_send(MM_PID, &req) != Error::Success {
        return Err(ERR_INVALID_ARG);
    }
    let rep = wait_peer_reply(MM_PID, CMD_MAP);
    let code = payload_u32(&rep, 4);
    if code == 0 {
        Ok(())
    } else if code == Error::CapDenied as u32 || code == Error::CapExpired as u32 {
        Err(ERR_CAP_DENIED)
    } else {
        Err(ERR_INVALID_ARG)
    }
}

fn handle_send(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_SEND, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if !net_engine().cfg.link_up && sender != PM_PID {
        reply_to(sender, CMD_SEND, ERR_NET_DOWN, 0, 0);
        return;
    }
    let client_gpa = payload_u64(msg, 4) as usize;
    let offset = payload_u32(msg, 12) as usize;
    let len = payload_u32(msg, 16) as usize;

    if len == 0 || len > FRAME_TMP_CAP || offset + len > 0x20_0000 {
        reply_to(sender, CMD_SEND, ERR_INVALID_ARG, 0, 0);
        return;
    }

    let (base_va, unmap_after) = if sender == PM_PID && client_gpa == 0 {
        (NET_SCRATCH_VA, false)
    } else {
        if let Err(err_code) = mm_map_client(client_gpa, sender) {
            reply_to(sender, CMD_SEND, err_code, 0, 0);
            return;
        }
        (NET_CLIENT_SCRATCH_VA, true)
    };
    copy_bytes(FRAME_TMP, base_va + offset, len);
    if unmap_after {
        let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);
    }

    let active = state_read(STATE_ACTIVE);
    let frame = unsafe { core::slice::from_raw_parts(FRAME_TMP as *const u8, len) };
    let send_err = match active {
        CHANNEL_VIRTIO => virtio_send_irq_aware(frame),
        CHANNEL_SIMULATED => sim_drv().send(frame),
        _ => Err(ChannelError::DeviceError),
    };
    let code = match send_err {
        Ok(()) => ERR_SUCCESS,
        Err(e) => map_err(e),
    };
    let tx = active_metrics(active).tx_frames;
    reply_to(sender, CMD_SEND, code, tx, 0);
}

fn handle_recv(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_RECV, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if !net_engine().cfg.link_up && sender != PM_PID {
        reply_to(sender, CMD_RECV, ERR_NET_DOWN, 0, 0);
        return;
    }
    let client_gpa = payload_u64(msg, 4) as usize;
    let offset = payload_u32(msg, 12) as usize;
    let max_len = payload_u32(msg, 16) as usize;

    if max_len == 0 || max_len > FRAME_TMP_CAP || offset + max_len > 0x20_0000 {
        reply_to(sender, CMD_RECV, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let active = state_read(STATE_ACTIVE);
    let frame = unsafe { core::slice::from_raw_parts_mut(FRAME_TMP as *mut u8, max_len) };
    let r = match active {
        CHANNEL_VIRTIO => virtio_recv_irq_aware(frame),
        CHANNEL_SIMULATED => sim_drv().recv(frame),
        _ => Err(ChannelError::DeviceError),
    };
    match r {
        Ok(len) => {
            let (base_va, unmap_after) = if sender == PM_PID && client_gpa == 0 {
                (NET_SCRATCH_VA, false)
            } else {
                if let Err(err_code) = mm_map_client(client_gpa, sender) {
                    reply_to(sender, CMD_RECV, err_code, 0, 0);
                    return;
                }
                (NET_CLIENT_SCRATCH_VA, true)
            };
            copy_bytes(base_va + offset, FRAME_TMP, len);
            if unmap_after {
                let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);
            }
            reply_to(sender, CMD_RECV, ERR_SUCCESS, len as u64, 0);
        }
        Err(e) => {
            reply_to(sender, CMD_RECV, map_err(e), 0, 0);
        }
    }
}

fn handle_metrics(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_METRICS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let active = state_read(STATE_ACTIVE);
    let m = active_metrics(active);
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
    let sender = msg.sender as usize;
    if !check_net_cap(sender, true) {
        reply_to(sender, CMD_SWITCH, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let target = payload_u32(msg, 4);
    let active = state_read(STATE_ACTIVE);
    match target {
        CHANNEL_VIRTIO => {
            if active == CHANNEL_VIRTIO && state_read(STATE_VIRTIO_READY) != 0 {
                reply_to(sender, CMD_SWITCH, ERR_SUCCESS, 0, 0);
                return;
            }
            if state_read(STATE_VIRTIO_READY) == 0 {
                let dma_hpa = state_read64(STATE_DMA_HPA) as usize;
                if !virtio_boot_try(dma_hpa) {
                    reply_to(sender, CMD_SWITCH, ERR_DEVICE, 0, 0);
                    return;
                }
            }
            state_write(STATE_ACTIVE, CHANNEL_VIRTIO);
            net_engine().cfg.mac = active_mac(CHANNEL_VIRTIO);
            net_engine().flush_arp();
        }
        CHANNEL_SIMULATED => {
            // 每次显式切入 simulated 渠道均重置回环队列与本轮统计，使 `run net` 多轮可重复断言。
            simulated_boot();
            state_write(STATE_ACTIVE, CHANNEL_SIMULATED);
            net_engine().cfg.mac = active_mac(CHANNEL_SIMULATED);
            net_engine().flush_arp();
        }
        _ => {
            reply_to(sender, CMD_SWITCH, ERR_BAD_CHANNEL, 0, 0);
            return;
        }
    }
    reply_to(sender, CMD_SWITCH, ERR_SUCCESS, 0, 0);
}

fn build_if_snapshot(active: u32, now: u64) -> NetIfSnapshot {
    let eng = net_engine();
    let m = active_metrics(active);
    let mut snap = NetIfSnapshot {
        active_channel: active,
        link_up: u8::from(eng.cfg.link_up),
        prefix_len: eng.cfg.prefix_len,
        mac: eng.cfg.mac,
        ipv4: eng.cfg.ipv4,
        gateway: eng.cfg.gateway,
        dns_server: eng.cfg.dns_server,
        mtu: eng.cfg.mtu,
        arp_count: 0,
        dns_count: 0,
        rx_frames: m.rx_frames,
        rx_bytes: m.rx_bytes,
        tx_frames: m.tx_frames,
        tx_bytes: m.tx_bytes,
        throughput_bps: m.throughput_bps(),
        drops: eng.counters.drops,
        arp_hits: eng.counters.arp_hits,
        arp_misses: eng.counters.arp_misses,
        icmp_rx: eng.counters.icmp_rx,
        icmp_tx: eng.counters.icmp_tx,
        dns_queries: eng.counters.dns_queries,
        tcp_conns: eng.counters.tcp_conns,
        _reserved: 0,
        arp_entries: [ArpSnapshotEntry::EMPTY; ARP_SNAPSHOT_CAP],
        dns_entries: [DnsSnapshotEntry::EMPTY; DNS_SNAPSHOT_CAP],
    };
    let mut ac = 0usize;
    for e in &eng.arp {
        if e.valid && ac < ARP_SNAPSHOT_CAP {
            snap.arp_entries[ac] = ArpSnapshotEntry {
                ip: e.ip,
                mac: e.mac,
                valid: 1,
                _pad: 0,
            };
            ac += 1;
        }
    }
    snap.arp_count = ac as u8;

    let mut dc = 0usize;
    for e in &eng.dns {
        if e.valid && now < e.expires_ticks && dc < DNS_SNAPSHOT_CAP {
            let rem = ((e.expires_ticks - now) / TICKS_PER_SEC) as u32;
            snap.dns_entries[dc] = DnsSnapshotEntry {
                ip: e.ip,
                ttl_secs: rem.max(1),
                name_len: e.name_len,
                valid: 1,
                _pad: [0; 2],
                name: e.name,
            };
            dc += 1;
        }
    }
    snap.dns_count = dc as u8;
    snap
}

fn handle_ifconfig(msg: &Message) {
    let sender = msg.sender as usize;
    let sub_op = msg.payload[1];
    let is_mutation = sub_op != IFCFG_OP_GET;
    if !check_net_cap(sender, is_mutation) {
        reply_to(sender, CMD_IFCONFIG, ERR_CAP_DENIED, 0, 0);
        return;
    }

    let active = state_read(STATE_ACTIVE);
    match sub_op {
        IFCFG_OP_GET => {
            let client_gpa = payload_u64(msg, 4) as usize;
            let data_off = payload_u32(msg, 20) as usize;
            let data_len = payload_u32(msg, 24) as usize;
            let snap = build_if_snapshot(active, now_ticks());
            let snap_size = core::mem::size_of::<NetIfSnapshot>();
            if data_len > 0 {
                if data_len < snap_size
                    || data_off.checked_add(snap_size).is_none_or(|end| end > 0x20_0000)
                {
                    reply_to(sender, CMD_IFCONFIG, ERR_INVALID_ARG, 0, 0);
                    return;
                }
                if let Err(err_code) = mm_map_client(client_gpa, sender) {
                    reply_to(sender, CMD_IFCONFIG, err_code, 0, 0);
                    return;
                }
                let raw = unsafe {
                    core::slice::from_raw_parts(
                        (&snap as *const NetIfSnapshot) as *const u8,
                        snap_size,
                    )
                };
                copy_bytes(NET_CLIENT_SCRATCH_VA + data_off, raw.as_ptr() as usize, snap_size);
                let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);
            }
            let val0 = u64::from(u32::from_be_bytes(snap.ipv4))
                | (u64::from(snap.prefix_len) << 32)
                | (u64::from(snap.link_up) << 40)
                | (u64::from(snap.active_channel) << 48);
            let val1 = (snap.rx_frames & 0xffff_ffff) | ((snap.tx_frames & 0xffff_ffff) << 32);
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, val0, val1);
        }
        IFCFG_OP_SET_LINK => {
            let up = msg.payload[2] != 0;
            net_engine().cfg.link_up = up;
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, u64::from(up), 0);
        }
        IFCFG_OP_SET_IPV4 => {
            let prefix = msg.payload[2];
            let ip = [msg.payload[16], msg.payload[17], msg.payload[18], msg.payload[19]];
            if prefix > 32 || ip == [0, 0, 0, 0] {
                reply_to(sender, CMD_IFCONFIG, ERR_INVALID_ARG, 0, 0);
                return;
            }
            let eng = net_engine();
            eng.cfg.ipv4 = ip;
            eng.cfg.prefix_len = prefix;
            eng.flush_arp();
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, u64::from(u32::from_be_bytes(ip)), 0);
        }
        IFCFG_OP_SET_GW => {
            let gw = [msg.payload[16], msg.payload[17], msg.payload[18], msg.payload[19]];
            let eng = net_engine();
            eng.cfg.gateway = gw;
            eng.flush_arp();
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, u64::from(u32::from_be_bytes(gw)), 0);
        }
        IFCFG_OP_SET_DNS => {
            let dns = [msg.payload[16], msg.payload[17], msg.payload[18], msg.payload[19]];
            net_engine().cfg.dns_server = dns;
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, u64::from(u32::from_be_bytes(dns)), 0);
        }
        IFCFG_OP_FLUSH_ARP => {
            net_engine().flush_arp();
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, 0, 0);
        }
        IFCFG_OP_FLUSH_DNS => {
            net_engine().flush_dns();
            reply_to(sender, CMD_IFCONFIG, ERR_SUCCESS, 0, 0);
        }
        _ => reply_to(sender, CMD_IFCONFIG, ERR_INVALID_ARG, 0, 0),
    }
}

fn handle_ping(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_PING, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let dst_ip = [msg.payload[4], msg.payload[5], msg.payload[6], msg.payload[7]];
    let ident = u16::from_le_bytes([msg.payload[8], msg.payload[9]]);
    let seq = u16::from_le_bytes([msg.payload[10], msg.payload[11]]);
    let timeout_ms = payload_u32(msg, 12);
    let payload_len = payload_u32(msg, 16) as usize;
    let timeout_ticks = ticks_from_ms(timeout_ms, 1000);

    let mut io = ActiveChannelIo {
        active: state_read(STATE_ACTIVE),
    };
    let rep = reply_msg_mut();
    *rep = Message::new();
    rep.payload[0] = CMD_PING;
    match net_engine().ping(
        dst_ip,
        ident,
        seq,
        payload_len,
        timeout_ticks,
        now_ticks,
        &mut io,
    ) {
        Ok(res) => {
            rep.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
            rep.payload[8..12].copy_from_slice(&res.rtt_us.to_le_bytes());
            rep.payload[12] = res.ttl;
            rep.payload[13..15].copy_from_slice(&res.reply_bytes.to_le_bytes());
            rep.payload[16..20].copy_from_slice(&res.src_ip);
        }
        Err(e) => {
            rep.payload[4..8].copy_from_slice(&map_stack_err(e).to_le_bytes());
        }
    }
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_dns(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_DNS, ERR_CAP_DENIED, 0, 0);
        return;
    }
    if msg.payload[1] != DNS_OP_RESOLVE {
        reply_to(sender, CMD_DNS, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let client_gpa = payload_u64(msg, 4) as usize;
    let host_off = payload_u32(msg, 12) as usize;
    let host_len = payload_u32(msg, 16) as usize;
    let override_srv = [msg.payload[20], msg.payload[21], msg.payload[22], msg.payload[23]];
    let timeout_ms = payload_u32(msg, 24);

    if host_len == 0
        || host_len > DNS_NAME_MAX
        || host_off.checked_add(host_len).is_none_or(|end| end > 0x20_0000)
    {
        reply_to(sender, CMD_DNS, ERR_INVALID_ARG, 0, 0);
        return;
    }
    if let Err(err_code) = mm_map_client(client_gpa, sender) {
        reply_to(sender, CMD_DNS, err_code, 0, 0);
        return;
    }
    let mut host_buf = [0u8; DNS_NAME_MAX];
    copy_bytes(
        host_buf.as_mut_ptr() as usize,
        NET_CLIENT_SCRATCH_VA + host_off,
        host_len,
    );
    let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);

    let timeout_ticks = ticks_from_ms(timeout_ms, 1500);
    let mut io = ActiveChannelIo {
        active: state_read(STATE_ACTIVE),
    };
    let rep = reply_msg_mut();
    *rep = Message::new();
    rep.payload[0] = CMD_DNS;
    match net_engine().resolve_dns(
        &host_buf[..host_len],
        override_srv,
        timeout_ticks,
        now_ticks,
        &mut io,
    ) {
        Ok(res) => {
            rep.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
            rep.payload[8..12].copy_from_slice(&res.ip);
            rep.payload[12..16].copy_from_slice(&res.ttl_secs.to_le_bytes());
            rep.payload[16..20].copy_from_slice(&res.rtt_us.to_le_bytes());
            rep.payload[20] = res.source;
        }
        Err(e) => {
            rep.payload[4..8].copy_from_slice(&map_stack_err(e).to_le_bytes());
        }
    }
    let _ = syscall::ipc_send(sender, rep);
}

fn handle_http(msg: &Message) {
    let sender = msg.sender as usize;
    if !check_net_cap(sender, false) {
        reply_to(sender, CMD_HTTP, ERR_CAP_DENIED, 0, 0);
        return;
    }
    let method = msg.payload[1];
    let is_head = match method {
        HTTP_METHOD_GET => false,
        HTTP_METHOD_HEAD => true,
        _ => {
            reply_to(sender, CMD_HTTP, ERR_INVALID_ARG, 0, 0);
            return;
        }
    };
    let client_gpa = payload_u64(msg, 4) as usize;
    let req_off = payload_u32(msg, 12) as usize;
    let req_len = payload_u32(msg, 16) as usize;
    let resp_off = payload_u32(msg, 20) as usize;
    let resp_cap = payload_u32(msg, 24) as usize;
    let port = u16::from_le_bytes([msg.payload[28], msg.payload[29]]);
    let timeout_div10 = u16::from_le_bytes([msg.payload[30], msg.payload[31]]);

    if !(2..=512).contains(&req_len)
        || resp_cap < 256
        || port == 0
        || req_off.checked_add(req_len).is_none_or(|end| end > 0x20_0000)
        || resp_off.checked_add(resp_cap).is_none_or(|end| end > 0x20_0000)
    {
        reply_to(sender, CMD_HTTP, ERR_INVALID_ARG, 0, 0);
        return;
    }

    if let Err(err_code) = mm_map_client(client_gpa, sender) {
        reply_to(sender, CMD_HTTP, err_code, 0, 0);
        return;
    }
    let mut req_meta = [0u8; 512];
    copy_bytes(
        req_meta.as_mut_ptr() as usize,
        NET_CLIENT_SCRATCH_VA + req_off,
        req_len,
    );
    let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);

    let Some(sep) = req_meta[..req_len].iter().position(|&b| b == 0) else {
        reply_to(sender, CMD_HTTP, ERR_INVALID_ARG, 0, 0);
        return;
    };
    let host = &req_meta[..sep];
    let path = &req_meta[sep + 1..req_len];
    if host.is_empty() || path.is_empty() {
        reply_to(sender, CMD_HTTP, ERR_INVALID_ARG, 0, 0);
        return;
    }

    let cap = resp_cap.min(HTTP_SCRATCH_CAP);
    let scratch = unsafe { core::slice::from_raw_parts_mut(HTTP_SCRATCH as *mut u8, cap) };
    let timeout_ms = if timeout_div10 == 0 {
        3000
    } else {
        u32::from(timeout_div10) * 10
    };
    let timeout_ticks = ticks_from_ms(timeout_ms, 3000);
    let mut io = ActiveChannelIo {
        active: state_read(STATE_ACTIVE),
    };

    let rep = reply_msg_mut();
    *rep = Message::new();
    rep.payload[0] = CMD_HTTP;
    match net_engine().http_request(
        is_head,
        host,
        port,
        path,
        scratch,
        timeout_ticks,
        now_ticks,
        &mut io,
    ) {
        Ok(res) => {
            let total_out = res.header_len.saturating_add(res.body_len).min(cap);
            if let Err(err_code) = mm_map_client(client_gpa, sender) {
                reply_to(sender, CMD_HTTP, err_code, 0, 0);
                return;
            }
            copy_bytes(NET_CLIENT_SCRATCH_VA + resp_off, HTTP_SCRATCH, total_out);
            let _ = syscall::unmap_block(NET_PID, NET_CLIENT_SCRATCH_VA);

            rep.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
            rep.payload[8..12].copy_from_slice(&u32::from(res.status_code).to_le_bytes());
            rep.payload[12..16].copy_from_slice(&(res.header_len as u32).to_le_bytes());
            rep.payload[16..20].copy_from_slice(&(res.body_len as u32).to_le_bytes());
            rep.payload[20..24].copy_from_slice(&res.rtt_us.to_le_bytes());
            rep.payload[24..28].copy_from_slice(&res.resolved_ip);
            rep.payload[28] = u8::from(res.truncated);
        }
        Err(e) => {
            rep.payload[4..8].copy_from_slice(&map_stack_err(e).to_le_bytes());
        }
    }
    let _ = syscall::ipc_send(sender, rep);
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

fn reply_to(sender: usize, cmd: u8, code: u32, value0: u64, value1: u64) {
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
