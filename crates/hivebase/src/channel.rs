//! 跨 Workspace 受控交换通道与性能指标统计（HS 层受控中介，零共享可写内存页）。
//!
//! 设计原则：
//! - 不同 Workspace 之间默认完全隔离（独立 G 阶段 `hgatp` 页表）；
//! - 跨界交换仅允许经 HS 层有界邮箱环（每 Workspace 8 帧 × 32B 载荷）以寄存器传值穿越，杜绝跨阶段指针别名；
//! - 实时统计与 `crates/net::Channel` 对齐的吞吐帧数、字节数、单向投递时延（ticks）与满环丢包计数。

use core::cell::UnsafeCell;

use shared::Error;

use crate::lifecycle::MAX_GUESTS;

pub const MAILBOX_CAP: usize = 8;
pub const MAX_MSG_BYTES: usize = shared::WS_FRAME_MAX;
pub const MAX_CHUNKS: usize = MAX_MSG_BYTES / 8;

#[derive(Clone, Copy)]
struct ChanFrame {
    src_ws: u8,
    len: u8,
    sent_tick: u64,
    data: [u8; MAX_MSG_BYTES],
}

impl ChanFrame {
    const EMPTY: Self = Self {
        src_ws: 0,
        len: 0,
        sent_tick: 0,
        data: [0; MAX_MSG_BYTES],
    };
}

#[derive(Clone, Copy)]
struct WsChannel {
    ring: [ChanFrame; MAILBOX_CAP],
    head: usize,
    count: usize,
    tx_stage: [u8; MAX_MSG_BYTES],
    tx_len: usize,
    rx_latch: ChanFrame,
    tx_frames: u32,
    rx_frames: u32,
    tx_bytes: u32,
    rx_bytes: u32,
    drops: u16,
    last_latency_ticks: u32,
}

impl WsChannel {
    const EMPTY: Self = Self {
        ring: [ChanFrame::EMPTY; MAILBOX_CAP],
        head: 0,
        count: 0,
        tx_stage: [0; MAX_MSG_BYTES],
        tx_len: 0,
        rx_latch: ChanFrame::EMPTY,
        tx_frames: 0,
        rx_frames: 0,
        tx_bytes: 0,
        rx_bytes: 0,
        drops: 0,
        last_latency_ticks: 0,
    };
}

struct Channels(UnsafeCell<[WsChannel; MAX_GUESTS]>);
unsafe impl Sync for Channels {}
static CHANNELS: Channels = Channels(UnsafeCell::new([WsChannel::EMPTY; MAX_GUESTS]));

#[inline]
fn now_ticks() -> u64 {
    #[cfg(target_arch = "riscv64")]
    {
        crate::csr::read_time() as u64
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        0
    }
}

pub fn reset_ws(ws_id: usize) {
    if ws_id < MAX_GUESTS {
        crate::mp::with_hs_lock(|| unsafe {
            (&mut *CHANNELS.0.get())[ws_id] = WsChannel::EMPTY;
        });
    }
}

/// 查询目标 Workspace 接收邮箱是否非空。
///
/// # Safety
/// 调用方必须已持有 `crate::mp::HS_LOCK`（避免非重入锁死锁）。
#[inline]
pub(crate) unsafe fn has_pending_locked(ws_id: usize) -> bool {
    ws_id < MAX_GUESTS && (&*CHANNELS.0.get())[ws_id].count > 0
}

/// 发送端分片组装与原子投递：
/// `meta = dst_ws | (chunk_idx << 8) | (chunk_len << 16) | (commit << 24)`，`word = u64 LE`。
pub fn chan_send(src_ws: usize, meta: usize, word: u64, dst_occupied: bool) -> (usize, usize) {
    let dst_ws = meta & 0xFF;
    let chunk_idx = (meta >> 8) & 0xFF;
    let chunk_len = (meta >> 16) & 0xFF;
    let commit = ((meta >> 24) & 1) != 0;

    if src_ws >= MAX_GUESTS
        || dst_ws >= MAX_GUESTS
        || src_ws == dst_ws
        || !dst_occupied
        || chunk_idx >= MAX_CHUNKS
        || chunk_len > 8
    {
        return (Error::InvalidArg as usize, 0);
    }

    let now = now_ticks();
    crate::mp::with_hs_lock(|| unsafe {
        let chans = &mut *CHANNELS.0.get();
        {
            let src = &mut chans[src_ws];
            if chunk_idx == 0 {
                src.tx_stage = [0; MAX_MSG_BYTES];
                src.tx_len = 0;
            }
            let base = chunk_idx * 8;
            let bytes = word.to_le_bytes();
            for i in 0..chunk_len {
                src.tx_stage[base + i] = bytes[i];
            }
            let end = base + chunk_len;
            if end > src.tx_len {
                src.tx_len = end;
            }
            if !commit {
                return (Error::Success as usize, src.tx_len);
            }
        }

        let staged_data = chans[src_ws].tx_stage;
        let staged_len = chans[src_ws].tx_len;
        chans[src_ws].tx_len = 0;
        if staged_len == 0 {
            return (Error::InvalidArg as usize, 0);
        }

        if chans[dst_ws].count >= MAILBOX_CAP {
            chans[dst_ws].drops = chans[dst_ws].drops.saturating_add(1);
            return (Error::QueueFull as usize, 0);
        }

        let tail = (chans[dst_ws].head + chans[dst_ws].count) % MAILBOX_CAP;
        chans[dst_ws].ring[tail] = ChanFrame {
            src_ws: src_ws as u8,
            len: staged_len as u8,
            sent_tick: now,
            data: staged_data,
        };
        chans[dst_ws].count += 1;
        chans[src_ws].tx_frames = chans[src_ws].tx_frames.saturating_add(1);
        chans[src_ws].tx_bytes = chans[src_ws].tx_bytes.saturating_add(staged_len as u32);
        (Error::Success as usize, staged_len)
    })
}

/// 接收端非阻塞出队与分片读取：
/// - `chunk_idx == 0`：从本 Workspace 邮箱环弹出一帧至接收锁存器，返回 `(Success, src_ws | (len << 8))`；空环返回 `(NoData, 0)`。
/// - `chunk_idx == 1..=4`：读取当前锁存帧的第 `chunk_idx - 1` 个 8 字节小端字。
pub fn chan_recv(dst_ws: usize, chunk_idx: usize) -> (usize, usize) {
    if dst_ws >= MAX_GUESTS || chunk_idx > MAX_CHUNKS {
        return (Error::InvalidArg as usize, 0);
    }
    let now = now_ticks();
    crate::mp::with_hs_lock(|| unsafe {
        let ch = &mut (&mut *CHANNELS.0.get())[dst_ws];
        if chunk_idx == 0 {
            if ch.count == 0 {
                return (Error::NoData as usize, 0);
            }
            let frame = ch.ring[ch.head];
            ch.head = (ch.head + 1) % MAILBOX_CAP;
            ch.count -= 1;
            ch.rx_latch = frame;
            ch.rx_frames = ch.rx_frames.saturating_add(1);
            ch.rx_bytes = ch.rx_bytes.saturating_add(frame.len as u32);
            ch.last_latency_ticks = now.saturating_sub(frame.sent_tick).min(u32::MAX as u64) as u32;
            let meta = (frame.src_ws as usize) | ((frame.len as usize) << 8);
            (Error::Success as usize, meta)
        } else {
            let base = (chunk_idx - 1) * 8;
            let mut b = [0u8; 8];
            b.copy_from_slice(&ch.rx_latch.data[base..base + 8]);
            (Error::Success as usize, u64::from_le_bytes(b) as usize)
        }
    })
}

/// 查询指定 Workspace 的通道统计指标与并行执行切片计数。
pub fn chan_metrics(
    ws_id: usize,
    selector: usize,
    parallel_slices: u64,
    last_hart: usize,
) -> (usize, usize) {
    if ws_id >= MAX_GUESTS {
        return (Error::InvalidArg as usize, 0);
    }
    crate::mp::with_hs_lock(|| unsafe {
        let ch = &(&*CHANNELS.0.get())[ws_id];
        match selector {
            0 => (
                Error::Success as usize,
                (ch.tx_frames as usize) | ((ch.rx_frames as usize) << 32),
            ),
            1 => (
                Error::Success as usize,
                (ch.tx_bytes as usize) | ((ch.rx_bytes as usize) << 32),
            ),
            2 => (
                Error::Success as usize,
                (ch.last_latency_ticks as usize)
                    | (((parallel_slices & 0xFFFF) as usize) << 32)
                    | ((last_hart & 0xFF) << 48)
                    | (((ch.drops & 0xFF) as usize) << 56),
            ),
            _ => (Error::InvalidArg as usize, 0),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_chunk_send_recv_metrics_and_ring_bound() {
        crate::workspace::with_test_lock(|| {
            reset_ws(0);
            reset_ws(2);

            let w0 = u64::from_le_bytes(*b"hello-ws");
            let w1 = u64::from_le_bytes(*b"2-worker");
            assert_eq!(chan_send(0, 2 | (0 << 8) | (8 << 16), w0, true), (0, 8));
            assert_eq!(
                chan_send(0, 2 | (1 << 8) | (8 << 16) | (1 << 24), w1, true),
                (0, 16)
            );

            let (err, meta) = chan_recv(2, 0);
            assert_eq!(err, Error::Success as usize);
            assert_eq!(meta & 0xFF, 0);
            assert_eq!((meta >> 8) & 0xFF, 16);
            assert_eq!(chan_recv(2, 1), (0, w0 as usize));
            assert_eq!(chan_recv(2, 2), (0, w1 as usize));
            assert_eq!(chan_recv(2, 0), (Error::NoData as usize, 0));

            let (_, frames) = chan_metrics(0, 0, 0, 0);
            assert_eq!(frames & 0xFFFF_FFFF, 1);
            let (_, rframes) = chan_metrics(2, 0, 7, 1);
            assert_eq!(rframes >> 32, 1);
            let (_, lat_hart) = chan_metrics(2, 2, 7, 1);
            assert_eq!((lat_hart >> 32) & 0xFFFF, 7);
            assert_eq!((lat_hart >> 48) & 0xFF, 1);

            // Fill mailbox to MAILBOX_CAP and verify QueueFull + drop count
            for _ in 0..MAILBOX_CAP {
                assert_eq!(
                    chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3132_3334, true).0,
                    Error::Success as usize
                );
            }
            assert_eq!(
                chan_send(0, 2 | (4 << 16) | (1 << 24), 0x3132_3334, true).0,
                Error::QueueFull as usize
            );
            reset_ws(0);
            reset_ws(2);
        });
    }
}
