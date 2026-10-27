//! Source business records in MM's original operation journal. Kernel Source/HS custody is
//! never rebuilt here. Root cache charges remain held until the physical owner is confirmed
//! closed; receiving or losing an IPC reply is not settlement.

use super::*;
use runtime_native::trap::{KernelCallError, KernelCallSuccess};
use shared::kernel_abi::KernelStatus;
use shared::memory_control_source::{
    MemoryControlPeerSourceOffer, MemoryControlPeerSourceRequest, MemoryControlSourceAction,
    MemoryControlSourceObservation, MemoryControlSourceRequest,
};
use shared::memory_service::{MmSourceFactoryRequest, MmSourceFactoryState, MmSystemMemoryReply};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSourceFactoryOperation {
    // Preserve the Kernel layout slot generation while this non-layout journal occupies it.
    layout_generation: u32,
    virtual_operation: MmLayoutOperationId,
    residency_operation: MmLayoutOperationId,
    requester: MmSystemMemoryRequester,
    begin_request: MmSystemMemoryRequestId,
    peer_sequence: Option<u64>,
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
    pub const fn peer_sequence(self) -> Option<u64> {
        self.peer_sequence
    }
    pub const fn peer_import_request(self) -> Option<MemoryControlPeerSourceRequest> {
        match self.peer_sequence {
            Some(sequence) => Some(MemoryControlPeerSourceRequest::Import {
                sequence,
                virtual_operation: self.virtual_operation.raw(),
                residency_operation: self.residency_operation.raw(),
                object: shared::workspace_memory_gateway::MemoryObjectIdentity {
                    slot: self.object.slot,
                    generation: self.object.generation,
                },
                mapping_id: self.mapping_id,
                source_identity: match self.source_identity {
                    Some(id) => id,
                    None => 0,
                },
            }),
            None => None,
        }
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
                    if (!operation.settled || operation.awaits_terminal_ack())
                        && !(operation.peer_sequence.is_some()
                            && matches!(
                                operation.phase,
                                None | Some(
                                    MmSourceFactoryState::Building | MmSourceFactoryState::Sealing
                                )
                            )) =>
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

    /// Advance one peer import through the existing journal. Unknown exchanges retain the
    /// exact MM namespace tuple; only a decoded current-MM observation changes its fees/state.
    pub fn progress_peer_source(
        &mut self,
        mut exchange: impl FnMut(
            MemoryControlPeerSourceRequest,
        ) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<(), KernelCallError> {
        let result = (|| {
            let pending = self.runtime_layouts.iter().find_map(|slot| match slot {
                MmRuntimeLayoutSlot::Source(operation)
                    if operation.peer_sequence.is_some()
                        && !operation.settled
                        && matches!(
                            operation.phase,
                            None | Some(
                                MmSourceFactoryState::Building | MmSourceFactoryState::Sealing
                            )
                        ) =>
                {
                    Some(*operation)
                }
                _ => None,
            });
            let operation = match pending {
                Some(operation) => operation,
                None => {
                    let result = exchange(MemoryControlPeerSourceRequest::Observe)?;
                    let Some(offer) = MemoryControlPeerSourceOffer::from_result_words(result.words)
                        .map_err(|_| KernelCallError::NonCanonicalSuccess)?
                    else {
                        return Ok(());
                    };
                    self.prepare_peer_source_import(offer)
                        .map_err(|error| match error {
                            MmRuntimeLayoutError::CapacityExceeded => {
                                KernelCallError::Kernel(KernelStatus::ResourceExhausted)
                            }
                            // An earlier Source Close still needs its physical ACK, or the
                            // requester's anonymous prepare is pending in this same journal.
                            MmRuntimeLayoutError::WrongPhase => {
                                KernelCallError::Kernel(KernelStatus::WouldBlock)
                            }
                            _ => KernelCallError::NonCanonicalSuccess,
                        })?
                }
            };
            let result = exchange(operation.peer_import_request().unwrap())?;
            let observation = MemoryControlSourceObservation::from_result_words(result.words)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            if observation.source.is_some() {
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            self.observe_source_factory(operation, observation.source_identity, observation.state)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            Ok(())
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
            for record in self.runtime_layouts.iter().filter_map(|slot| match slot {
                MmRuntimeLayoutSlot::Source(record) => Some(*record),
                _ => None,
            }) {
                if record.peer_sequence.is_none()
                    && record.requester == requester
                    && record.begin_request == request_id
                {
                    return if record.byte_length == byte_length {
                        Ok(record)
                    } else {
                        Err(MmRuntimeLayoutError::StaleRequest)
                    };
                }
            }
            let layout = self.layouts[root_index].as_ref().unwrap();
            if request_id.raw() <= layout.request_high_water {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            self.prepare_source_begin(
                root_index,
                requester,
                request_id,
                byte_length,
                request_words,
                None,
            )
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

    /// Record metadata for an authenticated peer Source offer in the existing Source journal.
    /// This reserves the same bookkeeping charges as the native factory path; it does not import
    /// pages or create a caller identity. The actual current-MM Import gate supplies all results.
    pub fn prepare_peer_source_import(
        &mut self,
        offer: MemoryControlPeerSourceOffer,
    ) -> Result<MmSourceFactoryOperation, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        offer
            .words()
            .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
        let header = self.header.ok_or(MmRuntimeLayoutError::NotActive)?;
        let root_index = offer.root_index as usize;
        if root_index >= header.root_count as usize {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let root = self
            .roots
            .get(root_index)
            .and_then(|root| *root)
            .ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?;
        if root.root_index != offer.root_index
            || root.role
                != shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS
                    [shared::system_boot::ASSEMBLER_ROOT_INDEX]
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let layout = self
            .layouts
            .get(root_index)
            .and_then(Option::as_ref)
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let requester = layout
            .requester
            .ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?;
        if layout.root_index != Some(root.root_index)
            || layout.address_space != root.address_space
            || layout.layout_generation != root.layout_generation
            || requester.root_role != root.role
            || requester.boot_generation != header.generation
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }

        // The peer channel sequence is independent of the MM business request high-water.
        // Replay is exact across root/requester/length, and never allocates or charges twice.
        if let Some(record) = self
            .runtime_layouts
            .iter()
            .filter_map(|slot| match slot {
                MmRuntimeLayoutSlot::Source(record) => Some(*record),
                _ => None,
            })
            .find(|record| record.peer_sequence == Some(offer.sequence))
        {
            let record_root = self.layouts.iter().position(|layout| {
                layout
                    .as_ref()
                    .is_some_and(|layout| layout.requester == Some(record.requester))
            });
            return if record_root == Some(root_index)
                && record.requester == requester
                && record.byte_length == offer.byte_length
            {
                Ok(record)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        let request_id = MmSystemMemoryRequestId::new(offer.sequence)
            .ok_or(MmRuntimeLayoutError::InvalidRequest)?;
        self.prepare_source_begin(
            root_index,
            requester,
            request_id,
            offer.byte_length,
            [0; 4],
            Some(offer.sequence),
        )
    }

    fn prepare_source_begin(
        &mut self,
        root_index: usize,
        requester: MmSystemMemoryRequester,
        request_id: MmSystemMemoryRequestId,
        byte_length: u64,
        request_words: [u64; 4],
        peer_sequence: Option<u64>,
    ) -> Result<MmSourceFactoryOperation, MmRuntimeLayoutError> {
        self.require_no_pending_anonymous(requester)?;
        let (journal_slot, layout_generation) = if peer_sequence.is_some() {
            self.peer_source_factory_available_slot(requester)?
        } else {
            self.source_factory_available_slot(requester, request_id)?
        };
        let layout = self.layouts[root_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let root = self.roots[root_index].ok_or(MmRuntimeLayoutError::WrongPhase)?;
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
        if !usage.fits_within(root.memory_limits) {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let record = MmSourceFactoryOperation {
            layout_generation,
            virtual_operation: MmLayoutOperationId(virtual_id),
            residency_operation: MmLayoutOperationId(residency_id),
            requester,
            begin_request: request_id,
            peer_sequence,
            byte_length,
            last_request: request_id,
            last_request_words: request_words,
            object: BootMemoryImportIdentity {
                slot: self.next_memory_object_slot,
                generation: self
                    .header
                    .ok_or(MmRuntimeLayoutError::NotActive)?
                    .object_generation_high_water,
            },
            mapping_id: self.next_mapping_id,
            source_identity: None,
            phase: None,
            settled: false,
            acknowledged: false,
        };
        // All exhaustion/charge checks precede journal and namespace publication.
        if peer_sequence.is_none() {
            self.retire_source_factory_terminals(requester, request_id, None);
        }
        self.next_layout_operation = next_operation;
        self.next_memory_object_slot = next_object;
        self.next_mapping_id += 1;
        let layout = self.layouts[root_index].as_mut().unwrap();
        layout.requester = Some(requester);
        if peer_sequence.is_none() {
            layout.request_high_water = request_id.raw();
        }
        layout.memory_usage = usage;
        self.runtime_layouts[journal_slot] = MmRuntimeLayoutSlot::Source(record);
        self.last_runtime_releases[journal_slot] = None;
        Ok(record)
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
                    && record.peer_sequence.is_none()
                    && record.settled
                    && record.acknowledged
                    && record.last_request.raw() < request.raw()
                    && retained_operation != Some(record.operation())
                {
                    *slot = MmRuntimeLayoutSlot::Vacant {
                        next_generation: record.layout_generation,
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
                        && record.peer_sequence.is_none()
                        && record.settled
                        && record.acknowledged
                        && record.last_request.raw() < request.raw() =>
                {
                    Some((index, record.layout_generation))
                }
                _ => None,
            })
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)
    }

    fn peer_source_factory_available_slot(
        &self,
        requester: MmSystemMemoryRequester,
    ) -> Result<(usize, u32), MmRuntimeLayoutError> {
        self.runtime_layouts
            .iter()
            .enumerate()
            .find_map(|(index, slot)| match slot {
                MmRuntimeLayoutSlot::Vacant { next_generation } => Some((index, *next_generation)),
                MmRuntimeLayoutSlot::Source(record)
                    if record.requester == requester
                        && record.peer_sequence.is_some()
                        && record.settled
                        && record.acknowledged =>
                {
                    Some((index, record.layout_generation))
                }
                _ => None,
            })
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)
    }
}
