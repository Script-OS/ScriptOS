//! Authority-free data-plane state for trusted SYSTEM device services.
//!
//! This module never owns a `DeviceHandle`, MMIO mapping, DMA address or `Buffer` capability.
//! A production Endpoint/Buffer adapter must authenticate the caller and retain the exact live
//! buffer attachment before constructing the local correlation values accepted here.

use shared::block_service::{
    BlockEndpointRequest, BlockServiceProtocolError, BlockServiceProviderStatus,
};
use shared::kernel_abi::{BufferLocalWindowObservation, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOperation {
    Read = 1,
    Write = 2,
    Flush = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferCustody {
    /// The service may read the exact window for a block write.
    ReadBorrowed = 1,
    /// The service owns observation of the exact window until a block read completes.
    WriteTransferred = 2,
}

/// Adapter-local correlation identity for one retained Buffer attachment.
///
/// This value is deliberately not a Native handle and is never authorization by itself. The
/// Endpoint adapter must resolve it back to the still-live Invocation/Buffer attachment whenever
/// data is copied or a completion is delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferTransferId {
    slot: u32,
    generation: u32,
}

impl BufferTransferId {
    pub const fn from_adapter(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }
}

/// Authority-free projection of an exact Buffer window already retained by the trusted adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundBufferWindow {
    transfer: BufferTransferId,
    authorized_length: u64,
    custody: BufferCustody,
}

impl BoundBufferWindow {
    /// Bind only facts returned by the kernel's current-provider Buffer observation. The service
    /// cannot independently choose a length or claim a weaker/stronger custody mode.
    pub const fn from_kernel_observation(
        transfer: BufferTransferId,
        observation: BufferLocalWindowObservation,
    ) -> Self {
        let custody = if observation.access() == BUFFER_RIGHT_READ {
            BufferCustody::ReadBorrowed
        } else {
            debug_assert!(observation.access() == BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
            BufferCustody::WriteTransferred
        };
        Self {
            transfer,
            authorized_length: observation.length(),
            custody,
        }
    }

    pub const fn transfer(self) -> BufferTransferId {
        self.transfer
    }

    pub const fn authorized_length(self) -> u64 {
        self.authorized_length
    }

    pub const fn custody(self) -> BufferCustody {
        self.custody
    }
}

/// Canonical service-side request shape. `Flush` cannot carry an accidental Buffer or LBA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockRequest {
    Read {
        lba: u64,
        block_count: u32,
        buffer: BoundBufferWindow,
        buffer_offset: u64,
    },
    Write {
        lba: u64,
        block_count: u32,
        buffer: BoundBufferWindow,
        buffer_offset: u64,
    },
    Flush,
}

impl BlockRequest {
    /// Bind one syntax-only Receive envelope to the exact kernel observation retained by the
    /// trusted Endpoint adapter. `binding` must correspond to `wire.buffer()` in the same adapter
    /// gate; neither the observation nor the resulting queue record grants authority once copied.
    pub fn from_endpoint(
        wire: BlockEndpointRequest,
        binding: Option<(BufferTransferId, BufferLocalWindowObservation)>,
    ) -> Result<Self, BlockServiceProtocolError> {
        match (wire, binding) {
            (
                BlockEndpointRequest::Read {
                    lba,
                    block_count,
                    buffer_offset,
                    ..
                },
                Some((transfer, observation)),
            ) if observation.access() == BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE => Ok(Self::Read {
                lba,
                block_count,
                buffer: BoundBufferWindow::from_kernel_observation(transfer, observation),
                buffer_offset,
            }),
            (
                BlockEndpointRequest::Write {
                    lba,
                    block_count,
                    buffer_offset,
                    ..
                },
                Some((transfer, observation)),
            ) if observation.access() == BUFFER_RIGHT_READ => Ok(Self::Write {
                lba,
                block_count,
                buffer: BoundBufferWindow::from_kernel_observation(transfer, observation),
                buffer_offset,
            }),
            (BlockEndpointRequest::Flush, None) => Ok(Self::Flush),
            _ => Err(BlockServiceProtocolError::InvalidShape),
        }
    }

    pub const fn operation(self) -> BlockOperation {
        match self {
            Self::Read { .. } => BlockOperation::Read,
            Self::Write { .. } => BlockOperation::Write,
            Self::Flush => BlockOperation::Flush,
        }
    }
}

impl BlockCompletionOutcome {
    pub const fn provider_status(self) -> BlockServiceProviderStatus {
        match self {
            Self::Success => BlockServiceProviderStatus::Success,
            Self::DeviceError => BlockServiceProviderStatus::DeviceError,
            Self::Cancelled => BlockServiceProviderStatus::Cancelled,
            Self::CompletionUnknown => BlockServiceProviderStatus::CompletionUnknown,
        }
    }
}

impl BlockDataError {
    pub const fn provider_status(self) -> BlockServiceProviderStatus {
        match self {
            Self::InvalidRequest => BlockServiceProviderStatus::InvalidRequest,
            Self::QueueExhausted => BlockServiceProviderStatus::QueueExhausted,
            Self::StaleCompletion | Self::AlreadyCompleted | Self::EpochExhausted => {
                BlockServiceProviderStatus::Unavailable
            }
        }
    }
}

/// Queue-local exact request identity. It is data, not a transferable completion authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockTicket {
    slot: u32,
    generation: u32,
    queue_epoch: u64,
    request_id: u64,
    lease_epoch: u64,
    transfer_bytes: u64,
}

impl BlockTicket {
    pub const fn slot(self) -> u32 {
        self.slot
    }

    pub const fn generation(self) -> u32 {
        self.generation
    }

    pub const fn queue_epoch(self) -> u64 {
        self.queue_epoch
    }

    pub const fn request_id(self) -> u64 {
        self.request_id
    }

    pub const fn lease_epoch(self) -> u64 {
        self.lease_epoch
    }

    pub const fn transfer_bytes(self) -> u64 {
        self.transfer_bytes
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockCompletionOutcome {
    Success = 1,
    DeviceError = 2,
    Cancelled = 3,
    /// Reset/revoke cannot prove whether a non-idempotent effect reached stable media.
    CompletionUnknown = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockCompletion {
    ticket: BlockTicket,
    outcome: BlockCompletionOutcome,
    request: BlockRequest,
}

impl BlockCompletion {
    pub const fn ticket(self) -> BlockTicket {
        self.ticket
    }

    pub const fn outcome(self) -> BlockCompletionOutcome {
        self.outcome
    }

    pub const fn request(self) -> BlockRequest {
        self.request
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockDataError {
    InvalidRequest,
    QueueExhausted,
    StaleCompletion,
    AlreadyCompleted,
    EpochExhausted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockResetSummary {
    pub previous_queue_epoch: u64,
    pub new_queue_epoch: u64,
    pub reads_cancelled: u32,
    pub writes_unknown: u32,
    pub flushes_unknown: u32,
}

#[derive(Clone, Copy)]
enum BlockSlot {
    Vacant {
        next_generation: u32,
    },
    Pending {
        generation: u32,
        ticket: BlockTicket,
        request: BlockRequest,
    },
    Completed {
        generation: u32,
        completion: BlockCompletion,
    },
    Retired,
}

impl BlockSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// Bounded queue for one exact live device lease.
///
/// `capacity_blocks` is the logical namespace already approved by resource policy. In
/// particular, protected boot ranges must have been removed before this value is constructed.
pub struct BlockQueue<const N: usize> {
    capacity_blocks: u64,
    logical_block_size: u32,
    lease_epoch: u64,
    queue_epoch: u64,
    next_request_id: u64,
    slots: [BlockSlot; N],
}

impl<const N: usize> BlockQueue<N> {
    pub const fn new(
        capacity_blocks: u64,
        logical_block_size: u32,
        lease_epoch: u64,
        queue_epoch: u64,
    ) -> Option<Self> {
        if capacity_blocks == 0
            || logical_block_size < 512
            || logical_block_size > 4096
            || !logical_block_size.is_power_of_two()
            || lease_epoch == 0
            || queue_epoch == 0
            || N == 0
            || N > u32::MAX as usize
        {
            return None;
        }
        Some(Self {
            capacity_blocks,
            logical_block_size,
            lease_epoch,
            queue_epoch,
            next_request_id: 1,
            slots: [BlockSlot::fresh(); N],
        })
    }

    pub const fn capacity_blocks(&self) -> u64 {
        self.capacity_blocks
    }

    pub const fn logical_block_size(&self) -> u32 {
        self.logical_block_size
    }

    pub const fn lease_epoch(&self) -> u64 {
        self.lease_epoch
    }

    pub const fn queue_epoch(&self) -> u64 {
        self.queue_epoch
    }

    pub fn submit(&mut self, request: BlockRequest) -> Result<BlockTicket, BlockDataError> {
        let transfer_bytes = self.validate_request(request)?;
        if self.next_request_id == 0 {
            return Err(BlockDataError::EpochExhausted);
        }
        let slot = self
            .slots
            .iter()
            .position(|slot| matches!(slot, BlockSlot::Vacant { .. }))
            .ok_or(BlockDataError::QueueExhausted)?;
        let generation = match self.slots[slot] {
            BlockSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!(),
        };
        let request_id = self.next_request_id;
        self.next_request_id = request_id.checked_add(1).unwrap_or(0);
        let ticket = BlockTicket {
            slot: slot as u32,
            generation,
            queue_epoch: self.queue_epoch,
            request_id,
            lease_epoch: self.lease_epoch,
            transfer_bytes,
        };
        self.slots[slot] = BlockSlot::Pending {
            generation,
            ticket,
            request,
        };
        Ok(ticket)
    }

    /// Trusted driver completion path. Reset-only outcomes are not accepted from device data.
    pub fn complete(
        &mut self,
        ticket: BlockTicket,
        observed_lease_epoch: u64,
        outcome: BlockCompletionOutcome,
    ) -> Result<(), BlockDataError> {
        if !matches!(
            outcome,
            BlockCompletionOutcome::Success | BlockCompletionOutcome::DeviceError
        ) || observed_lease_epoch != self.lease_epoch
            || ticket.lease_epoch != self.lease_epoch
            || ticket.queue_epoch != self.queue_epoch
        {
            return Err(BlockDataError::StaleCompletion);
        }
        let slot = self.locate(ticket)?;
        match self.slots[slot] {
            BlockSlot::Pending {
                generation,
                ticket: found,
                request,
            } if found == ticket => {
                self.slots[slot] = BlockSlot::Completed {
                    generation,
                    completion: BlockCompletion {
                        ticket,
                        outcome,
                        request,
                    },
                };
                Ok(())
            }
            BlockSlot::Pending { .. } => Err(BlockDataError::StaleCompletion),
            BlockSlot::Completed { .. } => Err(BlockDataError::AlreadyCompleted),
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    pub fn take_completion(
        &mut self,
        ticket: BlockTicket,
    ) -> Result<BlockCompletion, BlockDataError> {
        let slot = self.locate(ticket)?;
        match self.slots[slot] {
            BlockSlot::Completed {
                generation,
                completion,
            } if completion.ticket == ticket => {
                self.recycle_slot(slot, generation);
                Ok(completion)
            }
            BlockSlot::Pending { .. } | BlockSlot::Completed { .. } => {
                Err(BlockDataError::StaleCompletion)
            }
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    /// Advance the lease and queue epochs without discarding uncertain terminal outcomes.
    pub fn reset(&mut self, new_lease_epoch: u64) -> Result<BlockResetSummary, BlockDataError> {
        if new_lease_epoch == 0 || new_lease_epoch <= self.lease_epoch {
            return Err(BlockDataError::StaleCompletion);
        }
        let new_queue_epoch = self
            .queue_epoch
            .checked_add(1)
            .ok_or(BlockDataError::EpochExhausted)?;
        let mut reads_cancelled = 0u32;
        let mut writes_unknown = 0u32;
        let mut flushes_unknown = 0u32;
        for slot in 0..N {
            let BlockSlot::Pending {
                generation,
                ticket,
                request,
            } = self.slots[slot]
            else {
                continue;
            };
            let outcome = match request.operation() {
                BlockOperation::Read => {
                    reads_cancelled = reads_cancelled
                        .checked_add(1)
                        .ok_or(BlockDataError::EpochExhausted)?;
                    BlockCompletionOutcome::Cancelled
                }
                BlockOperation::Write => {
                    writes_unknown = writes_unknown
                        .checked_add(1)
                        .ok_or(BlockDataError::EpochExhausted)?;
                    BlockCompletionOutcome::CompletionUnknown
                }
                BlockOperation::Flush => {
                    flushes_unknown = flushes_unknown
                        .checked_add(1)
                        .ok_or(BlockDataError::EpochExhausted)?;
                    BlockCompletionOutcome::CompletionUnknown
                }
            };
            self.slots[slot] = BlockSlot::Completed {
                generation,
                completion: BlockCompletion {
                    ticket,
                    outcome,
                    request,
                },
            };
        }
        let summary = BlockResetSummary {
            previous_queue_epoch: self.queue_epoch,
            new_queue_epoch,
            reads_cancelled,
            writes_unknown,
            flushes_unknown,
        };
        self.lease_epoch = new_lease_epoch;
        self.queue_epoch = new_queue_epoch;
        Ok(summary)
    }

    pub fn occupied(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| !matches!(slot, BlockSlot::Vacant { .. } | BlockSlot::Retired))
            .count()
    }

    fn validate_request(&self, request: BlockRequest) -> Result<u64, BlockDataError> {
        let (lba, block_count, buffer, buffer_offset, expected_custody) = match request {
            BlockRequest::Read {
                lba,
                block_count,
                buffer,
                buffer_offset,
            } => (
                lba,
                block_count,
                Some(buffer),
                buffer_offset,
                Some(BufferCustody::WriteTransferred),
            ),
            BlockRequest::Write {
                lba,
                block_count,
                buffer,
                buffer_offset,
            } => (
                lba,
                block_count,
                Some(buffer),
                buffer_offset,
                Some(BufferCustody::ReadBorrowed),
            ),
            BlockRequest::Flush => return Ok(0),
        };
        if block_count == 0 || buffer_offset % self.logical_block_size as u64 != 0 {
            return Err(BlockDataError::InvalidRequest);
        }
        let end_lba = lba
            .checked_add(u64::from(block_count))
            .ok_or(BlockDataError::InvalidRequest)?;
        if end_lba > self.capacity_blocks {
            return Err(BlockDataError::InvalidRequest);
        }
        let bytes = u64::from(block_count)
            .checked_mul(u64::from(self.logical_block_size))
            .ok_or(BlockDataError::InvalidRequest)?;
        let buffer = buffer.expect("read/write always carry a typed buffer window");
        if buffer_offset
            .checked_add(bytes)
            .is_none_or(|end| end > buffer.authorized_length())
            || Some(buffer.custody()) != expected_custody
        {
            return Err(BlockDataError::InvalidRequest);
        }
        Ok(bytes)
    }

    fn locate(&self, ticket: BlockTicket) -> Result<usize, BlockDataError> {
        let slot = ticket.slot as usize;
        if slot >= N {
            return Err(BlockDataError::StaleCompletion);
        }
        let generation = match self.slots[slot] {
            BlockSlot::Pending { generation, .. } | BlockSlot::Completed { generation, .. } => {
                generation
            }
            BlockSlot::Vacant { .. } | BlockSlot::Retired => {
                return Err(BlockDataError::StaleCompletion)
            }
        };
        if generation != ticket.generation {
            return Err(BlockDataError::StaleCompletion);
        }
        Ok(slot)
    }

    fn recycle_slot(&mut self, slot: usize, generation: u32) {
        self.slots[slot] = if generation == u32::MAX {
            BlockSlot::Retired
        } else {
            BlockSlot::Vacant {
                next_generation: generation + 1,
            }
        };
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceAdapterKind {
    UartInput = 1,
    EntropySample = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceDriverId {
    slot: u32,
    generation: u32,
}

impl SourceDriverId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceptedSourceBatch {
    pub kind: SourceAdapterKind,
    pub driver: SourceDriverId,
    pub lease_epoch: u64,
    pub source_epoch: u64,
    pub sequence: u64,
    pub bytes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceGateError {
    UnauthorizedSource,
    StaleEpoch,
    Replay,
    InvalidBatch,
    EpochExhausted,
}

/// Narrow source-origin gate shared by UART and entropy adapters.
pub struct SourceEpochGate {
    kind: SourceAdapterKind,
    driver: SourceDriverId,
    lease_epoch: u64,
    source_epoch: u64,
    next_sequence: u64,
}

impl SourceEpochGate {
    pub const fn new(
        kind: SourceAdapterKind,
        driver: SourceDriverId,
        lease_epoch: u64,
        source_epoch: u64,
    ) -> Option<Self> {
        if lease_epoch == 0 || source_epoch == 0 {
            None
        } else {
            Some(Self {
                kind,
                driver,
                lease_epoch,
                source_epoch,
                next_sequence: 1,
            })
        }
    }

    pub fn accept(
        &mut self,
        caller: SourceDriverId,
        lease_epoch: u64,
        source_epoch: u64,
        sequence: u64,
        bytes: u32,
    ) -> Result<AcceptedSourceBatch, SourceGateError> {
        if caller != self.driver {
            return Err(SourceGateError::UnauthorizedSource);
        }
        if lease_epoch != self.lease_epoch || source_epoch != self.source_epoch {
            return Err(SourceGateError::StaleEpoch);
        }
        if bytes == 0 {
            return Err(SourceGateError::InvalidBatch);
        }
        if sequence != self.next_sequence {
            return Err(SourceGateError::Replay);
        }
        self.next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(SourceGateError::EpochExhausted)?;
        Ok(AcceptedSourceBatch {
            kind: self.kind,
            driver: caller,
            lease_epoch,
            source_epoch,
            sequence,
            bytes,
        })
    }

    pub fn rotate(
        &mut self,
        driver: SourceDriverId,
        lease_epoch: u64,
        source_epoch: u64,
    ) -> Result<(), SourceGateError> {
        if lease_epoch == 0
            || source_epoch == 0
            || lease_epoch < self.lease_epoch
            || (lease_epoch == self.lease_epoch && source_epoch <= self.source_epoch)
        {
            return Err(SourceGateError::StaleEpoch);
        }
        self.driver = driver;
        self.lease_epoch = lease_epoch;
        self.source_epoch = source_epoch;
        self.next_sequence = 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared::kernel_abi::{HandleType, RawHandle};

    fn window(custody: BufferCustody, length: u64) -> BoundBufferWindow {
        let access = match custody {
            BufferCustody::ReadBorrowed => BUFFER_RIGHT_READ,
            BufferCustody::WriteTransferred => BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        };
        BoundBufferWindow::from_kernel_observation(
            BufferTransferId::from_adapter(1, 1).unwrap(),
            BufferLocalWindowObservation::new(0x5000_0000, length, access).unwrap(),
        )
    }

    fn binding(
        custody: BufferCustody,
        length: u64,
    ) -> (BufferTransferId, BufferLocalWindowObservation) {
        let access = match custody {
            BufferCustody::ReadBorrowed => BUFFER_RIGHT_READ,
            BufferCustody::WriteTransferred => BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        };
        (
            BufferTransferId::from_adapter(1, 1).unwrap(),
            BufferLocalWindowObservation::new(0x5000_0000, length, access).unwrap(),
        )
    }

    fn read(lba: u64, block_count: u32) -> BlockRequest {
        BlockRequest::Read {
            lba,
            block_count,
            buffer: window(BufferCustody::WriteTransferred, 4096),
            buffer_offset: 0,
        }
    }

    #[test]
    fn endpoint_syntax_requires_the_adapter_to_supply_one_matching_custody_window() {
        let raw = RawHandle::new(3, 7, HandleType::Buffer).unwrap();
        let read_wire = BlockEndpointRequest::read(2, 1, 512, raw).unwrap();
        let read = BlockRequest::from_endpoint(
            read_wire,
            Some(binding(BufferCustody::WriteTransferred, 4096)),
        )
        .unwrap();
        assert!(matches!(
            read,
            BlockRequest::Read {
                lba: 2,
                block_count: 1,
                buffer_offset: 512,
                ..
            }
        ));
        assert_eq!(
            BlockRequest::from_endpoint(read_wire, None),
            Err(BlockServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            BlockRequest::from_endpoint(
                BlockEndpointRequest::Flush,
                Some(binding(BufferCustody::ReadBorrowed, 4096)),
            ),
            Err(BlockServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            BlockRequest::from_endpoint(BlockEndpointRequest::Flush, None),
            Ok(BlockRequest::Flush)
        );
        assert_eq!(
            BlockRequest::from_endpoint(
                read_wire,
                Some(binding(BufferCustody::ReadBorrowed, 4096)),
            ),
            Err(BlockServiceProtocolError::InvalidShape)
        );
        let write_wire = BlockEndpointRequest::write(2, 1, 0, raw).unwrap();
        assert_eq!(
            BlockRequest::from_endpoint(
                write_wire,
                Some(binding(BufferCustody::WriteTransferred, 4096)),
            ),
            Err(BlockServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn queue_and_completion_errors_map_to_closed_provider_statuses() {
        assert_eq!(
            BlockDataError::QueueExhausted.provider_status(),
            BlockServiceProviderStatus::QueueExhausted
        );
        assert_eq!(
            BlockDataError::StaleCompletion.provider_status(),
            BlockServiceProviderStatus::Unavailable
        );
        assert_eq!(
            BlockCompletionOutcome::CompletionUnknown.provider_status(),
            BlockServiceProviderStatus::CompletionUnknown
        );
    }

    #[test]
    fn lba_buffer_and_custody_are_checked_before_credit() {
        assert!(BlockQueue::<1>::new(8, 256, 3, 5).is_none());
        assert!(BlockQueue::<1>::new(8, 8192, 3, 5).is_none());
        let mut queue = BlockQueue::<2>::new(8, 512, 3, 5).unwrap();
        assert_eq!(
            queue.submit(read(7, 2)),
            Err(BlockDataError::InvalidRequest)
        );
        assert_eq!(
            queue.submit(read(u64::MAX, 2)),
            Err(BlockDataError::InvalidRequest)
        );
        assert_eq!(
            queue.submit(BlockRequest::Read {
                lba: 0,
                block_count: 1,
                buffer: window(BufferCustody::WriteTransferred, 4096),
                buffer_offset: 4096,
            }),
            Err(BlockDataError::InvalidRequest)
        );
        assert_eq!(
            queue.submit(BlockRequest::Read {
                lba: 0,
                block_count: 1,
                buffer: window(BufferCustody::ReadBorrowed, 4096),
                buffer_offset: 0,
            }),
            Err(BlockDataError::InvalidRequest)
        );
        assert_eq!(queue.occupied(), 0);
    }

    #[test]
    fn queue_exhaustion_is_backpressure_and_completion_is_exactly_once() {
        let mut queue = BlockQueue::<1>::new(8, 512, 3, 5).unwrap();
        let ticket = queue.submit(read(0, 1)).unwrap();
        assert_eq!(
            queue.submit(BlockRequest::Flush),
            Err(BlockDataError::QueueExhausted)
        );
        queue
            .complete(ticket, 3, BlockCompletionOutcome::Success)
            .unwrap();
        assert_eq!(
            queue.complete(ticket, 3, BlockCompletionOutcome::Success),
            Err(BlockDataError::AlreadyCompleted)
        );
        assert_eq!(
            queue.take_completion(ticket).unwrap().outcome(),
            BlockCompletionOutcome::Success
        );
        assert_eq!(
            queue.complete(ticket, 3, BlockCompletionOutcome::Success),
            Err(BlockDataError::StaleCompletion)
        );
    }

    #[test]
    fn flush_has_no_buffer_and_reset_preserves_unknown_non_idempotent_effects() {
        let mut queue = BlockQueue::<3>::new(8, 512, 3, 5).unwrap();
        let read_ticket = queue.submit(read(0, 1)).unwrap();
        let write_ticket = queue
            .submit(BlockRequest::Write {
                lba: 1,
                block_count: 1,
                buffer: window(BufferCustody::ReadBorrowed, 4096),
                buffer_offset: 0,
            })
            .unwrap();
        let flush_ticket = queue.submit(BlockRequest::Flush).unwrap();
        assert_eq!(flush_ticket.transfer_bytes(), 0);
        assert_eq!(
            queue.reset(4).unwrap(),
            BlockResetSummary {
                previous_queue_epoch: 5,
                new_queue_epoch: 6,
                reads_cancelled: 1,
                writes_unknown: 1,
                flushes_unknown: 1,
            }
        );
        assert_eq!(
            queue.complete(write_ticket, 3, BlockCompletionOutcome::Success),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(
            queue.take_completion(read_ticket).unwrap().outcome(),
            BlockCompletionOutcome::Cancelled
        );
        assert_eq!(
            queue.take_completion(write_ticket).unwrap().outcome(),
            BlockCompletionOutcome::CompletionUnknown
        );
        let flush = queue.take_completion(flush_ticket).unwrap();
        assert_eq!(flush.outcome(), BlockCompletionOutcome::CompletionUnknown);
        assert_eq!(flush.request(), BlockRequest::Flush);
    }

    #[test]
    fn reset_only_outcomes_cannot_be_forged_by_the_driver() {
        let mut queue = BlockQueue::<1>::new(8, 512, 3, 5).unwrap();
        let ticket = queue.submit(BlockRequest::Flush).unwrap();
        assert_eq!(
            queue.complete(ticket, 3, BlockCompletionOutcome::Cancelled),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(
            queue.complete(ticket, 3, BlockCompletionOutcome::CompletionUnknown),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(queue.occupied(), 1);
    }

    #[test]
    fn uart_and_entropy_sources_reject_forgery_replay_and_old_epoch() {
        let driver = SourceDriverId::new(2, 3).unwrap();
        for kind in [
            SourceAdapterKind::UartInput,
            SourceAdapterKind::EntropySample,
        ] {
            let mut gate = SourceEpochGate::new(kind, driver, 7, 11).unwrap();
            assert_eq!(
                gate.accept(SourceDriverId::new(9, 1).unwrap(), 7, 11, 1, 32),
                Err(SourceGateError::UnauthorizedSource)
            );
            assert!(gate.accept(driver, 7, 11, 1, 32).is_ok());
            assert_eq!(
                gate.accept(driver, 7, 11, 1, 32),
                Err(SourceGateError::Replay)
            );
            gate.rotate(SourceDriverId::new(2, 4).unwrap(), 8, 1)
                .unwrap();
            assert_eq!(
                gate.accept(driver, 7, 11, 2, 32),
                Err(SourceGateError::UnauthorizedSource)
            );
            assert_eq!(
                gate.accept(SourceDriverId::new(2, 4).unwrap(), 7, 11, 2, 32),
                Err(SourceGateError::StaleEpoch)
            );
        }
    }
}
