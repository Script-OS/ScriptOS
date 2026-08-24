//! DEV-1 SYSTEM driver/resource service 的纯数据面状态机。
//!
//! 微内核不解析 LBA、virtio descriptor、UART session 或 entropy health policy。本模块
//! 在用户态服务层固定 block queue 的边界/credit/completion epoch，以及 UART/RNG
//! source adapter 的 sealed-source epoch。它不触达 MMIO/DMA，也不接受裸地址；真实
//! Endpoint/BufferHandle adapter 尚未接入 production trap。

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOperation {
    Read = 1,
    Write = 2,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BufferCustody {
    /// device/service 只读取 caller bytes；用于 block write。
    ReadBorrowed = 1,
    /// 写 ownership 已转给 service，完成前 caller 不得观察；用于 block read。
    WriteTransferred = 2,
}

/// kernel/MM adapter 已解析并验证过的 MM-backed Buffer exact window。
/// slot/generation 只用于关联，不是可凭数值伪造的授权。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidatedBufferWindow {
    pub slot: u32,
    pub generation: u32,
    pub authorized_length: u64,
    pub custody: BufferCustody,
}

impl ValidatedBufferWindow {
    pub const fn from_validated_handle(
        slot: u32,
        generation: u32,
        authorized_length: u64,
        custody: BufferCustody,
    ) -> Option<Self> {
        if generation == 0 || authorized_length == 0 {
            None
        } else {
            Some(Self {
                slot,
                generation,
                authorized_length,
                custody,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRequest {
    pub operation: BlockOperation,
    pub lba: u64,
    pub block_count: u32,
    pub buffer: ValidatedBufferWindow,
    pub buffer_offset: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockTicket {
    pub slot: u32,
    pub generation: u32,
    pub queue_epoch: u64,
    pub request_id: u64,
    pub lease_epoch: u64,
    pub transfer_bytes: u64,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockCompletionOutcome {
    Success = 1,
    DeviceError = 2,
    Cancelled = 3,
    /// reset/restart 后无法证明非幂等 write 是否已落盘；禁止自动重放。
    CompletionUnknown = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockCompletion {
    pub ticket: BlockTicket,
    pub outcome: BlockCompletionOutcome,
    pub operation: BlockOperation,
    pub buffer: ValidatedBufferWindow,
    pub buffer_offset: u64,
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

/// 单个 device lease 的有界 block queue。N 是 service resource-policy 参数，不是 ABI。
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
            || logical_block_size == 0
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

    pub fn submit(&mut self, request: BlockRequest) -> Result<BlockTicket, BlockDataError> {
        let transfer_bytes = self.validate_request(request)?;
        if self.next_request_id == u64::MAX {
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
        let ticket = BlockTicket {
            slot: slot as u32,
            generation,
            queue_epoch: self.queue_epoch,
            request_id: self.next_request_id,
            lease_epoch: self.lease_epoch,
            transfer_bytes,
        };
        self.next_request_id += 1;
        self.slots[slot] = BlockSlot::Pending {
            generation,
            ticket,
            request,
        };
        Ok(ticket)
    }

    /// trusted driver completion path；caller payload 不能直接调用本入口。
    pub fn complete(
        &mut self,
        ticket: BlockTicket,
        observed_lease_epoch: u64,
        outcome: BlockCompletionOutcome,
    ) -> Result<(), BlockDataError> {
        if observed_lease_epoch != self.lease_epoch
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
            } => {
                if found != ticket
                    || matches!(
                        outcome,
                        BlockCompletionOutcome::Cancelled
                            | BlockCompletionOutcome::CompletionUnknown
                    )
                {
                    return Err(BlockDataError::StaleCompletion);
                }
                self.slots[slot] = BlockSlot::Completed {
                    generation,
                    completion: BlockCompletion {
                        ticket,
                        outcome,
                        operation: request.operation,
                        buffer: request.buffer,
                        buffer_offset: request.buffer_offset,
                    },
                };
                Ok(())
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
            BlockSlot::Pending { .. } => Err(BlockDataError::StaleCompletion),
            BlockSlot::Completed { .. } => Err(BlockDataError::StaleCompletion),
            BlockSlot::Vacant { .. } | BlockSlot::Retired => unreachable!(),
        }
    }

    /// driver reset/lease replacement。Pending read 变 Cancelled；Pending write 变
    /// CompletionUnknown。终态保留在原 slot，consumer 必须显式领取，不能因 reset
    /// 丢失非幂等 write 的未知结果。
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
        for slot in 0..N {
            let BlockSlot::Pending {
                generation,
                ticket,
                request,
            } = self.slots[slot]
            else {
                continue;
            };
            let outcome = match request.operation {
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
            };
            self.slots[slot] = BlockSlot::Completed {
                generation,
                completion: BlockCompletion {
                    ticket,
                    outcome,
                    operation: request.operation,
                    buffer: request.buffer,
                    buffer_offset: request.buffer_offset,
                },
            };
        }
        let summary = BlockResetSummary {
            previous_queue_epoch: self.queue_epoch,
            new_queue_epoch,
            reads_cancelled,
            writes_unknown,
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
        if request.block_count == 0 || request.buffer_offset % self.logical_block_size as u64 != 0 {
            return Err(BlockDataError::InvalidRequest);
        }
        let end_lba = request
            .lba
            .checked_add(request.block_count as u64)
            .ok_or(BlockDataError::InvalidRequest)?;
        if end_lba > self.capacity_blocks {
            return Err(BlockDataError::InvalidRequest);
        }
        let bytes = (request.block_count as u64)
            .checked_mul(self.logical_block_size as u64)
            .ok_or(BlockDataError::InvalidRequest)?;
        if request
            .buffer_offset
            .checked_add(bytes)
            .is_none_or(|end| end > request.buffer.authorized_length)
        {
            return Err(BlockDataError::InvalidRequest);
        }
        let expected = match request.operation {
            BlockOperation::Read => BufferCustody::WriteTransferred,
            BlockOperation::Write => BufferCustody::ReadBorrowed,
        };
        if request.buffer.custody != expected {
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
    pub slot: u32,
    pub generation: u32,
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

/// UART/RNG driver 到上层 provider 的窄 source gate。它只认证来源和顺序；
/// Entropy Service 是否给 sample 记 entropy credit 仍由独立 health policy 决定。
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

    fn window(custody: BufferCustody, length: u64) -> ValidatedBufferWindow {
        ValidatedBufferWindow::from_validated_handle(1, 1, length, custody).unwrap()
    }

    fn read(lba: u64, blocks: u32) -> BlockRequest {
        BlockRequest {
            operation: BlockOperation::Read,
            lba,
            block_count: blocks,
            buffer: window(BufferCustody::WriteTransferred, 4096),
            buffer_offset: 0,
        }
    }

    #[test]
    fn lba_buffer_and_custody_are_checked_before_credit() {
        let mut queue = BlockQueue::<2>::new(8, 512, 3, 5).unwrap();
        assert_eq!(
            queue.submit(read(7, 2)),
            Err(BlockDataError::InvalidRequest)
        );
        let mut overflow = read(u64::MAX, 2);
        assert_eq!(queue.submit(overflow), Err(BlockDataError::InvalidRequest));
        overflow = read(0, 1);
        overflow.buffer.authorized_length = 256;
        assert_eq!(queue.submit(overflow), Err(BlockDataError::InvalidRequest));
        let mut wrong_custody = read(0, 1);
        wrong_custody.buffer.custody = BufferCustody::ReadBorrowed;
        assert_eq!(
            queue.submit(wrong_custody),
            Err(BlockDataError::InvalidRequest)
        );
        assert_eq!(queue.occupied(), 0);
    }

    #[test]
    fn queue_exhaustion_is_backpressure_and_completion_is_exactly_once() {
        let mut queue = BlockQueue::<1>::new(8, 512, 3, 5).unwrap();
        let ticket = queue.submit(read(0, 1)).unwrap();
        assert_eq!(
            queue.submit(read(1, 1)),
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
            queue.take_completion(ticket).unwrap().outcome,
            BlockCompletionOutcome::Success
        );
        assert_eq!(
            queue.complete(ticket, 3, BlockCompletionOutcome::Success),
            Err(BlockDataError::StaleCompletion)
        );
    }

    #[test]
    fn reset_preserves_unknown_write_and_rejects_old_device_completion() {
        let mut queue = BlockQueue::<2>::new(8, 512, 3, 5).unwrap();
        let read_ticket = queue.submit(read(0, 1)).unwrap();
        let write_ticket = queue
            .submit(BlockRequest {
                operation: BlockOperation::Write,
                lba: 1,
                block_count: 1,
                buffer: window(BufferCustody::ReadBorrowed, 512),
                buffer_offset: 0,
            })
            .unwrap();
        assert_eq!(
            queue.reset(4).unwrap(),
            BlockResetSummary {
                previous_queue_epoch: 5,
                new_queue_epoch: 6,
                reads_cancelled: 1,
                writes_unknown: 1,
            }
        );
        assert_eq!(
            queue.complete(write_ticket, 3, BlockCompletionOutcome::Success),
            Err(BlockDataError::StaleCompletion)
        );
        assert_eq!(
            queue.take_completion(read_ticket).unwrap().outcome,
            BlockCompletionOutcome::Cancelled
        );
        assert_eq!(
            queue.take_completion(write_ticket).unwrap().outcome,
            BlockCompletionOutcome::CompletionUnknown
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
