//! Shared typed byte-stream facets.
//!
//! `HandleType::ByteSource` and `HandleType::ByteSink` are already assigned by the Native ABI.
//! These are the readiness bits owned by their respective stream objects. The observation
//! sequence belongs to the existing WaitCore source; it is never stored in a stream codec.

pub const BYTE_SOURCE_READABLE: u32 = 1 << 0;
pub const BYTE_SOURCE_EOF: u32 = 1 << 1;
pub const BYTE_SOURCE_READINESS_MASK: u32 = BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF;

pub const BYTE_SINK_WRITABLE: u32 = 1 << 0;
/// A failed atomic write waits with `BROKEN` interest and the exact sink sequence returned by
/// that attempt. While the peer is live, the interest is not a readiness level; credit increases
/// still wake it through WaitCore's sequence mismatch. Peer close sets this level directly.
/// The sink producer publishes on credit increase, reader loss, and writable-level changes.
pub const BYTE_SINK_BROKEN: u32 = 1 << 1;
pub const BYTE_SINK_READINESS_MASK: u32 = BYTE_SINK_WRITABLE | BYTE_SINK_BROKEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryClass {
    LosslessStream,
    PresentationStream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurabilityClass {
    Volatile,
    Flushable,
    DurableReceiptCapable,
}
