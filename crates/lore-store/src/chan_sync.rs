//! 32-byte cross-VM mailbox framing codec and compact sync handshake encoders (`no_std + alloc`).
//!
//! Designed for `hivebase`'s bounded `1..=32`-byte `ws_send` / `ws_recv` mailbox:
//! - Frame wire layout (`8..=32` bytes):
//!   - `[0..2]` magic `b"SM"` (`0x53, 0x4D` — Sync Message)
//!   - `[2]`    `msg_kind: u8` (`MSG_ADVERTISE..=MSG_ERR`)
//!   - `[3]`    `flags: u8` (`FLAG_FIRST = 1 << 0`, `FLAG_LAST = 1 << 1`)
//!   - `[4..6]` `seq: u16` (LE, `0..total_frames`)
//!   - `[6..8]` `total_frames: u16` (LE, `>= 1`)
//!   - `[8..8+payload_len]` payload chunk (`0..=24` bytes)
//! - Integrates directly with [`crate::sync_proto`] (`build_advertisement`, `compute_want_list`,
//!   `encode_delta`, `apply_delta`) for full 2-way incremental BLAKE3 CAS sync across workspaces.

use alloc::string::String;
use alloc::vec::Vec;

use crate::backend::BackendError;
use crate::hash::Hash;
use crate::object::{KIND_CHUNK, KIND_COMMIT, KIND_MANIFEST};
use crate::store::Error as StoreError;
use crate::sync_proto::SyncAdvertisement;

/// 2-byte sync frame magic (`"SM"` — Sync Message).
pub const CHAN_FRAME_MAGIC: &[u8; 2] = b"SM";
/// Maximum total wire bytes per mailbox frame (`hivebase` `ws_send`/`ws_recv` limit).
pub const CHAN_FRAME_MAX: usize = 32;
/// Fixed sync frame header length in bytes.
pub const CHAN_HEADER_LEN: usize = 8;
/// Maximum payload bytes carried per sync frame (`32 - 8 = 24`).
pub const CHAN_PAYLOAD_MAX: usize = 24;
/// Upper bound on a single reassembled sync message (bounds untrusted peer memory).
pub const MAX_SYNC_MESSAGE_BYTES: usize = 48_640;

const _: () = assert!(CHAN_HEADER_LEN + CHAN_PAYLOAD_MAX == CHAN_FRAME_MAX);

/// Sync message kinds.
pub const MSG_ADVERTISE: u8 = 1;
pub const MSG_WANT: u8 = 2;
pub const MSG_DELTA: u8 = 3;
pub const MSG_ACK: u8 = 4;
pub const MSG_ERR: u8 = 5;

/// Frame boundary flags.
pub const FLAG_FIRST: u8 = 1 << 0;
pub const FLAG_LAST: u8 = 1 << 1;

const HANDSHAKE_WIRE_VERSION: u8 = 1;
const OBJECT_ENTRY_BYTES: usize = 1 + 32;

const fn is_valid_msg_kind(msg_kind: u8) -> bool {
    matches!(
        msg_kind,
        MSG_ADVERTISE | MSG_WANT | MSG_DELTA | MSG_ACK | MSG_ERR
    )
}

const fn is_valid_object_kind(kind: u8) -> bool {
    matches!(kind, KIND_CHUNK | KIND_MANIFEST | KIND_COMMIT)
}

fn malformed() -> StoreError {
    StoreError::MalformedObject {
        address: Hash::ZERO,
    }
}

/// Stateless 32-byte mailbox message framer.
pub struct ChanFramer;

impl ChanFramer {
    /// Split `payload` into `1..=32`-byte frames with `FLAG_FIRST`/`FLAG_LAST` set accurately.
    ///
    /// Even a 0-byte payload produces a single valid 8-byte frame (`FLAG_FIRST | FLAG_LAST`).
    /// Rejects unknown `msg_kind` or payloads exceeding [`MAX_SYNC_MESSAGE_BYTES`].
    pub fn frame_message(msg_kind: u8, payload: &[u8]) -> Result<Vec<Vec<u8>>, StoreError> {
        if !is_valid_msg_kind(msg_kind) {
            return Err(StoreError::InvalidArg("unknown sync message kind"));
        }
        if payload.len() > MAX_SYNC_MESSAGE_BYTES {
            return Err(StoreError::InvalidArg(
                "sync message exceeds maximum payload size",
            ));
        }

        if payload.is_empty() {
            let mut frame = Vec::with_capacity(CHAN_HEADER_LEN);
            frame.extend_from_slice(CHAN_FRAME_MAGIC);
            frame.push(msg_kind);
            frame.push(FLAG_FIRST | FLAG_LAST);
            frame.extend_from_slice(&0u16.to_le_bytes());
            frame.extend_from_slice(&1u16.to_le_bytes());
            return Ok(alloc::vec![frame]);
        }

        let total_frames_usize = payload.len().div_ceil(CHAN_PAYLOAD_MAX);
        let total_frames = u16::try_from(total_frames_usize)
            .map_err(|_| StoreError::InvalidArg("sync message exceeds maximum frame count"))?;

        let mut frames = Vec::with_capacity(total_frames_usize);
        for (idx, chunk) in payload.chunks(CHAN_PAYLOAD_MAX).enumerate() {
            let seq = idx as u16;
            let mut flags = 0u8;
            if seq == 0 {
                flags |= FLAG_FIRST;
            }
            if seq + 1 == total_frames {
                flags |= FLAG_LAST;
            }
            let mut frame = Vec::with_capacity(CHAN_HEADER_LEN + chunk.len());
            frame.extend_from_slice(CHAN_FRAME_MAGIC);
            frame.push(msg_kind);
            frame.push(flags);
            frame.extend_from_slice(&seq.to_le_bytes());
            frame.extend_from_slice(&total_frames.to_le_bytes());
            frame.extend_from_slice(chunk);
            frames.push(frame);
        }

        Ok(frames)
    }
}

#[derive(Debug)]
struct ActiveMessage {
    msg_kind: u8,
    next_seq: u16,
    total_frames: u16,
    buf: Vec<u8>,
}

/// Stateful, self-resetting 32-byte mailbox frame reassembler.
///
/// Any invalid, out-of-order, truncated, or oversized frame resets internal state
/// immediately so a misbehaving peer cannot wedge subsequent sync exchanges.
#[derive(Debug, Default)]
pub struct ChanReassembler {
    active: Option<ActiveMessage>,
}

impl ChanReassembler {
    pub const fn new() -> Self {
        Self { active: None }
    }

    /// Drop any in-progress partial message.
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Returns `true` when no partial multi-frame message is currently buffered.
    pub fn is_idle(&self) -> bool {
        self.active.is_none()
    }

    fn fail(&mut self) -> StoreError {
        self.reset();
        malformed()
    }

    /// Feed one raw `8..=32`-byte mailbox frame.
    ///
    /// Returns:
    /// - `Ok(None)` when a valid non-final frame was accepted;
    /// - `Ok(Some((msg_kind, payload)))` when the final frame completes a message;
    /// - `Err(StoreError::MalformedObject { .. })` (after resetting state) on any framing violation.
    pub fn push_frame(&mut self, frame: &[u8]) -> Result<Option<(u8, Vec<u8>)>, StoreError> {
        if frame.len() < CHAN_HEADER_LEN || frame.len() > CHAN_FRAME_MAX {
            return Err(self.fail());
        }
        if &frame[0..2] != CHAN_FRAME_MAGIC {
            return Err(self.fail());
        }
        let msg_kind = frame[2];
        if !is_valid_msg_kind(msg_kind) {
            return Err(self.fail());
        }
        let flags = frame[3];
        if flags & !(FLAG_FIRST | FLAG_LAST) != 0 {
            return Err(self.fail());
        }
        let seq = u16::from_le_bytes([frame[4], frame[5]]);
        let total_frames = u16::from_le_bytes([frame[6], frame[7]]);
        if total_frames == 0 || seq >= total_frames {
            return Err(self.fail());
        }
        let max_frame_span = (total_frames as usize).saturating_mul(CHAN_PAYLOAD_MAX);
        if max_frame_span > MAX_SYNC_MESSAGE_BYTES + CHAN_PAYLOAD_MAX {
            return Err(self.fail());
        }

        let expect_first = seq == 0;
        let expect_last = seq + 1 == total_frames;
        let has_first = (flags & FLAG_FIRST) != 0;
        let has_last = (flags & FLAG_LAST) != 0;
        if has_first != expect_first || has_last != expect_last {
            return Err(self.fail());
        }

        let payload = &frame[CHAN_HEADER_LEN..];

        match self.active.as_mut() {
            None => {
                if seq != 0 {
                    return Err(self.fail());
                }
                if payload.len() > MAX_SYNC_MESSAGE_BYTES {
                    return Err(self.fail());
                }
                let mut buf = Vec::new();
                if buf.try_reserve(payload.len()).is_err() {
                    self.reset();
                    return Err(StoreError::Backend(BackendError::NoSpace));
                }
                buf.extend_from_slice(payload);
                if total_frames == 1 {
                    return Ok(Some((msg_kind, buf)));
                }
                self.active = Some(ActiveMessage {
                    msg_kind,
                    next_seq: 1,
                    total_frames,
                    buf,
                });
                Ok(None)
            }
            Some(active) => {
                if msg_kind != active.msg_kind
                    || total_frames != active.total_frames
                    || seq != active.next_seq
                {
                    return Err(self.fail());
                }
                let next_len = match active.buf.len().checked_add(payload.len()) {
                    Some(n) if n <= MAX_SYNC_MESSAGE_BYTES => n,
                    _ => return Err(self.fail()),
                };
                if active
                    .buf
                    .try_reserve(next_len - active.buf.len())
                    .is_err()
                {
                    self.reset();
                    return Err(StoreError::Backend(BackendError::NoSpace));
                }
                active.buf.extend_from_slice(payload);
                active.next_seq += 1;
                if active.next_seq == active.total_frames {
                    let done = self.active.take().unwrap();
                    Ok(Some((done.msg_kind, done.buf)))
                } else {
                    Ok(None)
                }
            }
        }
    }
}

/// Compact wire encoding for [`SyncAdvertisement`]:
/// `[u8 version=1][u16 branch_len LE][branch UTF-8][u64 seq LE][32B filtered_fs_root][u32 count LE][(u8 kind, 32B hash) * count]`.
pub fn encode_advertisement(ad: &SyncAdvertisement) -> Vec<u8> {
    let branch_bytes = ad.branch.as_bytes();
    let branch_len = branch_bytes.len().min(u16::MAX as usize);
    let obj_count = ad.object_hashes.len().min(u32::MAX as usize);
    let total = 1 + 2 + branch_len + 8 + 32 + 4 + obj_count * OBJECT_ENTRY_BYTES;

    let mut out = Vec::with_capacity(total);
    out.push(HANDSHAKE_WIRE_VERSION);
    out.extend_from_slice(&(branch_len as u16).to_le_bytes());
    out.extend_from_slice(&branch_bytes[..branch_len]);
    out.extend_from_slice(&ad.seq.to_le_bytes());
    out.extend_from_slice(ad.filtered_fs_root.as_bytes());
    out.extend_from_slice(&(obj_count as u32).to_le_bytes());
    for &(kind, hash) in &ad.object_hashes[..obj_count] {
        out.push(kind);
        out.extend_from_slice(hash.as_bytes());
    }
    out
}

/// Strictly decode a wire-encoded [`SyncAdvertisement`].
pub fn decode_advertisement(bytes: &[u8]) -> Result<SyncAdvertisement, StoreError> {
    let &version = bytes.first().ok_or_else(malformed)?;
    if version != HANDSHAKE_WIRE_VERSION {
        return Err(malformed());
    }
    let mut pos = 1usize;

    let blen_slice = bytes.get(pos..pos + 2).ok_or_else(malformed)?;
    let branch_len = u16::from_le_bytes([blen_slice[0], blen_slice[1]]) as usize;
    pos += 2;

    let branch_end = pos.checked_add(branch_len).ok_or_else(malformed)?;
    let branch_slice = bytes.get(pos..branch_end).ok_or_else(malformed)?;
    let branch_str = core::str::from_utf8(branch_slice).map_err(|_| malformed())?;
    if branch_str.is_empty() || branch_str.bytes().any(|b| b == 0) {
        return Err(malformed());
    }
    pos = branch_end;

    let seq_end = pos.checked_add(8).ok_or_else(malformed)?;
    let seq_slice = bytes.get(pos..seq_end).ok_or_else(malformed)?;
    let seq = u64::from_le_bytes(seq_slice.try_into().unwrap());
    pos = seq_end;

    let root_end = pos.checked_add(32).ok_or_else(malformed)?;
    let root_slice = bytes.get(pos..root_end).ok_or_else(malformed)?;
    let filtered_fs_root = Hash::from(<[u8; 32]>::try_from(root_slice).unwrap());
    pos = root_end;

    let count_end = pos.checked_add(4).ok_or_else(malformed)?;
    let count_slice = bytes.get(pos..count_end).ok_or_else(malformed)?;
    let count = u32::from_le_bytes([
        count_slice[0],
        count_slice[1],
        count_slice[2],
        count_slice[3],
    ]) as usize;
    pos = count_end;

    let expected_tail = count.checked_mul(OBJECT_ENTRY_BYTES).ok_or_else(malformed)?;
    if bytes.len().saturating_sub(pos) != expected_tail {
        return Err(malformed());
    }

    let mut object_hashes = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = bytes[pos];
        if !is_valid_object_kind(kind) {
            return Err(malformed());
        }
        let hash = Hash::from(<[u8; 32]>::try_from(&bytes[pos + 1..pos + 33]).unwrap());
        pos += OBJECT_ENTRY_BYTES;
        object_hashes.push((kind, hash));
    }

    Ok(SyncAdvertisement {
        branch: String::from(branch_str),
        seq,
        filtered_fs_root,
        object_hashes,
    })
}

/// Compact wire encoding for a `(kind, hash)` want list:
/// `[u8 version=1][u32 count LE][(u8 kind, 32B hash) * count]`.
pub fn encode_want_list(want: &[(u8, Hash)]) -> Vec<u8> {
    let count = want.len().min(u32::MAX as usize);
    let mut out = Vec::with_capacity(1 + 4 + count * OBJECT_ENTRY_BYTES);
    out.push(HANDSHAKE_WIRE_VERSION);
    out.extend_from_slice(&(count as u32).to_le_bytes());
    for &(kind, hash) in &want[..count] {
        out.push(kind);
        out.extend_from_slice(hash.as_bytes());
    }
    out
}

/// Strictly decode a wire-encoded `(kind, hash)` want list.
pub fn decode_want_list(bytes: &[u8]) -> Result<Vec<(u8, Hash)>, StoreError> {
    if bytes.len() < 5 {
        return Err(malformed());
    }
    if bytes[0] != HANDSHAKE_WIRE_VERSION {
        return Err(malformed());
    }
    let count = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]) as usize;
    let expected_tail = count.checked_mul(OBJECT_ENTRY_BYTES).ok_or_else(malformed)?;
    if bytes.len() - 5 != expected_tail {
        return Err(malformed());
    }

    let mut pos = 5usize;
    let mut want = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = bytes[pos];
        if !is_valid_object_kind(kind) {
            return Err(malformed());
        }
        let hash = Hash::from(<[u8; 32]>::try_from(&bytes[pos + 1..pos + 33]).unwrap());
        pos += OBJECT_ENTRY_BYTES;
        want.push((kind, hash));
    }
    Ok(want)
}
