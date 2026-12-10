//! 无堆分配（zero-alloc `no_std`）32 字节跨 Workspace 邮箱同步分帧与重组编解码器。
//!
//! 线协议与 `lore_store::chan_sync` 逐字节完全一致（供无堆 PIE `/bin/lore` 直接通过
//! `WS_OP_CHAN_SEND` / `WS_OP_CHAN_RECV` 与对端 Workspace 交换 `MSG_ADVERTISE` /
//! `MSG_WANT` / `MSG_DELTA` / `MSG_ACK` / `MSG_ERR` 多帧同步消息）：
//! - 帧布局（`8..=32` 字节）：
//!   - `[0..2]` 魔数 `b"SM"`（`0x53, 0x4D`）
//!   - `[2]`    `msg_kind: u8`（`MSG_ADVERTISE..=MSG_ERR`）
//!   - `[3]`    `flags: u8`（`FLAG_FIRST = 1 << 0`, `FLAG_LAST = 1 << 1`）
//!   - `[4..6]` `seq: u16` LE（`0..total_frames`）
//!   - `[6..8]` `total_frames: u16` LE（`>= 1`）
//!   - `[8..8+payload_len]` 载荷分片（`0..=24` 字节）

use crate::vfs_protocol::FS_CONTENT_MAX;

/// 2 字节同步帧魔数（`"SM"`）。
pub const CHAN_FRAME_MAGIC: &[u8; 2] = b"SM";
/// 单帧邮箱字节上限（匹配 `hivebase` `WS_FRAME_MAX = 32`）。
pub const CHAN_FRAME_MAX: usize = 32;
/// 固定同步帧头长度（字节）。
pub const CHAN_HEADER_LEN: usize = 8;
/// 单帧最大载荷字节数（`32 - 8 = 24`）。
pub const CHAN_PAYLOAD_MAX: usize = 24;
/// 单条重组同步消息的硬上限（与 `FS_CONTENT_MAX` 及 `lore_store::chan_sync` 一致）。
pub const MAX_SYNC_MESSAGE_BYTES: usize = FS_CONTENT_MAX;

const _: () = {
    assert!(CHAN_HEADER_LEN + CHAN_PAYLOAD_MAX == CHAN_FRAME_MAX);
    assert!(CHAN_FRAME_MAX == shared::WS_FRAME_MAX);
    assert!(MAX_SYNC_MESSAGE_BYTES == 48_640);
};

/// 同步消息类型。
pub const MSG_ADVERTISE: u8 = 1;
pub const MSG_WANT: u8 = 2;
pub const MSG_DELTA: u8 = 3;
pub const MSG_ACK: u8 = 4;
pub const MSG_ERR: u8 = 5;

/// 帧边界标志位。
pub const FLAG_FIRST: u8 = 1 << 0;
pub const FLAG_LAST: u8 = 1 << 1;

/// 零分配分帧/重组错误。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    InvalidKind,
    MessageTooLarge,
    InvalidFrame,
    InvalidSequence,
    BufferTooSmall,
}

impl FrameError {
    pub const fn to_error(self) -> shared::Error {
        match self {
            Self::MessageTooLarge | Self::BufferTooSmall => shared::Error::NoSpace,
            Self::InvalidKind | Self::InvalidFrame | Self::InvalidSequence => {
                shared::Error::InvalidArg
            }
        }
    }
}

/// 判断消息类型码是否合法。
#[inline]
pub const fn is_valid_msg_kind(msg_kind: u8) -> bool {
    matches!(
        msg_kind,
        MSG_ADVERTISE | MSG_WANT | MSG_DELTA | MSG_ACK | MSG_ERR
    )
}

/// 解析后的 8 字节同步帧头。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub msg_kind: u8,
    pub flags: u8,
    pub seq: u16,
    pub total_frames: u16,
}

/// 计算给定载荷长度所需的邮箱帧总数（空载荷编码为 1 帧空体）。
pub fn frame_count(payload_len: usize) -> Result<u16, FrameError> {
    if payload_len > MAX_SYNC_MESSAGE_BYTES {
        return Err(FrameError::MessageTooLarge);
    }
    if payload_len == 0 {
        return Ok(1);
    }
    let count = payload_len.div_ceil(CHAN_PAYLOAD_MAX);
    u16::try_from(count).map_err(|_| FrameError::MessageTooLarge)
}

/// 将指定序号 `seq` 的同步帧编码到固定 32 字节缓冲，返回实际帧字节数（`8..=32`）。
pub fn encode_frame(
    msg_kind: u8,
    payload: &[u8],
    seq: u16,
    out: &mut [u8; CHAN_FRAME_MAX],
) -> Result<usize, FrameError> {
    if !is_valid_msg_kind(msg_kind) {
        return Err(FrameError::InvalidKind);
    }
    let total_frames = frame_count(payload.len())?;
    if seq >= total_frames {
        return Err(FrameError::InvalidSequence);
    }

    let chunk = if payload.is_empty() {
        &[][..]
    } else {
        let start = (seq as usize) * CHAN_PAYLOAD_MAX;
        let end = (start + CHAN_PAYLOAD_MAX).min(payload.len());
        &payload[start..end]
    };

    let mut flags = 0u8;
    if seq == 0 {
        flags |= FLAG_FIRST;
    }
    if seq + 1 == total_frames {
        flags |= FLAG_LAST;
    }

    out[0..2].copy_from_slice(CHAN_FRAME_MAGIC);
    out[2] = msg_kind;
    out[3] = flags;
    out[4..6].copy_from_slice(&seq.to_le_bytes());
    out[6..8].copy_from_slice(&total_frames.to_le_bytes());
    out[CHAN_HEADER_LEN..CHAN_HEADER_LEN + chunk.len()].copy_from_slice(chunk);

    Ok(CHAN_HEADER_LEN + chunk.len())
}

/// 无堆分配多帧同步消息迭代器，按序生成每帧 `([u8; 32], valid_len)`。
pub struct FrameIter<'a> {
    msg_kind: u8,
    payload: &'a [u8],
    next_seq: u16,
    total_frames: u16,
}

impl<'a> FrameIter<'a> {
    #[inline]
    pub const fn total_frames(&self) -> u16 {
        self.total_frames
    }
}

impl Iterator for FrameIter<'_> {
    type Item = ([u8; CHAN_FRAME_MAX], usize);

    fn next(&mut self) -> Option<Self::Item> {
        if self.next_seq >= self.total_frames {
            return None;
        }
        let mut buf = [0u8; CHAN_FRAME_MAX];
        let len = encode_frame(self.msg_kind, self.payload, self.next_seq, &mut buf).ok()?;
        self.next_seq += 1;
        Some((buf, len))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = (self.total_frames - self.next_seq) as usize;
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for FrameIter<'_> {}

/// 构造无堆分配多帧迭代器（入口即校验 `msg_kind` 与消息体积上限）。
pub fn frame_iter(msg_kind: u8, payload: &[u8]) -> Result<FrameIter<'_>, FrameError> {
    if !is_valid_msg_kind(msg_kind) {
        return Err(FrameError::InvalidKind);
    }
    let total_frames = frame_count(payload.len())?;
    Ok(FrameIter {
        msg_kind,
        payload,
        next_seq: 0,
        total_frames,
    })
}

/// 严格校验单帧同步头并返回 `(FrameHeader, payload_slice)`。
pub fn parse_frame(frame: &[u8]) -> Result<(FrameHeader, &[u8]), FrameError> {
    if frame.len() < CHAN_HEADER_LEN || frame.len() > CHAN_FRAME_MAX {
        return Err(FrameError::InvalidFrame);
    }
    if &frame[0..2] != CHAN_FRAME_MAGIC {
        return Err(FrameError::InvalidFrame);
    }
    let msg_kind = frame[2];
    if !is_valid_msg_kind(msg_kind) {
        return Err(FrameError::InvalidKind);
    }
    let flags = frame[3];
    if flags & !(FLAG_FIRST | FLAG_LAST) != 0 {
        return Err(FrameError::InvalidFrame);
    }
    let seq = u16::from_le_bytes([frame[4], frame[5]]);
    let total_frames = u16::from_le_bytes([frame[6], frame[7]]);
    if total_frames == 0 || seq >= total_frames {
        return Err(FrameError::InvalidSequence);
    }
    let max_frame_span = (total_frames as usize).saturating_mul(CHAN_PAYLOAD_MAX);
    if max_frame_span > MAX_SYNC_MESSAGE_BYTES + CHAN_PAYLOAD_MAX {
        return Err(FrameError::MessageTooLarge);
    }
    let expect_first = seq == 0;
    let expect_last = seq + 1 == total_frames;
    let has_first = (flags & FLAG_FIRST) != 0;
    let has_last = (flags & FLAG_LAST) != 0;
    if has_first != expect_first || has_last != expect_last {
        return Err(FrameError::InvalidFrame);
    }
    Ok((
        FrameHeader {
            msg_kind,
            flags,
            seq,
            total_frames,
        },
        &frame[CHAN_HEADER_LEN..],
    ))
}

/// 无堆分配、异常自动复位的 32 字节同步消息重组状态机（写入调用方提供的 `&mut [u8]` 缓冲）。
///
/// 任何非法、乱序、类型突变或越界帧都会立即复位状态，防止恶意对端卡死后续会话。
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameAssembler {
    active: bool,
    msg_kind: u8,
    next_seq: u16,
    total_frames: u16,
    written: usize,
}

impl FrameAssembler {
    pub const fn new() -> Self {
        Self {
            active: false,
            msg_kind: 0,
            next_seq: 0,
            total_frames: 0,
            written: 0,
        }
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.msg_kind = 0;
        self.next_seq = 0;
        self.total_frames = 0;
        self.written = 0;
    }

    #[inline]
    pub const fn is_idle(&self) -> bool {
        !self.active
    }

    #[inline]
    pub const fn written(&self) -> usize {
        self.written
    }

    /// 喂入单帧 `8..=32` 字节邮箱帧，载荷增量写入 `out`：
    /// - `Ok(None)`：合法非末帧已接纳；
    /// - `Ok(Some((msg_kind, total_len)))`：末帧到达，完整载荷位于 `out[..total_len]` 且状态机自动复位；
    /// - `Err(e)`：校验失败，状态机已自动复位。
    pub fn push(&mut self, frame: &[u8], out: &mut [u8]) -> Result<Option<(u8, usize)>, FrameError> {
        let (hdr, payload) = match parse_frame(frame) {
            Ok(pair) => pair,
            Err(e) => {
                self.reset();
                return Err(e);
            }
        };

        if !self.active {
            if hdr.seq != 0 {
                self.reset();
                return Err(FrameError::InvalidSequence);
            }
            if payload.len() > MAX_SYNC_MESSAGE_BYTES {
                self.reset();
                return Err(FrameError::MessageTooLarge);
            }
            if payload.len() > out.len() {
                self.reset();
                return Err(FrameError::BufferTooSmall);
            }
            out[..payload.len()].copy_from_slice(payload);
            if hdr.total_frames == 1 {
                return Ok(Some((hdr.msg_kind, payload.len())));
            }
            self.active = true;
            self.msg_kind = hdr.msg_kind;
            self.next_seq = 1;
            self.total_frames = hdr.total_frames;
            self.written = payload.len();
            return Ok(None);
        }

        if hdr.msg_kind != self.msg_kind
            || hdr.total_frames != self.total_frames
            || hdr.seq != self.next_seq
        {
            self.reset();
            return Err(FrameError::InvalidSequence);
        }
        let Some(next_len) = self.written.checked_add(payload.len()) else {
            self.reset();
            return Err(FrameError::MessageTooLarge);
        };
        if next_len > MAX_SYNC_MESSAGE_BYTES {
            self.reset();
            return Err(FrameError::MessageTooLarge);
        }
        if next_len > out.len() {
            self.reset();
            return Err(FrameError::BufferTooSmall);
        }
        out[self.written..next_len].copy_from_slice(payload);
        self.written = next_len;
        self.next_seq += 1;
        if self.next_seq == self.total_frames {
            let kind = self.msg_kind;
            let len = self.written;
            self.reset();
            Ok(Some((kind, len)))
        } else {
            Ok(None)
        }
    }
}

/// 通过 `WS_OP_CHAN_SEND` 向目标 Workspace 完整发送一条多帧同步消息（遇 `QueueFull` 让出重试）。
#[cfg(target_arch = "riscv64")]
pub fn ws_send_message(
    dst_ws: u8,
    msg_kind: u8,
    payload: &[u8],
    max_retries_per_frame: usize,
) -> Result<u16, shared::Error> {
    let iter = frame_iter(msg_kind, payload).map_err(FrameError::to_error)?;
    let total = iter.total_frames();
    for (frame, len) in iter {
        let mut retries = 0usize;
        loop {
            match crate::syscall::ws_send(dst_ws, &frame[..len]) {
                Ok(()) => break,
                Err(shared::Error::QueueFull) if retries < max_retries_per_frame => {
                    retries += 1;
                    crate::syscall::yield_now();
                }
                Err(err) => return Err(err),
            }
        }
    }
    Ok(total)
}

/// 通过 `WS_OP_CHAN_RECV` 从当前 Workspace 邮箱接收并重组一条完整同步消息。
///
/// 若 `expected_peer` 为 `Some(peer)`，仅接受来自该对端的帧（其余对端帧在会话空闲时跳过、会话进行中视为异常）；
/// 返回 `(peer_ws, msg_kind, payload_len)`。
#[cfg(target_arch = "riscv64")]
pub fn ws_recv_message(
    expected_peer: Option<u8>,
    out: &mut [u8],
    max_idle_polls: usize,
) -> Result<(u8, u8, usize), shared::Error> {
    let mut asm = FrameAssembler::new();
    let mut active_peer: Option<u8> = expected_peer;
    let mut idle_polls = 0usize;
    let mut frame = [0u8; CHAN_FRAME_MAX];

    loop {
        match crate::syscall::ws_recv(&mut frame) {
            Ok((sender_ws, len)) => {
                idle_polls = 0;
                if let Some(peer) = active_peer {
                    if sender_ws != peer {
                        if asm.is_idle() {
                            continue;
                        }
                        asm.reset();
                        return Err(shared::Error::InvalidArg);
                    }
                } else {
                    active_peer = Some(sender_ws);
                }
                match asm.push(&frame[..len], out) {
                    Ok(Some((kind, msg_len))) => return Ok((sender_ws, kind, msg_len)),
                    Ok(None) => {}
                    Err(e) => return Err(e.to_error()),
                }
            }
            Err(shared::Error::NoData) => {
                if idle_polls >= max_idle_polls {
                    return Err(shared::Error::NoData);
                }
                idle_polls += 1;
                crate::syscall::yield_now();
            }
            Err(err) => return Err(err),
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use lore_store::chan_sync::{
        ChanFramer as LoreFramer, ChanReassembler as LoreReassembler,
        CHAN_FRAME_MAGIC as LORE_MAGIC, CHAN_FRAME_MAX as LORE_FRAME_MAX,
        CHAN_HEADER_LEN as LORE_HEADER_LEN, CHAN_PAYLOAD_MAX as LORE_PAYLOAD_MAX,
        FLAG_FIRST as LORE_FLAG_FIRST, FLAG_LAST as LORE_FLAG_LAST,
        MAX_SYNC_MESSAGE_BYTES as LORE_MAX_BYTES, MSG_ACK as LORE_MSG_ACK,
        MSG_ADVERTISE as LORE_MSG_ADVERTISE, MSG_DELTA as LORE_MSG_DELTA,
        MSG_ERR as LORE_MSG_ERR, MSG_WANT as LORE_MSG_WANT,
    };
    use std::vec;
    use std::vec::Vec;

    #[test]
    fn constants_match_lore_store_chan_sync_exactly() {
        assert_eq!(CHAN_FRAME_MAGIC, LORE_MAGIC);
        assert_eq!(CHAN_FRAME_MAX, LORE_FRAME_MAX);
        assert_eq!(CHAN_HEADER_LEN, LORE_HEADER_LEN);
        assert_eq!(CHAN_PAYLOAD_MAX, LORE_PAYLOAD_MAX);
        assert_eq!(MAX_SYNC_MESSAGE_BYTES, LORE_MAX_BYTES);
        assert_eq!(MSG_ADVERTISE, LORE_MSG_ADVERTISE);
        assert_eq!(MSG_WANT, LORE_MSG_WANT);
        assert_eq!(MSG_DELTA, LORE_MSG_DELTA);
        assert_eq!(MSG_ACK, LORE_MSG_ACK);
        assert_eq!(MSG_ERR, LORE_MSG_ERR);
        assert_eq!(FLAG_FIRST, LORE_FLAG_FIRST);
        assert_eq!(FLAG_LAST, LORE_FLAG_LAST);
    }

    #[test]
    fn wire_equivalence_with_lore_store_across_sizes_and_kinds() {
        let sizes = [0usize, 1, 7, 23, 24, 25, 48, 49, 257, 4096, MAX_SYNC_MESSAGE_BYTES];
        let kinds = [MSG_ADVERTISE, MSG_WANT, MSG_DELTA, MSG_ACK, MSG_ERR];

        let mut reasm_buf = vec![0u8; MAX_SYNC_MESSAGE_BYTES];

        for (k_idx, &kind) in kinds.iter().enumerate() {
            for &sz in &sizes {
                let payload: Vec<u8> = (0..sz)
                    .map(|i| ((i * 31 + k_idx * 17 + sz) & 0xFF) as u8)
                    .collect();

                // 1. Frame with chan_frame and compare byte-for-byte with lore_store::ChanFramer.
                let lore_frames = LoreFramer::frame_message(kind, &payload).unwrap();
                let iter = frame_iter(kind, &payload).unwrap();
                assert_eq!(iter.len(), lore_frames.len());
                let local_frames: Vec<Vec<u8>> = iter
                    .map(|(buf, len)| {
                        assert!((CHAN_HEADER_LEN..=CHAN_FRAME_MAX).contains(&len));
                        buf[..len].to_vec()
                    })
                    .collect();
                assert_eq!(local_frames, lore_frames);

                // 2. Feed lore_store frames into zero-alloc FrameAssembler.
                let mut local_asm = FrameAssembler::new();
                assert!(local_asm.is_idle());
                let mut completed = None;
                for frame in &lore_frames {
                    assert!(completed.is_none());
                    completed = local_asm.push(frame, &mut reasm_buf).unwrap();
                }
                let (got_kind, got_len) = completed.expect("must complete on last frame");
                assert!(local_asm.is_idle());
                assert_eq!(got_kind, kind);
                assert_eq!(got_len, payload.len());
                assert_eq!(&reasm_buf[..got_len], payload.as_slice());

                // 3. Feed chan_frame frames into lore_store::ChanReassembler.
                let mut lore_asm = LoreReassembler::new();
                let mut lore_done = None;
                for frame in &local_frames {
                    assert!(lore_done.is_none());
                    lore_done = lore_asm.push_frame(frame).unwrap();
                }
                let (l_kind, l_payload) = lore_done.expect("lore_store must complete on last frame");
                assert!(lore_asm.is_idle());
                assert_eq!(l_kind, kind);
                assert_eq!(l_payload, payload);
            }
        }
    }

    #[test]
    fn rejects_malformed_frames_oversized_messages_and_recovers_cleanly() {
        // Oversized & invalid kind on encode
        assert_eq!(frame_count(MAX_SYNC_MESSAGE_BYTES + 1), Err(FrameError::MessageTooLarge));
        assert!(frame_iter(0, b"hi").is_err());
        assert!(frame_iter(99, b"hi").is_err());

        let mut out = [0u8; 128];
        let mut asm = FrameAssembler::new();

        // Short / bad magic / unknown flags / bad kind
        assert_eq!(asm.push(&[0u8; 7], &mut out), Err(FrameError::InvalidFrame));
        assert!(asm.is_idle());

        let mut valid_two = frame_iter(MSG_DELTA, &[0xAB; 40]).unwrap();
        let (f0, l0) = valid_two.next().unwrap();
        let (f1, l1) = valid_two.next().unwrap();
        assert!(valid_two.next().is_none());

        // Bad magic
        let mut bad_magic = f0;
        bad_magic[0] = b'X';
        assert_eq!(asm.push(&bad_magic[..l0], &mut out), Err(FrameError::InvalidFrame));
        assert!(asm.is_idle());

        // Starting with seq=1
        assert_eq!(asm.push(&f1[..l1], &mut out), Err(FrameError::InvalidSequence));
        assert!(asm.is_idle());

        // Extra flag bit
        let mut bad_flag = f0;
        bad_flag[3] |= 1 << 7;
        assert_eq!(asm.push(&bad_flag[..l0], &mut out), Err(FrameError::InvalidFrame));
        assert!(asm.is_idle());

        // Mid-stream kind mismatch resets state cleanly
        assert_eq!(asm.push(&f0[..l0], &mut out), Ok(None));
        assert!(!asm.is_idle());
        let mut wrong_kind = f1;
        wrong_kind[2] = MSG_WANT;
        assert_eq!(asm.push(&wrong_kind[..l1], &mut out), Err(FrameError::InvalidSequence));
        assert!(asm.is_idle());

        // BufferTooSmall resets state cleanly
        let mut tiny = [0u8; 30];
        assert_eq!(asm.push(&f0[..l0], &mut tiny), Ok(None));
        assert_eq!(asm.push(&f1[..l1], &mut tiny), Err(FrameError::BufferTooSmall));
        assert!(asm.is_idle());

        // Subsequent valid message succeeds after all errors
        assert_eq!(asm.push(&f0[..l0], &mut out), Ok(None));
        assert_eq!(asm.push(&f1[..l1], &mut out), Ok(Some((MSG_DELTA, 40))));
        assert!(asm.is_idle());
        assert_eq!(&out[..40], &[0xAB; 40]);
    }
}
