//! Narrow lifecycle facts for moving an ordinary, fresh StartPermit into the PM
//! Start request. This module does not authorize generic IPC attachment modes and
//! does not create a second owner registry; the existing PermitSlot remains the
//! lifecycle authority while the IPC reservation owns the moved reference.

use super::*;

/// Effect-free proof that one ordinary StartPermit is still in the only state
/// eligible for the first PM transfer: its target is Prepared, the target has no
/// staged initial handles, and neither lifecycle nor HandleTable has pinned the
/// permit to a coordinator.
///
/// The caller/current-machine and endpoint policy must be authenticated by the
/// enclosing production IPC composite. This proof only binds that composite to
/// lifecycle's exact existing permit/process/authority generations.
#[must_use = "ordinary StartPermit Move must commit in the same IPC authority gate"]
pub(crate) struct PreparedOrdinaryStartPermitMove {
    permit: ObjectRef,
    permit_slot: usize,
    process: ObjectRef,
    process_slot: usize,
    lifecycle_epoch: LifecycleEpoch,
    launch: LaunchOperationId,
    authority: ObjectRef,
    authority_generation: AuthorityGeneration,
    revocation_epoch: u32,
    source_table: HandleTableSnapshotId,
    source_handle: RawHandle,
    invocation: ObjectRef,
    destination: ObjectRef,
}

impl PreparedOrdinaryStartPermitMove {
    pub(crate) const fn permit(&self) -> ObjectRef { self.permit }
    pub(crate) const fn permit_slot(&self) -> usize { self.permit_slot }
    pub(crate) const fn process(&self) -> ObjectRef { self.process }
    pub(crate) const fn process_slot(&self) -> usize { self.process_slot }
    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch { self.lifecycle_epoch }
    pub(crate) const fn authority(&self) -> ObjectRef { self.authority }
    pub(crate) const fn launch(&self) -> LaunchOperationId { self.launch }
    pub(crate) const fn authority_generation(&self) -> AuthorityGeneration {
        self.authority_generation
    }
    pub(crate) const fn revocation_epoch(&self) -> u32 { self.revocation_epoch }
    pub(crate) const fn source_table_snapshot(&self) -> HandleTableSnapshotId {
        self.source_table
    }
    pub(crate) const fn source_handle(&self) -> RawHandle { self.source_handle }
    pub(crate) const fn invocation(&self) -> ObjectRef { self.invocation }
    pub(crate) const fn destination(&self) -> ObjectRef { self.destination }
}

/// Typed permission to close the exact ordinary permit observation after lifecycle
/// already reached StartCommit or the ordinary D90 StartFailed terminal path.
/// This token does not advance lifecycle or release a handle by itself.
#[must_use = "terminal StartPermit observation close must use the exact prepared proof"]
pub(crate) struct PreparedOrdinaryStartPermitTerminalRelease {
    permit: ObjectRef,
    process: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
}

impl PreparedOrdinaryStartPermitTerminalRelease {
    pub(crate) const fn permit(&self) -> ObjectRef { self.permit }
    pub(crate) const fn process(&self) -> ObjectRef { self.process }
    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch { self.lifecycle_epoch }
}

/// Prepared, no-staging failure cut for the actual PM-owned ordinary permit. The
/// enclosing PM/IPC composite must authenticate its caller and establish that the
/// request is rejected, unknown-terminal, or abandoned before consuming this plan.
#[must_use = "ordinary StartFailed abort must commit in the same lifecycle gate"]
pub(crate) struct PreparedOrdinaryStartPermitIpcFailure {
    abort: AbortPlan,
    source_handle: RawHandle,
    exit: ExitOperationId,
    status: KernelStatus,
}

/// Exact lifecycle result after the original Prepared permit and target have been
/// advanced to StartFailed/ExitPending. This carries the identity needed by the
/// separate asynchronous D130 unpublished rollback; it does not attest D130 closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryStartFailedIpcFact {
    permit: ObjectRef,
    process: ObjectRef,
    launch: LaunchOperationId,
    authority: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    exit: ExitOperationId,
    termination: TerminationFact,
}

impl OrdinaryStartFailedIpcFact {
    pub(crate) const fn permit(self) -> ObjectRef { self.permit }
    pub(crate) const fn process(self) -> ObjectRef { self.process }
    pub(crate) const fn launch(self) -> LaunchOperationId { self.launch }
    pub(crate) const fn authority(self) -> ObjectRef { self.authority }
    pub(crate) const fn lifecycle_epoch(self) -> LifecycleEpoch { self.lifecycle_epoch }
    pub(crate) const fn exit(self) -> ExitOperationId { self.exit }
    pub(crate) const fn termination(self) -> TerminationFact { self.termination }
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
    /// Lifecycle half of the ordinary PM IPC Move gate. The outer composite must
    /// independently prove that `current_assembler` is the current approved M1
    /// assembler and that `destination` is that machine's approved PM endpoint.
    /// The source raw handle and every lifecycle generation are checked here.
    pub(crate) fn preflight_ordinary_start_permit_ipc_move<const SOURCE: usize>(
        &self,
        source: &HandleTable<SOURCE>,
        source_handle: RawHandle,
        current_assembler: StartFact,
        invocation: ObjectRef,
        destination: ObjectRef,
        permit: ObjectRef,
    ) -> Result<PreparedOrdinaryStartPermitMove, KernelStatus> {
        if invocation.kind != HandleType::Invocation
            || destination.kind != HandleType::Endpoint
            || current_assembler.process.kind != HandleType::Process
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.start_fact(current_assembler.process)? != current_assembler {
            return Err(KernelStatus::StalePermit);
        }
        let capability = source.resolve(source_handle, HandleType::StartPermit, Rights::NONE)?;
        if capability.object != permit {
            return Err(KernelStatus::StalePermit);
        }
        source
            .preflight_pin_start_permit(permit)
            .map_err(|_| KernelStatus::OperationDenied)?;
        if source.start_permit_is_coordinator_pinned(permit)? {
            return Err(KernelStatus::OperationDenied);
        }

        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let (issuer, launch, process, lifecycle_epoch, authority, authority_generation,
            revocation_epoch, boot_observation, coordinator, address_space) =
            match self.permits[permit_slot] {
                PermitSlot::Prepared {
                    issuer, launch, process, lifecycle_epoch, authority,
                    authority_generation, revocation_epoch, boot_observation,
                    coordinator, address_space, ..
                } => (issuer, launch, process, lifecycle_epoch, authority,
                    authority_generation, revocation_epoch, boot_observation,
                    coordinator, address_space),
                PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
                PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
                PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
                PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
            };
        if !matches!(issuer, PermitIssuer::Assembler { .. })
            || boot_observation != BootPermitObservation::Ordinary
            || coordinator.is_some()
        {
            return Err(KernelStatus::OperationDenied);
        }

        let process_slot = self.locate_process(process)?;
        let image = match self.processes[process_slot] {
            ProcessSlot::Prepared {
                generation, lifecycle_epoch: found_epoch, image,
                permit: Some(found_permit),
            } if generation == process.generation && found_epoch == lifecycle_epoch
                && found_permit == permit => image,
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } =>
                return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::StalePermit),
        };
        if image.address_space != address_space
            || matches!(image.context.subject, ExecutionSubject::BootRoot { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        let target_table = self.publication.handles(process_slot);
        if target_table.pending() != 0 || !target_table.is_quiescent() {
            return Err(KernelStatus::OperationDenied);
        }

        let authority_slot = self.locate_launch_authority(authority)?;
        match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation, revocation_epoch: current_revocation, scope,
                system_parent, ..
            } if generation == authority.generation
                && generation as u64 == authority_generation.raw()
                && current_revocation == revocation_epoch
                && scope.issuer == IssuerClass::Assembler => {
                    // System-issued children must still be owned by this exact live
                    // assembler. Direct assembler authorities are authenticated by
                    // the enclosing current-role/authority-source gate.
                    if let Some(parent) = system_parent {
                        let stamp = self.system_launch_issuer_revocation(
                            current_assembler.process, parent.issuer(),
                        )?;
                        if stamp.epoch != u64::from(parent.revocation_epoch()) {
                            return Err(KernelStatus::StalePermit);
                        }
                    }
                }
            _ => return Err(KernelStatus::StalePermit),
        }
        let space_slot = self.locate_address_space(address_space)?;
        if !matches!(self.address_spaces[space_slot],
            AddressSpaceSlot::DraftBound { process: owner, .. } if owner == process)
            || !matches!(self.address_space_mutations[space_slot], AddressSpaceMutationSlot::Idle)
        {
            return Err(KernelStatus::StalePermit);
        }

        Ok(PreparedOrdinaryStartPermitMove {
            permit, permit_slot, process, process_slot, lifecycle_epoch, launch,
            authority, authority_generation, revocation_epoch,
            source_table: source.snapshot_id(), source_handle, invocation, destination,
        })
    }

    /// Prepare the typed last-observation close only after the same ordinary permit
    /// reached a terminal lifecycle state. An Aborted slot carries the original
    /// issuer/epoch so StartFailed can be checked without inferring its ownership
    /// from a Process tombstone that may later be replaced.
    pub(crate) fn preflight_ordinary_start_permit_terminal_release(
        &self,
        permit: ObjectRef,
    ) -> Result<PreparedOrdinaryStartPermitTerminalRelease, KernelStatus> {
        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        match self.permits[permit_slot] {
            PermitSlot::Consumed {
                generation, fact, observation_open: true, target_finalized,
                ..
            }
                if generation == permit.generation
                    && fact.issuer.is_assembler() =>
            {
                let process = fact.process;
                if !target_finalized {
                    let process_slot = self.locate_process(process)?;
                    let exact_live = matches!(self.processes[process_slot],
                        ProcessSlot::Live { fact: live, .. } if live == fact);
                    let exact_exit = match self.processes[process_slot] {
                        ProcessSlot::ExitPending { exit, .. }
                        | ProcessSlot::Reclaiming { exit, .. } => {
                            let term = exit.termination;
                            term.process == fact.process
                                && term.lifecycle_epoch == fact.lifecycle_epoch
                                && term.address_space == Some(fact.address_space)
                                && term.context == Some(fact.context)
                        }
                        _ => false,
                    };
                    if !exact_live && !exact_exit {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                Ok(PreparedOrdinaryStartPermitTerminalRelease {
                    permit, process, lifecycle_epoch: fact.lifecycle_epoch,
                })
            }
            PermitSlot::Aborted {
                generation,
                process,
                issuer,
                lifecycle_epoch,
                observation_open: true,
                target_finalized,
                ..
            } if generation == permit.generation && issuer.is_assembler() => {
                if !target_finalized {
                    let expected_exit = ExitOperationId::new(lifecycle_epoch.raw())
                        .ok_or(KernelStatus::StalePermit)?;
                    let process_slot = self.locate_process(process)?;
                    let termination = match self.processes[process_slot] {
                        ProcessSlot::ExitPending { exit, .. }
                        | ProcessSlot::Reclaiming { exit, .. } => exit.termination,
                        _ => return Err(KernelStatus::OperationDenied),
                    };
                    let exact_context = termination.context.is_some_and(|context| {
                        context.process == process
                            && context.subject.matches_issuer(
                                issuer,
                                context.package_instance,
                            )
                            && !matches!(context.subject, ExecutionSubject::BootRoot { .. })
                    });
                    if termination.process != process
                        || termination.exit != expected_exit
                        || termination.lifecycle_epoch != lifecycle_epoch
                        || termination.cause != TerminationCause::StartFailed
                        || termination.actor != TerminationActor::Kernel
                        || termination.address_space.is_none()
                        || !exact_context
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                Ok(PreparedOrdinaryStartPermitTerminalRelease {
                    permit,
                    process,
                    lifecycle_epoch,
                })
            }
            PermitSlot::Aborted { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::Prepared { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::Consumed { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        }
    }

    /// Prepare the narrow ordinary failure path. This admits only the exact ordinary,
    /// coordinator-free Prepared permit with zero staged handles. PM/current-role and
    /// request-outcome authorization remain the enclosing composite's responsibility.
    pub(crate) fn preflight_ordinary_start_permit_ipc_failure<const SOURCE: usize>(
        &self,
        source: &HandleTable<SOURCE>,
        source_handle: RawHandle,
        current_pm: StartFact,
        permit: ObjectRef,
        status: KernelStatus,
    ) -> Result<PreparedOrdinaryStartPermitIpcFailure, KernelStatus> {
        if status == KernelStatus::Success {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.start_fact(current_pm.process)? != current_pm {
            return Err(KernelStatus::StalePermit);
        }
        let capability = source.resolve(source_handle, HandleType::StartPermit, Rights::NONE)?;
        if capability.object != permit {
            return Err(KernelStatus::StalePermit);
        }
        source
            .preflight_pin_start_permit(permit)
            .map_err(|_| KernelStatus::OperationDenied)?;
        if source.start_permit_is_coordinator_pinned(permit)? {
            return Err(KernelStatus::OperationDenied);
        }
        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let (process, issuer, boot_observation, coordinator) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                process, issuer, boot_observation, coordinator, ..
            } => (process, issuer, boot_observation, coordinator),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
        if !matches!(issuer, PermitIssuer::Assembler { .. })
            || boot_observation != BootPermitObservation::Ordinary
            || coordinator.is_some()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let abort = self.preflight_prepared_abort(source, process)?;
        if abort.permit != permit || abort.staged_count != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let exit = ExitOperationId::new(abort.lifecycle_epoch.raw())
            .ok_or(KernelStatus::StalePermit)?;
        Ok(PreparedOrdinaryStartPermitIpcFailure {
            abort,
            source_handle,
            exit,
            status,
        })
    }

    /// Commit the preflighted original HandleTable rollback, Prepared→StartFailed,
    /// and the real StartFailed TerminationFact. D130/unpublished rollback remains
    /// asynchronous and must consume the returned exact identity before final close.
    pub(crate) fn commit_ordinary_start_permit_ipc_failure<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        prepared: PreparedOrdinaryStartPermitIpcFailure,
        objects: &mut O,
    ) -> OrdinaryStartFailedIpcFact {
        let abort = prepared.abort;
        let permit = abort.permit;
        let capability = source
            .resolve(prepared.source_handle, HandleType::StartPermit, Rights::NONE)
            .expect("ordinary PM failure preflight fixed the owned permit observation");
        assert_eq!(capability.object, permit);
        assert_eq!(abort.staged_count, 0);
        self.commit_prepared_abort(source, abort, objects);
        let termination = self
            .declare_exit_core(
                abort.process,
                prepared.exit,
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                prepared.status as u64,
            )
            .expect("ordinary PM failure preflight fixed the StartFailed transition");
        assert_eq!(termination.process, abort.process);
        assert_eq!(termination.lifecycle_epoch, abort.lifecycle_epoch);
        assert_eq!(termination.cause, TerminationCause::StartFailed);
        OrdinaryStartFailedIpcFact {
            permit,
            process: abort.process,
            launch: abort.launch,
            authority: abort.authority,
            lifecycle_epoch: abort.lifecycle_epoch,
            exit: prepared.exit,
            termination,
        }
    }
}

impl PermitIssuer {
    const fn is_assembler(self) -> bool {
        matches!(self, Self::Assembler { .. })
    }
}
