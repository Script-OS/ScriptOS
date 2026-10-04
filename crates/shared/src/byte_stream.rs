//! Shared typed byte-stream facets and the v1 nonblocking I/O wire.
//!
//! `HandleType::ByteSource` and `HandleType::ByteSink` are already assigned by the Native ABI.
//! These are the readiness bits owned by their respective stream objects. The observation
//! sequence belongs to the existing WaitCore source; the result codec only carries one observed
//! value from the same object gate as the attempted I/O.

use crate::kernel_abi::OperationId;

/// Operation numbers are scoped by the target handle kind; both interfaces have one v1 I/O op.
pub const BYTE_SOURCE_OPERATION_READ: OperationId = OperationId(1);
pub const BYTE_SINK_OPERATION_WRITE: OperationId = OperationId(1);
pub const BYTE_SOURCE_RIGHT_READ: u64 = 1 << 0;
pub const BYTE_SOURCE_RIGHT_WAIT: u64 = 1 << 1;
pub const BYTE_SOURCE_KNOWN_RIGHTS: u64 = BYTE_SOURCE_RIGHT_READ | BYTE_SOURCE_RIGHT_WAIT;
pub const BYTE_SINK_RIGHT_WRITE: u64 = 1 << 0;
pub const BYTE_SINK_RIGHT_WAIT: u64 = 1 << 1;
pub const BYTE_SINK_KNOWN_RIGHTS: u64 = BYTE_SINK_RIGHT_WRITE | BYTE_SINK_RIGHT_WAIT;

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

/// Successful `CapInvoke` returns one of these typed outcomes in a1, the accepted byte count
/// in a2 (zero for all other outcomes), and the exact WaitCore sequence in a3. A transport or
/// authority error is instead returned in a0 as `KernelStatus` with zero payload words.
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteIoOutcomeKind {
    Bytes = 1,
    WouldBlock = 2,
    EndOfFile = 3,
    BrokenStream = 4,
}

impl ByteIoOutcomeKind {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            1 => Some(Self::Bytes),
            2 => Some(Self::WouldBlock),
            3 => Some(Self::EndOfFile),
            4 => Some(Self::BrokenStream),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteIoResult {
    pub kind: ByteIoOutcomeKind,
    pub count: u64,
    pub readiness_sequence: u64,
}

impl ByteIoResult {
    pub const fn bytes(count: u64, sequence: u64) -> Self {
        Self {
            kind: ByteIoOutcomeKind::Bytes,
            count,
            readiness_sequence: sequence,
        }
    }

    pub const fn would_block(sequence: u64) -> Self {
        Self {
            kind: ByteIoOutcomeKind::WouldBlock,
            count: 0,
            readiness_sequence: sequence,
        }
    }

    pub const fn end_of_file(sequence: u64) -> Self {
        Self {
            kind: ByteIoOutcomeKind::EndOfFile,
            count: 0,
            readiness_sequence: sequence,
        }
    }

    pub const fn broken_stream(sequence: u64) -> Self {
        Self {
            kind: ByteIoOutcomeKind::BrokenStream,
            count: 0,
            readiness_sequence: sequence,
        }
    }

    pub const fn to_result_words(self) -> [u64; 3] {
        [self.kind as u64, self.count, self.readiness_sequence]
    }

    /// Decode only the typed success payload. `requested` is the exact call's input length;
    /// count must not exceed it or turn a nonempty call into a false zero-byte success.
    pub const fn from_read_words(words: [u64; 3], requested: u64) -> Option<Self> {
        Self::decode(words, requested, true)
    }

    pub const fn from_write_words(words: [u64; 3], requested: u64) -> Option<Self> {
        Self::decode(words, requested, false)
    }

    const fn decode(words: [u64; 3], requested: u64, read: bool) -> Option<Self> {
        let kind = match ByteIoOutcomeKind::from_raw(words[0]) {
            Some(kind) => kind,
            None => return None,
        };
        let count = words[1];
        match kind {
            ByteIoOutcomeKind::Bytes if count > requested || (requested != 0 && count == 0) => {
                return None;
            }
            ByteIoOutcomeKind::Bytes => {}
            ByteIoOutcomeKind::WouldBlock if requested == 0 || count != 0 => return None,
            ByteIoOutcomeKind::EndOfFile if !read || requested == 0 || count != 0 => return None,
            ByteIoOutcomeKind::BrokenStream if read || count != 0 => return None,
            _ => {}
        }
        Some(Self {
            kind,
            count,
            readiness_sequence: words[2],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        decode_request, CapInvokeControl, DecodedKernelRequest, HandleType, InvokeMode, KernelCall,
        KernelStatus, RawHandle, TrapRequestWords,
    };

    fn request(kind: HandleType, operation: OperationId, address: u64, length: u64) -> [u64; 7] {
        [
            RawHandle::new(0, 1, kind).unwrap().raw(),
            CapInvokeControl::new(operation, InvokeMode::Blocking, 2, 0)
                .unwrap()
                .raw(),
            0,
            0,
            address,
            length,
            0,
        ]
    }

    #[test]
    fn read_and_write_have_one_canonical_request_shape() {
        for (kind, operation) in [
            (HandleType::ByteSource, BYTE_SOURCE_OPERATION_READ),
            (HandleType::ByteSink, BYTE_SINK_OPERATION_WRITE),
        ] {
            for (address, length) in [(0, 0), (0x1000, 1), (0x1000, u64::MAX - 0x1000)] {
                assert!(matches!(
                    decode_request(
                        KernelCall::CapInvoke as u64,
                        TrapRequestWords {
                            words: request(kind, operation, address, length)
                        }
                    ),
                    Ok(DecodedKernelRequest::CapInvoke(_))
                ));
            }
            for (address, length) in [(1, 0), (0, 1), (u64::MAX, 2)] {
                assert_eq!(
                    decode_request(
                        KernelCall::CapInvoke as u64,
                        TrapRequestWords {
                            words: request(kind, operation, address, length)
                        }
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
            let mut malformed = request(kind, operation, 0x1000, 1);
            malformed[2] = 1;
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: malformed }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
            malformed = request(kind, operation, 0x1000, 1);
            malformed[1] = CapInvokeControl::new(operation, InvokeMode::Receive, 2, 0)
                .unwrap()
                .raw();
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: malformed }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
            for (inline_count, attachment_count) in [(1, 0), (2, 1)] {
                malformed = request(kind, operation, 0x1000, 1);
                malformed[1] = CapInvokeControl::new(
                    operation,
                    InvokeMode::Blocking,
                    inline_count,
                    attachment_count,
                )
                .unwrap()
                .raw();
                assert_eq!(
                    decode_request(
                        KernelCall::CapInvoke as u64,
                        TrapRequestWords { words: malformed }
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                );
            }
            malformed = request(kind, operation, 0x1000, 1);
            malformed[3] = 1;
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: malformed }
                ),
                Err(KernelStatus::InvalidDescriptor)
            );
            let unknown = request(kind, OperationId(2), 0x1000, 1);
            assert_eq!(
                decode_request(
                    KernelCall::CapInvoke as u64,
                    TrapRequestWords { words: unknown }
                ),
                Err(KernelStatus::UnsupportedOperation)
            );
        }
    }

    #[test]
    fn typed_result_codec_rejects_wrong_direction_count_and_zero_progress() {
        for count in [0, 1, 7] {
            let result = ByteIoResult::bytes(count, 0);
            assert_eq!(
                ByteIoResult::from_read_words(result.to_result_words(), count),
                Some(result)
            );
            assert_eq!(
                ByteIoResult::from_write_words(result.to_result_words(), count),
                Some(result)
            );
        }
        assert_eq!(ByteIoResult::from_read_words([1, 0, 2], 1), None);
        assert_eq!(ByteIoResult::from_write_words([1, 2, 2], 1), None);
        assert_eq!(ByteIoResult::from_read_words([2, 0, 0], 0), None);
        assert_eq!(
            ByteIoResult::from_read_words([3, 0, 1], 1),
            Some(ByteIoResult::end_of_file(1))
        );
        assert_eq!(ByteIoResult::from_write_words([3, 0, 1], 1), None);
        assert_eq!(
            ByteIoResult::from_write_words([4, 0, 1], 0),
            Some(ByteIoResult::broken_stream(1))
        );
        assert_eq!(ByteIoResult::from_read_words([4, 0, 1], 1), None);
        assert_eq!(ByteIoResult::from_read_words([5, 0, 1], 1), None);
        assert_eq!(ByteIoResult::from_write_words([2, 1, 1], 1), None);
        assert_eq!(
            ByteIoResult::from_write_words([2, 0, u64::MAX], 4),
            Some(ByteIoResult::would_block(u64::MAX))
        );
    }
}
