//! Selection and local reclaim observations from the original lifecycle slots.
use super::*;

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
            if let Some(completion) = tombstone.completion.as_ref() {
                let fact = bound_termination(cursor, tombstone.generation, completion.exit,
                    true, &completion.termination)?.ok_or(KernelStatus::StalePermit)?;
                let waiting = match state {
                    ProcessSlot::Vacant { next_generation } =>
                        tombstone.generation < RawHandle::GENERATION_MASK as u32
                            && tombstone.generation.checked_add(1) == Some(*next_generation),
                    ProcessSlot::Retired =>
                        tombstone.generation == RawHandle::GENERATION_MASK as u32,
                    _ => false,
                };
                if !waiting || completion.process != fact.process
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
                    || completion.ipc_closure.is_some_and(|closed|
                        closed.process != fact.process || closed.exit != fact.exit)
                    || completion.device_closure.is_some_and(|closed|
                        closed.driver() != fact.process || closed.exit() != fact.exit)
                { return Err(KernelStatus::StalePermit); }
                return Ok((next, Some(fact)));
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
