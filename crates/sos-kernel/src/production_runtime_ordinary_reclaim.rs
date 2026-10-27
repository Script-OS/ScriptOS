//! Mechanical cleanup of the original payload after real AS ownership transfer.
//! All progress stays in the same lease, backing owners and original D130 cursor.
use super::*;
use crate::memory_control::{ordinary_private::{OrdinaryInitialBacking, OrdinaryPrivateCleanupStep}, MemoryControlAuthority};

impl<PUB> ProductionRuntimeAuthority<PUB>
where PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Dynamic children are selected from the original Lifecycle exit records,
    /// before MM/root retirement. They never acquire a boot-root ledger row.
    pub(crate) unsafe fn progress_ordinary_dynamic_address_space_reclaim(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let selected = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            if !lifecycle.execution_inactive() { return Err(KernelStatus::WrongState); }
            let ledger = &*core::ptr::addr_of!((*target).boot_generation);
            let control = &*core::ptr::addr_of!((*target).memory_control);
            let mut selected = None;
            // Share the complete original-slot/membership/terminal-owner proof with IPC and
            // Device before this driver can select its first physical effect.
            let candidates = Self::generation_resource_terminations(target)?;
            for termination in candidates.filter(|fact|
                !matches!(fact.context.map(|context| context.subject), Some(ExecutionSubject::BootRoot { .. }))) {
                if ledger.root_membership(termination.process)? {
                    return Err(KernelStatus::StalePermit);
                }
                let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
                let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                let Some((_, lease)) = control.ordinary_address_space_owner(object)? else { continue; };
                if !lease.is_address_space_owned() { return Err(KernelStatus::StalePermit); }
                if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
                    && !lifecycle.exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
                { continue; }
                let (required, complete) = lifecycle.exit_record_device_reclaim_state(
                    termination.process, termination.exit)?;
                if required && !complete { continue; }
                match lifecycle.address_space_phase(object)? {
                    AddressSpacePhase::DraftBound if termination.cause == TerminationCause::StartFailed => {
                        selected = Some((termination, object, false)); break;
                    }
                    AddressSpacePhase::Frozen if termination.cause != TerminationCause::StartFailed => {
                        selected = Some((termination, object, false)); break;
                    }
                    AddressSpacePhase::DetachedAwaitingScrub => {
                        if lease.address_space_cleanup_exit() != Some((termination.process, termination.exit))
                            || lease.initial_backings_complete()
                        { selected = Some((termination, object, true)); break; }
                    }
                    _ => return Err(KernelStatus::WrongState),
                }
            }
            selected
        };
        let Some((termination, object, _detached)) = selected else { return Ok(false); };
        Self::progress_ordinary_dynamic_reclaim_one(target, termination, object)
    }

    /// One exact ordinary target after the caller's authority gate. Physical admission
    /// still requires the original IPC/Device closures and the same retained AS owner.
    pub(crate) unsafe fn progress_ordinary_dynamic_reclaim_one(
        target: *mut Self, termination: TerminationFact, object: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.root_membership(termination.process)?
            || lifecycle.termination_fact(termination.process)? != termination
        { return Err(KernelStatus::StalePermit); }
        let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
        if object != ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?
        { return Err(KernelStatus::StalePermit); }
        if lifecycle.reclaim_requires_ipc(termination.process, termination.exit)?
            && !lifecycle.exit_record_ipc_reclaim_complete(termination.process, termination.exit)?
        { return Err(KernelStatus::WouldBlock); }
        let (required, complete) = lifecycle.exit_record_device_reclaim_state(termination.process, termination.exit)?;
        if required && !complete { return Err(KernelStatus::WouldBlock); }
        if !control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?.1.is_address_space_owned() {
            return Err(KernelStatus::StalePermit);
        }
        if lifecycle.address_space_phase(object)? == AddressSpacePhase::Frozen {
            let next = lifecycle.prepare_reclaim_step(termination.process, termination.exit)?;
            let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
            let resident = &mut *core::ptr::addr_of_mut!((*target).resident);
            if resident.initialized_generation() != ledger.generation() { return Err(KernelStatus::StalePermit); }
            let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
            if lifecycle.reclaim_ordinary_owner_bulk(termination, objects, fault, resident.authority_mut()?)? {
                control.observe_exited_anonymous_bulk_projections(lifecycle, termination);
                lifecycle.commit_reclaim_step(termination.process, termination.exit, next);
                return Ok(true);
            }
        }
        // Drain the same dynamic anonymous operations before whole-AS D130. Their original
        // Preserve/Decommit owns physical scrub and ACK; initial backing cleanup cannot consume it.
        if matches!(lifecycle.address_space_phase(object)?, AddressSpacePhase::Frozen) {
            let original = ledger.retained_mm_memory_control_fact().map_err(published_root_closure_status)?;
            control.preflight_ordinary_termination_owner(lifecycle, termination, original)?;
            let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
            let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
            let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
            let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
            let selected = (ledger.phase() == crate::boot_generation_ledger::BootGenerationPhase::Active)
                .then_some(termination);
            if control.progress_exited_anonymous(lifecycle, fault, resident, generation, selected,
                |action, request| boot.exchange_exited_workspace_memory(ledger, selected, action, request))? {
                return Ok(true);
            }
        }
        // A consumed anonymous bulk page advances through the original anonymous journal above.
        // Only after both owners have had a turn may an outstanding projection block D130.
        if lifecycle.address_space_phase(object)? == AddressSpacePhase::Frozen
            && lifecycle.ordinary_reclaim_has_runtime_layout(space)
        { return Ok(false); }
        let (key, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        match lifecycle.address_space_phase(object)? {
            AddressSpacePhase::DraftBound if termination.cause == TerminationCause::StartFailed => {
                let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
                let resident = &mut *core::ptr::addr_of_mut!((*target).resident);
                if resident.initialized_generation() != ledger.generation() { return Err(KernelStatus::StalePermit); }
                let resident = resident.authority_mut()?;
                let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
                let owner = lifecycle.ordinary_start_failed_reclaim(lease, key)?.view_owner();
                control.preflight_ordinary_address_space_reference_release(object, 1)?;
                control.release_ordinary_address_space_reference(object);
                control.with_retained_ordinary_creator(object, |_, key, lease| {
                    for (_, binding) in lease.ordinary_outputs() {
                        match objects.preflight_ordinary_output_closing(binding.id, owner) {
                            Ok(()) => {}
                            Err(KernelStatus::WrongState) => {
                                let next = lifecycle.prepare_reclaim_step(termination.process, termination.exit)?;
                                objects.close_ordinary_output(binding.id, owner)?;
                                lifecycle.commit_reclaim_step(termination.process, termination.exit, next);
                                return Ok(());
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    lifecycle.detach_preclosed_ordinary_start_failed_owner(
                        lease, key, objects, fault, resident)
                })?;
                return Ok(true);
            }
            AddressSpacePhase::Frozen if termination.cause != TerminationCause::StartFailed => {
                let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
                let resident = &mut *core::ptr::addr_of_mut!((*target).resident);
                if resident.initialized_generation() != ledger.generation() { return Err(KernelStatus::StalePermit); }
                let resident = resident.authority_mut()?;
                lifecycle.prepare_reclaim_step(termination.process, termination.exit)?;
                lifecycle.begin_reclaim(termination.process, termination.exit)?;
                let prepared = lifecycle.prepare_d130_address_space_reclaim(
                    termination.process, termination.exit, fault, resident)?;
                lifecycle.commit_d130_address_space_reclaim(prepared, fault, resident)?;
                control.bind_retained_ordinary_address_space_reclaim(lifecycle, object)
                    .expect("same-gate exact retained owner follows its committed D130 detach");
                return Ok(true);
            }
            AddressSpacePhase::DetachedAwaitingScrub => {}
            _ => return Err(KernelStatus::WrongState),
        }
        control.bind_retained_ordinary_address_space_reclaim(lifecycle, object)?;
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        if lease.initial_backings_complete() {
            if termination.cause == TerminationCause::StartFailed {
                Self::commit_ordinary_start_failed_d90_final_release(target, termination.process, termination.exit)?;
            } else {
                Self::commit_published_d90_final_release(target, termination.process, termination.exit)?;
            }
            return Ok(true);
        }
        Self::progress_ordinary_backing_cleanup_one(target, object)
    }

    pub(crate) unsafe fn commit_ordinary_start_failed_d90_final_release(
        target: *mut Self, process: ObjectRef, exit: ExitOperationId,
    ) -> Result<CompletionRecord, KernelStatus> {
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        if let Ok(completion) = lifecycle.completion_record(process) {
            if completion.process != process || completion.exit != exit
                || completion.address_space_closure.kind() != AddressSpaceClosureKind::OrdinaryUnpublishedRollback
            { return Err(KernelStatus::AlreadyCompleted); }
            return Ok(completion);
        }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.root_membership(process)? { return Err(KernelStatus::OperationDenied); }
        let termination = lifecycle.termination_fact(process)?;
        if termination.cause != TerminationCause::StartFailed || termination.exit != exit {
            return Err(KernelStatus::StalePermit);
        }
        let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let fault = &*core::ptr::addr_of!((*target).fault);
        let resident = &mut *core::ptr::addr_of_mut!((*target).resident);
        if resident.initialized_generation() != ledger.generation() { return Err(KernelStatus::StalePermit); }
        let resident = resident.authority_mut()?;
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let completion = control.with_retained_ordinary_creator(object, |_, _, lease| {
            if lease.address_space_cleanup_exit() != Some((process, exit)) {
                return Err(KernelStatus::StalePermit);
            }
            let prepared = lifecycle.prepare_ordinary_start_failed_final_release(lease, fault, resident, waits)?;
            Ok(lifecycle.commit_ordinary_start_failed_final_release(lease, prepared, fault, resident, waits))
        })?;
        control.retire_closed_ordinary_address_space(object)
            .expect("actual unpublished closure and all backing ACKs precede original lease retirement");
        Ok(completion)
    }

    /// The idle entry keeps the original global inactive gate. Active PM selects an exact
    /// target through its separate coordinator gate and enters the same backing body.
    pub(crate) unsafe fn progress_ordinary_address_space_cleanup(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        if !(&*core::ptr::addr_of!((*target).lifecycle)).execution_inactive() {
            return Err(KernelStatus::WrongState);
        }
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let Some(object) = control.next_ordinary_address_space_cleanup() else { return Ok(false); };
        Self::progress_ordinary_backing_cleanup_one(target, object)
    }

    pub(super) unsafe fn progress_ordinary_backing_cleanup_one(
        target: *mut Self, object: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let resident_state = &mut *core::ptr::addr_of_mut!((*target).resident);
        if resident_state.initialized_generation() != ledger.generation() { return Err(KernelStatus::StalePermit); }
        let resident = resident_state.authority_mut()?;
        let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
        let progressed = control.with_retained_ordinary_creator(object, |control, key, lease| {
            if lease.is_physically_closed() { return Ok(false); }
            if lease.address_space_cleanup_exit().is_none() {
                // Pure creator cancellation has no Process exit record or sequence.
                lifecycle.detach_ordinary_address_space_owner(lease, key, objects, fault, resident)?;
            }
            let progress = lease.address_space_cleanup_exit().map(|(process, exit)|
                lifecycle.prepare_reclaim_step(process, exit).map(|next| (process, exit, next))).transpose()?;
            let commit = |lifecycle: &mut ProductionLifeAuthority<PUB>| {
                if let Some((process, exit, next)) = progress {
                    lifecycle.commit_reclaim_step(process, exit, next);
                }
            };
            for slot in 0..MAX_LAYOUT_MAPPINGS {
                if matches!(lease.initial_backings[slot], Some(OrdinaryInitialBacking::Private(_)))
                    && !lease.ordinary_private_is_closing(slot)?
                {
                    MemoryControlAuthority::begin_ordinary_private_owner_close(lease, lifecycle, resident, slot)?;
                    commit(lifecycle);
                    return Ok(true);
                }
            }
            // The original D130 cursor chooses exactly one detached page. A real backing
            // Release must precede page closure, and every page closure precedes backing ACK.
            if let Some(request) = lifecycle.next_ordinary_creator_scrub(lease, resident)? {
                let teardown = lifecycle.ordinary_creator_detached_key(lease)?;
                if let Some(id) = resident.detached_ordinary_output_id(teardown, request.page())? {
                    let slot = lease.ordinary_outputs().find_map(|(slot, binding)|
                        (binding.id == id).then_some(slot)).ok_or(KernelStatus::StalePermit)?;
                    let owner = objects.ordinary_output_creation(id)?.owner;
                    lifecycle.validate_ordinary_output_cleanup_owner(lease, key, owner)?;
                    if objects.released_ordinary_output(id, owner).is_ok() {
                        let released = objects.released_ordinary_output(id, owner)?;
                        lifecycle.commit_ordinary_output_cache_release(lease, resident, request.page(), &released)?;
                        return Ok(true);
                    }
                    let changed = boot.close_ordinary_output_owner_one(ledger, control, lease,
                        objects, resident, slot, id, owner, true).map_err(reclaim_failure)?;
                    if changed { commit(lifecycle); }
                    return Ok(changed);
                } else if let Some(slot) = lifecycle.ordinary_creator_private_release_slot(lease, resident, request.page())? {
                    if lease.ordinary_private_preserve_released(slot).is_ok() {
                        let released = lease.ordinary_private_preserve_released(slot)?;
                        lifecycle.commit_ordinary_private_preserve_release(lease, resident, request.page(), &released)?;
                        return Ok(true);
                    }
                    let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                        MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, resident, slot)?
                        else { return Err(KernelStatus::WrongState); };
                    let receipt = boot.exchange_ordinary_initial_stack_cleanup(ledger, action, request)
                        .map_err(reclaim_failure)?;
                    MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, resident, slot, receipt)
                        .map_err(|(status, _receipt)| status)?;
                    commit(lifecycle);
                    return Ok(true);
                } else { return Err(KernelStatus::WrongState); }
            }
            if let Some((slot, id, owner)) = MemoryControlAuthority::next_ordinary_output_owner(
                lifecycle, objects, lease, key)?
            {
                if objects.ordinary_output_physically_closed(id, owner)? {
                    control.retire_ordinary_output_owner(lifecycle, objects, lease, key, slot, id)?;
                    commit(lifecycle);
                    return Ok(true);
                }
                let changed = boot.close_ordinary_output_owner_one(ledger, control, lease,
                    objects, resident, slot, id, owner, false).map_err(reclaim_failure)?;
                if changed {
                    // The final local phase transition and original owner retirement form one
                    // unit. All earlier HS receipt transitions have already returned separately.
                    if objects.ordinary_output_physically_closed(id, owner)? {
                        control.retire_ordinary_output_owner(lifecycle, objects, lease, key, slot, id)
                            .expect("same-gate original owner was validated before local closure");
                    }
                    commit(lifecycle);
                }
                return Ok(changed);
            }
            for slot in 0..MAX_LAYOUT_MAPPINGS {
                if !matches!(lease.initial_backings[slot], Some(OrdinaryInitialBacking::Private(_))) { continue; }
                match MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, resident, slot)? {
                    OrdinaryPrivateCleanupStep::Transaction { action, request } => {
                        let receipt = boot.exchange_ordinary_initial_stack_cleanup(ledger, action, request)
                            .map_err(reclaim_failure)?;
                        MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, resident, slot, receipt)
                            .map_err(|(status, _receipt)| status)?;
                    }
                    OrdinaryPrivateCleanupStep::LocalReady => {
                        control.finish_ordinary_private_owner_close(lease, resident, key, slot)?;
                    }
                }
                commit(lifecycle);
                return Ok(true);
            }
            if lease.address_space_cleanup_exit().is_none() {
                lifecycle.close_ordinary_creator_physical(lease, fault, resident)?;
                return Ok(true);
            }
            Ok(false)
        })?;
        if control.ordinary_address_space_owner(object)?.is_some_and(|(_, lease)| lease.is_physically_closed()) {
            control.retire_closed_ordinary_address_space(object)?;
            return Ok(true);
        }
        Ok(progressed)
    }

}

fn reclaim_failure(error: crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure) -> KernelStatus {
    match error {
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent(status) => status,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Rejected(_)
        | crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain => KernelStatus::WouldBlock,
    }
}
