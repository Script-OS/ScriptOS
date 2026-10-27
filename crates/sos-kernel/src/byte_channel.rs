//! Bounded byte queue shared by the two typed ends of an anonymous stream.
//!
//! The outer object/handle gate owns endpoint references. The typed read/write helpers
//! publish readiness through `WaitCore` while the caller holds that same gate. This core
//! deliberately has no second readiness sequence; endpoint creation and close still belong
//! to the outer authority.

use core::mem::MaybeUninit;

use crate::capability::{HandleTable, ObjectRef};
use crate::lifecycle::ChargeOwner;
use crate::wait::{WaitCore, WaitSourceId, WakeBatch};
use security::{GrantCeiling, RevocationStamp, Rights};
use shared::byte_stream::{
    BYTE_SINK_BROKEN, BYTE_SINK_READINESS_MASK, BYTE_SINK_RIGHT_WAIT, BYTE_SINK_WRITABLE,
    BYTE_SOURCE_EOF, BYTE_SOURCE_READABLE, BYTE_SOURCE_READINESS_MASK, BYTE_SOURCE_RIGHT_WAIT,
    ByteIoResult,
};
use shared::kernel_abi::{HandleType, KernelStatus, RawHandle};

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
    /// Predict the exact readiness publications before a write changes bytes. The formal
    /// trap uses this slice for the joint WaitCore/scheduler wake preflight.
    pub(crate) fn planned_write_events(
        &self,
        source: WaitSourceId,
        sink: WaitSourceId,
        requested: usize,
    ) -> ([(WaitSourceId, u32, bool); 2], usize) {
        let credit = self.available_credit();
        let accepted = self.writers != 0
            && self.readers != 0
            && requested != 0
            && credit != 0
            && (requested > self.atomic_write_limit || credit >= requested);
        let mut events = [(source, BYTE_SOURCE_READABLE, false), (sink, 0, false)];
        if !accepted {
            return (events, 0);
        }
        if requested >= credit {
            events[1].1 = 0;
            (events, 2)
        } else {
            (events, 1)
        }
    }

    /// A reader can drain buffered bytes after the final writer destroys its WaitSource.
    /// In that state only the source may publish its transition to EOF.
    pub(crate) fn planned_read_events(
        &self,
        source: WaitSourceId,
        sink: WaitSourceId,
        requested: usize,
    ) -> ([(WaitSourceId, u32, bool); 2], usize) {
        let mut events = [
            (
                source,
                if self.writers == 0 {
                    BYTE_SOURCE_EOF
                } else {
                    0
                },
                false,
            ),
            (sink, BYTE_SINK_WRITABLE, false),
        ];
        if self.readers == 0 || requested == 0 || self.len == 0 {
            return (events, 0);
        }
        let drains = requested >= self.len;
        if self.writers == 0 {
            return (events, usize::from(drains));
        }
        if drains {
            (events, 2)
        } else {
            events[0] = events[1];
            (events, 1)
        }
    }

    /// The caller holds the channel and WaitCore under one mutation gate. Both readiness
    /// publications are preflighted before bytes change; the result sequence is the exact
    /// sink source snapshot after this attempt. The caller dispatches both wake batches.
    pub(crate) fn write_with_wait<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        source: WaitSourceId,
        sink: WaitSourceId,
        input: &[u8],
    ) -> Result<(ByteIoResult, [WakeBatch<T>; 2]), KernelStatus> {
        let mut wakes = [WakeBatch::new(), WakeBatch::new()];
        let (mut sequence, _) = waits.source_snapshot(sink)?;
        let (events, count) = self.planned_write_events(source, sink, input.len());
        for (event_source, _, _) in &events[..count] {
            waits.preflight_publish_readiness(*event_source)?;
        }
        let outcome = self.write(input);
        for (event_source, readiness, _) in &events[..count] {
            wakes[usize::from(*event_source == sink)] = waits
                .publish_readiness(*event_source, *readiness)
                .expect("preflighted byte readiness under the same gate");
            if *event_source == sink {
                sequence = waits.source_snapshot(sink).expect("live sink source").0;
            }
        }
        let result = match outcome {
            WriteOutcome::Bytes(count) => ByteIoResult::bytes(count as u64, sequence),
            WriteOutcome::WouldBlock => ByteIoResult::would_block(sequence),
            WriteOutcome::BrokenStream => ByteIoResult::broken_stream(sequence),
            WriteOutcome::Closed => return Err(KernelStatus::StaleHandle),
        };
        Ok((result, wakes))
    }

    /// A failed copyout leaves the queue and both WaitCore sequences unchanged.
    pub(crate) fn read_with_wait<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        source: WaitSourceId,
        sink: WaitSourceId,
        requested: usize,
        copyout: impl FnOnce(&[u8], &[u8]) -> Result<(), KernelStatus>,
    ) -> Result<(ByteIoResult, [WakeBatch<T>; 2]), KernelStatus> {
        let mut wakes = [WakeBatch::new(), WakeBatch::new()];
        let (mut sequence, _) = waits.source_snapshot(source)?;
        let (events, count) = self.planned_read_events(source, sink, requested);
        for (event_source, _, _) in &events[..count] {
            waits.preflight_publish_readiness(*event_source)?;
        }
        let outcome = self.read_with(requested, copyout)?;
        for (event_source, readiness, _) in &events[..count] {
            wakes[usize::from(*event_source == sink)] = waits
                .publish_readiness(*event_source, *readiness)
                .expect("preflighted byte readiness under the same gate");
            if *event_source == source {
                sequence = waits.source_snapshot(source).expect("live source").0;
            }
        }
        let result = match outcome {
            ReadOutcome::Bytes(count) => ByteIoResult::bytes(count as u64, sequence),
            ReadOutcome::WouldBlock => ByteIoResult::would_block(sequence),
            ReadOutcome::EndOfFile => ByteIoResult::end_of_file(sequence),
            ReadOutcome::Closed => return Err(KernelStatus::StaleHandle),
        };
        Ok((result, wakes))
    }

    /// Release one source reference. Its last close destroys the source WaitSource and
    /// publishes BROKEN to a surviving sink. The caller dispatches both wake batches.
    pub(crate) fn release_reader_with_wait<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        source: WaitSourceId,
        sink: WaitSourceId,
    ) -> Result<[WakeBatch<T>; 2], KernelStatus> {
        let last = self.readers == 1;
        if last {
            waits.preflight_destroy_source(source)?;
            if self.writers != 0 {
                waits.preflight_publish_readiness(sink)?;
            }
        }
        self.release_reader();
        let mut wakes = [WakeBatch::new(), WakeBatch::new()];
        if last {
            wakes[0] = waits
                .destroy_source(source)
                .expect("preflighted source destruction under the same gate");
            if self.writers != 0 {
                wakes[1] = waits
                    .publish_readiness(sink, self.sink_readiness())
                    .expect("preflighted sink publication under the same gate");
            }
        }
        Ok(wakes)
    }

    /// Release one sink reference. Its last close destroys the sink WaitSource and
    /// publishes EOF or remaining READABLE bytes to a surviving source.
    pub(crate) fn release_writer_with_wait<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        source: WaitSourceId,
        sink: WaitSourceId,
    ) -> Result<[WakeBatch<T>; 2], KernelStatus> {
        let last = self.writers == 1;
        if last {
            waits.preflight_destroy_source(sink)?;
            if self.readers != 0 {
                waits.preflight_publish_readiness(source)?;
            }
        }
        self.release_writer();
        let mut wakes = [WakeBatch::new(), WakeBatch::new()];
        if last {
            wakes[0] = waits
                .destroy_source(sink)
                .expect("preflighted sink destruction under the same gate");
            if self.readers != 0 {
                wakes[1] = waits
                    .publish_readiness(source, self.source_readiness())
                    .expect("preflighted source publication under the same gate");
            }
        }
        Ok(wakes)
    }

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
            zeroize::Zeroize::zeroize(&mut self.bytes);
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
        zeroize::Zeroize::zeroize(&mut self.bytes[self.head..self.head + first]);
        zeroize::Zeroize::zeroize(&mut self.bytes[..count - first]);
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

struct LiveChannel<const BYTES: usize> {
    generation: u32,
    channel: ByteChannel<BYTES>,
    source: WaitSourceId,
    sink: WaitSourceId,
    charge_owner: Option<ChargeOwner>,
}

enum ChannelSlot<const BYTES: usize> {
    Vacant { next_generation: u32 },
    Live(LiveChannel<BYTES>),
    Retired,
}

/// Generation-local storage for charged anonymous channels. One slot owns a source/sink
/// pair and its byte credit; each end has its own typed object reference and WaitSource.
pub(crate) struct ByteChannelArena<const CHANNELS: usize, const BYTES: usize> {
    slots: [ChannelSlot<BYTES>; CHANNELS],
}

impl<const CHANNELS: usize, const BYTES: usize> ByteChannelArena<CHANNELS, BYTES> {
    pub(crate) const fn new() -> Self {
        assert!(CHANNELS <= RawHandle::SLOT_MASK as usize + 1);
        Self {
            slots: [const { ChannelSlot::Vacant { next_generation: 1 } }; CHANNELS],
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(CHANNELS <= RawHandle::SLOT_MASK as usize + 1);
        // SAFETY: `out` is uninitialized storage and every slot is written exactly once.
        let slots = unsafe { core::ptr::addr_of_mut!((*out.as_mut_ptr()).slots) }
            .cast::<ChannelSlot<BYTES>>();
        for index in 0..CHANNELS {
            // SAFETY: `index` is in range and no overlapping initialized slot is read.
            unsafe {
                slots
                    .add(index)
                    .write(ChannelSlot::Vacant { next_generation: 1 })
            };
        }
    }

    pub(crate) fn create<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        atomic_write_limit: usize,
    ) -> Result<(ObjectRef, ObjectRef), KernelStatus> {
        let channel =
            ByteChannel::<BYTES>::new(atomic_write_limit).ok_or(KernelStatus::InvalidDescriptor)?;
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, ChannelSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let ChannelSlot::Vacant { next_generation } = &self.slots[slot] else {
            unreachable!()
        };
        let next_generation = *next_generation;
        let source = ObjectRef::new(HandleType::ByteSource, slot as u32, next_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let sink = ObjectRef::new(HandleType::ByteSink, slot as u32, next_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let pair = waits.preflight_create_source_pair()?;
        let (source_wait, sink_wait) = waits.commit_create_source_pair(pair);
        waits
            .publish_readiness(sink_wait, channel.sink_readiness())
            .expect("new sink source has sequence zero and no registrations");
        self.slots[slot] = ChannelSlot::Live(LiveChannel {
            generation: next_generation,
            channel,
            source: source_wait,
            sink: sink_wait,
            charge_owner: None,
        });
        Ok((source, sink))
    }

    /// The creator holds the process handle table, channel arena and WaitCore under one
    /// authority gate. Check both local slots before allocating either channel end.
    pub(crate) fn create_owned<const H: usize, const T: usize, const S: usize, const R: usize>(
        &mut self,
        handles: &mut HandleTable<H>,
        waits: &mut WaitCore<T, S, R>,
        atomic_write_limit: usize,
        source_grant: GrantCeiling,
        sink_grant: GrantCeiling,
    ) -> Result<(RawHandle, RawHandle), KernelStatus> {
        handles.preflight_issue_byte_channel_pair()?;
        let (source, sink) = self.create(waits, atomic_write_limit)?;
        Ok(handles.issue_byte_channel_pair(source, source_grant, sink, sink_grant)
            .expect("preflighted pair under the same authority gate"))
    }

    /// The ring remains charged to its original canonical owner after handle transfer or
    /// creator exit. No refund counter exists: the live slot is the occupancy receipt.
    pub(crate) fn create_charged_owned<const H: usize, const T: usize, const S: usize, const R: usize>(
        &mut self,
        handles: &mut HandleTable<H>,
        waits: &mut WaitCore<T, S, R>,
        owner: ChargeOwner,
        source_grant: GrantCeiling,
        sink_grant: GrantCeiling,
    ) -> Result<(RawHandle, RawHandle), KernelStatus> {
        const CHANNELS_PER_OWNER: usize = 4;
        if self.slots.iter().filter(|slot| matches!(slot,
            ChannelSlot::Live(live) if live.charge_owner == Some(owner))).count() >= CHANNELS_PER_OWNER {
            return Err(KernelStatus::ResourceExhausted);
        }
        let pair = self.create_owned(handles, waits, BYTES, source_grant, sink_grant)?;
        let object = handles.resolve(pair.0, HandleType::ByteSource, Rights::NONE)?.object;
        self.locate_mut(object)?.charge_owner = Some(owner);
        Ok(pair)
    }

    pub(crate) fn next_pair_revocations(&self) -> Result<(RevocationStamp, RevocationStamp), KernelStatus> {
        let (slot, generation) = self.slots.iter().enumerate().find_map(|(slot, entry)|
            match entry { ChannelSlot::Vacant { next_generation } => Some((slot, *next_generation)), _ => None })
            .ok_or(KernelStatus::ResourceExhausted)?;
        let stamp = |kind| RawHandle::new(slot as u32, generation, kind)
            .map(|raw| RevocationStamp::new(raw.raw(), 1)).ok_or(KernelStatus::ResourceExhausted);
        Ok((stamp(HandleType::ByteSource)?, stamp(HandleType::ByteSink)?))
    }

    pub(crate) fn io_plan(&self, object: ObjectRef, requested: usize)
        -> Result<(usize, [(WaitSourceId, u32, bool); 2], usize), KernelStatus> {
        let live = self.locate(object)?;
        let (bytes, events, count) = match object.kind {
            HandleType::ByteSource => {
                let (events, count) = live.channel.planned_read_events(live.source, live.sink, requested);
                (requested.min(live.channel.len), events, count)
            }
            HandleType::ByteSink => {
                let credit = live.channel.available_credit();
                let bytes = if live.channel.readers == 0
                    || (requested <= live.channel.atomic_write_limit && requested > credit) {
                    0
                } else { requested.min(credit) };
                let (events, count) = live.channel.planned_write_events(live.source, live.sink, requested);
                (bytes, events, count)
            }
            _ => unreachable!(),
        };
        Ok((bytes, events, count))
    }

    pub(crate) fn validate_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        let live = self.locate(object)?;
        let refs = if object.kind == HandleType::ByteSource { live.channel.readers } else { live.channel.writers };
        if count == 0 || count > refs { Err(KernelStatus::StalePermit) } else { Ok(()) }
    }

    /// A generic staging rollback always retains its original owned reference. Final releases
    /// must use the IPC composite's WaitCore-aware release hook.
    pub(crate) fn release_retained(&mut self, object: ObjectRef) {
        let live = self.locate_mut(object).expect("exact retained Byte reference");
        if object.kind == HandleType::ByteSource {
            assert!(live.channel.readers > 1, "final ByteSource release requires WaitCore");
            live.channel.release_reader();
        } else {
            assert!(live.channel.writers > 1, "final ByteSink release requires WaitCore");
            live.channel.release_writer();
        }
    }

    fn locate(&self, object: ObjectRef) -> Result<&LiveChannel<BYTES>, KernelStatus> {
        if !matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            return Err(KernelStatus::WrongHandleType);
        }
        match self.slots.get(object.slot as usize) {
            Some(ChannelSlot::Live(live))
                if live.generation == object.generation
                    && match object.kind {
                        HandleType::ByteSource => live.channel.readers != 0,
                        HandleType::ByteSink => live.channel.writers != 0,
                        _ => unreachable!(),
                    } =>
            {
                Ok(live)
            }
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    fn locate_mut(&mut self, object: ObjectRef) -> Result<&mut LiveChannel<BYTES>, KernelStatus> {
        if !matches!(object.kind, HandleType::ByteSource | HandleType::ByteSink) {
            return Err(KernelStatus::WrongHandleType);
        }
        match self.slots.get_mut(object.slot as usize) {
            Some(ChannelSlot::Live(live))
                if live.generation == object.generation
                    && match object.kind {
                        HandleType::ByteSource => live.channel.readers != 0,
                        HandleType::ByteSink => live.channel.writers != 0,
                        _ => unreachable!(),
                    } =>
            {
                Ok(live)
            }
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    pub(crate) fn wait_source(
        &self,
        object: ObjectRef,
        rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        let live = self.locate(object)?;
        let (required, mask, source) = match object.kind {
            HandleType::ByteSource => (
                BYTE_SOURCE_RIGHT_WAIT,
                BYTE_SOURCE_READINESS_MASK,
                live.source,
            ),
            HandleType::ByteSink => (BYTE_SINK_RIGHT_WAIT, BYTE_SINK_READINESS_MASK, live.sink),
            _ => unreachable!(),
        };
        if !rights.contains(Rights::from_bits(required)) {
            return Err(KernelStatus::OperationDenied);
        }
        if interests == 0 || interests & !mask != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(source)
    }

    pub(crate) fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        let live = self.locate_mut(object)?;
        let retained = match object.kind {
            HandleType::ByteSource => live.channel.retain_reader(),
            HandleType::ByteSink => live.channel.retain_writer(),
            _ => unreachable!(),
        };
        if retained {
            Ok(())
        } else {
            Err(KernelStatus::ResourceExhausted)
        }
    }

    pub(crate) fn current_revocation(
        &self,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        self.locate(object)?;
        let raw = RawHandle::new(object.slot, object.generation, object.kind)
            .ok_or(KernelStatus::ResourceExhausted)?;
        Ok(RevocationStamp::new(raw.raw(), 1))
    }

    /// Validate an exact batch of references before a typed Close or D90 commit. Closing
    /// the final end may destroy its source and publish a terminal level to its peer.
    pub(crate) fn preflight_release<const T: usize, const S: usize, const R: usize>(
        &self,
        waits: &WaitCore<T, S, R>,
        object: ObjectRef,
        count: u32,
    ) -> Result<(), KernelStatus> {
        let live = self.locate(object)?;
        let (references, own, peer, peer_live) = match object.kind {
            HandleType::ByteSource => (
                live.channel.readers,
                live.source,
                live.sink,
                live.channel.writers != 0,
            ),
            HandleType::ByteSink => (
                live.channel.writers,
                live.sink,
                live.source,
                live.channel.readers != 0,
            ),
            _ => unreachable!(),
        };
        if count == 0 || count > references {
            return Err(KernelStatus::StalePermit);
        }
        if count == references {
            waits.preflight_destroy_source(own)?;
            if peer_live {
                waits.preflight_publish_readiness(peer)?;
            }
        }
        Ok(())
    }

    pub(crate) fn release<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        object: ObjectRef,
    ) -> Result<[WakeBatch<T>; 2], KernelStatus> {
        let live = self.locate_mut(object)?;
        let wakes = match object.kind {
            HandleType::ByteSource => {
                live.channel
                    .release_reader_with_wait(waits, live.source, live.sink)?
            }
            HandleType::ByteSink => {
                live.channel
                    .release_writer_with_wait(waits, live.source, live.sink)?
            }
            _ => unreachable!(),
        };
        if live.channel.readers == 0 && live.channel.writers == 0 {
            let generation = live.generation;
            self.slots[object.slot as usize] = if generation == RawHandle::GENERATION_MASK as u32 {
                ChannelSlot::Retired
            } else {
                ChannelSlot::Vacant {
                    next_generation: generation + 1,
                }
            };
        }
        Ok(wakes)
    }

    pub(crate) fn write<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        sink: ObjectRef,
        input: &[u8],
    ) -> Result<(ByteIoResult, [WakeBatch<T>; 2]), KernelStatus> {
        if sink.kind != HandleType::ByteSink {
            return Err(KernelStatus::WrongHandleType);
        }
        let live = self.locate_mut(sink)?;
        live.channel
            .write_with_wait(waits, live.source, live.sink, input)
    }

    /// Input is the already copied accepted prefix. A nonempty request with no credit is
    /// still WouldBlock; it must not become a successful zero-byte write after clipping.
    pub(crate) fn write_prepared<const T: usize, const S: usize, const R: usize>(
        &mut self, waits: &mut WaitCore<T, S, R>, sink: ObjectRef,
        requested: usize, input: &[u8],
    ) -> Result<(ByteIoResult, [WakeBatch<T>; 2]), KernelStatus> {
        if requested != 0 && input.is_empty() {
            let live = self.locate(sink)?;
            let sequence = waits.source_snapshot(live.sink)?.0;
            let result = if live.channel.readers == 0 {
                ByteIoResult::broken_stream(sequence)
            } else { ByteIoResult::would_block(sequence) };
            return Ok((result, [WakeBatch::new(), WakeBatch::new()]));
        }
        self.write(waits, sink, input)
    }

    pub(crate) fn read<const T: usize, const S: usize, const R: usize>(
        &mut self,
        waits: &mut WaitCore<T, S, R>,
        source: ObjectRef,
        requested: usize,
        copyout: impl FnOnce(&[u8], &[u8]) -> Result<(), KernelStatus>,
    ) -> Result<(ByteIoResult, [WakeBatch<T>; 2]), KernelStatus> {
        if source.kind != HandleType::ByteSource {
            return Err(KernelStatus::WrongHandleType);
        }
        let live = self.locate_mut(source)?;
        live.channel
            .read_with_wait(waits, live.source, live.sink, requested, copyout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::{ThreadKey, WaitCommit, WaitCore, WaitSpec, WaitStart};
    use security::Deadline;
    use shared::byte_stream::ByteIoOutcomeKind;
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
    fn typed_io_uses_waitcore_sequence_and_failed_copyout_preserves_credit() {
        let mut channel = ByteChannel::<8>::new(4).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        waits
            .publish_readiness(sink, channel.sink_readiness())
            .unwrap();

        let (written, _) = channel
            .write_with_wait(&mut waits, source, sink, b"abcdef")
            .unwrap();
        assert_eq!(written.kind, ByteIoOutcomeKind::Bytes);
        assert_eq!(written.count, 6);
        assert_eq!(written.readiness_sequence, 1);
        let (blocked, _) = channel
            .write_with_wait(&mut waits, source, sink, b"WXYZ")
            .unwrap();
        assert_eq!(blocked.kind, ByteIoOutcomeKind::WouldBlock);
        assert_eq!(blocked.readiness_sequence, 1);

        assert_eq!(
            channel.read_with_wait(&mut waits, source, sink, 1, |_, _| Err(
                KernelStatus::InvalidUserBuffer
            )),
            Err(KernelStatus::InvalidUserBuffer)
        );
        assert_eq!(waits.source_snapshot(sink).unwrap().0, 1);
        assert_eq!(channel.available_credit(), 2);

        let (read, _) = channel
            .read_with_wait(&mut waits, source, sink, 1, |first, second| {
                assert_eq!([first, second].concat(), b"a");
                Ok(())
            })
            .unwrap();
        assert_eq!(read.kind, ByteIoOutcomeKind::Bytes);
        assert_eq!(read.count, 1);
        assert_eq!(
            waits.source_snapshot(sink).unwrap(),
            (2, BYTE_SINK_WRITABLE)
        );
        let (blocked, _) = channel
            .write_with_wait(&mut waits, source, sink, b"WXYZ")
            .unwrap();
        assert_eq!(blocked.readiness_sequence, 2);
        assert_eq!(blocked.kind, ByteIoOutcomeKind::WouldBlock);
    }

    #[test]
    fn final_end_close_publishes_peer_terminal_and_destroys_own_wait_source() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let wait = match waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                    observed_sequence: 0,
                    user_key: 1,
                }],
                Deadline::new(100, 1),
                Deadline::new(10, 1),
            )
            .unwrap()
        {
            WaitStart::Prepared(wait) => wait,
            other => panic!("unexpected wait state: {other:?}"),
        };
        assert_eq!(
            waits.commit_wait(wait, Deadline::new(11, 1)).unwrap(),
            WaitCommit::Waiting
        );
        let wakes = channel
            .release_writer_with_wait(&mut waits, source, sink)
            .unwrap();
        assert!(wakes[0].as_slice().is_empty());
        assert_eq!(wakes[1].as_slice(), &[wait]);
        assert_eq!(waits.source_snapshot(source).unwrap(), (1, BYTE_SOURCE_EOF));
        assert_eq!(waits.source_snapshot(sink), Err(KernelStatus::StaleHandle));
        assert_eq!(waits.take_result(wait).unwrap().readiness, BYTE_SOURCE_EOF);
        channel
            .release_reader_with_wait(&mut waits, source, sink)
            .unwrap();
        assert_eq!(
            waits.source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );

        let mut channel = ByteChannel::<4>::new(2).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        channel
            .release_reader_with_wait(&mut waits, source, sink)
            .unwrap();
        assert_eq!(waits.source_snapshot(sink).unwrap(), (1, BYTE_SINK_BROKEN));
        assert_eq!(
            waits.source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );
        channel
            .release_writer_with_wait(&mut waits, source, sink)
            .unwrap();
        assert_eq!(waits.source_snapshot(sink), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn buffered_bytes_remain_readable_after_final_writer_closes() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        channel
            .write_with_wait(&mut waits, source, sink, b"abc")
            .unwrap();
        channel
            .release_writer_with_wait(&mut waits, source, sink)
            .unwrap();
        let mut output = Vec::new();
        let (result, wakes) = channel
            .read_with_wait(&mut waits, source, sink, 3, |first, second| {
                output.extend_from_slice(first);
                output.extend_from_slice(second);
                Ok(())
            })
            .unwrap();
        assert_eq!(output, b"abc");
        assert_eq!(result.kind, ByteIoOutcomeKind::Bytes);
        assert_eq!(
            result.readiness_sequence,
            waits.source_snapshot(source).unwrap().0
        );
        assert_eq!(waits.source_snapshot(source).unwrap().1, BYTE_SOURCE_EOF);
        assert!(wakes[1].as_slice().is_empty());
        assert_eq!(waits.source_snapshot(sink), Err(KernelStatus::StaleHandle));
        assert_eq!(
            channel
                .read_with_wait(&mut waits, source, sink, 1, |_, _| Ok(()))
                .unwrap()
                .0
                .kind,
            ByteIoOutcomeKind::EndOfFile
        );
    }

    #[test]
    fn readiness_plan_supports_joint_batch_preflight_before_byte_effect() {
        let mut channel = ByteChannel::<4>::new(2).unwrap();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let source = waits.create_source().unwrap();
        let sink = waits.create_source().unwrap();
        waits.publish_readiness(sink, BYTE_SINK_WRITABLE).unwrap();
        let (events, count) = channel.planned_write_events(source, sink, 4);
        assert_eq!(count, 2);
        let preview = waits
            .preflight_publish_readiness_batch::<2>(&events[..count])
            .unwrap();
        assert_eq!(channel.available_credit(), 4);
        assert_eq!(waits.source_snapshot(source).unwrap(), (0, 0));
        assert_eq!(channel.write(b"abcd"), WriteOutcome::Bytes(4));
        waits.commit_publish_readiness_batch(preview);
        assert_eq!(
            waits.source_snapshot(source).unwrap(),
            (1, BYTE_SOURCE_READABLE)
        );
        assert_eq!(waits.source_snapshot(sink).unwrap(), (2, 0));

        let (events, count) = channel.planned_read_events(source, sink, 4);
        assert_eq!(count, 2);
        let preview = waits
            .preflight_publish_readiness_batch::<2>(&events[..count])
            .unwrap();
        assert_eq!(
            channel.read_with(4, |_, _| Err::<(), _>(KernelStatus::InvalidUserBuffer)),
            Err(KernelStatus::InvalidUserBuffer)
        );
        assert_eq!(channel.available_credit(), 0);
        assert_eq!(waits.source_snapshot(sink).unwrap(), (2, 0));
        assert_eq!(
            channel
                .read_with(4, |_, _| Ok::<(), KernelStatus>(()))
                .unwrap(),
            ReadOutcome::Bytes(4)
        );
        waits.commit_publish_readiness_batch(preview);
        assert_eq!(waits.source_snapshot(source).unwrap(), (2, 0));
        assert_eq!(
            waits.source_snapshot(sink).unwrap(),
            (3, BYTE_SINK_WRITABLE)
        );
    }

    #[test]
    fn channel_arena_creates_typed_pair_and_reuses_only_after_both_ends_close() {
        let mut arena = ByteChannelArena::<1, 8>::new();
        let mut too_small = WaitCore::<1, 1, 1>::new();
        assert_eq!(
            arena.create(&mut too_small, 4),
            Err(KernelStatus::ResourceExhausted)
        );
        assert!(matches!(
            arena.slots[0],
            ChannelSlot::Vacant { next_generation: 1 }
        ));

        let mut waits = WaitCore::<1, 2, 1>::new();
        let (source, sink) = arena.create(&mut waits, 4).unwrap();
        assert_eq!(source.kind, HandleType::ByteSource);
        assert_eq!(sink.kind, HandleType::ByteSink);
        assert_eq!(source.slot, sink.slot);
        assert_eq!(source.generation, sink.generation);
        assert_ne!(
            arena.current_revocation(source).unwrap(),
            arena.current_revocation(sink).unwrap()
        );
        let source_wait = arena
            .wait_source(
                source,
                Rights::from_bits(BYTE_SOURCE_RIGHT_WAIT),
                BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
            )
            .unwrap();
        let sink_wait = arena
            .wait_source(
                sink,
                Rights::from_bits(BYTE_SINK_RIGHT_WAIT),
                BYTE_SINK_WRITABLE | BYTE_SINK_BROKEN,
            )
            .unwrap();
        assert_eq!(waits.source_snapshot(source_wait).unwrap(), (0, 0));
        assert_eq!(
            waits.source_snapshot(sink_wait).unwrap(),
            (1, BYTE_SINK_WRITABLE)
        );
        assert_eq!(
            arena.wait_source(source, Rights::NONE, BYTE_SOURCE_READABLE),
            Err(KernelStatus::OperationDenied)
        );

        assert_eq!(arena.write(&mut waits, sink, b"xy").unwrap().0.count, 2);
        let mut output = Vec::new();
        assert_eq!(
            arena
                .read(&mut waits, source, 2, |first, second| {
                    output.extend_from_slice(first);
                    output.extend_from_slice(second);
                    Ok(())
                })
                .unwrap()
                .0
                .count,
            2
        );
        assert_eq!(output, b"xy");
        arena.retain(source).unwrap();
        arena.preflight_release(&waits, source, 2).unwrap();
        arena.release(&mut waits, source).unwrap();
        assert!(arena.current_revocation(source).is_ok());
        arena.release(&mut waits, sink).unwrap();
        assert_eq!(
            arena.wait_source(
                sink,
                Rights::from_bits(BYTE_SINK_RIGHT_WAIT),
                BYTE_SINK_BROKEN
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            arena
                .read(&mut waits, source, 1, |_, _| Ok(()))
                .unwrap()
                .0
                .kind,
            ByteIoOutcomeKind::EndOfFile
        );
        arena.release(&mut waits, source).unwrap();
        let (new_source, new_sink) = arena.create(&mut waits, 4).unwrap();
        assert_eq!(new_source.generation, source.generation + 1);
        assert_eq!(new_sink.generation, sink.generation + 1);
        assert_eq!(
            arena.read(&mut waits, source, 1, |_, _| Ok(())),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn owned_pair_creation_rejects_full_handle_table_before_channel_publication() {
        use security::{Deadline, GrantBounds};

        let mut arena = ByteChannelArena::<1, 8>::new();
        let mut waits = WaitCore::<1, 2, 1>::new();
        let grant = GrantCeiling::new(
            GrantBounds::new(Rights::from_bits(BYTE_SOURCE_RIGHT_WAIT),
                Deadline::new(100, 1), 1, 0),
            RevocationStamp::new(1, 1),
        );
        let mut one_slot = HandleTable::<1>::new();
        assert_eq!(arena.create_owned(&mut one_slot, &mut waits, 4, grant, grant),
            Err(KernelStatus::HandleTableFull));
        assert!(waits.preflight_create_source_pair().is_ok());
        assert!(matches!(arena.slots[0], ChannelSlot::Vacant { next_generation: 1 }));

        let mut two_slots = HandleTable::<2>::new();
        let (source, sink) = arena.create_owned(&mut two_slots, &mut waits, 4, grant, grant)
            .unwrap();
        assert_eq!(two_slots.resolve(source, HandleType::ByteSource, Rights::NONE)
            .unwrap().object.kind, HandleType::ByteSource);
        assert_eq!(two_slots.resolve(sink, HandleType::ByteSink, Rights::NONE)
            .unwrap().object.kind, HandleType::ByteSink);
        assert!(matches!(waits.preflight_create_source_pair(),
            Err(KernelStatus::ResourceExhausted)));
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
