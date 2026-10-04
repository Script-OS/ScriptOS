//! Bounded byte queue shared by the two typed ends of an anonymous stream.
//!
//! The outer object/handle gate owns endpoint references and publishes the two readiness
//! levels through `WaitCore`. This core deliberately has no second readiness sequence. A
//! producer must preflight its WaitCore publications before mutating the queue, then publish
//! the levels returned here while it still holds that gate.

use shared::byte_stream::{
    BYTE_SINK_BROKEN, BYTE_SINK_WRITABLE, BYTE_SOURCE_EOF, BYTE_SOURCE_READABLE,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum ReadOutcome {
    Bytes(usize),
    WouldBlock,
    EndOfFile,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum WriteOutcome {
    Bytes(usize),
    WouldBlock,
    BrokenStream,
    Closed,
}

/// One ring is the data plane for every reader and writer reference to this channel.
/// The outer authority gate serializes calls on the same instance. `N` is charged capacity,
/// not an automatically growing allocation or a promise of free workspace quota.
pub struct ByteChannel<const N: usize> {
    bytes: [u8; N],
    head: usize,
    len: usize,
    readers: u32,
    writers: u32,
    atomic_write_limit: usize,
}

impl<const N: usize> ByteChannel<N> {
    /// The initial pair owns one reader and one writer reference each. A later attachment
    /// may retain an existing end, but an end with no references cannot be resurrected.
    pub const fn new(atomic_write_limit: usize) -> Option<Self> {
        if N == 0 || N > u32::MAX as usize || atomic_write_limit == 0 || atomic_write_limit > N {
            return None;
        }
        Some(Self {
            bytes: [0; N],
            head: 0,
            len: 0,
            readers: 1,
            writers: 1,
            atomic_write_limit,
        })
    }

    pub const fn capacity(&self) -> usize {
        N
    }

    pub const fn available_credit(&self) -> usize {
        N - self.len
    }

    pub const fn atomic_write_limit(&self) -> usize {
        self.atomic_write_limit
    }

    pub const fn source_readiness(&self) -> u32 {
        if self.len != 0 {
            BYTE_SOURCE_READABLE
        } else if self.writers == 0 {
            BYTE_SOURCE_EOF
        } else {
            0
        }
    }

    pub const fn sink_readiness(&self) -> u32 {
        if self.readers == 0 {
            BYTE_SINK_BROKEN
        } else if self.len < N {
            BYTE_SINK_WRITABLE
        } else {
            0
        }
    }

    pub fn retain_reader(&mut self) -> bool {
        if self.readers == 0 {
            return false;
        }
        match self.readers.checked_add(1) {
            Some(next) => {
                self.readers = next;
                true
            }
            None => false,
        }
    }

    pub fn retain_writer(&mut self) -> bool {
        if self.writers == 0 {
            return false;
        }
        match self.writers.checked_add(1) {
            Some(next) => {
                self.writers = next;
                true
            }
            None => false,
        }
    }

    /// Exact handle release cannot fail. Last-reader close discards unread bytes because no
    /// source authority remains to consume them; later writes report `BrokenStream`.
    pub fn release_reader(&mut self) {
        assert!(self.readers != 0);
        self.readers -= 1;
        if self.readers == 0 {
            self.bytes.fill(0);
            self.head = 0;
            self.len = 0;
        }
    }

    pub fn release_writer(&mut self) {
        assert!(self.writers != 0);
        self.writers -= 1;
    }

    /// The caller snapshots untrusted input before this operation. A write within the atomic
    /// limit either appends all bytes under the gate or appends none; larger writes may be
    /// partial. A closed peer is reported even for an empty request.
    pub fn write(&mut self, input: &[u8]) -> WriteOutcome {
        if self.writers == 0 {
            return WriteOutcome::Closed;
        }
        if self.readers == 0 {
            return WriteOutcome::BrokenStream;
        }
        if input.is_empty() {
            return WriteOutcome::Bytes(0);
        }
        let credit = self.available_credit();
        if credit == 0 || (input.len() <= self.atomic_write_limit && credit < input.len()) {
            return WriteOutcome::WouldBlock;
        }
        let count = core::cmp::min(input.len(), credit);
        let tail = self.advance(self.head, self.len);
        let first = core::cmp::min(count, N - tail);
        self.bytes[tail..tail + first].copy_from_slice(&input[..first]);
        self.bytes[..count - first].copy_from_slice(&input[first..count]);
        self.len += count;
        WriteOutcome::Bytes(count)
    }

    /// Invokes copyout while the caller holds the one channel/WaitCore gate. If copyout fails,
    /// no bytes are consumed and no credit is returned. The callback may write a partial user
    /// buffer before failing; it must not reenter this channel or release the gate.
    pub fn read_with<E>(
        &mut self,
        requested: usize,
        copyout: impl FnOnce(&[u8], &[u8]) -> Result<(), E>,
    ) -> Result<ReadOutcome, E> {
        if self.readers == 0 {
            return Ok(ReadOutcome::Closed);
        }
        if requested == 0 {
            return Ok(ReadOutcome::Bytes(0));
        }
        if self.len == 0 {
            return Ok(if self.writers == 0 {
                ReadOutcome::EndOfFile
            } else {
                ReadOutcome::WouldBlock
            });
        }
        let count = core::cmp::min(requested, self.len);
        let first = core::cmp::min(count, N - self.head);
        copyout(
            &self.bytes[self.head..self.head + first],
            &self.bytes[..count - first],
        )?;
        self.bytes[self.head..self.head + first].fill(0);
        self.bytes[..count - first].fill(0);
        self.head = self.advance(self.head, count);
        self.len -= count;
        Ok(ReadOutcome::Bytes(count))
    }

    const fn advance(&self, start: usize, count: usize) -> usize {
        if count >= N - start {
            count - (N - start)
        } else {
            start + count
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::{ThreadKey, WaitCommit, WaitCore, WaitSpec, WaitStart};
    use security::Deadline;
    extern crate std;
    use std::vec::Vec;

    fn read<const N: usize>(
        channel: &mut ByteChannel<N>,
        requested: usize,
    ) -> (ReadOutcome, Vec<u8>) {
        let mut output = Vec::new();
        let outcome = channel
            .read_with(requested, |first, second| {
                output.extend_from_slice(first);
                output.extend_from_slice(second);
                Ok::<_, ()>(())
            })
            .unwrap();
        (outcome, output)
    }

    #[test]
    fn ring_wrap_partial_and_credit_reuse_preserve_exact_bytes() {
        let mut channel = ByteChannel::<8>::new(4).unwrap();
        assert_eq!(channel.write(b"abcdef"), WriteOutcome::Bytes(6));
        assert_eq!(
            read(&mut channel, 4),
            (ReadOutcome::Bytes(4), b"abcd".to_vec())
        );
        assert_eq!(channel.available_credit(), 6);
        assert_eq!(channel.write(b"ghijklmn"), WriteOutcome::Bytes(6));
        assert_eq!(channel.write(b"x"), WriteOutcome::WouldBlock);
        assert_eq!(
            read(&mut channel, 8),
            (ReadOutcome::Bytes(8), b"efghijkl".to_vec())
        );
        assert_eq!(channel.available_credit(), 8);
        assert_eq!(channel.write(b"mn"), WriteOutcome::Bytes(2));
        assert_eq!(
            read(&mut channel, 8),
            (ReadOutcome::Bytes(2), b"mn".to_vec())
        );
    }

    #[test]
    fn small_writes_are_all_or_nothing_across_writers() {
        let mut channel = ByteChannel::<8>::new(4).unwrap();
        assert!(channel.retain_writer());
        assert_eq!(channel.write(b"aaaaaa"), WriteOutcome::Bytes(6));
        assert_eq!(channel.write(b"BBBB"), WriteOutcome::WouldBlock);
        assert_eq!(
            read(&mut channel, 3),
            (ReadOutcome::Bytes(3), b"aaa".to_vec())
        );
        assert_eq!(channel.write(b"BBBB"), WriteOutcome::Bytes(4));
        assert_eq!(
            read(&mut channel, 8),
            (ReadOutcome::Bytes(7), b"aaaBBBB".to_vec())
        );
    }

    #[test]
    fn failed_copyout_neither_consumes_data_nor_refunds_credit() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        assert_eq!(channel.write(b"abcd"), WriteOutcome::Bytes(4));
        assert_eq!(
            channel.read_with(3, |_, _| Err::<(), _>("copyout")),
            Err("copyout")
        );
        assert_eq!(channel.available_credit(), 0);
        assert_eq!(
            read(&mut channel, 4),
            (ReadOutcome::Bytes(4), b"abcd".to_vec())
        );
    }

    #[test]
    fn half_close_and_duplicate_references_control_eof_and_broken_stream() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        assert!(channel.retain_writer());
        channel.release_writer();
        assert_eq!(read(&mut channel, 1).0, ReadOutcome::WouldBlock);
        assert_eq!(channel.write(b"xy"), WriteOutcome::Bytes(2));
        channel.release_writer();
        assert_eq!(channel.source_readiness(), BYTE_SOURCE_READABLE);
        assert_eq!(
            read(&mut channel, 2),
            (ReadOutcome::Bytes(2), b"xy".to_vec())
        );
        assert_eq!(read(&mut channel, 1).0, ReadOutcome::EndOfFile);
        assert_eq!(channel.source_readiness(), BYTE_SOURCE_EOF);
        assert!(!channel.retain_writer());
        channel.release_reader();
        assert_eq!(channel.sink_readiness(), BYTE_SINK_BROKEN);
        assert!(!channel.retain_reader());

        let mut other = ByteChannel::<4>::new(2).unwrap();
        assert_eq!(other.write(b"xy"), WriteOutcome::Bytes(2));
        other.release_reader();
        assert_eq!(other.available_credit(), 4);
        assert_eq!(other.write(b"z"), WriteOutcome::BrokenStream);
        assert_eq!(other.write(b""), WriteOutcome::BrokenStream);
    }

    #[test]
    fn empty_operations_do_not_change_closed_or_pending_state() {
        let mut channel = ByteChannel::<2>::new(1).unwrap();
        assert_eq!(channel.write(b""), WriteOutcome::Bytes(0));
        assert_eq!(read(&mut channel, 0).0, ReadOutcome::Bytes(0));
        assert_eq!(channel.source_readiness(), 0);
        channel.release_writer();
        assert_eq!(read(&mut channel, 0).0, ReadOutcome::Bytes(0));
        assert_eq!(read(&mut channel, 1).0, ReadOutcome::EndOfFile);
    }

    #[test]
    fn bounded_producer_and_consumer_advance_past_many_wraps() {
        let mut channel = ByteChannel::<7>::new(3).unwrap();
        let expected = b"first-writer-second-writer-third-writer";
        let mut accepted = 0;
        let mut received = Vec::new();
        while accepted != expected.len() || received.len() != expected.len() {
            if accepted != expected.len() {
                match channel.write(&expected[accepted..]) {
                    WriteOutcome::Bytes(count) => accepted += count,
                    WriteOutcome::WouldBlock => {}
                    other => panic!("unexpected write outcome: {other:?}"),
                }
            }
            let (outcome, bytes) = read(&mut channel, 2);
            match outcome {
                ReadOutcome::Bytes(count) => {
                    assert_eq!(count, bytes.len());
                    received.extend_from_slice(&bytes);
                }
                ReadOutcome::WouldBlock => {}
                other => panic!("unexpected read outcome: {other:?}"),
            }
        }
        assert_eq!(received, expected);
        assert_eq!(channel.available_credit(), channel.capacity());
    }

    #[test]
    fn one_reader_close_does_not_break_a_remaining_reader() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        assert!(channel.retain_reader());
        channel.release_reader();
        assert_eq!(channel.write(b"ok"), WriteOutcome::Bytes(2));
        assert_eq!(
            read(&mut channel, 4),
            (ReadOutcome::Bytes(2), b"ok".to_vec())
        );
        assert!(ByteChannel::<4>::new(0).is_none());
        assert!(ByteChannel::<4>::new(5).is_none());
        assert!(ByteChannel::<0>::new(1).is_none());
    }

    #[test]
    fn readable_and_eof_wake_through_the_existing_wait_sequence() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let spec = |observed_sequence| WaitSpec {
            source,
            interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
            observed_sequence,
            user_key: 17,
        };
        let wait = match waits
            .prepare_wait(
                thread,
                &[spec(0)],
                Deadline::new(100, 1),
                Deadline::new(10, 1),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            other => panic!("unexpected initial poll: {other:?}"),
        };
        assert_eq!(
            waits.commit_wait(wait, Deadline::new(11, 1)).unwrap(),
            WaitCommit::Waiting
        );
        waits.preflight_publish_readiness(source).unwrap();
        waits.preflight_publish_readiness(sink).unwrap();
        assert_eq!(channel.write(b"x"), WriteOutcome::Bytes(1));
        assert_eq!(
            waits
                .publish_readiness(source, channel.source_readiness())
                .unwrap()
                .as_slice(),
            &[wait]
        );
        let _ = waits
            .publish_readiness(sink, channel.sink_readiness())
            .unwrap();
        let first = waits.take_result(wait).unwrap();
        assert_eq!(first.readiness_sequence, 1);
        assert_eq!(first.readiness, BYTE_SOURCE_READABLE);
        waits.preflight_publish_readiness(source).unwrap();
        assert_eq!(
            read(&mut channel, 1),
            (ReadOutcome::Bytes(1), b"x".to_vec())
        );
        let _ = waits
            .publish_readiness(source, channel.source_readiness())
            .unwrap();
        waits.preflight_publish_readiness(source).unwrap();
        channel.release_writer();
        let _ = waits
            .publish_readiness(source, channel.source_readiness())
            .unwrap();
        assert_eq!(waits.source_snapshot(source).unwrap(), (3, BYTE_SOURCE_EOF));
        match waits
            .prepare_wait(
                thread,
                &[spec(2)],
                Deadline::new(100, 1),
                Deadline::new(12, 1),
            )
            .unwrap()
        {
            WaitStart::Immediate(result) => {
                assert_eq!(result.readiness_sequence, 3);
                assert_eq!(result.readiness, BYTE_SOURCE_EOF);
            }
            other => panic!("EOF lost its readiness: {other:?}"),
        }
    }

    #[test]
    fn atomic_writer_waits_for_credit_change_without_writable_level_spin() {
        let mut channel = ByteChannel::<8>::new(4).unwrap();
        let mut waits = WaitCore::<1, 1, 1>::new();
        let sink = waits.create_source().unwrap();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        assert_eq!(channel.write(b"abcdef"), WriteOutcome::Bytes(6));
        let _ = waits
            .publish_readiness(sink, channel.sink_readiness())
            .unwrap();
        assert_eq!(channel.sink_readiness(), BYTE_SINK_WRITABLE);
        assert_eq!(channel.write(b"WXYZ"), WriteOutcome::WouldBlock);

        for expected_credit in [3, 4] {
            // A failed typed write returns this exact sequence from the same outer gate.
            let (sequence, _) = waits.source_snapshot(sink).unwrap();
            let spec = WaitSpec {
                source: sink,
                interests: BYTE_SINK_BROKEN,
                observed_sequence: sequence,
                user_key: 1,
            };
            let wait = match waits
                .prepare_wait(thread, &[spec], Deadline::new(100, 1), Deadline::new(10, 1))
                .unwrap()
            {
                WaitStart::Prepared(wait) => wait,
                other => panic!("writable level caused a spin: {other:?}"),
            };
            assert_eq!(
                waits.commit_wait(wait, Deadline::new(11, 1)).unwrap(),
                WaitCommit::Waiting
            );
            waits.preflight_publish_readiness(sink).unwrap();
            assert_eq!(read(&mut channel, 1).0, ReadOutcome::Bytes(1));
            assert_eq!(channel.available_credit(), expected_credit);
            assert_eq!(
                waits
                    .publish_readiness(sink, channel.sink_readiness())
                    .unwrap()
                    .as_slice(),
                &[wait]
            );
            let result = waits.take_result(wait).unwrap();
            assert_eq!(result.readiness_sequence, sequence + 1);
            assert_eq!(result.readiness, BYTE_SINK_WRITABLE);
            if expected_credit == 3 {
                assert_eq!(channel.write(b"WXYZ"), WriteOutcome::WouldBlock);
            }
        }
        assert_eq!(channel.write(b"WXYZ"), WriteOutcome::Bytes(4));
    }
}
