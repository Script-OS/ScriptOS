//! net-test —— 网络渠道测试 app（Task H，D16/D26/R7）。
//!
//! VU 用户态进程：独立 Sv39 根（E5）；**映像位于共享包 cache 区**
//! （HPA 0x89E00000，QEMU loader 装配期装入，R|X——进程对映像区零写入、
//! 零可变 static）。可写状态位于独立 MM 区块（VA 0x40400000..0x40600000：
//! 栈 0x40400000..0x40404000、recv/reply 缓冲、帧发送区 0x40408000
//! （8×1024B）、帧接收区 0x4040A000（8×1024B））。**同一 app 块两轮复用**
//! （R7：app1 退出后 pm 保留块、app2 创建后重新 map_block 进 app2 根）。
//!
//! 行为（每轮，GO 语义两轮相同——渠道选择在服务侧，app 零修改，D26）：
//! ① 构造 8 帧（14B 以太头：dst/src MAC + EtherType 0x88B5 + 1010B 确定性
//!    pattern——byte i of frame j = (j*67 + i*13 + 0x42) & 0xFF）写入发送区；
//! ② 逐帧 CMD_SEND（offset/len；HPA 参数填 0——R7 预映射 VA，服务侧忽略）
//!    → 等回复 err=0；
//! ③ 逐帧 CMD_RECV → NotReady 重试（yield 间隔，有界）→ 写接收区；
//! ④ RX 按完整帧内容关联到唯一 TX，按 send 调用→匹配 echo 计算样本；
//! ⑤ CMD_METRICS → 当前渠道吞吐与计数；
//! ⑥ RESULT → pm（round_ok + rx_bytes + throughput_bps + frames + echo 样本）；
//! ⑦ exit_request → 批准 → process_exit（watch 已清 → 无死亡记录）。
//!
//! 帧数据面纪律：帧字节经服务预映射 VA 搬运（禁止 IPC 消息流冒充——
//! payload 只带 offset/len 元数据）。

#![no_std]
#![no_main]

use core::arch::global_asm;
use core::panic::PanicInfo;
use net::echo::EchoSamples;

global_asm!(include_str!("../../app_entry.S"));

use shared::{Error, Message};
use sos_services::console::{putdec, putstr};
use sos_services::net_protocol::{
    APP_GO_MAGIC, APP_RESULT_MAGIC, APP_RX_OFF, APP_TX_OFF, CMD_METRICS, CMD_RECV, CMD_SEND,
    ERR_NOT_READY, ERR_SUCCESS, FRAMES_PER_ROUND, FRAME_LEN, NET_PID,
};
use sos_services::pm_protocol::PM_PID;
use sos_services::protocol::CMD_EXIT_REQUEST;
use sos_services::syscall;

/// 可写块基址（app 块）。
const W_BASE: usize = 0x4040_0000;
/// recv 缓冲（固定 VA）。
const RECV_MSG: usize = 0x4040_4100;
/// 回复缓冲（固定 VA）。
const REPLY_MSG: usize = 0x4040_4128;
/// recv 重试上限（NotReady 重试的失败可见边界；simulated 最坏帧间距
/// ~2.7s / 片 50ms ≈ 54 次 × 8 帧，20000 余量充足）。
const RECV_RETRY_MAX: usize = 20000;
/// 轮次失败码（byte-exact 校验破坏）。
const ROUND_ERR_MISMATCH: u32 = 0xE1;
/// 轮次失败码（服务返回非预期错误）。
const ROUND_ERR_SERVICE: u32 = 0xE2;
/// 轮次失败码（recv 重试耗尽）。
const ROUND_ERR_RETRY: u32 = 0xE3;

/// 帧头（14B）：dst MAC（QEMU virtio-net 缺省 MAC 52:54:00:12:34:56）、
/// src MAC（02:00:00:00:00:01）、EtherType 0x88B5（POC 私有 L2 协议）。
const DST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
const SRC_MAC: [u8; 6] = [0x02, 0x00, 0x00, 0x00, 0x00, 0x01];
const ETHERTYPE: u16 = 0x88B5;

/// 服务入口（app_entry.S 设置栈后调用；不返回）。
#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    putstr("[sos-services] net-test: boot at VA 0x40000000 (app image from package cache 0x89E00000 R|X, D16)\n");

    // 等 pm 的 GO（可写块映射后发送；GO 语义两轮相同——渠道选择在服务侧）
    let mut msg = Message::new();
    loop {
        let err = syscall::ipc_recv(&mut msg);
        let magic = unsafe { core::ptr::read_volatile(msg.payload.as_ptr() as *const u32) };
        if err == Error::Success && magic == APP_GO_MAGIC {
            break;
        }
    }
    putstr("[sos-services] net-test: go received — channel round via service-net (pid 12), 8 frames x 1024B (D26)\n");

    // ① 构造 8 帧到发送区（确定性 pattern；接收区清零）
    build_frames();
    let expected: [&[u8]; FRAMES_PER_ROUND] = core::array::from_fn(|i| {
        // SAFETY: the mapped app block holds all eight initialized TX frames for this round.
        unsafe {
            core::slice::from_raw_parts(
                (W_BASE + APP_TX_OFF + i * FRAME_LEN) as *const u8,
                FRAME_LEN,
            )
        }
    });
    let mut samples = EchoSamples::<FRAMES_PER_ROUND>::new();

    // ② 逐帧 send
    let mut round_ok: u32 = 0;
    for i in 0..FRAMES_PER_ROUND {
        samples.sent(i, syscall::time() as u64);
        let code = round_send(i);
        if code != ERR_SUCCESS {
            putstr("[sos-services] net-test: send frame ");
            putdec(i);
            putstr(" -> err ");
            putdec(code as usize);
            putstr(" (service error)\n");
            round_ok = ROUND_ERR_SERVICE;
            break;
        }
    }

    // ③ 逐帧 recv（NotReady → yield 重试，有界）
    if round_ok == 0 {
        for i in 0..FRAMES_PER_ROUND {
            if !round_recv(i) {
                round_ok = ROUND_ERR_RETRY;
                break;
            }
            // RX bytes were written by another process before its IPC reply.
            let mut frame = [0u8; FRAME_LEN];
            for (offset, byte) in frame.iter_mut().enumerate() {
                // SAFETY: round_recv checked the exact length in the mapped RX slot.
                *byte = unsafe {
                    core::ptr::read_volatile(
                        (W_BASE + APP_RX_OFF + i * FRAME_LEN + offset) as *const u8,
                    )
                };
            }
            if samples
                .received(&frame, &expected, syscall::time() as u64)
                .is_none()
            {
                round_ok = ROUND_ERR_MISMATCH;
                break;
            }
        }
    }

    // ④ 每个 RX 已按完整帧内容与唯一 TX 身份关联，顺序可与发送不同。
    if round_ok == 0 && samples.count() != FRAMES_PER_ROUND {
        round_ok = ROUND_ERR_MISMATCH;
    }

    // ⑤ 指标查询（当前渠道累计；RESULT 数据源）
    let (throughput, rx_frames) = query_metrics();
    let rx_bytes = rx_frames as u64 * FRAME_LEN as u64;

    if round_ok == 0 {
        putstr("[sos-services] net-test: round complete - 8 frames x 1024B byte-exact, rx_bytes ");
        putdec(rx_bytes as usize);
        putstr(", throughput_bps ");
        putdec(throughput as usize);
        putstr(", echo_samples ");
        putdec(samples.count());
        putstr(", avg_send_call_to_echo_ticks ");
        putdec(samples.avg_ticks().unwrap_or(0) as usize);
        putstr("\n");
    } else {
        putstr("[sos-services] net-test: round FAILED (code ");
        putdec(round_ok as usize);
        putstr(")\n");
    }

    // ⑥ RESULT → pm
    let result = reply_msg_mut();
    *result = Message::new();
    result.payload[0..4].copy_from_slice(&APP_RESULT_MAGIC.to_le_bytes());
    result.payload[4..8].copy_from_slice(&round_ok.to_le_bytes());
    result.payload[8..16].copy_from_slice(&rx_bytes.to_le_bytes());
    result.payload[16..24].copy_from_slice(&throughput.to_le_bytes());
    result.payload[24..28].copy_from_slice(&(rx_frames as u32).to_le_bytes());
    result.payload[28..32].copy_from_slice(&(samples.count() as u32).to_le_bytes());
    result.payload[32..40].copy_from_slice(&samples.avg_ticks().unwrap_or(0).to_le_bytes());
    let serr = syscall::ipc_send(PM_PID, result);
    putstr("[sos-services] net-test: RESULT sent to pm (round_ok ");
    putdec(round_ok as usize);
    putstr("), err ");
    putdec(serr as usize);
    putstr("\n");

    // ⑦ pm 退出协议（exit_request → 批准 → 内核 exit 为末步）
    let mut req = Message::new();
    req.payload[0] = CMD_EXIT_REQUEST;
    let eerr = syscall::ipc_send(PM_PID, &req);
    putstr("[sos-services] net-test: exit_request sent to service-pm (pid 1), err ");
    putdec(eerr as usize);
    putstr("\n");
    wait_exit_approval();
}

/// 构造 8 帧（发送区）+ 清零接收区。帧 j：dst/src MAC + EtherType 0x88B5 +
/// 1010B pattern（byte i = (j*67 + i*13 + 0x42) & 0xFF）。
fn build_frames() {
    // 接收区清零（byte-exact 校验的基线）
    for i in 0..FRAMES_PER_ROUND * FRAME_LEN {
        // SAFETY：接收区位于可写块内（map_block 映射）。
        unsafe { core::ptr::write_volatile((W_BASE + APP_RX_OFF + i) as *mut u8, 0) };
    }
    for j in 0..FRAMES_PER_ROUND {
        let base = W_BASE + APP_TX_OFF + j * FRAME_LEN;
        // SAFETY：发送区位于可写块内。
        unsafe {
            for (i, b) in DST_MAC.iter().enumerate() {
                core::ptr::write_volatile((base + i) as *mut u8, *b);
            }
            for (i, b) in SRC_MAC.iter().enumerate() {
                core::ptr::write_volatile((base + 6 + i) as *mut u8, *b);
            }
            core::ptr::write_volatile((base + 12) as *mut u8, (ETHERTYPE & 0xFF) as u8);
            core::ptr::write_volatile((base + 13) as *mut u8, (ETHERTYPE >> 8) as u8);
            for i in 0..FRAME_LEN - 14 {
                let v = (j as u8)
                    .wrapping_mul(67)
                    .wrapping_add((i as u8).wrapping_mul(13))
                    .wrapping_add(0x42);
                core::ptr::write_volatile((base + 14 + i) as *mut u8, v);
            }
        }
    }
}

/// 一轮 send（帧 i）：CMD_SEND(offset, len) → 回复 err。HPA 参数填 0
/// （R7 预映射 VA，服务侧忽略）。返回服务错误码。
fn round_send(i: usize) -> u32 {
    let mut req = Message::new();
    req.payload[0] = CMD_SEND;
    req.payload[4..12].copy_from_slice(&0u64.to_le_bytes()); // HPA（R7 忽略）
    req.payload[12..16].copy_from_slice(&((APP_TX_OFF + i * FRAME_LEN) as u32).to_le_bytes());
    req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
    let err = syscall::ipc_send(NET_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] net-test: send IPC failed err ");
        putdec(err as usize);
        putstr("\n");
        return ROUND_ERR_SERVICE;
    }
    let reply = wait_reply(CMD_SEND);
    payload_u32(&reply, 4)
}

/// 一轮 recv（帧 i）：CMD_RECV(offset, max_len) → 回复（NotReady → 重试）。
/// 返回是否成功收到一帧。
fn round_recv(i: usize) -> bool {
    let mut retries = 0usize;
    loop {
        let mut req = Message::new();
        req.payload[0] = CMD_RECV;
        req.payload[4..12].copy_from_slice(&0u64.to_le_bytes()); // HPA（R7 忽略）
        req.payload[12..16].copy_from_slice(&((APP_RX_OFF + i * FRAME_LEN) as u32).to_le_bytes());
        req.payload[16..20].copy_from_slice(&(FRAME_LEN as u32).to_le_bytes());
        let err = syscall::ipc_send(NET_PID, &req);
        if err != Error::Success {
            putstr("[sos-services] net-test: recv IPC failed err ");
            putdec(err as usize);
            putstr("\n");
            return false;
        }
        let reply = wait_reply(CMD_RECV);
        let code = payload_u32(&reply, 4);
        if code == ERR_SUCCESS {
            return payload_u64(&reply, 8) as usize == FRAME_LEN;
        }
        if code != ERR_NOT_READY {
            putstr("[sos-services] net-test: recv frame ");
            putdec(i);
            putstr(" -> err ");
            putdec(code as usize);
            putstr("\n");
            return false;
        }
        retries += 1;
        if retries >= RECV_RETRY_MAX {
            putstr("[sos-services] net-test: recv frame ");
            putdec(i);
            putstr(" retries exhausted (");
            putdec(retries);
            putstr(")\n");
            return false;
        }
        syscall::yield_now();
    }
}

/// CMD_METRICS → (throughput_bps, rx_frames)。往返样本由应用按帧身份测量。
fn query_metrics() -> (u64, u32) {
    let mut req = Message::new();
    req.payload[0] = CMD_METRICS;
    let err = syscall::ipc_send(NET_PID, &req);
    if err != Error::Success {
        putstr("[sos-services] net-test: metrics IPC failed err ");
        putdec(err as usize);
        putstr("\n");
        return (0, 0);
    }
    let reply = wait_reply(CMD_METRICS);
    (payload_u64(&reply, 8), payload_u32(&reply, 24))
}

/// 等批准并退出（app 无继续服务义务——批准即 exit）。
fn wait_exit_approval() -> ! {
    loop {
        let msg = recv_msg_mut();
        let err = syscall::ipc_recv(msg);
        if err != Error::Success {
            continue;
        }
        let sender = unsafe { core::ptr::read_volatile(&msg.sender as *const u32) };
        let cmd = unsafe { core::ptr::read_volatile(msg.payload.as_ptr()) };
        if sender as usize == PM_PID && cmd == CMD_EXIT_REQUEST {
            putstr("[sos-services] net-test: exit granted by service-pm — kernel exit (pm protocol final step)\n");
            syscall::process_exit();
        }
    }
}

/// 等 net 服务的命令回显回复。
fn wait_reply(cmd: u8) -> Message {
    loop {
        let reply = reply_msg_mut();
        let err = syscall::ipc_recv(reply);
        if err != Error::Success {
            continue;
        }
        let echo = unsafe { core::ptr::read_volatile(reply.payload.as_ptr()) };
        if echo == cmd {
            return *reply;
        }
        putstr("[sos-services] net-test: unexpected reply (payload[0]=");
        putdec(reply.payload[0] as usize);
        putstr(") — ignored\n");
    }
}

/// Message.payload 的 4 字节对齐 offset 读 u32（volatile 跨 ecall 纪律——
/// Task I payload_u32 同病类，见 service_pm 注释）。
fn payload_u32(msg: &Message, off: usize) -> u32 {
    // SAFETY：off 为 4 对齐（4/8/16/24）；Message 布局见 shared/ 契约。
    unsafe { core::ptr::read_volatile(msg.payload.as_ptr().add(off) as *const u32) }
}

/// Message.payload 的 4 字节对齐 offset 读 u64（两个 volatile u32 组合）。
fn payload_u64(msg: &Message, off: usize) -> u64 {
    (payload_u32(msg, off) as u64) | ((payload_u32(msg, off + 4) as u64) << 32)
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
    putstr("[sos-services] net-test PANIC: ");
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
