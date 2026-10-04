//! service-net —— 网络渠道服务（Task H，well-known pid 12，D16/D26/R7）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89C00000，QEMU loader 装配期装入，R|X），pm 经
//! process_create(源=cache 区 HPA) 运行期创建——与 exec/shell/blk 同模式
//! （D46/D49/D50；R7：H 场景在 MM 退出协议后触发，MAX_PROCS 13）。
//!
//! 进程形态约束（cache 区映像 R|X，零写入）：
//! - 映像区（VA 0x40000000..0x40200000）**零写入**——本进程零可变 static
//!   （.bss/.data 为空；net_entry.S 不清 bss、栈不进映像）；
//! - 可写状态块（VA 0x40400000..0x40600000）：栈 0x40400000..0x40404000
//!   （16KiB，向下生长）、recv/reply 缓冲 0x40404100/0x40404128、帧临时
//!   缓冲 0x40404150（2048B）、驱动状态区 0x40420000 起（virtio/simulated
//!   driver 实例 + simulated 回环缓冲 0x40422000，8×2048B）；
//! - DMA 块（VA 0x40A00000..0x40C00000）：virtio 描述符/avail/used 环 +
//!   RX/TX 帧缓冲池（布局见 net crate virtio 常量；设备寄存器写 HPA）。
//!   三块均 pm 经内核 map_block 映射（R7 阶段 1 六分配 + 创建后映射）。
//!
//! 行为（D16/D26）：
//! - GO（pm → net，payload[4..8]=初始渠道 id）后按渠道初始化驱动并打印
//!   证据行；virtio = MMIO magic/version/features/FEATURES_OK/MAC/DRIVER_OK。
//! - 渠道协议：CMD_SEND/CMD_RECV/CMD_METRICS/CMD_SWITCH/CMD_SHUTDOWN
//!   （协议布局见 lib.rs net_protocol）。
//! - **帧数据面（R7 裁决）**：客户端块（app 块）由 pm 经内核 map_block
//!   **预映射**进本进程根（NET_SCRATCH_VA）——CMD_SEND/RECV 直接经该 VA
//!   搬运，**不走 MM CMD_MAP/SCRATCH 流程**（MM 在 H 时刻已死）。请求里
//!   的 HPA 参数保留（协议兼容形态）但服务侧以预映射 VA 为准。
//! - 双驱动（同一渠道协议，热切换）：virtio = 真实设备 + 宿主 echo helper
//!   往返（L2 帧，QEMU socket 后端）；simulated = 内部回环 + rdtime 截止
//!   时间 + token bucket（真实延迟/限速/指标）。指标按驱动累计——切换不
//!   清指标（两轮渠道各自的吞吐断言数据源）。
//! - boot 注册 IPC-REG 进程 provider「net 」（D42 统一键空间）。
//! - shutdown（pm → net）：走 pm 退出协议（exit_request → 批准 → 内核
//!   exit；批准等待期间继续服务 1-4——D43 teardown 可读）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;

global_asm!(include_str!("../../net_entry.S"));

#[path = "../net_state.rs"]
mod net_state;

use net::channel::{Channel, ChannelError, ChannelMetrics};
use net::simulated::SimulatedChannel;
use net::virtio::{VirtioChannel, VIRTIO_MMIO_BASE};
use shared::{Error, Message};
use sos_services::console::{putdec, puthex, puthex_bytes, putstr};
use sos_services::net_protocol::{
    CHANNEL_SIMULATED, CHANNEL_VIRTIO, CMD_METRICS, CMD_RECV, CMD_SEND, CMD_SHUTDOWN, CMD_SWITCH,
    ERR_BAD_CHANNEL, ERR_BUF_TOO_SMALL, ERR_DEVICE, ERR_INVALID_ARG, ERR_NOT_READY, ERR_SUCCESS,
    GO_MAGIC, NAME_NET, NET_DMA_VA, NET_PID, NET_SCRATCH_VA,
};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::quiet;
use sos_services::reg_protocol::CMD_REGISTER;
use sos_services::syscall;

/// IPC-REG 的 well-known pid（注册目标）。
const IP_PID: usize = 3;

// ---- 可写状态块固定 VA 布局（与 net_protocol::NET_W_VA 互指） ----
/// recv 缓冲（固定 VA；本进程零可变 static——cache 区映像 R|X 无写）。
const RECV_MSG: usize = 0x4040_4100;
/// 回复缓冲（固定 VA）。
const REPLY_MSG: usize = 0x4040_4128;
/// 帧临时缓冲（2048B；send 数据面中转 / recv 出口缓冲）。
const FRAME_TMP: usize = 0x4040_4150;
/// 帧临时缓冲容量。
const FRAME_TMP_CAP: usize = 2048;
/// virtio 驱动实例（固定 VA；~1.1KiB 状态）。
const VIRTIO_STATE: usize = 0x4042_0000;
/// simulated 驱动实例（固定 VA）。
const SIM_STATE: usize = 0x4042_1000;
/// simulated 回环帧缓冲（8 × 2048B = 16KiB）。
const SIM_BUFS: usize = 0x4042_2000;
/// virtio 驱动就绪标志（u32）。
const STATE_VIRTIO_READY: usize = 0x4042_6000;
/// simulated 驱动就绪标志（u32）。
const STATE_SIM_READY: usize = 0x4042_6004;
/// 当前渠道 id（u32）。
const STATE_ACTIVE: usize = 0x4042_6008;
/// boot GO 的 DMA 块 HPA（u64——切回 virtio 时的设备重建参数）。
const STATE_DMA_HPA: usize = 0x4042_600C;

/// 时间源（rdtime ticks；syscall 10——注入 net crate 驱动的 clock closure）。
fn now_ticks() -> u64 {
    syscall::time()
}

/// virtio 驱动实例（固定 VA 可写状态区内；单 hart 顺序执行唯一使用者）。
fn virtio_drv() -> &'static mut VirtioChannel {
    // SAFETY：VIRTIO_STATE 位于可写状态块内（map_block 映射）；本进程
    // 单 hart 顺序执行（无并发访问路径）。
    unsafe { &mut *(VIRTIO_STATE as *mut VirtioChannel) }
}

/// simulated 驱动实例（同 virtio_drv 纪律）。
fn sim_drv() -> &'static mut SimulatedChannel {
    // SAFETY：同 virtio_drv。
    unsafe { &mut *(SIM_STATE as *mut SimulatedChannel) }
}

/// 状态区 u32 读（volatile——状态区为跨函数共享的固定 VA）。
fn state_read(addr: usize) -> u32 {
    // SAFETY：addr 为可写状态块内 4 对齐地址。
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

/// 状态区 u32 写（volatile）。
fn state_write(addr: usize, v: u32) {
    // SAFETY：同上。
    unsafe { core::ptr::write_volatile(addr as *mut u32, v) };
}

/// 状态区 u64 读（两个 volatile u32 组合）。
fn state_read64(addr: usize) -> u64 {
    (state_read(addr) as u64) | ((state_read(addr + 4) as u64) << 32)
}

/// 构造 virtio 驱动（就位构造 + MMIO 初始化 + 证据行）。失败 → PANIC spin
/// （禁止静默——设备初始化失败必须可见）。
fn virtio_boot(dma_hpa: usize) {
    if !net_state::valid_dma_hpa(dma_hpa) {
        putstr("[sos-services] service-net: PANIC: invalid virtio DMA HPA ");
        puthex(dma_hpa);
        putstr("\n");
        loop {}
    }
    // SAFETY：VIRTIO_STATE 位于可写状态块内；就位构造后立即 init。
    unsafe {
        core::ptr::write(
            VIRTIO_STATE as *mut VirtioChannel,
            VirtioChannel::new(VIRTIO_MMIO_BASE, NET_DMA_VA, dma_hpa, now_ticks),
        );
    }
    match virtio_drv().init() {
        Ok(()) => {}
        Err(e) => {
            let drv = virtio_drv();
            putstr("[sos-services] service-net: PANIC: virtio init failed (stage ");
            putdec(drv.init_stage as usize);
            putstr(", err ");
            putdec(e as usize);
            putstr(", version ");
            putdec(drv.version as usize);
            putstr(", device ");
            putdec(drv.device_id as usize);
            putstr(")\n");
            // 平台事实探针：QEMU virt 机 virtio-mmio 槽（DTB 实证 0x1000
            // 间距、8 槽）逐槽读 magic/version/device——定位真实网卡槽
            for slot in 0..8u32 {
                let base = VIRTIO_MMIO_BASE + slot as usize * 0x1000;
                // SAFETY：MMIO 区（0x10000000..0x10200000）已映射；槽内寄存器读。
                let magic = unsafe { core::ptr::read_volatile(base as *const u32) };
                let ver = unsafe { core::ptr::read_volatile((base + 4) as *const u32) };
                let dev = unsafe { core::ptr::read_volatile((base + 8) as *const u32) };
                putstr("[sos-services] service-net: virtio slot ");
                putdec(slot as usize);
                putstr(" @ ");
                puthex(base);
                putstr(": magic ");
                puthex(magic as usize);
                putstr(", version ");
                putdec(ver as usize);
                putstr(", device ");
                putdec(dev as usize);
                putstr("\n");
            }
            putstr("[sos-services] service-net: PANIC spin\n");
            loop {}
        }
    }
    let drv = virtio_drv();
    if !quiet() {
        putstr("[sos-services] service-net: virtio mmio ");
        puthex(drv.mmio);
        putstr(" magic 0x74726976, version ");
        putdec(drv.version as usize);
        putstr(" (legacy, QEMU 11 measured), device id ");
        putdec(drv.device_id as usize);
        putstr(" (net), features 0x");
        puthex(drv.features_lo as usize);
        putstr(", MAC ");
        puthex_bytes(&drv.mac);
        putstr(" (config 0x100, D16)\n");
        putstr("[sos-services] service-net: virtio legacy flow: GuestPageSize 4096 + QueueAlign + QueuePFN queues rx0/tx1 num 128, DRIVER_OK (QEMU 11 Version=1 measured, D16)\n");
    }
    state_write(STATE_VIRTIO_READY, 1);
}

/// 构造 simulated 驱动（无设备初始化——回环 + 延迟/限速在 recv 表达）。
fn simulated_boot() {
    // SAFETY：SIM_STATE 位于可写状态块内；就位构造。
    unsafe {
        core::ptr::write(
            SIM_STATE as *mut SimulatedChannel,
            SimulatedChannel::new(SIM_BUFS, now_ticks),
        );
    }
    state_write(STATE_SIM_READY, 1);
    if !quiet() {
        putstr("[sos-services] service-net: simulated channel ready (loopback bufs + rdtime deadline + token bucket, D26)\n");
    }
}

/// 当前渠道名（日志用；纯 ASCII）。
fn channel_name(ch: u32) -> &'static str {
    match ch {
        CHANNEL_VIRTIO => "virtio",
        CHANNEL_SIMULATED => "simulated",
        _ => "unknown",
    }
}

/// 服务入口（net_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] service-net: boot at VA 0x40000000 (pid 12, well-known network channel service; image from package cache 0x89C00000 R|X, D16/D26)\n");

    // 等 pm 的 GO（三块映射后发送；GO 到达即映射已就位）。
    // payload 经 volatile 读取（跨 ecall 纪律，见 blk payload_u32 注释）。
    let mut msg = Message::new();
    let (go_channel, dma_hpa) = loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == GO_MAGIC {
            break (payload_u32(&msg, 4), payload_u64(&msg, 8) as usize);
        }
    };
    if !quiet() {
        putstr("[sos-services] service-net: go received — channel ");
        putdec(go_channel as usize);
        putstr(" (");
        putstr(channel_name(go_channel));
        putstr("), dma block HPA ");
        puthex(dma_hpa);
        putstr(" (R7: client block pre-mapped at VA ");
        puthex(NET_SCRATCH_VA);
        putstr(")\n");
    }
    // 状态块来自复用的 MM 池，先清全部 flags/旧地址，再保存 GO 的 DMA HPA。
    net_state::initialize_state(dma_hpa as u64, |word, value| {
        state_write(
            STATE_VIRTIO_READY + word * core::mem::size_of::<u32>(),
            value,
        );
    });

    // 初始渠道驱动；simulated 驱动无条件构造（纯数据结构初始化、无设备
    // 交互——switch 热切换的目标面）
    simulated_boot();
    match go_channel {
        CHANNEL_VIRTIO => virtio_boot(dma_hpa),
        CHANNEL_SIMULATED => {}
        other => {
            putstr("[sos-services] service-net: PANIC: unknown go channel ");
            putdec(other as usize);
            putstr(", spin\n");
            loop {}
        }
    }
    state_write(STATE_ACTIVE, go_channel);

    // D42（统一键空间）：注册自身为进程 provider「net 」。
    register_as_provider();

    if !quiet() {
        putstr("[sos-services] service-net: recv loop (send/recv/metrics/switch/shutdown; frame data plane via pre-mapped client block, D16)\n");
    }
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-net: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        match cmd {
            CMD_SEND => handle_send(msg),
            CMD_RECV => handle_recv(msg),
            CMD_METRICS => handle_metrics(msg),
            CMD_SWITCH => handle_switch(msg),
            CMD_SHUTDOWN => {
                if !quiet() {
                    putstr("[sos-services] service-net: shutdown received from pm — pm exit protocol (D43)\n");
                }
                let mut req = Message::new();
                req.payload[0] = CMD_EXIT_REQUEST;
                let send_err = syscall::ipc_send(PM_PID, &req);
                if !quiet() {
                    putstr(
                        "[sos-services] service-net: exit_request sent to service-pm (pid 1), err ",
                    );
                    putdec(send_err as usize);
                    putstr("\n");
                }
                wait_exit_approval();
            }
            other => {
                putstr("[sos-services] service-net: unknown command ");
                putdec(other as usize);
                putstr(" — ignored\n");
            }
        }
    }
}

/// D42：注册自身为进程 provider「net 」（pid 12，系统级）。
fn register_as_provider() {
    let mut req = Message::new();
    req.payload[0] = CMD_REGISTER;
    req.payload[4..8].copy_from_slice(&NAME_NET.to_le_bytes());
    req.payload[8..12].copy_from_slice(&(NET_PID as u32).to_le_bytes());
    let err = syscall::ipc_send(IP_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] service-net: provider register send failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    loop {
        let reply = recv_reply();
        let cmd = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if cmd == CMD_REGISTER {
            let reply_err = payload_u32(&reply, 4);
            if reply_err != 0 {
                putstr("[sos-services] service-net: provider register FAIL err ");
                putdec(reply_err as usize);
                putstr("\n");
                loop {}
            }
            break;
        }
        if !quiet() {
            putstr("[sos-services] service-net: unexpected message during provider register (payload[0]=");
            putdec(reply.payload[0] as usize);
            putstr(") — ignored\n");
        }
    }
    if !quiet() {
        putstr("[sos-services] service-net: registered provider 'net ' (pid 12) — unified key space (D42), D16 channel service\n");
    }
}

/// 等 pm 批准并退出；期间继续服务 send/recv/metrics/switch（D43 teardown 可读）。
fn wait_exit_approval() -> ! {
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            putstr("[sos-services] service-net: recv error ");
            putdec(err as usize);
            putstr(" — continue\n");
            continue;
        }
        // 批准判别含 sender==pm（防御性加固：编号空间与服务命令正交）。
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            if !quiet() {
                putstr("[sos-services] service-net: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            }
            syscall::process_exit();
        }
        match cmd {
            CMD_SEND => handle_send(msg),
            CMD_RECV => handle_recv(msg),
            CMD_METRICS => handle_metrics(msg),
            CMD_SWITCH => handle_switch(msg),
            other => {
                if !quiet() {
                    putstr("[sos-services] service-net: command ");
                    putdec(other as usize);
                    putstr(" during exit approval wait — ignored\n");
                }
            }
        }
    }
}

/// 命令 1：send（offset, len）——客户端块预映射 VA → 帧临时缓冲 → 渠道 TX。
/// 请求 [4..12]=客户端块 HPA u64（R7：参数保留、服务侧以预映射 VA 为准）、
/// [12..16]=块内 offset u32、[16..20]=帧长 u32。回复 [4..8]=err、
/// [8..16]=tx_frames u64。
fn handle_send(msg: &Message) {
    let offset = payload_u32(msg, 12) as usize;
    let len = payload_u32(msg, 16) as usize;

    if len == 0 || len > FRAME_TMP_CAP || offset + len > 0x20_0000 {
        putstr("[sos-services] service-net: send offset/len InvalidArg (");
        putdec(offset);
        putstr(", ");
        putdec(len);
        putstr(")\n");
        reply(CMD_SEND, ERR_INVALID_ARG, 0, 0);
        return;
    }
    // 数据面：客户端块预映射 VA（R7）→ 帧临时缓冲，逐字节 volatile
    copy_bytes(FRAME_TMP, NET_SCRATCH_VA + offset, len);
    let active = state_read(STATE_ACTIVE);
    // SAFETY：帧临时缓冲位于可写状态块内；len 已校验 ≤ FRAME_TMP_CAP。
    let frame = unsafe { core::slice::from_raw_parts(FRAME_TMP as *const u8, len) };
    let send_err = match active {
        CHANNEL_VIRTIO => virtio_drv().send(frame),
        CHANNEL_SIMULATED => sim_drv().send(frame),
        _ => Err(ChannelError::DeviceError),
    };
    let code = match send_err {
        Ok(()) => ERR_SUCCESS,
        Err(e) => {
            // 设备错误诊断（平台事实调试）：转储 desc[0]/avail/used/状态
            if e == ChannelError::DeviceError {
                let dma = NET_DMA_VA;
                putstr("[sos-services] service-net: DIAG tx desc0 addr_lo=");
                puthex(unsafe { core::ptr::read_volatile(dma as *const u32) } as usize);
                putstr(" len=");
                putdec(unsafe { core::ptr::read_volatile((dma + 8) as *const u32) } as usize);
                putstr(" flags=");
                putdec(unsafe { core::ptr::read_volatile((dma + 12) as *const u32) } as usize);
                putstr(" avail_idx=");
                putdec(unsafe { core::ptr::read_volatile((dma + 0x802) as *const u16) } as usize);
                putstr(" used_idx=");
                putdec(unsafe { core::ptr::read_volatile((dma + 0x906) as *const u16) } as usize);
                putstr(" pfn_readback=");
                putdec(unsafe {
                    core::ptr::read_volatile((VIRTIO_MMIO_BASE + 7 * 0x1000 + 0x40) as *const u32)
                } as usize);
                putstr(" dev_status=");
                putdec(unsafe {
                    core::ptr::read_volatile((VIRTIO_MMIO_BASE + 7 * 0x1000 + 0x70) as *const u32)
                } as usize);
                putstr("\n");
            }
            map_err(e)
        }
    };
    let tx = match active {
        CHANNEL_VIRTIO => virtio_drv().metrics().tx_frames,
        CHANNEL_SIMULATED => sim_drv().metrics().tx_frames,
        _ => 0,
    };
    if !quiet() {
        putstr("[sos-services] service-net: send frame ");
        putdec(len);
        putstr("B via channel ");
        putstr(channel_name(active));
        putstr(" -> err ");
        putdec(code as usize);
        putstr(" (tx ");
        putdec(tx as usize);
        putstr(" frames)\n");
    }
    reply(CMD_SEND, code, tx, 0);
}

/// 命令 2：recv（offset, max_len）——渠道 RX → 帧临时缓冲 → 客户端块预映射
/// VA。回复 [4..8]=err（NotReady → ERR_NOT_READY，调用方重试）、
/// [8..16]=帧长 u64。
fn handle_recv(msg: &Message) {
    let offset = payload_u32(msg, 12) as usize;
    let max_len = payload_u32(msg, 16) as usize;

    if max_len == 0 || max_len > FRAME_TMP_CAP || offset + max_len > 0x20_0000 {
        putstr("[sos-services] service-net: recv offset/len InvalidArg (");
        putdec(offset);
        putstr(", ");
        putdec(max_len);
        putstr(")\n");
        reply(CMD_RECV, ERR_INVALID_ARG, 0, 0);
        return;
    }
    let active = state_read(STATE_ACTIVE);
    // SAFETY：帧临时缓冲位于可写状态块内。
    let frame = unsafe { core::slice::from_raw_parts_mut(FRAME_TMP as *mut u8, max_len) };
    let r = match active {
        CHANNEL_VIRTIO => virtio_drv().recv(frame),
        CHANNEL_SIMULATED => sim_drv().recv(frame),
        _ => Err(ChannelError::DeviceError),
    };
    match r {
        Ok(len) => {
            copy_bytes(NET_SCRATCH_VA + offset, FRAME_TMP, len);
            let rx = match active {
                CHANNEL_VIRTIO => virtio_drv().metrics().rx_frames,
                CHANNEL_SIMULATED => sim_drv().metrics().rx_frames,
                _ => 0,
            };
            if !quiet() {
                putstr("[sos-services] service-net: recv frame ");
                putdec(len);
                putstr("B via channel ");
                putstr(channel_name(active));
                putstr(" (rx ");
                putdec(rx as usize);
                putstr(" frames)\n");
            }
            reply(CMD_RECV, ERR_SUCCESS, len as u64, 0);
        }
        Err(e) => {
            let code = map_err(e);
            reply(CMD_RECV, code, 0, 0);
        }
    }
}

/// 命令 3：metrics——当前渠道累计指标。回复 [8..16]=throughput_bps、
/// [16..24]=rx_bytes、[24..28]=rx_frames u32；完整指标行打印
/// 服务日志（run.sh 判定 + pm 断言的数据源）。
fn handle_metrics(msg: &Message) {
    let active = state_read(STATE_ACTIVE);
    let m = match active {
        CHANNEL_VIRTIO => virtio_drv().metrics(),
        CHANNEL_SIMULATED => sim_drv().metrics(),
        _ => ChannelMetrics::default(),
    };
    if !quiet() {
        putstr("[sos-services] service-net: metrics channel ");
        putstr(channel_name(active));
        putstr(": tx_frames=");
        putdec(m.tx_frames as usize);
        putstr(" rx_frames=");
        putdec(m.rx_frames as usize);
        putstr(" tx_bytes=");
        putdec(m.tx_bytes as usize);
        putstr(" rx_bytes=");
        putdec(m.rx_bytes as usize);
        putstr(" elapsed_ticks=");
        putdec(m.elapsed_ticks() as usize);
        putstr(" throughput_bps=");
        putdec(m.throughput_bps() as usize);
        putstr("\n");
    }
    let reply = reply_msg_mut();
    *reply = Message::new();
    reply.payload[0] = CMD_METRICS;
    reply.payload[4..8].copy_from_slice(&ERR_SUCCESS.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&m.throughput_bps().to_le_bytes());
    reply.payload[16..24].copy_from_slice(&m.rx_bytes.to_le_bytes());
    reply.payload[24..28].copy_from_slice(&(m.rx_frames as u32).to_le_bytes());
    send_reply(msg, reply);
}

/// 命令 4：switch（目标渠道 id）——热切换驱动（app 零修改，D26）。
/// 请求 [4..8]=目标渠道 u32。回复 [4..8]=err。
fn handle_switch(msg: &Message) {
    let target = payload_u32(msg, 4);
    let active = state_read(STATE_ACTIVE);
    if target == active {
        if !quiet() {
            putstr("[sos-services] service-net: switch -> channel ");
            putdec(target as usize);
            putstr(" (no-op, already active)\n");
        }
        reply(CMD_SWITCH, ERR_SUCCESS, 0, 0);
        return;
    }
    match target {
        CHANNEL_VIRTIO => {
            if state_read(STATE_VIRTIO_READY) == 0 {
                // 切回 virtio：以 boot GO 的 DMA 块 HPA 重建 + 初始化（R7 场景
                // 不切回——通用语义完整保留）
                let dma_hpa = state_read64(STATE_DMA_HPA) as usize;
                if !net_state::valid_dma_hpa(dma_hpa) {
                    putstr(
                        "[sos-services] service-net: switch -> virtio rejected invalid DMA HPA ",
                    );
                    puthex(dma_hpa);
                    putstr("\n");
                    reply(CMD_SWITCH, ERR_DEVICE, 0, 0);
                    return;
                }
                virtio_boot(dma_hpa);
            }
            state_write(STATE_ACTIVE, CHANNEL_VIRTIO);
        }
        CHANNEL_SIMULATED => {
            if state_read(STATE_SIM_READY) == 0 {
                simulated_boot();
            }
            state_write(STATE_ACTIVE, CHANNEL_SIMULATED);
        }
        other => {
            putstr("[sos-services] service-net: switch -> unknown channel ");
            putdec(other as usize);
            putstr(" = ErrBadChannel\n");
            reply(CMD_SWITCH, ERR_BAD_CHANNEL, 0, 0);
            return;
        }
    }
    if !quiet() {
        putstr("[sos-services] service-net: switch -> channel ");
        putdec(target as usize);
        putstr(" (");
        putstr(channel_name(target));
        putstr(") (hot driver swap, D26)\n");
    }
    reply(CMD_SWITCH, ERR_SUCCESS, 0, 0);
}

/// ChannelError → 服务错误码。
fn map_err(e: ChannelError) -> u32 {
    match e {
        ChannelError::NotReady => ERR_NOT_READY,
        ChannelError::BufferTooSmall => ERR_BUF_TOO_SMALL,
        ChannelError::DeviceError => ERR_DEVICE,
    }
}

/// 逐字节 volatile 搬运（dst ← src；运行时地址参数）。#[inline(never)] 布局
/// 隔离纵深（blk copy_bytes 同款纪律，J4 先例）。
#[inline(never)]
fn copy_bytes(dst: usize, src: usize, len: usize) {
    for i in 0..len {
        // SAFETY：dst/src 为已映射块内运行时地址（调用方校验）。
        unsafe {
            core::ptr::write_volatile(
                (dst + i) as *mut u8,
                core::ptr::read_volatile((src + i) as *const u8),
            );
        }
    }
}

/// 回复：payload[0]=命令回显、[4..8]=err、[8..16]=值 0、[16..24]=值 1。
fn reply(cmd: u8, code: u32, value0: u64, value1: u64) {
    let sender =
        unsafe { core::ptr::read_volatile(&(*(RECV_MSG as *const Message)).sender as *const u32) }
            as usize;
    let reply = reply_msg_mut();
    *reply = Message::new();
    reply.payload[0] = cmd;
    reply.payload[4..8].copy_from_slice(&code.to_le_bytes());
    reply.payload[8..16].copy_from_slice(&value0.to_le_bytes());
    reply.payload[16..24].copy_from_slice(&value1.to_le_bytes());
    let err = syscall::ipc_send(sender, reply);
    if err != Error::Success {
        putstr("[sos-services] service-net: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

/// 向 msg.sender 回复（handle_metrics 用）。
fn send_reply(msg: &Message, reply: &Message) {
    let sender = msg.sender as usize;
    let err = syscall::ipc_send(sender, reply);
    if err != Error::Success {
        putstr("[sos-services] service-net: reply send failed err ");
        putdec(err as usize);
        putstr("\n");
    }
}

/// Message.payload 的 4 字节对齐 offset 读 u32（volatile 跨 ecall 纪律——
/// Task I payload_u32 同病类，见 service_pm 注释）。
fn payload_u32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 为 4 对齐（4/8/12/16/20）；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合）。
fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
}

/// 等待并校验回复（payload[0] 应回显命令；由调用方按需再校验）。
fn recv_reply() -> Message {
    let reply = reply_msg_mut();
    let err = syscall::ipc_recv(reply);
    if err != Error::Success {
        putstr("[sos-services] service-net: reply recv failed err ");
        putdec(err as usize);
        putstr("\n");
        loop {}
    }
    *reply
}

#[inline]
fn recv_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(RECV_MSG as *mut Message) }
}

#[inline]
fn reply_msg_mut() -> &'static mut Message {
    // SAFETY：固定 VA 的可写区块；本进程唯一使用者（单 hart 顺序执行）。
    unsafe { &mut *(REPLY_MSG as *mut Message) }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    putstr("[sos-services] service-net PANIC: ");
    if let Some(location) = info.location() {
        putstr(location.file());
        putstr(":");
        putdec(location.line() as usize);
    } else {
        putstr("unknown location");
    }
    putstr(" — spin (visible via watchdog)\n");
    loop {}
}
