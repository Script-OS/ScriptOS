//! Source business records in MM's original operation journal. Kernel Source/HS custody is
//! never rebuilt here. Root cache charges remain held until the physical owner is confirmed
//! closed; receiving or losing an IPC reply is not settlement.

use super::*;
use runtime_native::trap::{KernelCallError, KernelCallSuccess};
use shared::kernel_abi::KernelStatus;
use shared::memory_control_source::{
    MemoryControlSourceAction, MemoryControlSourceObservation, MemoryControlSourceRequest,
};
use shared::memory_service::{MmSourceFactoryRequest, MmSourceFactoryState, MmSystemMemoryReply};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSourceFactoryOperation {
    journal_generation: u32,
    virtual_operation: MmLayoutOperationId,
    residency_operation: MmLayoutOperationId,
    requester: MmSystemMemoryRequester,
    begin_request: MmSystemMemoryRequestId,
    byte_length: u64,
    last_request: MmSystemMemoryRequestId,
    // Borrow handles are receiver-local; the kernel binds their actual lifetime and bytes.
    last_request_words: [u64; 4],
    object: BootMemoryImportIdentity,
    mapping_id: u64,
    // Only a result from the actual current MemoryControl records these observations.
    source_identity: Option<u64>,
    phase: Option<MmSourceFactoryState>,
    settled: bool,
    acknowledged: bool,
}

impl MmSourceFactoryOperation {
    pub const fn virtual_operation(self) -> u64 {
        self.virtual_operation.raw()
    }
    pub const fn operation(self) -> u64 {
        self.residency_operation.raw()
    }
    pub const fn requester(self) -> MmSystemMemoryRequester {
        self.requester
    }
    pub const fn byte_length(self) -> u64 {
        self.byte_length
    }
    pub const fn object(self) -> BootMemoryImportIdentity {
        self.object
    }
    pub const fn mapping_id(self) -> u64 {
        self.mapping_id
    }
    pub const fn source_identity(self) -> Option<u64> {
        self.source_identity
    }
    pub const fn phase(self) -> Option<MmSourceFactoryState> {
        self.phase
    }
    pub const fn settled(self) -> bool {
        self.settled
    }
    pub const fn awaits_terminal_ack(self) -> bool {
        self.settled
            && matches!(self.phase, Some(MmSourceFactoryState::Closed))
            && !self.acknowledged
    }
    pub const fn page_count(self) -> u64 {
        self.byte_length.div_ceil(layout_core::PAGE_SIZE)
    }

    fn control_request(
        self,
        action: MemoryControlSourceAction,
        reply: RawHandle,
        buffer: RawHandle,
    ) -> MemoryControlSourceRequest {
        MemoryControlSourceRequest {
            action,
            reply,
            virtual_operation: self.virtual_operation(),
            residency_operation: self.operation(),
            object: shared::workspace_memory_gateway::MemoryObjectIdentity {
                slot: self.object.slot,
                generation: self.object.generation,
            },
            mapping_id: self.mapping_id,
            source_identity: if action == MemoryControlSourceAction::Begin {
                0
            } else {
                self.source_identity.unwrap_or(0)
            },
            buffer,
        }
    }
}

impl<const R: usize, const O: usize, const P: usize> MmBootRegistry<R, O, P> {
    /// The actual provider supplies its received Reply and already-borrowed Buffer. Only a
    /// decoded current-MemoryControl observation can settle this original journal's charges.
    pub fn handle_source_factory(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSourceFactoryRequest,
        reply: RawHandle,
        mut exchange: impl FnMut(
            MemoryControlSourceRequest,
        ) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<MmSystemMemoryReply, KernelCallError> {
        let mut operation = match self.prepare_source_factory(caller, request) {
            Ok(operation) => operation,
            Err(error) => {
                return Ok(MmSystemMemoryReply::Failed(
                    crate::mm_runtime_layout_failure_status(error),
                ))
            }
        };
        let action = match request {
            MmSourceFactoryRequest::Begin { .. } => MemoryControlSourceAction::Begin,
            MmSourceFactoryRequest::Write { .. } => MemoryControlSourceAction::Write,
            MmSourceFactoryRequest::Seal { .. } => MemoryControlSourceAction::Seal,
            MmSourceFactoryRequest::Query { .. } => MemoryControlSourceAction::Query,
            MmSourceFactoryRequest::Cancel { .. } => MemoryControlSourceAction::Cancel,
        };
        if operation.settled {
            self.acknowledge_source_if_closed(operation, &mut exchange)?;
            return Ok(MmSystemMemoryReply::SourceFactory {
                operation: operation.operation(),
                state: operation
                    .phase
                    .ok_or(KernelCallError::NonCanonicalSuccess)?,
                source: None,
            });
        }
        if matches!(
            action,
            MemoryControlSourceAction::Write | MemoryControlSourceAction::Seal
        ) && operation.source_identity.is_none()
        {
            operation = self
                .exchange_source_operation(
                    operation,
                    MemoryControlSourceAction::Query,
                    RawHandle::INVALID,
                    RawHandle::INVALID,
                    &mut exchange,
                )?
                .0;
            if operation.settled {
                self.acknowledge_source_if_closed(operation, &mut exchange)?;
                return Ok(MmSystemMemoryReply::SourceFactory {
                    operation: operation.operation(),
                    state: operation
                        .phase
                        .ok_or(KernelCallError::NonCanonicalSuccess)?,
                    source: None,
                });
            }
        }
        let (operation, observation) = self.exchange_source_operation(
            operation,
            action,
            reply,
            request.buffer().unwrap_or(RawHandle::INVALID),
            &mut exchange,
        )?;
        self.acknowledge_source_if_closed(operation, &mut exchange)?;
        Ok(MmSystemMemoryReply::SourceFactory {
            operation: operation.operation(),
            state: observation.state,
            source: if action == MemoryControlSourceAction::Seal {
                observation.source
            } else {
                None
            },
        })
    }

    fn exchange_source_operation(
        &mut self,
        operation: MmSourceFactoryOperation,
        action: MemoryControlSourceAction,
        reply: RawHandle,
        buffer: RawHandle,
        exchange: &mut impl FnMut(
            MemoryControlSourceRequest,
        ) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(MmSourceFactoryOperation, MemoryControlSourceObservation), KernelCallError> {
        let request = operation.control_request(action, reply, buffer);
        request.validate().map_err(KernelCallError::Kernel)?;
        let result = exchange(request)?;
        let observation = MemoryControlSourceObservation::from_result_words(result.words)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        if observation.source.is_some() && action != MemoryControlSourceAction::Seal {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let operation = self
            .observe_source_factory(operation, observation.source_identity, observation.state)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        Ok((operation, observation))
    }

    fn acknowledge_source_if_closed(
        &mut self,
        operation: MmSourceFactoryOperation,
        exchange: &mut impl FnMut(
            MemoryControlSourceRequest,
        ) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), KernelCallError> {
        if operation.awaits_terminal_ack() {
            let (_, observation) = self.exchange_source_operation(
                operation,
                MemoryControlSourceAction::Acknowledge,
                RawHandle::INVALID,
                RawHandle::INVALID,
                exchange,
            )?;
            if observation.state != MmSourceFactoryState::Closed {
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            self.acknowledge_source_factory(operation)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        }
        Ok(())
    }

    /// One recovery step per existing Receive iteration. Poll every unclosed Source fairly:
    /// keeper death changes kernel custody without a new caller request or MM journal update.
    /// Unknown birth is cancelled by its exact tuple; errors never synthesize absence/refunds.
    pub fn progress_pending_source(
        &mut self,
        mut exchange: impl FnMut(
            MemoryControlSourceRequest,
        ) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), KernelCallError> {
        let selected = (0..self.runtime_layouts.len()).find_map(|distance| {
            let index = (self.source_recovery_cursor + distance) % self.runtime_layouts.len();
            match self.runtime_layouts[index] {
                MmRuntimeLayoutSlot::Source(operation)
                    if !operation.settled || operation.awaits_terminal_ack() =>
                {
                    Some((index, operation))
                }
                _ => None,
            }
        });
        let Some((index, operation)) = selected else {
            return Ok(());
        };
        // The cursor is scheduling only; actual identity, pending state and fees stay in the
        // original journal record even when this exact exchange has an unknown outcome.
        self.source_recovery_cursor = (index + 1) % self.runtime_layouts.len();
        let result = (|| {
            if operation.awaits_terminal_ack() {
                return self.acknowledge_source_if_closed(operation, &mut exchange);
            }
            let action = if operation.phase.is_none() {
                MemoryControlSourceAction::Cancel
            } else {
                MemoryControlSourceAction::Query
            };
            let (operation, _) = self.exchange_source_operation(
                operation,
                action,
                RawHandle::INVALID,
                RawHandle::INVALID,
                &mut exchange,
            )?;
            self.acknowledge_source_if_closed(operation, &mut exchange)
        })();
        match result {
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch
                | KernelStatus::Cancelled
                | KernelStatus::AuditUnavailable
                | KernelStatus::ReentrantCall
                | KernelStatus::HandleTableFull
                | KernelStatus::ResourceExhausted,
            )) => Ok(()),
            other => other,
        }
    }

    /// The live Receive policy has authorized this operation before this admission. This
    /// repeats exact imported requester binding and confines producers to SYSTEM Package.
    pub fn prepare_source_factory(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSourceFactoryRequest,
    ) -> Result<MmSourceFactoryOperation, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        if !request.is_canonical() {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        let (root_index, requester) = self.resolve_requester(caller)?;
        if requester.root_role
            != shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
                [shared::system_boot::PACKAGE_ROOT_INDEX]
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let request_id = request.request_id();
        let descriptor = request.descriptor_words();
        let request_words = [
            u64::from(request.operation().0),
            request.inline_words()[1],
            descriptor[0],
            descriptor[1],
        ];
        if let MmSourceFactoryRequest::Begin { byte_length, .. } = request {
            for slot in self
                .runtime_layouts
                .iter()
                .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            {
                if let MmRuntimeLayoutSlot::Source(record) = slot {
                    if record.requester == requester && record.begin_request == request_id {
                        return if record.byte_length == byte_length {
                            Ok(record)
                        } else {
                            Err(MmRuntimeLayoutError::StaleRequest)
                        };
                    }
                }
            }
            let layout = self.layouts[root_index].as_ref().unwrap();
            if request_id.raw() <= layout.request_high_water {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            self.require_no_pending_anonymous(requester)?;
            let (journal_slot, journal_generation) =
                self.source_factory_available_slot(requester, request_id)?;
            let virtual_id = self.next_layout_operation;
            let residency_id = virtual_id
                .checked_add(1)
                .filter(|_| virtual_id != 0)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            let next_operation = residency_id
                .checked_add(1)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            let next_object = self
                .next_memory_object_slot
                .checked_add(1)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            if self.next_mapping_id == 0 || self.next_mapping_id >= 1 << 32 {
                return Err(MmRuntimeLayoutError::CapacityExceeded);
            }
            let pages = byte_length.div_ceil(layout_core::PAGE_SIZE);
            let mut usage = layout.memory_usage;
            // Logical cache reservation, no AS guards and no Preserve promise.
            usage.virtual_pages = usage
                .virtual_pages
                .checked_add(pages)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            usage.resident_pages = usage
                .resident_pages
                .checked_add(pages)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            if !usage.fits_within(self.roots[root_index].unwrap().memory_limits) {
                return Err(MmRuntimeLayoutError::CapacityExceeded);
            }
            let record = MmSourceFactoryOperation {
                journal_generation,
                virtual_operation: MmLayoutOperationId(virtual_id),
                residency_operation: MmLayoutOperationId(residency_id),
                requester,
                begin_request: request_id,
                byte_length,
                last_request: request_id,
                last_request_words: request_words,
                object: BootMemoryImportIdentity {
                    slot: self.next_memory_object_slot,
                    generation: self.header.unwrap().object_generation_high_water,
                },
                mapping_id: self.next_mapping_id,
                source_identity: None,
                phase: None,
                settled: false,
                acknowledged: false,
            };
            // All exhaustion/charge checks precede this original journal and namespace commit.
            self.retire_source_factory_terminals(requester, request_id, None);
            self.next_layout_operation = next_operation;
            self.next_memory_object_slot = next_object;
            self.next_mapping_id += 1;
            let layout = self.layouts[root_index].as_mut().unwrap();
            layout.requester = Some(requester);
            layout.request_high_water = request_id.raw();
            layout.memory_usage = usage;
            self.runtime_layouts[journal_slot] = MmRuntimeLayoutSlot::Source(record);
            self.last_runtime_releases[journal_slot] = None;
            Ok(record)
        } else {
            let operation = request.inline_words()[1];
            let slot_index = self
                .runtime_layouts
                .iter()
                .position(|slot| {
                    matches!(slot, MmRuntimeLayoutSlot::Source(record)
                    if record.requester == requester && record.operation() == operation)
                })
                .ok_or(MmRuntimeLayoutError::StaleRequest)?;
            let MmRuntimeLayoutSlot::Source(record) = self.runtime_layouts[slot_index] else {
                unreachable!()
            };
            if matches!(
                request,
                MmSourceFactoryRequest::Write { .. } | MmSourceFactoryRequest::Seal { .. }
            ) && (record.settled
                || matches!(
                    record.phase,
                    Some(MmSourceFactoryState::Closing | MmSourceFactoryState::Closed)
                ))
            {
                return Err(MmRuntimeLayoutError::WrongPhase);
            }
            let layout = self.layouts[root_index].as_ref().unwrap();
            if request_id.raw() < layout.request_high_water {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            if (request_id == record.last_request && record.last_request_words != request_words)
                || (request_id.raw() == layout.request_high_water
                    && request_id != record.last_request)
            {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            let record = MmSourceFactoryOperation {
                last_request: request_id,
                last_request_words: request_words,
                ..record
            };
            self.retire_source_factory_terminals(requester, request_id, Some(operation));
            let layout = self.layouts[root_index].as_mut().unwrap();
            layout.request_high_water = request_id.raw();
            self.runtime_layouts[slot_index] = MmRuntimeLayoutSlot::Source(record);
            Ok(record)
        }
    }

    /// Called only with the actual MemoryControl result. Preflight all counters before storing
    /// its observation; Closed consumes each charge once, without creating a second fee owner.
    pub fn observe_source_factory(
        &mut self,
        expected: MmSourceFactoryOperation,
        identity: u64,
        phase: MmSourceFactoryState,
    ) -> Result<MmSourceFactoryOperation, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active
            || (phase == MmSourceFactoryState::Unallocated) != (identity == 0)
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let slot = self
            .runtime_layouts
            .iter()
            .position(|slot| {
                matches!(slot,
            MmRuntimeLayoutSlot::Source(record) if *record == expected)
            })
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        if expected
            .source_identity
            .is_some_and(|original| original != identity)
            || (expected.settled && Some(phase) != expected.phase)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        let root_index = self
            .layouts
            .iter()
            .position(|layout| {
                layout
                    .as_ref()
                    .is_some_and(|layout| layout.requester == Some(expected.requester))
            })
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        let mut usage = self.layouts[root_index].as_ref().unwrap().memory_usage;
        let settling = matches!(
            phase,
            MmSourceFactoryState::Closed | MmSourceFactoryState::Unallocated
        ) && !expected.settled;
        if settling {
            usage.virtual_pages = usage
                .virtual_pages
                .checked_sub(expected.page_count())
                .ok_or(MmRuntimeLayoutError::WrongPhase)?;
            usage.resident_pages = usage
                .resident_pages
                .checked_sub(expected.page_count())
                .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        }
        let observed = MmSourceFactoryOperation {
            source_identity: if identity == 0 { None } else { Some(identity) },
            phase: Some(phase),
            settled: expected.settled || settling,
            acknowledged: expected.acknowledged || phase == MmSourceFactoryState::Unallocated,
            ..expected
        };
        self.layouts[root_index].as_mut().unwrap().memory_usage = usage;
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Source(observed);
        Ok(observed)
    }

    // A higher authenticated request relinquishes only a fully settled terminal replay. The
    // selected Query/Cancel retains its own record, and unknown/live owners never lose custody.
    pub(super) fn retire_source_factory_terminals(
        &mut self,
        requester: MmSystemMemoryRequester,
        request: MmSystemMemoryRequestId,
        retained_operation: Option<u64>,
    ) {
        #[cfg(feature = "package-verification")]
        self.retire_ordinary_terminals(requester, request);
        for slot in &mut self.runtime_layouts {
            if let MmRuntimeLayoutSlot::Source(record) = *slot {
                if record.requester == requester
                    && record.settled
                    && record.acknowledged
                    && record.last_request.raw() < request.raw()
                    && retained_operation != Some(record.operation())
                {
                    *slot = match record.journal_generation.checked_add(1) {
                        Some(next_generation) => MmRuntimeLayoutSlot::Vacant { next_generation },
                        None => MmRuntimeLayoutSlot::Retired,
                    };
                }
            }
        }
    }

    pub fn acknowledge_source_factory(
        &mut self,
        expected: MmSourceFactoryOperation,
    ) -> Result<MmSourceFactoryOperation, MmRuntimeLayoutError> {
        if !expected.settled || expected.phase != Some(MmSourceFactoryState::Closed) {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let slot = self
            .runtime_layouts
            .iter_mut()
            .find(|slot| {
                matches!(slot,
            MmRuntimeLayoutSlot::Source(record) if *record == expected)
            })
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        let record = MmSourceFactoryOperation {
            acknowledged: true,
            ..expected
        };
        *slot = MmRuntimeLayoutSlot::Source(record);
        Ok(record)
    }

    pub(super) fn source_factory_available_slot(
        &self,
        requester: MmSystemMemoryRequester,
        request: MmSystemMemoryRequestId,
    ) -> Result<(usize, u32), MmRuntimeLayoutError> {
        self.runtime_layouts
            .iter()
            .enumerate()
            .find_map(|(index, slot)| match slot {
                MmRuntimeLayoutSlot::Vacant { next_generation } => Some((index, *next_generation)),
                MmRuntimeLayoutSlot::Source(record)
                    if record.requester == requester
                        && record.settled
                        && record.acknowledged
                        && record.last_request.raw() < request.raw() =>
                {
                    record
                        .journal_generation
                        .checked_add(1)
                        .map(|generation| (index, generation))
                }
                _ => None,
            })
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)
    }
}
