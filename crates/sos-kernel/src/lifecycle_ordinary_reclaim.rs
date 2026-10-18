//! Selection and local reclaim observations from the original lifecycle slots.
use super::*;

/// A short borrow of original lifecycle facts, not a reclaim permit or a second owner.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OrdinaryReclaimTargetObservation<'a> {
    Prepared {
        process: ObjectRef,
        epoch: LifecycleEpoch,
        context: &'a ExecutionContext,
        address_space: AddressSpaceId,
    },
    Live(&'a StartFact),
    StartFailed {
        process: ObjectRef,
        epoch: LifecycleEpoch,
        context: &'a ExecutionContext,
        address_space: AddressSpaceId,
    },
    ExitPending(&'a TerminationFact),
    Reclaiming(&'a TerminationFact),
    Completed(&'a CompletionRecord),
}

impl OrdinaryReclaimTargetObservation<'_> {
    pub(crate) fn process(&self) -> ObjectRef {
        match self {
            Self::Prepared { process, .. } | Self::StartFailed { process, .. } => *process,
            Self::Live(fact) => fact.process,
            Self::ExitPending(fact) | Self::Reclaiming(fact) => fact.process,
            Self::Completed(fact) => fact.process,
        }
    }

    pub(crate) fn lifecycle(&self) -> ProcessLifecycle {
        match self {
            Self::Prepared { .. } => ProcessLifecycle::Prepared,
            Self::Live(_) => ProcessLifecycle::Live,
            Self::StartFailed { .. } => ProcessLifecycle::StartFailed,
            Self::ExitPending(_) => ProcessLifecycle::ExitPending,
            Self::Reclaiming(_) => ProcessLifecycle::Reclaiming,
            Self::Completed(_) => ProcessLifecycle::Completed,
        }
    }

    pub(crate) fn lifecycle_epoch(&self) -> LifecycleEpoch {
        match self {
            Self::Prepared { epoch, .. } | Self::StartFailed { epoch, .. } => *epoch,
            Self::Live(fact) => fact.lifecycle_epoch,
            Self::ExitPending(fact) | Self::Reclaiming(fact) => fact.lifecycle_epoch,
            Self::Completed(fact) => fact.termination.lifecycle_epoch,
        }
    }

    pub(crate) fn context(&self) -> Option<BoundExecutionContext> {
        match self {
            Self::Prepared {
                process, context, ..
            }
            | Self::StartFailed {
                process, context, ..
            } => Some(BoundExecutionContext {
                process: *process,
                subject: context.subject,
                workspace: context.workspace,
                package_instance: context.package_instance,
            }),
            Self::Live(fact) => Some(fact.context),
            Self::ExitPending(fact) | Self::Reclaiming(fact) => fact.context,
            Self::Completed(fact) => fact.termination.context,
        }
    }
}

fn live_process_start(index: usize, state: &ProcessSlot) -> Result<Option<&StartFact>, KernelStatus> {
    let ProcessSlot::Live { generation, fact, .. } = state else { return Ok(None); };
    if *generation == 0
        || fact.process.kind != HandleType::Process
        || fact.process.slot as usize != index
        || fact.process.generation != *generation
        || fact.context.process != fact.process
        || matches!(fact.context.subject, ExecutionSubject::System { package_instance, .. }
            if package_instance != fact.context.package_instance)
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(Some(fact))
}

fn bound_termination(
    index: usize,
    generation: u32,
    operation: ExitOperationId,
    requires_address_space: bool,
    fact: &TerminationFact,
) -> Result<Option<&TerminationFact>, KernelStatus> {
    let Some(context) = fact.context else {
        return if fact.address_space.is_some() || requires_address_space {
            Err(KernelStatus::StalePermit)
        } else {
            Ok(None)
        };
    };
    match context.subject {
        ExecutionSubject::User(_) => {}
        ExecutionSubject::System {
            package_instance, ..
        } if package_instance == context.package_instance => {}
        ExecutionSubject::System { .. } => return Err(KernelStatus::StalePermit),
        ExecutionSubject::BootRoot { .. } => {}
    }
    if generation == 0
        || fact.process.kind != HandleType::Process
        || fact.process.slot as usize != index
        || fact.process.generation != generation
        || context.process != fact.process
        || operation != fact.exit
        || fact.address_space.is_none()
        || !requires_address_space
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(Some(fact))
}

fn bound_process_termination(
    index: usize,
    state: &ProcessSlot,
) -> Result<Option<TerminationFact>, KernelStatus> {
    let (generation, record) = match state {
        ProcessSlot::ExitPending { generation, exit }
        | ProcessSlot::Reclaiming { generation, exit } => (*generation, exit),
        _ => return Ok(None),
    };
    Ok(bound_termination(index, generation, record.operation,
        record.requires_address_space, &record.termination)?.copied())
}

fn bound_completion<'a>(
    index: usize,
    state: &ProcessSlot,
    tombstone: &'a SlotTombstone,
) -> Result<Option<&'a CompletionRecord>, KernelStatus> {
    let Some(completion) = tombstone.completion.as_ref() else {
        return Ok(None);
    };
    let fact = bound_termination(
        index,
        tombstone.generation,
        completion.exit,
        true,
        &completion.termination,
    )?
    .ok_or(KernelStatus::StalePermit)?;
    let slot_matches = if tombstone.acknowledged {
        process_slot_is_after_generation(state, tombstone.generation)
    } else {
        match state {
            ProcessSlot::Vacant { next_generation } => {
                tombstone.generation < RawHandle::GENERATION_MASK as u32
                    && tombstone.generation.checked_add(1) == Some(*next_generation)
            }
            ProcessSlot::Retired => tombstone.generation == RawHandle::GENERATION_MASK as u32,
            _ => false,
        }
    };
    if !slot_matches
        || completion.process != fact.process
        || completion.exit != fact.exit
        || completion.finalized.process != fact.process
        || completion.finalized.exit != fact.exit
        || completion.handle_table_closure.process != fact.process
        || completion.handle_table_closure.exit != fact.exit
        || completion.finalized.handles_closed
            != completion.handle_table_closure.closed_handle_count as usize
        || completion.address_space_closure.process != fact.process
        || completion.address_space_closure.exit != fact.exit
        || completion.address_space_closure.lifecycle_epoch != fact.lifecycle_epoch
        || Some(completion.address_space_closure.address_space) != fact.address_space
        || completion
            .ipc_closure
            .is_some_and(|closed| closed.process != fact.process || closed.exit != fact.exit)
        || completion
            .device_closure
            .is_some_and(|closed| closed.driver() != fact.process || closed.exit() != fact.exit)
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(Some(completion))
}

impl<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    > StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>
{
    /// Read only the original exit or retained completion for this exact pair.
    pub(crate) fn reclaim_progress_sequence(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<u64, KernelStatus> {
        locate_kind(process, HandleType::Process, P)?;
        let slot = process.slot as usize;
        let tombstone = &self.tombstones[slot];
        if tombstone.generation == process.generation && tombstone.completion.is_some() {
            let completion = bound_completion(slot, &self.processes[slot], tombstone)?
                .ok_or(KernelStatus::StalePermit)?;
            return if completion.exit == exit {
                Ok(tombstone.completed_reclaim_steps)
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. } => {
                if record.operation != exit {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                Ok(record.completed_reclaim_steps)
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Reserve numerical headroom before this unit's first effect. No state is changed.
    pub(crate) fn prepare_reclaim_step(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<u64, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => record
                .completed_reclaim_steps
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::AlreadyCompleted)
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// The same mutation gate has committed exactly the prepared original resource unit.
    pub(crate) fn commit_reclaim_step(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        next: u64,
    ) {
        let slot = self.locate_process(process)
            .expect("reclaim unit retains the exact Process generation");
        let record = match &mut self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => record,
            _ => unreachable!("reclaim unit retains the exact ExitOperationId"),
        };
        assert_eq!(record.completed_reclaim_steps.checked_add(1), Some(next));
        record.completed_reclaim_steps = next;
    }

    /// Runtime mappings outside the original initial Output/Private lease need their
    /// separate typed teardown paths; they cannot join active ordinary cleanup implicitly.
    pub(crate) fn ordinary_reclaim_has_runtime_layout(&self, space: AddressSpaceId) -> bool {
        self.runtime_mappings.iter().any(|slot|
            slot.reservation().is_some_and(|reservation| reservation.touches_space(space)))
    }

    /// Inspect one original physical slot. Roots remain visible so Runtime can join actual
    /// ledger membership before filtering. This borrowed fact grants no authority.
    pub(crate) fn reclaim_termination_at(
        &self,
        cursor: usize,
    ) -> Result<(Option<usize>, Option<&TerminationFact>), KernelStatus> {
        let state = self.processes.get(cursor).ok_or(KernelStatus::InvalidDescriptor)?;
        let next = cursor.checked_add(1).filter(|index| *index < P);
        let tombstone = &self.tombstones[cursor];
        if !tombstone.acknowledged {
            if let Some(completion) = bound_completion(cursor, state, tombstone)? {
                return Ok((next, Some(&completion.termination)));
            }
        }
        let (generation, record) = match state {
            ProcessSlot::ExitPending { generation, exit }
            | ProcessSlot::Reclaiming { generation, exit } => (*generation, exit),
            _ => return Ok((next, None)),
        };
        Ok((next, bound_termination(cursor, generation, record.operation,
            record.requires_address_space, &record.termination)?))
    }

    /// Only classifies replacement of an old canonical local grant's bounded tombstone.
    /// This neither ACKs nor reconstructs the old target's retired execution context.
    pub(crate) fn ordinary_completion_history_replacement(
        &self, coordinator: ObjectRef, raw: RawHandle,
    ) -> Result<Option<u32>, KernelStatus> {
        self.start_fact(coordinator)?;
        let capability = self.process_handle_table(coordinator)?.resolve(
            raw, HandleType::Process,
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
        )?;
        if capability.is_borrowed()
            || capability.grant != crate::capability::process_reclaim_coordinator_grant()
        { return Err(KernelStatus::OperationDenied); }
        let process = capability.object;
        locate_kind(process, HandleType::Process, P)?;
        let slot = process.slot as usize;
        let tombstone = &self.tombstones[slot];
        if tombstone.generation <= process.generation { return Ok(None); }
        let completion = bound_completion(slot, &self.processes[slot], tombstone)?
            .ok_or(KernelStatus::StaleHandle)?;
        Ok(Some(completion.process.generation))
    }

    /// Resolve a canonical local Coord observation, then borrow this exact generation's
    /// original facts. Runtime must separately join current PM, Root membership and MC owner.
    pub(crate) fn ordinary_reclaim_target_observation(
        &self,
        coordinator: ObjectRef,
        raw: RawHandle,
    ) -> Result<OrdinaryReclaimTargetObservation<'_>, KernelStatus> {
        let caller = self.start_fact(coordinator)?;
        let caller_slot = self.locate_process(coordinator)?;
        let capability = self.publication.handles(caller_slot).resolve(
            raw,
            HandleType::Process,
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
        )?;
        if capability.is_borrowed()
            || capability.grant != crate::capability::process_reclaim_coordinator_grant()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let process = capability.object;
        locate_kind(process, HandleType::Process, P)?;
        let slot = process.slot as usize;
        let state = &self.processes[slot];
        let tombstone = &self.tombstones[slot];
        // An ACK permits slot reuse; it does not erase the exact historical completion.
        let observation =
            if tombstone.generation == process.generation && tombstone.completion.is_some() {
                OrdinaryReclaimTargetObservation::Completed(
                    bound_completion(slot, state, tombstone)?.ok_or(KernelStatus::StalePermit)?,
                )
            } else {
                self.locate_process(process)?;
                match state {
                    ProcessSlot::Prepared {
                        lifecycle_epoch,
                        image,
                        ..
                    } => OrdinaryReclaimTargetObservation::Prepared {
                        process,
                        epoch: *lifecycle_epoch,
                        context: &image.context,
                        address_space: image.address_space,
                    },
                    ProcessSlot::Live { .. } => OrdinaryReclaimTargetObservation::Live(
                        live_process_start(slot, state)?.ok_or(KernelStatus::StalePermit)?,
                    ),
                    ProcessSlot::StartFailed {
                        lifecycle_epoch,
                        context: Some(context),
                        address_space: Some(address_space),
                        ..
                    } => OrdinaryReclaimTargetObservation::StartFailed {
                        process,
                        epoch: *lifecycle_epoch,
                        context,
                        address_space: *address_space,
                    },
                    ProcessSlot::ExitPending { generation, exit } => {
                        OrdinaryReclaimTargetObservation::ExitPending(
                            bound_termination(
                                slot,
                                *generation,
                                exit.operation,
                                exit.requires_address_space,
                                &exit.termination,
                            )?
                            .ok_or(KernelStatus::StalePermit)?,
                        )
                    }
                    ProcessSlot::Reclaiming { generation, exit } => {
                        OrdinaryReclaimTargetObservation::Reclaiming(
                            bound_termination(
                                slot,
                                *generation,
                                exit.operation,
                                exit.requires_address_space,
                                &exit.termination,
                            )?
                            .ok_or(KernelStatus::StalePermit)?,
                        )
                    }
                    _ => return Err(KernelStatus::OperationDenied),
                }
            };
        let context = observation.context().ok_or(KernelStatus::StalePermit)?;
        if observation.process() != process || context.process != process {
            return Err(KernelStatus::StalePermit);
        }
        if context.workspace != caller.context.workspace
            || !matches!(context.subject, ExecutionSubject::System { package_instance, .. }
                if package_instance == context.package_instance)
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(observation)
    }

    /// Runtime must first join sealed/current PM, actual Root membership and physical owner
    /// in the same short mutation gate. Revalidate the original fact before exposing even a
    /// cached observation. No StartPermit witness is refreshed by discovery.
    pub(crate) fn acquire_discovered_reclaim_target(
        &mut self,
        coordinator: ObjectRef,
        expected: &TerminationFact,
    ) -> Result<(RawHandle, LifecycleEpoch), KernelStatus> {
        let caller = self.start_fact(coordinator)?;
        if expected.process.kind != HandleType::Process {
            return Err(KernelStatus::WrongHandleType);
        }
        if self.reclaim_termination_at(expected.process.slot as usize)?.1 != Some(expected) {
            return Err(KernelStatus::StalePermit);
        }
        let context = expected.context.ok_or(KernelStatus::StalePermit)?;
        if context.workspace != caller.context.workspace
            || matches!(context.subject, ExecutionSubject::BootRoot { .. })
        { return Err(KernelStatus::OperationDenied); }
        let slot = self.locate_process(coordinator)?;
        if let Some(handle) = self.publication.handles(slot)
            .unique_process_reclaim_coordinator_for_object(expected.process)?
        { return Ok((handle, expected.lifecycle_epoch)); }
        let handle = self.publication.handles_mut(slot).issue(expected.process,
            crate::capability::process_reclaim_coordinator_grant())?;
        Ok((handle, expected.lifecycle_epoch))
    }

    /// Borrow the original Live slots only after validating the complete set. These facts
    /// grant no execution/teardown authority: callers must join ledger membership and the
    /// original physical owner before choosing any effect. No bad Live row is skipped.
    pub(crate) fn live_process_starts(
        &self,
    ) -> Result<impl Iterator<Item = &StartFact> + '_, KernelStatus> {
        for (index, state) in self.processes.iter().enumerate() {
            live_process_start(index, state)?;
        }
        Ok(self.processes.iter().enumerate().filter_map(|(index, state)| {
            live_process_start(index, state).expect("the borrowed original Live slots were validated")
        }))
    }

    /// Select actual bound User/System exit records without storing another owner list.
    /// StartFailed must first pass its existing freeze into ExitPending. The caller still
    /// checks boot-ledger root membership; a changed root context cannot select a new domain.
    /// Validate the complete candidate set before exposing its first fact. The shared borrow
    /// keeps the same original slots fixed for the lifetime of the returned iterator.
    pub(crate) fn dynamic_process_terminations(
        &self,
    ) -> Result<impl Iterator<Item = TerminationFact> + '_, KernelStatus> {
        Ok(self.bound_process_terminations()?.filter(|fact|
            !matches!(fact.context.unwrap().subject, ExecutionSubject::BootRoot { .. })))
    }

    /// Fault injection only: replace the context of an actual terminal row, never mint
    /// a receipt or owner. Tests restore it before leaving the original mutation gate.
    #[cfg(test)]
    pub(crate) fn replace_terminal_context_for_test(
        &mut self, process: ObjectRef, context: BoundExecutionContext,
    ) -> BoundExecutionContext {
        let slot = self.locate_process(process).unwrap();
        let (ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. }) =
            &mut self.processes[slot] else { panic!("actual terminal row required") };
        exit.termination.context.replace(context).unwrap()
    }

    /// All original bound exit rows, including BootRoots. Validate shape before subject
    /// filtering so Runtime can check actual ledger membership in both directions.
    pub(crate) fn bound_process_terminations(
        &self,
    ) -> Result<impl Iterator<Item = TerminationFact> + '_, KernelStatus> {
        for (index, state) in self.processes.iter().enumerate() {
            bound_process_termination(index, state)?;
        }
        Ok(self.processes.iter().enumerate().filter_map(|(index, state)| {
            bound_process_termination(index, state)
                .expect("the borrowed original bound exit records were validated")
        }))
    }
}
