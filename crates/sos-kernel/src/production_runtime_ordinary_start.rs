//! Ordinary execution and PM request provenance. The original Invocation owns the request
//! reservation; these checks add neither a permit registry nor a cleanup journal.
use super::*;
use crate::lifecycle::{LifecycleEpoch, PreparedOrdinaryStartPermitMove};
use crate::memory_control::MemoryControlPhase;
use shared::kernel_abi::START_PERMIT_READY_MASK;

fn pm_role() -> u64 {
    shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::C3_PM_ROOT_INDEX as usize]
}

fn assembler_role() -> u64 {
    shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[shared::system_boot::ASSEMBLER_ROOT_INDEX]
}

pub(super) fn ordinary_cancel_status(
    cause: crate::invocation::InvocationTerminalCause,
) -> Result<KernelStatus, KernelStatus> {
    match cause {
        crate::invocation::InvocationTerminalCause::Cancel => Ok(KernelStatus::Cancelled),
        crate::invocation::InvocationTerminalCause::Deadline => Ok(KernelStatus::DeadlineExceeded),
        _ => Err(KernelStatus::StalePermit),
    }
}

pub(super) fn is_ordinary_pm_provider(
    ledger: &BootGenerationLedger,
    root: u32,
) -> Result<bool, KernelStatus> {
    Ok(ledger.runtime_local_source_identity()?.is_some()
        && ledger.runtime_root_role(root)?.raw() == pm_role())
}

impl<PUB> ProductionRuntimeAuthority<PUB>
where
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
{
    /// Physical lineage only. The retained ledger fact checks the current generation's original
    /// MM Ready/handoff/materialization receipt even after MM D90. This deliberately applies no
    /// PM barrier or execution policy: scheduler/current/terminal callers must separately prove
    /// user admission, health/prospective loss, publication and VM state before any restore.
    pub(crate) unsafe fn preflight_ordinary_live_runtime_owner(
        target: *mut Self,
        start: &StartFact,
        observed_generation: Option<BootGenerationId>,
    ) -> Result<MemoryControlPhase, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if !matches!(ledger.phase(), BootGenerationPhase::Active | BootGenerationPhase::Unhealthy) {
            return Err(KernelStatus::WrongState);
        }
        if !matches!(start.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User(_))
            || ledger.root_membership(start.process)?
        {
            return Err(KernelStatus::OperationDenied);
        }
        let expected = match observed_generation {
            Some(generation) => ledger.retained_mm_memory_control_fact_after_health_preflight(generation)?,
            None => ledger.retained_mm_memory_control_fact().map_err(|_| KernelStatus::StalePermit)?,
        };
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        control.preflight_ordinary_execution_owner(lifecycle, start, expected)
    }

    /// The common caller already checked complete health and PM admission in this same gate.
    /// Normal execution also requires the actual live Ready MM and Committed handoff; an
    /// Unhealthy child's terminal-only route retains its captured lineage after MM death.
    pub(super) unsafe fn preflight_ordinary_system_execution_start(
        target: *mut Self,
        start: &StartFact,
        generation: BootGenerationId,
        prospective_loss: Option<&BootRootStartPlan>,
    ) -> Result<bool, KernelStatus> {
        let phase = Self::preflight_ordinary_live_runtime_owner(target, start, Some(generation))?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let available = ledger.ordinary_system_execution_available_after_health_preflight(
            generation, prospective_loss)?;
        if ledger.pending_source_release().is_some() {
            return Err(KernelStatus::WrongState);
        }
        if ledger.phase() == BootGenerationPhase::Active {
            let active = ledger.active_ready_mm_pager_owner_after_health_preflight(generation)?;
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let boot = &*core::ptr::addr_of!((*target).boot);
            if phase != MemoryControlPhase::Active
                || boot.handoff_phase() != crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
                || lifecycle.start_fact_ref(active.start().process)? != &active.start()
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(available)
    }

    /// Classify only an actual non-root ordinary current. Physical identity survives a dead
    /// creator, while Unhealthy grants only the explicit terminal dispatcher route.
    pub(crate) unsafe fn validate_formal_current_ordinary_system_trap(
        target: *mut Self,
    ) -> Result<(FormalFirstVuExecution, bool), KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let execution = lifecycle.current_formal_execution()?;
        let start = lifecycle.start_fact_ref(execution.process())?;
        if start.thread != execution.thread() {
            return Err(KernelStatus::StalePermit);
        }
        if !matches!(start.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User(_)) {
            return Err(KernelStatus::OperationDenied);
        }
        if !Self::preflight_formal_execution_start(target, start, None, None)? {
            return Err(KernelStatus::OperationDenied);
        }
        // The shared split must not turn a BootRoot that failed its role-specific gate into
        // a dynamic current. Its actual lease and ledger nonmembership are checked above.
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        Ok((execution, ledger.phase() == BootGenerationPhase::Unhealthy))
    }

    /// Prepare directly in the original terminal enum slot. All authority/VM/publication
    /// checks belong before the terminal stack switch; no BootRoot D90 fact is fabricated.
    pub(crate) unsafe fn prepare_formal_ordinary_system_d90_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        output: *mut PreparedGenerationD90,
    ) -> Result<(), KernelStatus> {
        match (cause, actor) {
            (TerminationCause::ExitDeclared, TerminationActor::ProcessSelf) => {}
            (TerminationCause::Fault, TerminationActor::Kernel)
                if status != 8 && status & (1u64 << 63) == 0 => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        Self::validate_formal_current_ordinary_system_trap(target)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        lifecycle.validate_current_formal_execution(execution)?;
        let start = lifecycle.start_fact_ref(execution.process())?;
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let object = ObjectRef::new(HandleType::AddressSpace,
            start.address_space.slot, start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let endpoints = EndpointAuthority::new(endpoints, waits);
        let fault = &*core::ptr::addr_of!((*target).fault);
        let slot = PreparedGenerationD90::dynamic_slot(output);
        lifecycle.prepare_ordinary_dynamic_d90_into(lease, start,
            crate::lifecycle::FORMAL_EXIT_OPERATION, cause, actor, status, &endpoints, fault,
            None, slot)
    }

    /// The current PM may stop only the exact live ordinary SYSTEM target named by its
    /// canonical coordinator capability. The caller owns the same mutation gate and must
    /// preflight publication wakes before committing this prepared transaction.
    pub(crate) unsafe fn prepare_formal_ordinary_pm_stop_into(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        raw: RawHandle,
        expected_epoch: u64,
        output: *mut PreparedGenerationD90,
    ) -> Result<(), KernelStatus> {
        use crate::lifecycle::OrdinaryReclaimTargetObservation as Observation;
        let (phase, epoch, _) = Self::observe_formal_ordinary_pm_reclaim_target(
            target, execution, raw)?;
        if phase != crate::lifecycle::ProcessLifecycle::Live || epoch.raw() != expected_epoch {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = match lifecycle.ordinary_reclaim_target_observation(execution.process(), raw)? {
            Observation::Live(start) => start,
            _ => return Err(KernelStatus::StalePermit),
        };
        if start.lifecycle_epoch.raw() != expected_epoch {
            return Err(KernelStatus::StalePermit);
        }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        Self::preflight_ordinary_live_runtime_owner(
            target, start, Some(ledger.generation().ok_or(KernelStatus::WrongState)?))?;
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let object = ObjectRef::new(HandleType::AddressSpace,
            start.address_space.slot, start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        let endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        lifecycle.prepare_ordinary_dynamic_d90_into(lease, start,
            crate::lifecycle::FORMAL_EXIT_OPERATION, TerminationCause::Killed,
            TerminationActor::AuthorizedController, KernelStatus::ProcessExiting as u64,
            &endpoints, &*core::ptr::addr_of!((*target).fault), None,
            PreparedGenerationD90::dynamic_slot(output))
    }

    /// Kernel-only selection from the original Live slots after actual PM D90. Validate
    /// every live identity before exposing the first candidate; a bad later row cannot be
    /// hidden by selecting an earlier child. This grants no user restore or role capability.
    pub(super) unsafe fn next_inactive_ordinary_system_start(
        target: *mut Self,
    ) -> Result<Option<StartFact>, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        if !lifecycle.execution_inactive() { return Err(KernelStatus::WrongState); }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.pm_terminated_generation()?;
        let mut selected = None;
        for start in lifecycle.live_process_starts()? {
            match (ledger.root_membership(start.process)?, start.context.subject) {
                (true, ExecutionSubject::BootRoot { .. }) => {
                    ledger.validate_terminal_started_root_runtime_facts(start)?;
                    if ledger.root_termination_fact(start.process)
                        .map_err(published_root_closure_status)?.is_some() {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                (false, ExecutionSubject::System { .. } | ExecutionSubject::User(_)) => {
                    Self::preflight_ordinary_live_runtime_owner(target, start, Some(generation))?;
                    if selected.is_none() { selected = Some(*start); }
                }
                _ => return Err(KernelStatus::OperationDenied),
            }
        }
        Ok(selected)
    }

    /// Direct-output inactive kernel kill. Actual PM death and physical owner provenance are
    /// authenticated above; the user/current admission is deliberately unavailable here.
    /// # Safety
    /// The caller owns the inactive mutation gate and disjoint aligned output storage. Only
    /// Ok(true) initializes a plan; Err/Ok(false) payloads must never be read or consumed.
    pub(crate) unsafe fn prepare_next_inactive_ordinary_system_d90_into(
        target: *mut Self,
        output: *mut PreparedGenerationD90,
    ) -> Result<bool, KernelStatus> {
        let Some(start) = Self::next_inactive_ordinary_system_start(target)? else { return Ok(false); };
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let object = ObjectRef::new(HandleType::AddressSpace,
            start.address_space.slot, start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        let endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        lifecycle.prepare_ordinary_dynamic_d90_into(lease, &start,
            crate::lifecycle::FORMAL_EXIT_OPERATION, TerminationCause::Killed, TerminationActor::Kernel,
            KernelStatus::ProcessExiting as u64, &endpoints, &*core::ptr::addr_of!((*target).fault),
            None, PreparedGenerationD90::dynamic_slot(output))?;
        Ok(true)
    }

    /// # Safety
    /// `prepared` is the complete, unconsumed Ok(true) output of the matching inactive
    /// prepare, retained under the same mutation gate through wake preflight and commit.
    pub(crate) unsafe fn revalidate_inactive_ordinary_system_d90(
        target: *mut Self,
        prepared: &PreparedGenerationD90,
    ) -> Result<(), KernelStatus> {
        let PreparedGenerationD90::Dynamic(payload) = prepared else { return Err(KernelStatus::OperationDenied); };
        let payload = payload.assume_init_ref();
        let Some(start) = Self::next_inactive_ordinary_system_start(target)? else { return Err(KernelStatus::StalePermit); };
        let expected = payload.expected_fact_ref();
        if start.process != payload.process() || expected.cause != TerminationCause::Killed
            || expected.actor != TerminationActor::Kernel || expected.status != KernelStatus::ProcessExiting as u64
        { return Err(KernelStatus::StalePermit); }
        Self::revalidate_ordinary_system_d90_owners(target, payload)
    }

    pub(super) unsafe fn revalidate_formal_ordinary_system_d90(
        target: *mut Self,
        prepared: &ProductionPreparedOrdinaryDynamicD90,
    ) -> Result<(), KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact_ref(prepared.process())?;
        if !Self::preflight_formal_execution_start(target, start, None, None)? {
            return Err(KernelStatus::OperationDenied);
        }
        Self::revalidate_ordinary_system_d90_owners(target, prepared)
    }

    unsafe fn revalidate_ordinary_system_d90_owners(
        target: *mut Self,
        prepared: &ProductionPreparedOrdinaryDynamicD90,
    ) -> Result<(), KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact_ref(prepared.process())?;
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let object = ObjectRef::new(HandleType::AddressSpace,
            start.address_space.slot, start.address_space.generation).ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let endpoints = EndpointAuthority::new(endpoints, waits);
        lifecycle.revalidate_ordinary_dynamic_d90(lease, &endpoints,
            &*core::ptr::addr_of!((*target).fault), prepared)
    }

    /// Mechanical post-switch tail. The original slot was fully revalidated and is consumed
    /// once in place; no authorization, owner lookup or Result remains after freeze begins.
    pub(super) unsafe fn commit_prevalidated_formal_ordinary_system_d90_in_place(
        target: *mut Self,
        prepared: *mut ProductionPreparedOrdinaryDynamicD90,
    ) {
        let termination = *(*prepared).expected_fact_ref();
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let mut endpoints = EndpointAuthority::new(endpoints, waits);
        lifecycle.commit_prevalidated_ordinary_dynamic_d90_in_place(&mut endpoints, fault, prepared);
        Self::commit_source_keeper_death(target, termination);
    }

    /// The exact raw observation/custody has already been authenticated by the
    /// caller. Only the original MC lease or a captured finalized PermitSlot can
    /// establish ordinary provenance; no current LA authorization is used here.
    pub(super) unsafe fn validate_ordinary_permit_retained_owner(
        target: *mut Self,
        permit: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        Self::validate_ordinary_permit_retained_owner_with_owner(target, permit, None)
    }

    pub(super) unsafe fn validate_ordinary_permit_retained_owner_with_owner(
        target: *mut Self,
        permit: ObjectRef,
        owner: Option<ObjectRef>,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let space = match owner {
            Some(owner) => lifecycle.ordinary_start_permit_owned_retained_space(owner, permit)?,
            None => lifecycle.ordinary_start_permit_retained_space(permit)?,
        };
        let Some(space) = space else {
            lifecycle.preflight_ordinary_start_permit_terminal_release(permit)?;
            return Ok(None);
        };
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let (_, lease) = control
            .ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        match owner {
            Some(owner) => lifecycle.validate_ordinary_start_permit_owned_retained_owner(lease, owner, permit)?,
            None => lifecycle.validate_ordinary_start_permit_retained_owner(lease, permit)?,
        }
        Ok(Some(object))
    }

    unsafe fn validate_ordinary_pm_coordinator(
        target: *mut Self,
        provider: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let pm = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        if pm.process() != provider
            || pm.generation() != ledger.generation().ok_or(KernelStatus::WrongState)?
            || !is_ordinary_pm_provider(ledger, pm.root_index())?
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// Observe only after actual current PM, membership and original physical provenance
    /// join in this gate. No borrowed owner escapes and the result grants no later effect.
    /// # Safety
    /// The caller holds the original Runtime mutation gate for the entire short projection.
    pub(crate) unsafe fn observe_formal_ordinary_pm_reclaim_target(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        raw: RawHandle,
    ) -> Result<
        (
            crate::lifecycle::ProcessLifecycle,
            LifecycleEpoch,
            Option<ExitOperationId>,
        ),
        KernelStatus,
    > {
        use crate::lifecycle::OrdinaryReclaimTargetObservation as Observation;
        let current = Self::validate_formal_current_pm_trap(target)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let observation = lifecycle.ordinary_reclaim_target_observation(current.process(), raw)?;
        let context = observation.context().ok_or(KernelStatus::StalePermit)?;
        if !matches!(
            (
                ledger.root_membership(observation.process())?,
                context.subject
            ),
            (false, ExecutionSubject::System { .. } | ExecutionSubject::User(_))
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        let phase = observation.lifecycle();
        let epoch = observation.lifecycle_epoch();
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let exit = match observation {
            Observation::Prepared {
                process,
                address_space,
                ..
            }
            | Observation::StartFailed {
                process,
                address_space,
                ..
            } => {
                let expected = ledger
                    .retained_mm_memory_control_fact()
                    .map_err(published_root_closure_status)?;
                control.preflight_ordinary_unstarted_owner(
                    lifecycle,
                    process,
                    address_space,
                    expected,
                )?;
                None
            }
            Observation::Live(start) => {
                let expected = ledger
                    .retained_mm_memory_control_fact()
                    .map_err(published_root_closure_status)?;
                control.preflight_ordinary_execution_owner(lifecycle, start, expected)?;
                None
            }
            Observation::ExitPending(termination) | Observation::Reclaiming(termination) => {
                let expected = ledger
                    .retained_mm_memory_control_fact()
                    .map_err(published_root_closure_status)?;
                control.preflight_ordinary_termination_owner(lifecycle, *termination, expected)?;
                Some(termination.exit)
            }
            // Core validates the full historical closure. Its AS/MC lease and old permit
            // may legitimately be retired/reused; neither is reconstructed for this read.
            Observation::Completed(completion) => Some(completion.exit),
        };
        Ok((phase, epoch, exit))
    }

    /// Canonical attempt checks precede every target/physical lookup.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn preflight_formal_ordinary_pm_reclaim_request(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
        read_clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<(shared::kernel_abi::ProcessReclaimRequest, Deadline), KernelStatus> {
        let decoded = shared::kernel_abi::ProcessReclaimRequest::decode(request)?;
        let (current, terminal_only) = match Self::validate_formal_current_pm_trap(target) {
            Ok(current) => (current, false),
            Err(_) => (Self::validate_formal_unhealthy_pm_trap(target)?, true),
        };
        if current.process() != execution.process() || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame() || current.kernel_stack_top() != execution.kernel_stack_top()
        { return Err(KernelStatus::StalePermit); }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let capability = lifecycle.process_handle_table(current.process())?.resolve(request.target,
            HandleType::Process, Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM))?;
        if capability.is_borrowed() || capability.grant != crate::capability::process_reclaim_coordinator_grant() {
            return Err(KernelStatus::OperationDenied);
        }
        if terminal_only { return Err(KernelStatus::ProcessExiting); }
        let now = read_clock()?;
        if request.deadline.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if request.deadline.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        // ACK alone may classify a newer, actual bound tombstone after the retained old
        // history has been replaced. All canonical current/grant/clock checks still precede it.
        if !matches!(decoded, shared::kernel_abi::ProcessReclaimRequest::AckCompletion { .. }) {
            Self::observe_formal_ordinary_pm_reclaim_target(target, execution, request.target)?;
        }
        Ok((decoded, now))
    }

    /// Project real obligations and the finite active cohort, without selecting an effect.
    pub(crate) unsafe fn observe_formal_ordinary_pm_reclaim_wire(
        target: *mut Self, execution: &FormalFirstVuExecution, raw: RawHandle,
        blocker: shared::kernel_abi::ProcessReclaimBlocker,
    ) -> Result<(shared::kernel_abi::ProcessReclaimObservation, bool), KernelStatus> {
        use shared::kernel_abi::{ProcessReclaimObservation as Wire, ProcessReclaimPhase as Phase};
        use crate::lifecycle::OrdinaryReclaimTargetObservation as Observation;
        Self::observe_formal_ordinary_pm_reclaim_target(target, execution, raw)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let observed = lifecycle.ordinary_reclaim_target_observation(execution.process(), raw)?;
        let phase = match observed.lifecycle() {
            crate::lifecycle::ProcessLifecycle::Prepared => Phase::Prepared,
            crate::lifecycle::ProcessLifecycle::Live => Phase::Live,
            crate::lifecycle::ProcessLifecycle::StartFailed => Phase::StartFailed,
            crate::lifecycle::ProcessLifecycle::ExitPending => Phase::ExitPending,
            crate::lifecycle::ProcessLifecycle::Reclaiming => Phase::Reclaiming,
            crate::lifecycle::ProcessLifecycle::Completed => Phase::Completed,
            _ => return Err(KernelStatus::StalePermit),
        };
        let termination = match observed {
            Observation::Completed(completion) => {
                return Ok((Wire::new(phase, 0, shared::kernel_abi::ProcessReclaimBlocker::None,
                    completion.exit.raw(), lifecycle.reclaim_progress_sequence(completion.process, completion.exit)?)
                    .ok_or(KernelStatus::StalePermit)?, false));
            }
            Observation::ExitPending(termination) | Observation::Reclaiming(termination) => *termination,
            _ => return Ok((Wire::new(phase, 0, shared::kernel_abi::ProcessReclaimBlocker::None, 0, 0)
                .ok_or(KernelStatus::StalePermit)?, false)),
        };
        let process = termination.process;
        let exit = termination.exit;
        let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let control = &*core::ptr::addr_of!((*target).memory_control);
        let (_, lease) = control.ordinary_address_space_owner(object)?.ok_or(KernelStatus::StalePermit)?;
        let mut pending = Wire::PENDING_ADDRESS_SPACE;
        if !lease.initial_backings_complete() { pending |= Wire::PENDING_BACKING; }
        // Caller rows, bulk participants and runtime projections cannot be erased by a
        // provider-only selector or a false requires_ipc flag.
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let invocations = InvocationAuthority::new(invocations, waits);
        let caller = invocations.has_caller_invocations(process)?;
        let (_, provider_count) = invocations.provider_invocations(process)?;
        let endpoints = EndpointAuthority::new(&mut *core::ptr::addr_of_mut!((*target).endpoints), waits);
        let (_, open_count) = endpoints.provider_endpoints(process)?;
        let (_, closing_count) = endpoints.provider_closing_endpoints(process)?;
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let bulk = objects.has_bulk_participant(process)? || lifecycle.ordinary_reclaim_has_runtime_layout(space);
        let requires_ipc = lifecycle.reclaim_requires_ipc(process, exit)?;
        let ipc_complete = lifecycle.exit_record_ipc_reclaim_complete(process, exit)?;
        let provider_untracked = !requires_ipc && (provider_count != 0 || open_count != 0 || closing_count != 0);
        let provider_inconsistent = requires_ipc && !ipc_complete
            && (open_count != 0 || (provider_count == 0 && closing_count == 0));
        let unsupported_ipc = caller || bulk || provider_untracked || provider_inconsistent;
        if (requires_ipc && !ipc_complete) || unsupported_ipc { pending |= Wire::PENDING_IPC; }
        let (requires_device, device_complete) = lifecycle.exit_record_device_reclaim_state(process, exit)?;
        let actual_device = match objects.devices().driver_device_needing_quiesce(process, exit) {
            Ok(value) => value.is_some(),
            Err(KernelStatus::WrongState | KernelStatus::AlreadyCompleted) => true,
            Err(status) => return Err(status),
        } || objects.dma_pins().has_custodian_pin(process)
            || objects.custodian_dma_window_to_revoke(
                (&*core::ptr::addr_of!((*target).boot_generation)).generation().ok_or(KernelStatus::WrongState)?, process)?.is_some()
            || objects.devices().driver_device_needing_release(process, exit)?.is_some()
            || objects.devices().driver_attachment_needing_reclaim(process, exit)?.is_some();
        // finish_driver_revoke only reads original Device slots and creates their typed
        // aggregate fact. This projection consumes neither that fact nor any owner state.
        let retained_device = match objects.devices_mut().finish_driver_revoke(process, exit) {
            Ok(_) | Err(KernelStatus::StalePermit | KernelStatus::AlreadyCompleted) => true,
            Err(KernelStatus::InvalidHandle) => false,
            Err(status) => return Err(status),
        };
        let unsupported_device = (requires_device && !device_complete)
            || actual_device || (retained_device && !device_complete);
        if unsupported_device { pending |= Wire::PENDING_DEVICE; }
        let wire = Wire::new(phase, pending, blocker, exit.raw(), lifecycle.reclaim_progress_sequence(process, exit)?)
            .ok_or(KernelStatus::StalePermit)?;
        Ok((wire, unsupported_ipc || unsupported_device))
    }

    /// One provider IPC stage under the current sealed PM gate. This is not the general
    /// ProgressReclaim entry itself: only an original terminal row may select an effect, and all
    /// retained bulk calls are rejected before even the first non-bulk terminal.
    /// # Safety
    /// The caller retains the same Runtime/publication mutation gate through wake publication.
    pub(crate) unsafe fn progress_formal_ordinary_pm_provider_ipc_reclaim(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        raw: RawHandle,
        exit: ExitOperationId,
        now: Deadline,
        admit_wakes: impl FnMut(
            &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>,
        ) -> Result<(), KernelStatus>,
    ) -> Result<crate::lifecycle::D90IpcReclaimProgress<PRODUCTION_THREAD_SLOTS>, KernelStatus> {
        // Reuse the complete current/membership/workspace/physical-owner validation, never
        // its returned observation as a cached grant. Historical completion is read-only.
        Self::observe_formal_ordinary_pm_reclaim_target(target, execution, raw)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let provider = match lifecycle.ordinary_reclaim_target_observation(execution.process(), raw)? {
            crate::lifecycle::OrdinaryReclaimTargetObservation::ExitPending(termination)
            | crate::lifecycle::OrdinaryReclaimTargetObservation::Reclaiming(termination) => {
                if termination.exit != exit { return Err(KernelStatus::AlreadyCompleted); }
                termination.process
            }
            _ => return Err(KernelStatus::WrongState),
        };
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let (retained, count) = InvocationAuthority::new(invocations, waits)
            .provider_invocations(provider)?;
        for invocation in retained[..count].iter().flatten() {
            if objects.bulk_buffer_for_invocation(*invocation)?.is_some() {
                return Err(KernelStatus::UnsupportedOperation);
            }
        }
        let resident = (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?;
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            invocations,
            &mut *core::ptr::addr_of_mut!((*target).replies),
            waits,
        );
        // The original leaf checks already-Closing Endpoints and sticky requires_ipc,
        // admits one exact future wake set, and alone consumes the final opaque receipt.
        lifecycle.reclaim_provider_ipc_step(
            &mut ipc,
            objects,
            &*core::ptr::addr_of!((*target).fault),
            resident,
            provider,
            exit,
            now,
            admit_wakes,
        )
    }

    /// One physical slot under the current PM's short mutation gate. Outer errors deny
    /// advancement; only inner HandleTableFull is known-noeffect and retains checked next.
    /// The Native leaf below checks its attempt deadline before entering this joint.
    pub(crate) unsafe fn discover_formal_ordinary_pm_reclaim_target(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        cursor: usize,
    ) -> Result<(Option<usize>, Result<Option<(RawHandle, LifecycleEpoch)>, KernelStatus>), KernelStatus> {
        // The original validator requires Active; an unhealthy PM cannot fresh-issue or
        // bypass that requirement through a previously cached observation.
        let current = Self::validate_formal_current_pm_trap(target)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        { return Err(KernelStatus::StalePermit); }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        let (next, termination) = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let ledger = &*core::ptr::addr_of!((*target).boot_generation);
            let (next, termination) = lifecycle.reclaim_termination_at(cursor)?;
            let Some(termination) = termination else { return Ok((next, Ok(None))); };
            let context = termination.context.ok_or(KernelStatus::StalePermit)?;
            match (ledger.root_membership(termination.process)?, context.subject) {
                (true, ExecutionSubject::BootRoot { .. }) => {
                    ledger.validate_root_subject(termination.process, context.subject)?;
                    if ledger.root_termination_fact(termination.process)
                        .map_err(published_root_closure_status)? != Some(*termination)
                    { return Err(KernelStatus::StalePermit); }
                    return Ok((next, Ok(None)));
                }
                (false, ExecutionSubject::System { .. } | ExecutionSubject::User(_)) => {}
                _ => return Err(KernelStatus::OperationDenied),
            }
            if context.workspace != lifecycle.start_fact_ref(current.process())?.context.workspace {
                return Err(KernelStatus::OperationDenied);
            }
            // Core has validated the original complete unACK tombstone before exposing
            // this Term. Its kernel-minted closure remains the terminal identity after
            // the original AS/MC owner is legitimately retired; never recreate that owner.
            if lifecycle.completion_ref(termination.process).is_none() {
                let expected = ledger.retained_mm_memory_control_fact()
                    .map_err(published_root_closure_status)?;
                let control = &*core::ptr::addr_of!((*target).memory_control);
                control.preflight_ordinary_termination_owner(lifecycle, *termination, expected)?;
            }
            (next, *termination)
        };
        // Shared field borrows have ended. Carry only the original Term into the Core,
        // which reprojects full identity and eligibility before cache/capacity/issue.
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        match lifecycle.acquire_discovered_reclaim_target(current.process(), &termination) {
            Ok(grant) => Ok((next, Ok(Some(grant)))),
            Err(KernelStatus::HandleTableFull) => Ok((next, Err(KernelStatus::HandleTableFull))),
            Err(status) => Err(status),
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_discovery(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        cursor: u32,
        deadline: AbsoluteDeadline,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_ordinary_pm_discovery_with_clock(
            target,
            execution,
            cursor,
            deadline,
            || Self::formal_boot_now(target),
        )
    }

    /// The Host substitutes only rdtime. Active/current/sealed PM checks precede clock and
    /// any original cache/issue effect; the terminal-only router never calls this leaf.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_discovery_with_clock(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        cursor: u32,
        deadline: AbsoluteDeadline,
        read_clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::{
            pack_pm_reclaim_discovery_cursor, PmReclaimDiscoveryOutcome as Outcome,
        };
        // Checked next from this concrete original physical table always fits the wire before
        // an effect. Encoding cannot introduce a fallible step after a capability is issued.
        const {
            assert!(PRODUCTION_PROCESS_SLOTS <= u32::MAX as usize);
        };
        let current = Self::validate_formal_current_pm_trap(target)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        if !deadline.is_well_formed() || deadline.clock_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = read_clock()?;
        if deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let (next, target) =
            Self::discover_formal_ordinary_pm_reclaim_target(target, execution, cursor as usize)?;
        let (outcome, raw, epoch) = match target {
            Ok(Some((raw, epoch))) => (Outcome::Target, raw.raw(), epoch.raw()),
            Ok(None) => (Outcome::Empty, 0, 0),
            Err(KernelStatus::HandleTableFull) => (Outcome::HandleTableFull, 0, 0),
            Err(status) => return Err(status),
        };
        Ok(TrapResultWords {
            words: [
                KernelStatus::Success as u64,
                pack_pm_reclaim_discovery_cursor(next.map(|index| index as u32), outcome),
                raw,
                epoch,
            ],
        })
    }

    pub(super) unsafe fn validate_ordinary_pm_owned_permit(
        target: *mut Self,
        provider: ObjectRef,
        raw: RawHandle,
    ) -> Result<ObjectRef, KernelStatus> {
        Self::validate_ordinary_pm_coordinator(target, provider)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(provider)?;
        let permit = table
            .resolve(raw, HandleType::StartPermit, Rights::NONE)?
            .object;
        table.preflight_pin_start_permit(permit)?;
        Self::validate_ordinary_permit_retained_owner_with_owner(target, permit, Some(provider))?;
        Ok(permit)
    }

    /// Original PM/current/permit provenance is the only target-grant authority. A cached
    /// observation and its local Close remain mechanical after MM/target/lease retirement.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_target_process(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_ordinary_pm_target_process_with_clock(
            target, execution, request, || Self::formal_boot_now(target),
        )
    }

    /// Same authority checks and ordering as the trap leaf; Host tests replace only rdtime.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_target_process_with_clock(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        read_clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS as ACQUIRE;
        let current = Self::validate_formal_current_pm_trap(target)
            .or_else(|_| Self::validate_formal_unhealthy_pm_trap(target))?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0; 2]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        match (
            request.target.decode().map(|parts| parts.kind),
            request.control.operation(),
        ) {
            (Some(HandleType::Process), shared::kernel_abi::META_OPERATION_CLOSE) => {
                if request.deadline != AbsoluteDeadline::new(0, 0) {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
                lifecycle
                    .process_handle_table_mut(current.process())?
                    .close_process_reclaim_coordinator(request.target)?;
                Ok(TrapResultWords {
                    words: [KernelStatus::Success as u64, 0, 0, 0],
                })
            }
            (Some(HandleType::StartPermit), ACQUIRE) => {
                if !request.deadline.is_well_formed() || request.deadline.clock_epoch == 0 {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let now = read_clock()?;
                if request.deadline.clock_epoch != now.clock_epoch {
                    return Err(KernelStatus::ClockEpochMismatch);
                }
                if request.deadline.ticks <= now.ticks {
                    return Err(KernelStatus::DeadlineExceeded);
                }
                let permit =
                    Self::validate_ordinary_pm_owned_permit(target, current.process(), request.target)?;
                // Acquire precedes the first stage. Broadening Commit/Close custody must not
                // turn a pinned observation into a first target-process grant.
                let life = &*core::ptr::addr_of!((*target).lifecycle);
                if life.process_handle_table(current.process())?
                    .start_permit_is_coordinator_pinned(permit)?
                { return Err(KernelStatus::OperationDenied); }
                let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
                let ledger = &*core::ptr::addr_of!((*target).boot_generation);
                if ledger.phase() != BootGenerationPhase::Active
                    && lifecycle
                        .ordinary_target_process_observation(permit)?
                        .is_none()
                {
                    return Err(KernelStatus::ProcessExiting);
                }
                let (process, epoch) =
                    lifecycle.acquire_ordinary_target_process(current.process(), request.target)?;
                Ok(TrapResultWords {
                    words: [KernelStatus::Success as u64, process.raw(), epoch.raw(), 0],
                })
            }
            _ => Err(KernelStatus::UnsupportedOperation),
        }
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn formal_pm_permit_is_ordinary(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        raw: RawHandle,
    ) -> Result<bool, KernelStatus> {
        let current = Self::validate_formal_current_pm_trap(target)
            .or_else(|_| Self::validate_formal_unhealthy_pm_trap(target))?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let permit = lifecycle.resolve_process_handle_object(
            current.process(),
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        match lifecycle.ordinary_start_permit_owned_retained_space(current.process(), permit) {
            Ok(_) => {
                Self::validate_ordinary_pm_owned_permit(target, current.process(), raw)?;
                Ok(true)
            }
            Err(KernelStatus::OperationDenied) => Ok(false),
            Err(status) => Err(status),
        }
    }

    pub(super) unsafe fn preflight_ordinary_permit_source_terminal(
        target: *mut Self,
        permit: ObjectRef,
    ) -> Result<crate::lifecycle::PreparedOrdinaryStartPermitWaitTerminal, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let waits = &*core::ptr::addr_of!((*target).waits);
        let source =
            lifecycle.resolve_ordinary_start_permit_wait_source(permit, START_PERMIT_READY_MASK)?;
        // There is exactly one nonduplicable observation and one PM root Thread.
        // A running Close/Commit or an undelivered reservation cannot own a wait;
        // D90 has already frozen and detached the PM's registrations.
        waits.preflight_destroy_unregistered_source(source)?;
        lifecycle.preflight_ordinary_start_permit_wait_terminal(permit, waits)
    }

    pub(super) unsafe fn commit_ordinary_permit_source_close(
        target: *mut Self,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        objects: &mut ordinary_endpoint::ProductionIpcObjects<'_, impl ObjectAccess>,
        permit: ObjectRef,
        terminal: crate::lifecycle::PreparedOrdinaryStartPermitWaitTerminal,
    ) {
        Self::abort_ordinary_endpoint_publications(target, lifecycle, objects, permit);
        let waits = objects.waits_mut();
        let mut wakes = WakeBatch::new();
        lifecycle.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
        assert!(
            wakes.as_slice().is_empty(),
            "the exact unique PM observation had no waiter"
        );
        let destroy = lifecycle
            .preflight_ordinary_start_permit_wait_destroy(permit, waits)
            .expect("terminal publication and the original no-waiter gate fix destruction");
        let wakes = lifecycle.commit_ordinary_start_permit_wait_destroy(waits, destroy);
        assert!(wakes.as_slice().is_empty());
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_start_stage(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_ordinary_pm_start_stage_with_clock(
            target, execution, request, || Self::formal_boot_now(target),
        )
    }

    /// The production PM Stage leaf. Host tests replace only the trusted rdtime read.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_start_stage_with_clock(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        use shared::kernel_abi::{START_PERMIT_OPERATION_STAGE_HANDLES as HANDLES,
            START_PERMIT_OPERATION_STAGE_PROCESS_SELF as SELF};
        let current = Self::validate_formal_current_pm_trap(target)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
            || !matches!(request.control.operation(), HANDLES | SELF)
        { return Err(KernelStatus::InvalidDescriptor); }
        Self::validate_ordinary_pm_coordinator(target, current.process())?;
        if (&*core::ptr::addr_of!((*target).boot_generation)).phase() != BootGenerationPhase::Active {
            return Err(KernelStatus::ProcessExiting);
        }
        let now = clock()?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let objects = &*core::ptr::addr_of!((*target).objects);
        // The original parser fixes descriptor/attempt error order and copies its immutable
        // words/attachments before any source escrow or target reservation can change.
        let count = if request.control.operation() == SELF {
            let (slot, bounds) = crate::lifecycle::parse_start_stage_process_self(
                lifecycle.process_handle_table(current.process())?, objects, request, now,
            )?;
            let permit = Self::validate_ordinary_pm_owned_permit(target, current.process(), request.target)?;
            lifecycle.preflight_ordinary_owned_stage_target(current.process(), permit)?;
            let generation = (&*core::ptr::addr_of!((*target).boot_generation)).active_runtime_generation()?;
            let binding = lifecycle.preflight_ordinary_clock_stage(current.process(), request.target, generation,
                (&*core::ptr::addr_of!((*target).boot_generation)).boot_clock_frequency()
                    .map_err(|_| KernelStatus::StalePermit)?)?;
            let boot = &mut *core::ptr::addr_of_mut!((*target).boot);
            let clock = if let Some(binding) = binding {
                let object = boot.machine_facets_mut().mint_ordinary_clock(binding)?;
                let stamp = boot.machine_facets().current_revocation(object).expect("fresh Clock");
                let spec = binding.plan.kernel_clock().expect("same Clock spec");
                Some((binding, object, security::GrantCeiling::new(GrantBounds::new(Rights::from_bits(spec.rights),
                    Deadline::new(binding.plan.deadline().ticks, binding.plan.deadline().clock_epoch), spec.operation_budget, 0), stamp)))
            } else { None };
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let staged = lifecycle.start_stage_ordinary_owned_process_self(
                current.process(), request.target, slot, bounds, now);
            match staged {
                Err(status) => {
                    if let Some((_, object, _)) = clock { boot.machine_facets_mut().release(object); }
                    return Err(status);
                }
                Ok(count) => if let Some((binding, object, grant)) = clock {
                    lifecycle.commit_ordinary_clock_stage(current.process(), request.target, binding, object, grant)
                } else { count },
            }
        } else {
            let (parsed, slots) = crate::lifecycle::parse_start_stage_handles(
                lifecycle.process_handle_table(current.process())?, objects, request, now,
            )?;
            let permit = Self::validate_ordinary_pm_owned_permit(target, current.process(), request.target)?;
            lifecycle.preflight_ordinary_owned_stage_target(current.process(), permit)?;
            let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits));
            let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
                &mut *core::ptr::addr_of_mut!((*target).objects),
                &mut *core::ptr::addr_of_mut!((*target).memory_control));
            let mut objects = ipc.object_router(&mut external);
            lifecycle.start_stage_ordinary_owned_handles(current.process(), request.target,
                parsed.attachments(), &slots[..parsed.attachments().len()], &mut objects)?
        };
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, count as u64, 0, 0] })
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_start_commit(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_ordinary_pm_start_commit_with_clock(
            target, execution, request, || Self::formal_boot_now(target),
        )
    }

    /// The same production Commit leaf; Host tests replace only the trusted clock read.
    #[cfg(any(target_arch = "riscv64", test))]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_start_commit_with_clock(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
        clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = Self::validate_formal_current_pm_trap(target)
            .or_else(|_| Self::validate_formal_unhealthy_pm_trap(target))?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
            || request.control.operation() != shared::kernel_abi::START_PERMIT_OPERATION_COMMIT
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.inline_words != [0; 2]
            || request.descriptor != RawHandle::INVALID
            || !request.deadline.is_well_formed()
            || request.deadline.clock_epoch == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let now = clock()?;
        // This is the syscall-attempt deadline. No target or source effect precedes it.
        if request.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if request.deadline.ticks <= now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let permit =
            Self::validate_ordinary_pm_owned_permit(target, current.process(), request.target)?;
        let terminal = Self::preflight_ordinary_permit_source_terminal(target, permit)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let observed = lifecycle.observe_ordinary_start_failed_outcome(permit)?;
        if let Some((epoch, status)) = observed {
            let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
            let mut wakes = WakeBatch::new();
            lifecycle.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
            assert!(wakes.as_slice().is_empty());
            Self::prepare_ordinary_start_failed_target_reclaim(target, permit)?;
            return Ok(TrapResultWords {
                words: [
                    KernelStatus::Success as u64,
                    shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                    epoch.raw(),
                    status as u64,
                ],
            });
        }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.phase() != BootGenerationPhase::Active
            && lifecycle
                .observe_ordinary_start_committed(permit)?
                .is_none()
        {
            return Err(KernelStatus::ProcessExiting);
        }
        let attempt = {
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits));
            let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
                &mut *core::ptr::addr_of_mut!((*target).objects),
                &mut *core::ptr::addr_of_mut!((*target).memory_control));
            lifecycle.preflight_ordinary_owned_start_commit(current.process(), request.target,
                &mut ipc.object_router(&mut external), now)?
        };
        match attempt {
            crate::lifecycle::OrdinaryStartCommitAttempt::FailurePending(pending) => {
                let failure = lifecycle.commit_ordinary_start_failed_attempt(pending);
                {
                    let mut ipc = IpcAuthority::new(
                        &mut *core::ptr::addr_of_mut!((*target).endpoints),
                        &mut *core::ptr::addr_of_mut!((*target).invocations),
                        &mut *core::ptr::addr_of_mut!((*target).replies),
                        &mut *core::ptr::addr_of_mut!((*target).waits));
                    let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
                        &mut *core::ptr::addr_of_mut!((*target).objects),
                        &mut *core::ptr::addr_of_mut!((*target).memory_control));
                    Self::abort_ordinary_endpoint_publications(target, lifecycle,
                        &mut ipc.object_router(&mut external), permit);
                }
                let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
                let mut wakes = WakeBatch::new();
                lifecycle.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
                assert!(wakes.as_slice().is_empty());
                Self::prepare_ordinary_start_failed_target_reclaim(target, permit)?;
                let term = failure.termination();
                Ok(TrapResultWords {
                    words: [
                        KernelStatus::Success as u64,
                        shared::kernel_abi::START_COMMIT_OUTCOME_TARGET_FAILED,
                        term.lifecycle_epoch.raw(),
                        term.status,
                    ],
                })
            }
            crate::lifecycle::OrdinaryStartCommitAttempt::Commit(plan) => {
                if plan.committed_fact().is_none() && ledger.phase() != BootGenerationPhase::Active
                {
                    return Err(KernelStatus::ProcessExiting);
                }
                let control = &*core::ptr::addr_of!((*target).memory_control);
                let fault = &mut *core::ptr::addr_of_mut!((*target).fault);
                let views = if plan.committed_fact().is_some() {
                    None
                } else {
                    let space = lifecycle
                        .ordinary_start_permit_owned_retained_space(current.process(), permit)?
                        .ok_or(KernelStatus::StalePermit)?;
                    let object =
                        ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
                            .ok_or(KernelStatus::StalePermit)?;
                    let (key, lease) = control
                        .ordinary_address_space_owner(object)?
                        .ok_or(KernelStatus::StalePermit)?;
                    lifecycle.preflight_ordinary_start_views(&plan, lease, key, fault)?
                };
                let clock = if plan.committed_fact().is_none() {
                    lifecycle.ordinary_staged_clock(permit, ledger.active_runtime_generation()?,
                        ledger.boot_clock_frequency().map_err(|_| KernelStatus::StalePermit)?)?
                } else { None };
                let facets = (&mut *core::ptr::addr_of_mut!((*target).boot)).machine_facets_mut();
                if let Some((object, binding)) = clock {
                    facets.preflight_ordinary_clock_activation(object, binding)?;
                }
                let endpoint_publications = Self::preflight_ordinary_endpoint_publications(target, lifecycle, &plan)?;
                let fact = lifecycle.commit_ordinary_owned_start_with(
                    current.process(),
                    request.target,
                    plan,
                    |fact| {
                        let mut endpoints = EndpointAuthority::new(
                            &mut *core::ptr::addr_of_mut!((*target).endpoints),
                            &mut *core::ptr::addr_of_mut!((*target).waits));
                        let permits = &mut *core::ptr::addr_of_mut!((*target).publication_permits);
                        for publication in endpoint_publications.into_iter().flatten() {
                            endpoints.commit_boot_publication(permits, publication);
                        }
                        if let Some((object, binding)) = clock {
                            facets.commit_ordinary_clock_activation(object, binding, fact);
                        }
                        if let Some(views) = views {
                            fault.commit_publish_ordinary_initial_views(views);
                        }
                    },
                );
                let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
                let mut wakes = WakeBatch::new();
                lifecycle.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
                assert!(wakes.as_slice().is_empty());
                // Activation belongs to the committed live driver. A pending HS outcome keeps
                // its original Device operation; the driver's existing Device wait retries it.
                let _ = Self::progress_formal_ordinary_uart_activation(target, fact.process, now);
                Ok(TrapResultWords {
                    words: [
                        KernelStatus::Success as u64,
                        shared::kernel_abi::START_COMMIT_OUTCOME_STARTED,
                        fact.lifecycle_epoch.raw(),
                        fact.start_commit_sequence,
                    ],
                })
            }
        }
    }

    /// Establish the original D130 owner before reporting a target failure. Backing
    /// Release/ACK remains asynchronous on that same retained lease and cursor.
    pub(crate) unsafe fn prepare_ordinary_start_failed_target_reclaim(
        target: *mut Self,
        permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let Some(object) = Self::validate_ordinary_permit_retained_owner(target, permit)? else {
            return Ok(());
        };
        let control = &mut *core::ptr::addr_of_mut!((*target).memory_control);
        control.detach_retained_ordinary_start_failed(
            &mut *core::ptr::addr_of_mut!((*target).lifecycle),
            object,
            &mut *core::ptr::addr_of_mut!((*target).objects),
            &mut *core::ptr::addr_of_mut!((*target).fault),
            (&mut *core::ptr::addr_of_mut!((*target).resident)).authority_mut()?,
        )
    }

    #[cfg(target_arch = "riscv64")]
    pub(super) unsafe fn dispatch_ordinary_pm_permit_close(
        target: *mut Self,
        owner: ObjectRef,
        raw: RawHandle,
    ) -> Result<TrapResultWords, KernelStatus> {
        let permit = Self::validate_ordinary_pm_owned_permit(target, owner, raw)?;
        let terminal = Self::preflight_ordinary_permit_source_terminal(target, permit)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let close = lifecycle.preflight_ordinary_start_permit_owned_close(
            owner,
            raw,
            KernelStatus::Cancelled,
        )?;
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        // Closing the observation leaves the real StartFailed exit in Lifecycle.
        // The original dynamic D130 driver owns every later physical step.
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), waits);
        let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
            &mut *core::ptr::addr_of_mut!((*target).objects),
            &mut *core::ptr::addr_of_mut!((*target).memory_control));
        let mut objects = ipc.object_router(&mut external);
        let _failure = lifecycle
            .commit_ordinary_start_permit_owned_close_with_terminal(close,
                &mut objects, |life, permit, objects| {
                Self::commit_ordinary_permit_source_close(target, life, objects, permit, terminal)
            });
        Ok(TrapResultWords {
            words: [KernelStatus::Success as u64, 0, 0, 0],
        })
    }

    /// Release an authenticated ordinary PM Reply observation through the original
    /// table/Reply/Invocation reference path. Close does not reply or cancel and
    /// needs no live grant deadline; a provider may abandon its own observation.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_reply_close(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = Self::validate_formal_current_pm_trap(target)
            .or_else(|_| Self::validate_formal_unhealthy_pm_trap(target))?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
            || request.control.operation() != shared::kernel_abi::META_OPERATION_CLOSE
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline != shared::kernel_abi::AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0; 2]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let capability = *lifecycle.process_handle_table(current.process())?
            .resolve(request.target, HandleType::Reply, Rights::NONE)?;
        let replies = &*core::ptr::addr_of!((*target).replies);
        let (invocation, _) = replies.binding_for_use(capability.object, current.process())?;
        Self::validate_retained_ordinary_pm_request(target, current.process(), invocation)?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let table = lifecycle.process_handle_table_mut(current.process())?;
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        table.close(request.target, &mut ipc)?;
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, 0, 0, 0] })
    }

    /// M1 ordinary StartPrepare has no StartAfter dependency gate. Its original
    /// source is always Eligible or Terminal, so this exact two-interest WaitOne
    /// uses WaitCore's immediate path and never creates a scheduler registration.
    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_ordinary_pm_permit_wait(
        target: *mut Self,
        execution: &FormalFirstVuExecution,
        request: WaitControlRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        let current = Self::validate_formal_current_pm_trap(target)?;
        if current.process() != execution.process()
            || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame()
            || current.kernel_stack_top() != execution.kernel_stack_top()
        {
            return Err(KernelStatus::StalePermit);
        }
        let (raw, interests, observed_sequence) = match request.arguments {
            WaitArguments::One {
                target,
                interests,
                expected,
            } if request.control.operation() == WaitOperation::WaitOne
                && request.control.spec_count() == 0
                && interests == START_PERMIT_READY_MASK =>
            {
                (target, interests, expected)
            }
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        if !request.deadline.is_well_formed() || request.deadline.clock_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit = Self::validate_ordinary_pm_owned_permit(target, current.process(), raw)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let capability = lifecycle.process_handle_table(current.process())?.resolve(
            raw,
            HandleType::StartPermit,
            Rights::NONE,
        )?;
        if capability.grant.bounds
            != security::GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
            || capability.grant.revocation != RevocationStamp::new(0, 0)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let source = lifecycle.resolve_ordinary_start_permit_wait_source(permit, interests)?;
        let now = Self::formal_boot_now(target)?;
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let (_, readiness) = waits.source_snapshot(source)?;
        if readiness & interests == 0 {
            return Err(KernelStatus::StalePermit);
        }
        let thread = ThreadKey::new(current.thread().slot, current.thread().generation)
            .ok_or(KernelStatus::StalePermit)?;
        match waits.prepare_wait(
            thread,
            &[crate::wait::WaitSpec {
                source,
                interests,
                observed_sequence,
                user_key: 0,
            }],
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch),
            now,
        )? {
            WaitStart::Immediate(result) => Ok(formal_wait_result(result)),
            WaitStart::Prepared(_) => unreachable!("same-gate intrinsic source was already ready"),
        }
    }

    unsafe fn validate_ordinary_pm_start_route(
        target: *mut Self, caller: StartFact, provider: StartFact, endpoint: ObjectRef,
        request: CapInvokeRequest,
    ) -> Result<(), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let (caller_root, _) = ledger.active_started_root_runtime_facts(caller)?;
        let (provider_root, _) = ledger.active_started_root_runtime_facts(provider)?;
        if !is_ordinary_pm_provider(ledger, provider_root.root_index)?
            || caller_root.role.raw() != assembler_role()
            || caller_root.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || formal_ordinary_invoke_client_handle(
                ledger,
                caller_root.root_index,
                provider_root.root_index,
            ) != Some(request.target)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (provider_handle, _, _, _) =
            formal_provider_endpoint_contract(ledger, provider_root.root_index)
                .ok_or(KernelStatus::OperationDenied)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let canonical = lifecycle.process_handle_table(provider.process)?.resolve(
            provider_handle, HandleType::Endpoint, canonical_mm_provider_wait_rights(),
        )?.object;
        if canonical != endpoint {
            return Err(KernelStatus::StalePermit);
        }
        let route = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        ).route(endpoint)?;
        validate_formal_provider_endpoint_route(ledger, provider_root.root_index, provider_handle,
            route, provider.process, lifecycle.sealed_caller(provider.process)?)?;
        Ok(())
    }

    pub(crate) unsafe fn preflight_ordinary_pm_service_start(
        target: *mut Self, caller: StartFact, provider: StartFact, endpoint: ObjectRef,
        request: CapInvokeRequest, now: Deadline,
    ) -> Result<Option<PreparedOrdinaryStartPermitMove>, KernelStatus> {
        if request.control.operation() == shared::process_service::START_ORDINARY {
            return Self::preflight_ordinary_pm_start_move(target, caller, provider, endpoint, request, now).map(Some);
        }
        Self::validate_ordinary_pm_start_route(target, caller, provider, endpoint, request)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(caller.process)?;
        if request.control.mode() != InvokeMode::Start || request.control.inline_count() != 2
            || request.control.attachment_count() != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match request.control.operation() {
            shared::process_service::FETCH_COMPLETION if request.descriptor == RawHandle::INVALID
                && shared::process_service::FetchCompletionRequest::new(request.inline_words[0], request.inline_words[1]).is_some() => {},
            shared::process_service::STOP_ORDINARY if request.descriptor == RawHandle::INVALID
                && shared::process_service::StopOrdinaryRequest::new(request.inline_words[0], request.inline_words[1]).is_some() => {},
            shared::process_service::CONFIRM_COMPLETION => {
                let parsed = read_invocation_descriptor(table, &*core::ptr::addr_of!((*target).objects), request.descriptor, 0, now)?;
                if parsed.words().len() != 4 || !parsed.attachments().is_empty()
                    || parsed.own_guard().is_some() || parsed.delegation_parent().is_some()
                    || shared::process_service::ConfirmCompletionRequest::new(request.inline_words[0], request.inline_words[1],
                        parsed.words().try_into().map_err(|_| KernelStatus::InvalidDescriptor)?).is_none()
                { return Err(KernelStatus::InvalidDescriptor); }
            },
            _ => return Err(KernelStatus::InvalidDescriptor),
        }
        Ok(None)
    }

    /// Mint before borrowing the two publication tables. The later IPC allocator
    /// binds its actual Invocation to this exact source/destination proof.
    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn preflight_ordinary_pm_start_move(
        target: *mut Self,
        caller: StartFact,
        provider: StartFact,
        endpoint: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<PreparedOrdinaryStartPermitMove, KernelStatus> {
        Self::validate_ordinary_pm_start_route(target, caller, provider, endpoint, request)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(caller.process)?;
        let parsed = read_invocation_descriptor(
            table,
            &*core::ptr::addr_of!((*target).objects),
            request.descriptor,
            request.control.attachment_count(),
            now,
        )?;
        let plan = shared::namespace::CoreInitialPlan::from_words(parsed.words())
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        if request.control.mode() != InvokeMode::Start
            || request.control.operation() != shared::process_service::START_ORDINARY
            || request.control.inline_count() != 1
            || request.inline_words[1] != 0
            || request.control.attachment_count() as usize != 2 + plan.moved_extra_count()
            || parsed.words().len() != shared::namespace::CORE_INITIAL_PLAN_WORDS
            || parsed.attachments().len() != 2 + plan.moved_extra_count()
            || plan.words() != parsed.words()
            || request.deadline.clock_epoch!=plan.deadline().clock_epoch
            || request.deadline.ticks>plan.deadline().ticks
            || parsed.own_guard().is_some()
            || parsed.delegation_parent().is_some()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit_attachment = parsed.attachments()[0];
        let namespace_attachment = parsed.attachments()[1];
        if permit_attachment.mode != TransferMode::Move
            || permit_attachment.requested
                != security::GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
            || namespace_attachment.mode != TransferMode::Move
            || namespace_attachment.requested
                != security::GrantBounds::new(
                    Rights::from_bits(plan.namespace_rights()),
                    Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch),
                    plan.namespace_operation_budget_ceiling(),
                    plan.namespace_delegation_depth(),
                )
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let permit = table
            .resolve(permit_attachment.source, HandleType::StartPermit, Rights::NONE)?
            .object;
        Self::validate_ordinary_permit_retained_owner(target, permit)?;
        let source =
            lifecycle.resolve_ordinary_start_permit_wait_source(permit, START_PERMIT_READY_MASK)?;
        let waits = &*core::ptr::addr_of!((*target).waits);
        if waits.source_snapshot(source)?.1
            != shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE
        {
            return Err(KernelStatus::StalePermit);
        }
        let proof = lifecycle.preflight_ordinary_start_permit_ipc_move(
            table,
            permit_attachment.source,
            caller,
            endpoint,
            permit,
        )?;
        let objects = &mut *core::ptr::addr_of_mut!((*target).objects);
        let endpoints = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        let mut ipc = IpcAuthority::new(endpoints,
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let routed_objects = ipc.object_router(objects);
        lifecycle.complete_ordinary_pm_namespace_move(
            table,
            proof,
            namespace_attachment.source,
            namespace_attachment.requested,
            plan,
            &parsed.attachments()[2..],
            &routed_objects,
            now,
        )
    }

    /// Cleanup uses immutable original IPC/boot provenance even after PM or the
    /// assembler died. It does not reauthorize a service effect in Unhealthy.
    pub(super) unsafe fn validate_retained_ordinary_pm_request(
        target: *mut Self,
        provider: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
        let pm = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        if pm.process() != provider
            || pm.generation() != generation
            || pm.role().raw() != pm_role()
            || !is_ordinary_pm_provider(ledger, pm.root_index())?
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (_, interface, revision, operations) =
            formal_provider_endpoint_contract(ledger, pm.root_index())
                .ok_or(KernelStatus::OperationDenied)?;
        let invocations = &mut *core::ptr::addr_of_mut!((*target).invocations);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let authority = InvocationAuthority::new(invocations, waits);
        let request = authority.request(invocation)?;
        let binding = authority.reply_binding(invocation)?;
        let context = authority.call_context(invocation)?;
        let audit = authority.audit_binding(invocation)?;
        let expected = pm.expected_context();
        let plan = if request.operation == shared::process_service::START_ORDINARY {
            Some(shared::namespace::CoreInitialPlan::from_words(
                &request.descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS])
                .map_err(|_| KernelStatus::StalePermit)?)
        } else { None };
        let canonical = match request.operation {
            shared::process_service::START_ORDINARY => request.inline_count == 1 && request.inline[1] == 0
                && request.descriptor_word_count as usize == shared::namespace::CORE_INITIAL_PLAN_WORDS
                && plan.is_some_and(|plan| plan.words()
                    == request.descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS])
                && plan.is_some_and(|plan| request.attachment_count as usize == 2 + plan.moved_extra_count()),
            shared::process_service::FETCH_COMPLETION => request.inline_count == 2 && request.descriptor_word_count == 0
                && request.attachment_count == 0 && request.descriptor_words.iter().all(|word| *word == 0)
                && shared::process_service::FetchCompletionRequest::new(request.inline[0], request.inline[1]).is_some(),
            shared::process_service::CONFIRM_COMPLETION => request.inline_count == 2 && request.descriptor_word_count == 4
                && request.attachment_count == 0 && request.descriptor_words[4..].iter().all(|word| *word == 0)
                && shared::process_service::ConfirmCompletionRequest::new(request.inline[0], request.inline[1],
                    request.descriptor_words[..4].try_into().expect("four digest words")).is_some(),
            shared::process_service::STOP_ORDINARY => request.inline_count == 2 && request.descriptor_word_count == 0
                && request.attachment_count == 0 && request.descriptor_words.iter().all(|word| *word == 0)
                && shared::process_service::StopOrdinaryRequest::new(request.inline[0], request.inline[1]).is_some(),
            _ => false,
        };
        if request.expected_interface_revision != revision || !canonical
            || !authority.expects_reply(invocation)?
            || authority.bulk_terminal_disposition(invocation)? != BulkTerminalDisposition::NoBulk
            || binding.authority.provider != provider
            || binding.call != context.call
            || binding.deadline != context.deadline
            || binding.caller != context.origin.local_process()
            || context.origin != context.current_sender
            || context.origin != context.charge_owner
            || plan.is_some_and(|plan| context.deadline.clock_epoch!=plan.deadline().clock_epoch
                || context.deadline.ticks>plan.deadline().ticks)
            || context.delegation.depth != 0
            || context.delegation.parent_call.is_some()
            || audit.interface_id != interface
            || audit.interface_revision != revision
            || audit.operation_set_id != operations
            || audit.mode != InvokeMode::Start
            || audit.provider_identity.local().is_none_or(|identity| {
                identity.process != provider
                    || identity.subject != expected.subject
                    || identity.workspace != expected.workspace
                    || identity.package_instance != expected.package_instance
                    || identity.issuer
                        != (crate::lifecycle::PermitIssuer::BootServiceSet { generation })
            })
            || audit.provider_package_instance_id != [expected.package_instance.raw(), 0]
            || audit.provider_workspace_id != [expected.workspace.workspace.raw(), 0]
        {
            return Err(KernelStatus::StalePermit);
        }
        let caller = context.origin.local().ok_or(KernelStatus::StalePermit)?;
        let known = ledger
            .known_root_mask()
            .map_err(published_root_closure_status)?;
        let mut original_assembler = false;
        for index in 0..shared::boot_bundle::MAX_BOOT_ROOTS {
            if known & (1 << index) == 0 {
                continue;
            }
            let receipt = ledger
                .root_materialization_receipt(index)
                .map_err(published_root_closure_status)?;
            if receipt.process() != caller.process {
                continue;
            }
            let original = receipt.expected_context();
            original_assembler = receipt.generation() == generation
                && receipt.role().raw() == assembler_role()
                && original.subject == caller.subject
                && original.workspace == caller.workspace
                && original.package_instance == caller.package_instance
                && caller.issuer == (crate::lifecycle::PermitIssuer::BootServiceSet { generation });
        }
        if !original_assembler {
            return Err(KernelStatus::StalePermit);
        }
        // These immutable facts were sealed by the original canonical Start/IPC gate.
        // The surrounding Receive/Reply or typed reservation gate fixes this Invocation.
        // Observing/closing it grants no new service effect: PM and its Endpoint may have
        // died, and the Endpoint's last reference may already have closed. Boot's initial
        // journal was retired at MM Ready and is not a retained authority.
        Ok(())
    }

    /// Check every selected terminal before the first effect. The fresh release
    /// snapshot here is read-only; the actual IPC plan retains its original one.
    pub(super) unsafe fn preflight_ordinary_pm_request_terminal(
        target: *mut Self,
        provider: ObjectRef,
        release: &crate::capability::PreparedRequestAttachmentRelease,
        status: KernelStatus,
    ) -> Result<bool, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(provider)?;
        let Some(custody) =
            crate::capability::prepare_release_ordinary_start_permit_request_attachments(
                table, release,
            )?
        else {
            return Ok(false);
        };
        Self::validate_retained_ordinary_pm_request(target, provider, custody.invocation())?;
        Self::validate_ordinary_permit_retained_owner(target, custody.permit())?;
        Self::preflight_ordinary_permit_source_terminal(target, custody.permit())?;
        let fresh =
            crate::capability::preflight_release_request_attachments(table, release.invocation())?;
        if fresh != *release {
            return Err(KernelStatus::StalePermit);
        }
        let namespace = custody.namespace();
        let prepared = lifecycle
            .preflight_ordinary_start_permit_reserved_failure_for_process(
                provider, custody, fresh, status,
            )?
            .ok_or(KernelStatus::StalePermit)?;
        let endpoints = &*core::ptr::addr_of!((*target).endpoints);
        if endpoints.namespace_binding(namespace)?.target != prepared.process() {
            return Err(KernelStatus::StalePermit);
        }
        endpoints.preflight_namespace_release(namespace, 1)?;
        Ok(true)
    }

    /// The caller holds the original joint gate and has preflighted the whole
    /// terminal set. Earlier entries may only have removed distinct reservations,
    /// so capture this entry's current full table snapshot without weakening it.
    pub(super) unsafe fn commit_ordinary_pm_request_terminal(
        target: *mut Self,
        provider: ObjectRef,
        release: crate::capability::PreparedRequestAttachmentRelease,
        status: KernelStatus,
    ) -> crate::lifecycle::OrdinaryStartPermitRequestTerminal {
        Self::validate_retained_ordinary_pm_request(target, provider, release.invocation())
            .expect("the original joint gate retains PM request provenance");
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
            lifecycle
                .process_handle_table(provider)
                .expect("original provider generation"),
            &release,
        )
        .expect("earlier prefix commits only remove distinct reservations")
        .expect("selected typed terminal retains its unique StartPermit reservation");
        let terminal = lifecycle
            .preflight_ordinary_start_permit_wait_terminal(
                custody.permit(),
                &*core::ptr::addr_of!((*target).waits),
            )
            .expect("the original joint gate retained the ordinary permit source");
        let prepared = lifecycle
            .preflight_ordinary_start_permit_reserved_failure_for_process(
                provider, custody, release, status,
            )
            .expect("all lifecycle terminals passed before the first effect")
            .expect("selected ordinary request has a lifecycle terminal plan");
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), waits);
        let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
            &mut *core::ptr::addr_of_mut!((*target).objects),
            &mut *core::ptr::addr_of_mut!((*target).memory_control));
        let mut objects = ipc.object_router(&mut external);
        lifecycle.commit_ordinary_start_permit_reserved_failure_owned_with_terminal(
            prepared,
            &mut objects,
            |life, permit, objects| Self::commit_ordinary_permit_source_close(target, life, objects, permit, terminal),
        )
    }

    /// Validate the complete original FIFO prefix before removing any custody.
    /// Received handles are not reservations and cannot be inferred closed here.
    pub(super) unsafe fn preflight_ordinary_pm_receive_terminals(
        target: *mut Self,
        provider: ObjectRef,
        prepared: &PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
    ) -> Result<(), KernelStatus> {
        for (index, release) in prepared.request_releases() {
            Self::validate_retained_ordinary_pm_request(target, provider, release.invocation())?;
            let request = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).waits)).request(release.invocation())?;
            if request.operation == shared::process_service::START_ORDINARY {
                if !Self::preflight_ordinary_pm_request_terminal(target, provider, release,
                    prepared.request_terminal_status(index))? { return Err(KernelStatus::StalePermit); }
            } else if !release.is_empty() { return Err(KernelStatus::StalePermit); }
        }
        Ok(())
    }

    /// Consume each original release exactly once. The caller has already joined
    /// the FIFO, readiness, delivery and lifecycle snapshots in the same gate.
    pub(super) unsafe fn commit_ordinary_pm_receive_terminals(
        target: *mut Self,
        provider: ObjectRef,
        prepared: &mut PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>,
        receipts: &mut [Option<crate::lifecycle::OrdinaryStartPermitRequestTerminal>; 4],
    ) {
        Self::preflight_ordinary_pm_receive_terminals(target, provider, prepared)
            .expect("all original FIFO lifecycle terminals pass before the first effect");
        let mut selected = [false; 4];
        for (index, release) in prepared.request_releases() {
            let request = InvocationAuthority::new(&mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).waits)).request(release.invocation())
                .expect("preflight fixed the original request");
            selected[index] = request.operation == shared::process_service::START_ORDINARY;
        }
        for (index, selected) in selected.into_iter().enumerate() {
            if selected {
                let status = prepared.request_terminal_status(index);
                let release = prepared
                    .take_request_release(index)
                    .expect("the original selected request release remains owned");
                receipts[index] = Some(Self::commit_ordinary_pm_request_terminal(
                    target, provider, release, status,
                ));
            }
        }
    }

    /// Intercept only an undelivered ordinary request in the original D90 loop.
    /// Other pending calls and already-Received owned handles use their own tails.
    pub(super) unsafe fn progress_ordinary_pm_reserved_provider_death(
        target: *mut Self,
        termination: TerminationFact,
        now: Deadline,
        admit_wakes: &mut impl FnMut(
            &crate::wait::PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, 2>,
        ) -> Result<(), KernelStatus>,
    ) -> Result<Option<WakeBatch<PRODUCTION_THREAD_SLOTS>>, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let pm = ledger
            .root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        if pm.process() != termination.process || !is_ordinary_pm_provider(ledger, pm.root_index())?
        {
            return Ok(None);
        }
        let provider = termination.process;
        let mut prepared = {
            let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits),
            );
            if ipc
                .preflight_begin_provider_death(provider)?
                .newly_closing_count()
                != 0
            {
                return Err(KernelStatus::WrongState);
            }
            let Some(invocation) = ipc.next_pending_provider_invocation(provider)? else {
                return Ok(None);
            };
            ipc.prepare_provider_dead_attempt(
                lifecycle.process_handle_table(provider)?,
                provider,
                invocation,
                now,
            )?
        };
        let Some(release) = prepared.request_release() else {
            return Ok(None);
        };
        if !Self::preflight_ordinary_pm_request_terminal(
            target,
            provider,
            release,
            KernelStatus::ProviderDead,
        )? {
            return Ok(None);
        }
        admit_wakes(prepared.wait_preview())?;
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        lifecycle.begin_reclaim(provider, termination.exit)?;
        let receipt = Self::commit_ordinary_pm_request_terminal(
            target,
            provider,
            prepared
                .take_request_release()
                .expect("selected original ProviderDead request release"),
            KernelStatus::ProviderDead,
        );
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies),
            &mut *core::ptr::addr_of_mut!((*target).waits),
        );
        ipc.commit_ordinary_start_permit_provider_dead_preterminal(
            lifecycle
                .process_handle_table(provider)
                .expect("D90 retains the original publication table"),
            &mut prepared,
            &receipt,
        );
        Ok(Some(ipc.commit_provider_dead_terminal(prepared)))
    }

    /// One exact owned observation from a genuinely frozen assembler/PM root.
    /// This runs before source-reference/final table plans, so a never-started
    /// target obtains its real exit before MM/generation retirement can proceed.
    pub(super) unsafe fn progress_ordinary_root_owned_permit_close(
        target: *mut Self,
    ) -> Result<bool, KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if ledger.runtime_local_source_identity()?.is_none() {
            return Ok(false);
        }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        if !lifecycle.execution_inactive() {
            return Err(KernelStatus::WrongState);
        }
        let mut selected = None;
        for term in ledger.reclaimable_root_terminations(false)? {
            if lifecycle.termination_fact(term.process)? != term {
                return Err(KernelStatus::StalePermit);
            }
            let receipt = (0..shared::boot_bundle::MAX_BOOT_ROOTS)
                .filter_map(|index| ledger.root_materialization_receipt(index).ok())
                .find(|receipt| receipt.process() == term.process)
                .ok_or(KernelStatus::StalePermit)?;
            if ![pm_role(), assembler_role()].contains(&receipt.role().raw()) {
                continue;
            }
            let table = lifecycle.process_handle_table(term.process)?;
            for slot in 0..MAX_HANDLES_PER_PROCESS {
                let capability = match table.occupied_capability_at_slot(
                    slot as u32,
                    HandleType::StartPermit,
                    Rights::NONE,
                ) {
                    Ok(capability) => capability,
                    Err(KernelStatus::OperationDenied | KernelStatus::WrongHandleType) => continue,
                    Err(status) => return Err(status),
                };
                match lifecycle.ordinary_start_permit_retained_space(capability.object) {
                    Ok(_) => {}
                    Err(KernelStatus::OperationDenied) => continue, // original Boot permit path
                    Err(status) => return Err(status),
                }
                Self::validate_ordinary_permit_retained_owner(target, capability.object)?;
                let (raw, _) = table
                    .unique_occupied_handle_for_object(capability.object)?
                    .ok_or(KernelStatus::StalePermit)?;
                let close = lifecycle.preflight_ordinary_start_permit_owned_close(
                    term.process,
                    raw,
                    KernelStatus::ProviderDead,
                )?;
                let terminal =
                    Self::preflight_ordinary_permit_source_terminal(target, capability.object)?;
                selected = Some((close, terminal));
                break;
            }
            if selected.is_some() {
                break;
            }
        }
        let Some((close, terminal)) = selected else {
            return Ok(false);
        };
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let waits = &mut *core::ptr::addr_of_mut!((*target).waits);
        let mut ipc = IpcAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).invocations),
            &mut *core::ptr::addr_of_mut!((*target).replies), waits);
        let mut external = (&mut *core::ptr::addr_of_mut!((*target).boot)).published_final_release_router(
            &mut *core::ptr::addr_of_mut!((*target).objects),
            &mut *core::ptr::addr_of_mut!((*target).memory_control));
        let mut objects = ipc.object_router(&mut external);
        let _failure = lifecycle
            .commit_ordinary_start_permit_owned_close_with_terminal(close,
                &mut objects, |life, permit, objects| {
                Self::commit_ordinary_permit_source_close(target, life, objects, permit, terminal)
            });
        Ok(true)
    }
    /// The actual SYSTEM Assembler and its original materialized shared provider.
    /// The source, root receipt and policy-sealed publication are rejoined in this gate.
    pub(super) unsafe fn current_namespace_provider(
        target: *mut Self, execution: &FormalFirstVuExecution,
    ) -> Result<(StartFact, RawHandle, Capability, EndpointRoute), KernelStatus> {
        let (current, generation, identity, root_index) =
            validate_formal_current_active_provider_service_trap(target, execution)?;
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let system=ledger.runtime_local_source_identity()?.ok_or(KernelStatus::OperationDenied)?.is_system();
        let count=if system {shared::boot_policy::M1_SYSTEM_ROOT_COUNT}else{shared::boot_policy::M1_NORMAL_ROOT_COUNT};
        if root_index != count - 1
            || ledger.known_root_mask().map_err(published_root_closure_status)? != (1u16 << count) - 1
        { return Err(KernelStatus::OperationDenied); }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact(current.process())?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if blueprint.role.raw() != assembler_role()
            || blueprint.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || receipt.generation() != generation
        { return Err(KernelStatus::StalePermit); }
        let (raw, _, _, _) = formal_provider_endpoint_contract(ledger, root_index)
            .ok_or(KernelStatus::OperationDenied)?;
        let capability = *lifecycle.process_handle_table(start.process)?.resolve(
            raw, HandleType::Endpoint, canonical_mm_provider_wait_rights())?;
        if capability.is_borrowed() { return Err(KernelStatus::OperationDenied); }
        let route = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits)).route(capability.object)?;
        validate_formal_provider_endpoint_route(ledger, root_index, raw, route, start.process, identity)?;
        Ok((start, raw, capability, route))
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_namespace_birth(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_namespace_birth_with_clock(target, execution, request,
            || Self::formal_boot_now(target))
    }

    /// One effect-free reservation followed by a single mechanical publication tail.
    /// Host tests substitute only the trusted clock, using the same production gate.
    pub(crate) unsafe fn dispatch_formal_namespace_birth_with_clock(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
        clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        let (assembler, provider_raw, provider_capability, _) =
            Self::current_namespace_provider(target, execution)?;
        if request.control.operation() != shared::kernel_abi::START_PERMIT_OPERATION_CREATE_NAMESPACE
            || request.control.mode() != InvokeMode::Blocking || request.control.inline_count() != 0
            || request.control.attachment_count() != 0 || request.inline_words != [0; 2]
            || request.descriptor == RawHandle::INVALID || !request.deadline.is_well_formed()
            || request.deadline.clock_epoch == 0
        { return Err(KernelStatus::InvalidDescriptor); }
        let now = clock()?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let source = lifecycle.process_handle_table(assembler.process)?;
        let objects = &*core::ptr::addr_of!((*target).objects);
        let descriptor = *source.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
        descriptor.grant.permits(BUFFER_READ, now, 0, objects.current_revocation(descriptor.object)?)
            .map_err(map_grant_use_error)?;
        let mut bytes = [0; shared::namespace::FACTORY_DESCRIPTOR_BYTES];
        if objects.buffer_len(descriptor.object)? != bytes.len() { return Err(KernelStatus::InvalidDescriptor); }
        objects.read_buffer_exact(descriptor.object, &mut bytes)?;
        let factory = shared::namespace::FactoryRequest::decode_descriptor(&bytes)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let plan = factory.plan();
        if factory.provider() != provider_raw || request.deadline.clock_epoch!=plan.deadline().clock_epoch
            || request.deadline.ticks>plan.deadline().ticks {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let end = Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch);
        if now.clock_epoch != end.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if now.ticks >= end.ticks { return Err(KernelStatus::DeadlineExceeded); }
        let revocation = (&*core::ptr::addr_of!((*target).endpoints))
            .current_revocation(provider_capability.object)?;
        provider_capability.grant.permits(crate::endpoint::ENDPOINT_RECEIVE, end, 1, revocation)
            .map_err(map_grant_use_error)?;
        let permit = source.resolve(request.target, HandleType::StartPermit, Rights::NONE)?.object;
        Self::validate_ordinary_permit_retained_owner(target, permit)?;
        // Reuse the fresh ordinary permit's original target/LA/AS proof with the
        // actual approved PM destination, even though this factory performs no IPC.
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        if plan.entry_contract_id() == shared::uart_driver::UART_ENTRY_CONTRACT_ID
            && (factory.checked_target().is_none()
                || factory.checked_target() != ledger.runtime_ordinary_uart_target()?)
        { return Err(KernelStatus::OperationDenied); }
        let pm = ledger.root_materialization_receipt(shared::system_boot::C3_PM_ROOT_INDEX as usize)
            .map_err(published_root_closure_status)?;
        let pm_start = lifecycle.start_fact(pm.process())?;
        ledger.active_started_root_runtime_facts(pm_start)?;
        let pm_raw = formal_provider_endpoint_contract(ledger, pm.root_index())
            .ok_or(KernelStatus::OperationDenied)?.0;
        let pm_cap = lifecycle.process_handle_table(pm.process())?.resolve(
            pm_raw, HandleType::Endpoint, canonical_mm_provider_wait_rights())?;
        let proof = lifecycle.preflight_ordinary_start_permit_ipc_move(
            source, request.target, assembler, pm_cap.object, permit)?;
        let binding = lifecycle.preflight_ordinary_namespace_binding(
            &proof, assembler, plan, factory.selector(), now)?;
        if matches!(lifecycle.ordinary_prepared_publication_context(&proof,assembler)?.context().subject,ExecutionSubject::System{..}) && !(&*core::ptr::addr_of!((*target).boot_generation)).runtime_local_source_identity()?
            .is_some_and(|source|source.is_system()) {
            let issuer=shared::system_boot::assembler_launch_issuer_handle(false);
            let cap=lifecycle.process_handle_table(assembler.process)?.resolve(issuer,HandleType::LaunchAuthority,Rights::NONE)?;
            let approved=lifecycle.system_launch_checked_source(cap.object)?.ok_or(KernelStatus::OperationDenied)?;
            if factory.checked_target().is_none_or(|(source,_)|source!=approved) {
                return Err(KernelStatus::OperationDenied);
            }
        }

        if let Some(birth) = lifecycle.ordinary_namespace_birth(permit)? {
            let capability = source.resolve(birth.source_handle, HandleType::Namespace,
                Rights::from_bits(plan.namespace_rights()))?;
            let arena = &*core::ptr::addr_of!((*target).endpoints);
            if birth.source_owner != assembler.process || birth.plan != plan
                || birth.checked_target != factory.checked_target()
                || capability.is_borrowed() || capability.object != birth.namespace
                || capability.grant != birth.grant || arena.namespace_binding(birth.namespace)? != binding
                || arena.namespace_endpoint(birth.namespace)? != provider_capability.object
                || arena.current_revocation(birth.namespace)? != birth.grant.revocation
            { return Err(KernelStatus::StalePermit); }
            return Ok(TrapResultWords { words: [KernelStatus::Success as u64, birth.source_handle.raw(), 0, 0] });
        }
        let raw = source.preflight_issue(HandleType::Namespace)?;
        let mut endpoints = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits));
        let birth = endpoints.preflight_namespace_birth(provider_capability.object, binding)?;
        let grant = security::GrantCeiling::new(security::GrantBounds::new(
            Rights::from_bits(plan.namespace_rights()), end, 1, 0), birth.revocation());
        let object = birth.object();
        // Nothing fallible remains: the original gate retains the exact table,
        // vacant arena slot, inner ref headroom, live permit and provider stamp.
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        assert_eq!(endpoints.commit_namespace_birth(birth), object);
        let issued = lifecycle.process_handle_table_mut(assembler.process)
            .expect("original source owner").issue(object, grant).expect("reserved source vacancy");
        assert_eq!(issued, raw);
        lifecycle.commit_ordinary_namespace_birth(&proof, crate::lifecycle::OrdinaryNamespaceBirth {
            source_owner: assembler.process, source_handle: raw, namespace: object, grant, plan,
            checked_target: factory.checked_target(),
        });
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, raw.raw(), 0, 0] })
    }

    /// Authenticate the original provider through its still-live Boot receipt and
    /// the exact materialized Receive entry, without treating the view scalars as rights.
    pub(super) unsafe fn validate_namespace_provider_object(
        target: *mut Self, view: crate::endpoint::NamespaceBinding, endpoint: ObjectRef,
    ) -> Result<(StartFact, SealedCaller, RawHandle), KernelStatus> {
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let system=ledger.runtime_local_source_identity()?.ok_or(KernelStatus::OperationDenied)?.is_system();
        let count=if system {shared::boot_policy::M1_SYSTEM_ROOT_COUNT}else{shared::boot_policy::M1_NORMAL_ROOT_COUNT};
        if ledger.active_runtime_generation()? != view.boot_generation
        { return Err(KernelStatus::StalePermit); }
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let start = lifecycle.start_fact(view.owner)?;
        let (blueprint, receipt) = ledger.active_started_root_runtime_facts(start)?;
        if blueprint.root_index != count - 1
            || blueprint.role.raw() != assembler_role()
            || blueprint.entry_contract != shared::system_boot::ASSEMBLER_ENTRY_CONTRACT_ID
            || receipt.generation() != view.boot_generation
            || ledger.health().ok_or(KernelStatus::WrongState)?.ready_mask
                & (1u16 << receipt.root_index()) == 0
        { return Err(KernelStatus::OperationDenied); }
        let raw = formal_provider_endpoint_contract(ledger, receipt.root_index())
            .ok_or(KernelStatus::OperationDenied)?.0;
        let capability = lifecycle.process_handle_table(view.owner)?.resolve(
            raw, HandleType::Endpoint, canonical_mm_provider_wait_rights())?;
        if capability.is_borrowed() || capability.object != endpoint {
            return Err(KernelStatus::StalePermit);
        }
        let identity = lifecycle.sealed_caller(view.owner)?;
        let route = EndpointAuthority::new(
            &mut *core::ptr::addr_of_mut!((*target).endpoints),
            &mut *core::ptr::addr_of_mut!((*target).waits)).route(endpoint)?;
        validate_formal_provider_endpoint_route(ledger, receipt.root_index(), raw,
            route, view.owner, identity)?;
        Ok((start, identity, raw))
    }

    #[cfg(target_arch = "riscv64")]
    pub(crate) unsafe fn dispatch_formal_namespace_metadata(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        Self::dispatch_formal_namespace_metadata_with_clock(target, execution, request,
            || Self::formal_boot_now(target))
    }

    pub(crate) unsafe fn dispatch_formal_namespace_metadata_with_clock(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
        clock: impl FnOnce() -> Result<Deadline, KernelStatus>,
    ) -> Result<TrapResultWords, KernelStatus> {
        shared::namespace::validate_request(request)?;
        if !matches!(request.control.operation(), shared::namespace::DESCRIBE_GRANT
            | shared::namespace::DESCRIBE_BINDING)
        { return Err(KernelStatus::UnsupportedOperation); }
        let current = match Self::validate_formal_current_ordinary_system_trap(target) {
            Ok((current, false)) => current,
            _ => {
                Self::current_namespace_provider(target, execution)?;
                (&*core::ptr::addr_of!((*target).lifecycle)).current_formal_execution()?
            }
        };
        if current.process() != execution.process() || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame() || current.kernel_stack_top() != execution.kernel_stack_top()
        { return Err(KernelStatus::StalePermit); }
        let now = clock()?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        let table = lifecycle.process_handle_table(current.process())?;
        let capability = *table.resolve(request.target, HandleType::Namespace, Rights::NONE)?;
        let arena = &*core::ptr::addr_of!((*target).endpoints);
        let view = arena.namespace_binding(capability.object)?;
        let endpoint = arena.namespace_endpoint(capability.object)?;
        let revocation = arena.current_revocation(capability.object)?;
        Self::validate_namespace_provider_object(target, view, endpoint)?;
        capability.grant.permits(Rights::NONE, now, 0, revocation).map_err(map_grant_use_error)?;
        let end = capability.grant.bounds.deadline;
        if end.clock_epoch == 0 || end.ticks == 0 || end.ticks == u64::MAX {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if request.control.operation() == shared::namespace::DESCRIBE_BINDING {
            Self::current_namespace_provider(target, execution)?;
            let call = crate::invocation::CallId {
                slot: request.inline_words[0] as u32, generation: request.inline_words[1] as u32,
            };
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits));
            let binding = ipc.namespace_borrow_binding(table, current.process(), request.target, call, now)?;
            return Ok(TrapResultWords { words: [KernelStatus::Success as u64,
                binding.owner_selector, binding.assembly_revision, binding.package_instance] });
        }
        if let Some(invocation) = capability.borrowed_invocation()? {
            let call = InvocationAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).waits)).call_context(invocation)?.call;
            let mut ipc = IpcAuthority::new(
                &mut *core::ptr::addr_of_mut!((*target).endpoints),
                &mut *core::ptr::addr_of_mut!((*target).invocations),
                &mut *core::ptr::addr_of_mut!((*target).replies),
                &mut *core::ptr::addr_of_mut!((*target).waits));
            ipc.namespace_borrow_binding(table, current.process(), request.target, call, now)?;
        } else if current.process() != view.target && current.process() != view.owner {
            return Err(KernelStatus::OperationDenied);
        }
        let call_end = end.ticks.min(now.ticks.saturating_add(shared::namespace::MAX_CALL_TICKS));
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, end.ticks,
            u64::from(end.clock_epoch), call_end] })
    }

    /// Actual current execution for the narrow immutable-content calls. Dynamic
    /// children retain their original User or System lineage; roots keep the original root gate.
    pub(crate) unsafe fn validate_formal_current_content_execution(
        target: *mut Self, execution: &FormalFirstVuExecution,
    ) -> Result<StartFact, KernelStatus> {
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        lifecycle.validate_current_formal_execution(execution)?;
        let start = lifecycle.start_fact(execution.process())?;
        let current = match start.context.subject {
            ExecutionSubject::System { .. } | ExecutionSubject::User(_) => {
                let (current, terminal_only) = Self::validate_formal_current_ordinary_system_trap(target)?;
                if terminal_only { return Err(KernelStatus::ProcessExiting); }
                current
            }
            ExecutionSubject::BootRoot { .. } => {
                let (current, is_mm) = Self::validate_formal_current_active_root_trap(target)?;
                if is_mm { return Err(KernelStatus::OperationDenied); }
                current
            }
            _ => return Err(KernelStatus::OperationDenied),
        };
        if current.process() != execution.process() || current.thread() != execution.thread()
            || current.address_space_satp() != execution.address_space_satp()
            || current.frame() != execution.frame() || current.kernel_stack_top() != execution.kernel_stack_top()
        { return Err(KernelStatus::StalePermit); }
        Ok(start)
    }

    pub(crate) unsafe fn formal_content_snapshot_target(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<RawHandle, KernelStatus> {
        let start = Self::validate_formal_current_content_execution(target, execution)?;
        let lifecycle = &*core::ptr::addr_of!((*target).lifecycle);
        if matches!(start.context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User(_)) {
            let capability = lifecycle.process_handle_table(start.process)?.resolve(
                request.target, HandleType::Process,
                Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER))?;
            if capability.object != start.process || capability.is_borrowed() {
                return Err(KernelStatus::OperationDenied);
            }
            return Ok(request.target);
        }
        let ledger = &*core::ptr::addr_of!((*target).boot_generation);
        let (_, receipt) = ledger.active_started_root_runtime_facts(start)?;
        Self::formal_ordinary_root_handles(ledger, receipt.root_index())
            .map(|handles| handles.0).ok_or(KernelStatus::OperationDenied)
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    pub(crate) unsafe fn dispatch_formal_namespace_close(
        target: *mut Self, execution: &FormalFirstVuExecution, request: CapInvokeRequest,
    ) -> Result<TrapResultWords, KernelStatus> {
        if let Ok(current) = Self::validate_formal_current_pm_trap(target) {
            // PM owns the Namespace received with StartOrdinary until staging succeeds.
            // Its cleanup uses the same release path, with its original PM identity gate.
            if current.process() != execution.process() || current.thread() != execution.thread()
                || current.address_space_satp() != execution.address_space_satp()
                || current.frame() != execution.frame() || current.kernel_stack_top() != execution.kernel_stack_top()
            { return Err(KernelStatus::StalePermit); }
        } else {
            Self::validate_formal_current_content_execution(target, execution)?;
        }
        if request.control.operation() != shared::kernel_abi::META_OPERATION_CLOSE
            || request.control.mode() != InvokeMode::Blocking || request.control.inline_count() != 0
            || request.control.attachment_count() != 0 || request.inline_words != [0; 2]
            || request.deadline != AbsoluteDeadline::new(0, 0) || request.descriptor != RawHandle::INVALID
        { return Err(KernelStatus::InvalidDescriptor); }
        let lifecycle = &mut *core::ptr::addr_of_mut!((*target).lifecycle);
        let table = lifecycle.process_handle_table_mut(execution.process())?;
        let namespace = table.resolve(request.target, HandleType::Namespace, Rights::NONE)?.object;
        let arena = &mut *core::ptr::addr_of_mut!((*target).endpoints);
        arena.preflight_namespace_release(namespace, 1)?;
        let mut objects = crate::endpoint::NamespaceObjectRouter::new(arena,
            &mut *core::ptr::addr_of_mut!((*target).objects));
        table.close(request.target, &mut objects)?;
        Ok(TrapResultWords { words: [KernelStatus::Success as u64, 0, 0, 0] })
    }

}
