//! Authority-free data-plane state for trusted SYSTEM device services.
//!
//! This module never owns a `DeviceHandle`, MMIO mapping, DMA address or `Buffer` capability.
//! A production Endpoint/Buffer adapter must authenticate the caller and retain the exact live
//! buffer attachment before constructing the local correlation values accepted here.

use shared::block_service::{
    BlockEndpointRequest, BlockServiceProtocolError, BlockServiceProviderStatus,
};
use shared::kernel_abi::{AbsoluteDeadline, RawHandle, ReceivedInvocationEnvelope};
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

    pub const fn buffer_window(self) -> Option<BoundBufferWindow> {
        match self {
            Self::Read { buffer, .. } | Self::Write { buffer, .. } => Some(buffer),
            Self::Flush => None,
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
    pub staged_cancelled: u32,
    pub reads_cancelled: u32,
    pub writes_unknown: u32,
    pub flushes_unknown: u32,
}

#[derive(Clone, Copy)]
enum BlockSlot {
    Vacant {
        next_generation: u32,
    },
    Staged {
        generation: u32,
        ticket: BlockTicket,
        request: BlockRequest,
    },
    Dispatched {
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

/// Bounded queue for one driver-local live transport instance.
///
/// `capacity_blocks` is the logical namespace already approved by resource policy. In
/// particular, protected boot ranges must have been removed before this value is constructed.
/// Physical DeviceLease identity stays inside the kernel Device authority and is revalidated by
/// every Device operation; this VU-local ledger must not copy or invent that hidden epoch.
pub struct BlockQueue<const N: usize> {
    capacity_blocks: u64,
    logical_block_size: u32,
    maximum_transfer_bytes: u64,
    queue_epoch: u64,
    next_request_id: u64,
    slots: [BlockSlot; N],
}

impl<const N: usize> BlockQueue<N> {
    pub const fn new(
        capacity_blocks: u64,
        logical_block_size: u32,
        maximum_transfer_bytes: u64,
        queue_epoch: u64,
    ) -> Option<Self> {
        if capacity_blocks == 0
            || logical_block_size < 512
            || logical_block_size > 4096
            || !logical_block_size.is_power_of_two()
            || maximum_transfer_bytes < logical_block_size as u64
            || maximum_transfer_bytes % logical_block_size as u64 != 0
            || maximum_transfer_bytes > u32::MAX as u64
            || queue_epoch == 0
            || N == 0
            || N > u32::MAX as usize
        {
            return None;
        }
        Some(Self {
            capacity_blocks,
            logical_block_size,
            maximum_transfer_bytes,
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

    pub const fn maximum_transfer_bytes(&self) -> u64 {
        self.maximum_transfer_bytes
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
            transfer_bytes,
        };
        self.slots[slot] = BlockSlot::Staged {
            generation,
            ticket,
            request,
        };
        Ok(ticket)
    }

    /// Withdraw a request before any descriptor or available-ring publication. This is the only
    /// effect-free exit after queue credit was reserved; once dispatch is marked, reset is the
    /// only path that may classify an uncertain device effect.
    pub fn withdraw_staged(&mut self, ticket: BlockTicket) -> Result<BlockRequest, BlockDataError> {
        if ticket.queue_epoch != self.queue_epoch {
            return Err(BlockDataError::StaleCompletion);
        }
        let slot = self.locate(ticket)?;
        match self.slots[slot] {
            BlockSlot::Staged {
                generation,
                ticket: found,
                request,
            } if found == ticket => {
                self.recycle_slot(slot, generation);
                Ok(request)
            }
            BlockSlot::Staged { .. } | BlockSlot::Dispatched { .. } => {
                Err(BlockDataError::StaleCompletion)
            }
            BlockSlot::Completed { .. } => Err(BlockDataError::AlreadyCompleted),
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    /// Linearize the trusted driver's decision that this request may become visible to the
    /// device. The driver must call this before publishing `avail.idx`; a later failure is closed
    /// through hardware reset, never `withdraw_staged`.
    pub fn mark_dispatched(&mut self, ticket: BlockTicket) -> Result<(), BlockDataError> {
        if ticket.queue_epoch != self.queue_epoch {
            return Err(BlockDataError::StaleCompletion);
        }
        let slot = self.locate(ticket)?;
        match self.slots[slot] {
            BlockSlot::Staged {
                generation,
                ticket: found,
                request,
            } if found == ticket => {
                self.slots[slot] = BlockSlot::Dispatched {
                    generation,
                    ticket,
                    request,
                };
                Ok(())
            }
            BlockSlot::Staged { .. } | BlockSlot::Dispatched { .. } => {
                Err(BlockDataError::StaleCompletion)
            }
            BlockSlot::Completed { .. } => Err(BlockDataError::AlreadyCompleted),
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    /// Trusted driver completion path. Reset-only outcomes are not accepted from device data.
    pub fn complete(
        &mut self,
        ticket: BlockTicket,
        outcome: BlockCompletionOutcome,
    ) -> Result<(), BlockDataError> {
        if !matches!(
            outcome,
            BlockCompletionOutcome::Success | BlockCompletionOutcome::DeviceError
        ) || ticket.queue_epoch != self.queue_epoch
        {
            return Err(BlockDataError::StaleCompletion);
        }
        let slot = self.locate(ticket)?;
        match self.slots[slot] {
            BlockSlot::Dispatched {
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
            BlockSlot::Staged { .. } | BlockSlot::Dispatched { .. } => {
                Err(BlockDataError::StaleCompletion)
            }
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
            BlockSlot::Staged { .. }
            | BlockSlot::Dispatched { .. }
            | BlockSlot::Completed { .. } => Err(BlockDataError::StaleCompletion),
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    /// Advance the transport queue epoch without copying or changing the hidden device lease.
    ///
    /// The caller must first complete the trusted hardware reset. Staged requests were never
    /// published and are cancelled independent of operation; dispatched reads are cancelled,
    /// while dispatched writes and flushes retain an explicit unknown-completion result.
    pub fn reset_transport(&mut self) -> Result<BlockResetSummary, BlockDataError> {
        let new_queue_epoch = self
            .queue_epoch
            .checked_add(1)
            .ok_or(BlockDataError::EpochExhausted)?;
        let mut staged_cancelled = 0u32;
        let mut reads_cancelled = 0u32;
        let mut writes_unknown = 0u32;
        let mut flushes_unknown = 0u32;
        for slot in 0..N {
            let (generation, ticket, request, dispatched) = match self.slots[slot] {
                BlockSlot::Staged {
                    generation,
                    ticket,
                    request,
                } => (generation, ticket, request, false),
                BlockSlot::Dispatched {
                    generation,
                    ticket,
                    request,
                } => (generation, ticket, request, true),
                BlockSlot::Vacant { .. } | BlockSlot::Completed { .. } | BlockSlot::Retired => {
                    continue;
                }
            };
            let outcome = if !dispatched {
                staged_cancelled = staged_cancelled
                    .checked_add(1)
                    .ok_or(BlockDataError::EpochExhausted)?;
                BlockCompletionOutcome::Cancelled
            } else {
                match request.operation() {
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
            staged_cancelled,
            reads_cancelled,
            writes_unknown,
            flushes_unknown,
        };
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
        if bytes > self.maximum_transfer_bytes {
            return Err(BlockDataError::InvalidRequest);
        }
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
            BlockSlot::Staged { generation, .. }
            | BlockSlot::Dispatched { generation, .. }
            | BlockSlot::Completed { generation, .. } => generation,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockAdapterError {
    Protocol(BlockServiceProtocolError),
    TransferExhausted,
    DuplicateTransfer,
    StaleTransfer,
    ObservationDrift,
    Queue(BlockDataError),
}

impl BlockAdapterError {
    pub const fn provider_status(self) -> BlockServiceProviderStatus {
        match self {
            Self::Protocol(_) => BlockServiceProviderStatus::InvalidRequest,
            Self::TransferExhausted => BlockServiceProviderStatus::QueueExhausted,
            Self::DuplicateTransfer | Self::StaleTransfer | Self::ObservationDrift => {
                BlockServiceProviderStatus::Unavailable
            }
            Self::Queue(error) => error.provider_status(),
        }
    }
}

#[derive(Clone, Copy)]
enum BufferTransferSlot {
    Vacant {
        next_generation: u32,
    },
    Active {
        generation: u32,
        call_slot: u32,
        call_generation: u32,
        audit_trace_epoch: u32,
        audit_trace_sequence: u64,
        request: BlockRequest,
        buffer: RawHandle,
        deadline: AbsoluteDeadline,
        observation: BufferLocalWindowObservation,
    },
    Retired,
}

impl BufferTransferSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// Bounded provider-local correlation between one Received call, its borrowed Buffer handle and
/// the first kernel observation. It owns no Buffer/PTE/Reply authority; all callers must remain
/// inside the service's single runtime gate (or its future SMP-equivalent lock).
pub struct BlockEndpointAdapter<const N: usize> {
    transfers: [BufferTransferSlot; N],
}

impl<const N: usize> BlockEndpointAdapter<N> {
    pub const fn new() -> Self {
        assert!(N > 0 && N <= u32::MAX as usize);
        Self {
            transfers: [BufferTransferSlot::fresh(); N],
        }
    }

    /// Decode one Receive envelope whose kernel-minted caller identity has already passed the
    /// service's resource policy, bind its exact Buffer observation and publish the queue entry as
    /// one local transaction. This method validates protocol shape, not caller authorization.
    /// Queue rejection recycles the invisible transfer reservation.
    pub fn submit_received<const QUEUE: usize>(
        &mut self,
        queue: &mut BlockQueue<QUEUE>,
        envelope: ReceivedInvocationEnvelope,
        observation: Option<BufferLocalWindowObservation>,
    ) -> Result<(BlockTicket, BlockRequest), BlockAdapterError> {
        let wire = BlockEndpointRequest::decode(envelope).map_err(BlockAdapterError::Protocol)?;
        if matches!(wire, BlockEndpointRequest::Flush) {
            if observation.is_some() {
                return Err(BlockAdapterError::Protocol(
                    BlockServiceProtocolError::InvalidShape,
                ));
            }
            let request =
                BlockRequest::from_endpoint(wire, None).map_err(BlockAdapterError::Protocol)?;
            let ticket = queue.submit(request).map_err(BlockAdapterError::Queue)?;
            return Ok((ticket, request));
        }

        let observation = observation.ok_or(BlockAdapterError::Protocol(
            BlockServiceProtocolError::InvalidShape,
        ))?;
        let buffer = wire.buffer().ok_or(BlockAdapterError::Protocol(
            BlockServiceProtocolError::InvalidShape,
        ))?;
        if self.transfers.iter().any(|slot| {
            matches!(
                slot,
                BufferTransferSlot::Active {
                    call_slot,
                    call_generation,
                    audit_trace_epoch,
                    audit_trace_sequence,
                    buffer: found_buffer,
                    ..
                } if (*call_slot, *call_generation, *audit_trace_epoch, *audit_trace_sequence)
                    == (
                        envelope.call_slot,
                        envelope.call_generation,
                        envelope.audit_trace_epoch,
                        envelope.audit_trace_sequence,
                    ) || *found_buffer == buffer
            )
        }) {
            return Err(BlockAdapterError::DuplicateTransfer);
        }
        let slot = self
            .transfers
            .iter()
            .position(|slot| matches!(slot, BufferTransferSlot::Vacant { .. }))
            .ok_or(BlockAdapterError::TransferExhausted)?;
        let generation = match self.transfers[slot] {
            BufferTransferSlot::Vacant { next_generation } => next_generation,
            BufferTransferSlot::Active { .. } | BufferTransferSlot::Retired => unreachable!(),
        };
        let transfer = BufferTransferId::from_adapter(slot as u32, generation)
            .expect("active transfer generation is nonzero");
        let request = BlockRequest::from_endpoint(wire, Some((transfer, observation)))
            .map_err(BlockAdapterError::Protocol)?;
        self.transfers[slot] = BufferTransferSlot::Active {
            generation,
            call_slot: envelope.call_slot,
            call_generation: envelope.call_generation,
            audit_trace_epoch: envelope.audit_trace_epoch,
            audit_trace_sequence: envelope.audit_trace_sequence,
            request,
            buffer,
            deadline: envelope.deadline,
            observation,
        };
        match queue.submit(request) {
            Ok(ticket) => Ok((ticket, request)),
            Err(error) => {
                self.abort_invisible_transfer(slot, generation);
                Err(BlockAdapterError::Queue(error))
            }
        }
    }

    /// Return the exact provider-local handle and original Invocation deadline for a fresh
    /// `Buffer::DescribeLocalWindow` call. The returned tuple is data, not a retained authority.
    pub fn revalidation_target(
        &self,
        request: BlockRequest,
    ) -> Result<(RawHandle, AbsoluteDeadline), BlockAdapterError> {
        let (_, slot) = self.locate_request(request)?;
        match self.transfers[slot] {
            BufferTransferSlot::Active {
                buffer, deadline, ..
            } => Ok((buffer, deadline)),
            BufferTransferSlot::Vacant { .. } | BufferTransferSlot::Retired => unreachable!(),
        }
    }

    /// Compare a newly decoded kernel observation with the exact initial mapping fact. Any GVA,
    /// length or access drift quarantines use of the request; it never updates the saved baseline.
    pub fn revalidate(
        &self,
        request: BlockRequest,
        fresh: BufferLocalWindowObservation,
    ) -> Result<BufferLocalWindowObservation, BlockAdapterError> {
        let (_, slot) = self.locate_request(request)?;
        match self.transfers[slot] {
            BufferTransferSlot::Active { observation, .. } if observation == fresh => Ok(fresh),
            BufferTransferSlot::Active { .. } => Err(BlockAdapterError::ObservationDrift),
            BufferTransferSlot::Vacant { .. } | BufferTransferSlot::Retired => unreachable!(),
        }
    }

    /// Release one transfer only after the corresponding Reply terminal transaction succeeded,
    /// or after a pre-queue abort. Device completion alone is not a terminal condition.
    pub fn release_after_terminal(
        &mut self,
        request: BlockRequest,
    ) -> Result<(), BlockAdapterError> {
        if matches!(request, BlockRequest::Flush) {
            return Ok(());
        }
        let (generation, slot) = self.locate_request(request)?;
        self.recycle_transfer(slot, generation);
        Ok(())
    }

    pub fn active_transfers(&self) -> usize {
        self.transfers
            .iter()
            .filter(|slot| matches!(slot, BufferTransferSlot::Active { .. }))
            .count()
    }

    fn locate_request(&self, request: BlockRequest) -> Result<(u32, usize), BlockAdapterError> {
        let window = request
            .buffer_window()
            .ok_or(BlockAdapterError::StaleTransfer)?;
        let transfer = window.transfer();
        let slot = transfer.slot() as usize;
        if slot >= N {
            return Err(BlockAdapterError::StaleTransfer);
        }
        match self.transfers[slot] {
            BufferTransferSlot::Active {
                generation,
                request: found_request,
                observation,
                ..
            } if generation == transfer.generation()
                && found_request == request
                && BoundBufferWindow::from_kernel_observation(transfer, observation) == window =>
            {
                Ok((generation, slot))
            }
            BufferTransferSlot::Active { .. }
            | BufferTransferSlot::Vacant { .. }
            | BufferTransferSlot::Retired => Err(BlockAdapterError::StaleTransfer),
        }
    }

    fn recycle_transfer(&mut self, slot: usize, generation: u32) {
        self.transfers[slot] = if generation == u32::MAX {
            BufferTransferSlot::Retired
        } else {
            BufferTransferSlot::Vacant {
                next_generation: generation + 1,
            }
        };
    }

    fn abort_invisible_transfer(&mut self, slot: usize, generation: u32) {
        assert!(matches!(
            self.transfers[slot],
            BufferTransferSlot::Active {
                generation: found,
                ..
            } if found == generation
        ));
        self.transfers[slot] = BufferTransferSlot::Vacant {
            next_generation: generation,
        };
    }
}

impl<const N: usize> Default for BlockEndpointAdapter<N> {
    fn default() -> Self {
        Self::new()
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
    use shared::{
        block_service::BLOCK_SERVICE_INTERFACE_REVISION,
        kernel_abi::{
            HandleType, RawHandle, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
            MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
        },
    };

    fn received_caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 5,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            subject_primary: 11,
            subject_role: 7,
            workspace_id: 13,
            package_instance_id: 17,
            issuer_revision: 11,
        }
    }

    fn received_envelope(
        call_slot: u32,
        call_generation: u32,
        request: BlockEndpointRequest,
    ) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        if let Some(offset) = request.buffer_offset() {
            descriptor_words[0] = offset;
        }
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        if let Some(buffer) = request.buffer() {
            attachments[0] = buffer;
        }
        let caller = received_caller();
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: BLOCK_SERVICE_INTERFACE_REVISION,
            operation: request.operation(),
            inline_count: request.inline_count(),
            descriptor_word_count: if request.buffer_offset().is_some() {
                1
            } else {
                0
            },
            attachment_count: request.attachment_count(),
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 7),
            call_slot,
            call_generation,
            audit_trace_epoch: 19,
            audit_trace_sequence: u64::from(call_slot) + 23,
            origin: caller,
            current_sender: caller,
            inline_words: request.inline_words(),
            descriptor_words,
            attachments,
        }
    }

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
    fn endpoint_adapter_revalidates_exact_window_and_rejects_slot_aba() {
        let raw = RawHandle::new(3, 7, HandleType::Buffer).unwrap();
        let wire = BlockEndpointRequest::read(2, 1, 0, raw).unwrap();
        let envelope = received_envelope(5, 9, wire);
        let observation = BufferLocalWindowObservation::new(
            0x5000_0000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        let mut adapter = BlockEndpointAdapter::<2>::new();
        let mut queue = BlockQueue::<2>::new(8, 512, 4096, 5).unwrap();
        let (ticket, request) = adapter
            .submit_received(&mut queue, envelope, Some(observation))
            .unwrap();
        assert_eq!(adapter.active_transfers(), 1);
        assert_eq!(
            adapter.revalidation_target(request),
            Ok((raw, envelope.deadline))
        );
        assert_eq!(adapter.revalidate(request, observation), Ok(observation));
        let tampered_request = match request {
            BlockRequest::Read {
                block_count,
                buffer,
                buffer_offset,
                ..
            } => BlockRequest::Read {
                lba: 3,
                block_count,
                buffer,
                buffer_offset,
            },
            BlockRequest::Write { .. } | BlockRequest::Flush => unreachable!(),
        };
        assert_eq!(
            adapter.revalidate(tampered_request, observation),
            Err(BlockAdapterError::StaleTransfer)
        );
        let drift = BufferLocalWindowObservation::new(
            0x5000_1000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        assert_eq!(
            adapter.revalidate(request, drift),
            Err(BlockAdapterError::ObservationDrift)
        );
        queue.mark_dispatched(ticket).unwrap();
        queue
            .complete(ticket, BlockCompletionOutcome::Success)
            .unwrap();
        let completed = queue.take_completion(ticket).unwrap();
        assert_eq!(completed.request(), request);
        assert_eq!(adapter.active_transfers(), 1);
        adapter.release_after_terminal(request).unwrap();
        assert_eq!(adapter.active_transfers(), 0);
        assert_eq!(
            adapter.revalidation_target(request),
            Err(BlockAdapterError::StaleTransfer)
        );

        let next_envelope = received_envelope(6, 9, wire);
        let (next_ticket, next_request) = adapter
            .submit_received(&mut queue, next_envelope, Some(observation))
            .unwrap();
        assert_ne!(
            request.buffer_window().unwrap().transfer(),
            next_request.buffer_window().unwrap().transfer()
        );
        assert_eq!(
            adapter.revalidate(request, observation),
            Err(BlockAdapterError::StaleTransfer)
        );
        assert_eq!(
            adapter.submit_received(&mut queue, next_envelope, Some(observation)),
            Err(BlockAdapterError::DuplicateTransfer)
        );
        queue.mark_dispatched(next_ticket).unwrap();
        queue
            .complete(next_ticket, BlockCompletionOutcome::Success)
            .unwrap();
        let completed = queue.take_completion(next_ticket).unwrap();
        adapter.release_after_terminal(completed.request()).unwrap();
    }

    #[test]
    fn endpoint_adapter_rolls_back_transfer_when_queue_rejects() {
        let raw = RawHandle::new(3, 7, HandleType::Buffer).unwrap();
        let wire = BlockEndpointRequest::read(2, 1, 0, raw).unwrap();
        let envelope = received_envelope(5, 9, wire);
        let read_write = BufferLocalWindowObservation::new(
            0x5000_0000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        let read_only =
            BufferLocalWindowObservation::new(0x5000_0000, 4096, BUFFER_RIGHT_READ).unwrap();
        let mut adapter = BlockEndpointAdapter::<2>::new();
        let mut queue = BlockQueue::<1>::new(8, 512, 4096, 5).unwrap();
        let flush = received_envelope(4, 9, BlockEndpointRequest::Flush);
        adapter.submit_received(&mut queue, flush, None).unwrap();
        assert_eq!(
            adapter.submit_received(&mut queue, envelope, Some(read_write)),
            Err(BlockAdapterError::Queue(BlockDataError::QueueExhausted))
        );
        assert_eq!(adapter.active_transfers(), 0);

        let mut empty_queue = BlockQueue::<1>::new(8, 512, 4096, 5).unwrap();
        assert_eq!(
            adapter.submit_received(&mut empty_queue, envelope, Some(read_only)),
            Err(BlockAdapterError::Protocol(
                BlockServiceProtocolError::InvalidShape
            ))
        );
        assert_eq!(adapter.active_transfers(), 0);
        let (_, request) = adapter
            .submit_received(&mut empty_queue, envelope, Some(read_write))
            .unwrap();
        assert_eq!(request.buffer_window().unwrap().transfer().generation(), 1);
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
        assert_eq!(
            BlockAdapterError::TransferExhausted.provider_status(),
            BlockServiceProviderStatus::QueueExhausted
        );
        assert_eq!(
            BlockAdapterError::ObservationDrift.provider_status(),
            BlockServiceProviderStatus::Unavailable
        );
    }

    #[test]
    fn lba_buffer_and_custody_are_checked_before_credit() {
        assert!(BlockQueue::<1>::new(8, 256, 4096, 5).is_none());
        assert!(BlockQueue::<1>::new(8, 8192, 4096, 5).is_none());
        assert!(BlockQueue::<1>::new(8, 512, 256, 5).is_none());
        assert!(BlockQueue::<1>::new(8, 512, 513, 5).is_none());
        let mut queue = BlockQueue::<2>::new(8, 512, 4096, 5).unwrap();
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
        assert_eq!(queue.maximum_transfer_bytes(), 4096);
        let mut wide_queue = BlockQueue::<1>::new(16, 512, 4096, 5).unwrap();
        assert_eq!(
            wide_queue.submit(BlockRequest::Read {
                lba: 0,
                block_count: 9,
                buffer: window(BufferCustody::WriteTransferred, 8192),
                buffer_offset: 0,
            }),
            Err(BlockDataError::InvalidRequest)
        );
    }

    #[test]
    fn queue_exhaustion_is_backpressure_and_completion_is_exactly_once() {
        let mut queue = BlockQueue::<1>::new(8, 512, 4096, 5).unwrap();
        let ticket = queue.submit(read(0, 1)).unwrap();
        assert_eq!(
            queue.submit(BlockRequest::Flush),
            Err(BlockDataError::QueueExhausted)
        );
        queue.mark_dispatched(ticket).unwrap();
        queue
            .complete(ticket, BlockCompletionOutcome::Success)
            .unwrap();
        assert_eq!(
            queue.complete(ticket, BlockCompletionOutcome::Success),
            Err(BlockDataError::AlreadyCompleted)
        );
        assert_eq!(
            queue.take_completion(ticket).unwrap().outcome(),
            BlockCompletionOutcome::Success
        );
        assert_eq!(
            queue.complete(ticket, BlockCompletionOutcome::Success),
            Err(BlockDataError::StaleCompletion)
        );
    }

    #[test]
    fn flush_has_no_buffer_and_reset_preserves_unknown_non_idempotent_effects() {
        let mut queue = BlockQueue::<3>::new(8, 512, 4096, 5).unwrap();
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
        queue.mark_dispatched(read_ticket).unwrap();
        queue.mark_dispatched(write_ticket).unwrap();
        queue.mark_dispatched(flush_ticket).unwrap();
        assert_eq!(
            queue.reset_transport().unwrap(),
            BlockResetSummary {
                previous_queue_epoch: 5,
                new_queue_epoch: 6,
                staged_cancelled: 0,
                reads_cancelled: 1,
                writes_unknown: 1,
                flushes_unknown: 1,
            }
        );
        assert_eq!(
            queue.complete(write_ticket, BlockCompletionOutcome::Success),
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
        let mut queue = BlockQueue::<1>::new(8, 512, 4096, 5).unwrap();
        let ticket = queue.submit(BlockRequest::Flush).unwrap();
        queue.mark_dispatched(ticket).unwrap();
        assert_eq!(
            queue.complete(ticket, BlockCompletionOutcome::Cancelled),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(
            queue.complete(ticket, BlockCompletionOutcome::CompletionUnknown),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(queue.occupied(), 1);
    }

    #[test]
    fn staged_request_can_withdraw_without_claiming_an_unknown_device_effect() {
        let mut queue = BlockQueue::<1>::new(8, 512, 4096, 5).unwrap();
        let write = BlockRequest::Write {
            lba: 1,
            block_count: 1,
            buffer: window(BufferCustody::ReadBorrowed, 4096),
            buffer_offset: 0,
        };
        let ticket = queue.submit(write).unwrap();
        assert_eq!(queue.withdraw_staged(ticket), Ok(write));
        assert_eq!(queue.occupied(), 0);
        assert_eq!(
            queue.mark_dispatched(ticket),
            Err(BlockDataError::StaleCompletion)
        );

        let staged = queue.submit(write).unwrap();
        assert_eq!(
            queue.reset_transport().unwrap(),
            BlockResetSummary {
                previous_queue_epoch: 5,
                new_queue_epoch: 6,
                staged_cancelled: 1,
                reads_cancelled: 0,
                writes_unknown: 0,
                flushes_unknown: 0,
            }
        );
        assert_eq!(
            queue.take_completion(staged).unwrap().outcome(),
            BlockCompletionOutcome::Cancelled
        );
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
