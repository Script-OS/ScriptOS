//! Read-only selection from the original Live and dynamic exit Process slots.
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

fn bound_process_termination(
    index: usize,
    state: &ProcessSlot,
) -> Result<Option<TerminationFact>, KernelStatus> {
    let (generation, record) = match state {
        ProcessSlot::ExitPending { generation, exit }
        | ProcessSlot::Reclaiming { generation, exit } => (*generation, exit),
        _ => return Ok(None),
    };
    let fact = record.termination;
    let Some(context) = fact.context else {
        return if fact.address_space.is_some() || record.requires_address_space {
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
        || record.operation != fact.exit
        || fact.address_space.is_none()
        || !record.requires_address_space
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(Some(fact))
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
