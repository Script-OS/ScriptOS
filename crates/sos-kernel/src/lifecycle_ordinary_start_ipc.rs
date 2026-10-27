//! Narrow lifecycle facts for moving an ordinary, fresh StartPermit into the PM
//! Start request. This module does not authorize generic IPC attachment modes and
//! does not create a second owner registry; the existing PermitSlot remains the
//! lifecycle authority while the IPC reservation owns the moved reference.

use super::*;

/// The complete fresh or staged ordinary Prepared subset of this exact publication table. The original Wait
/// tokens retain permit/source/sequence bindings; no target, handle or debit is owned here.
/// Boot's same-gate composite authenticates the retained MC leases before using this proof.
#[must_use = "PM Prepared children must terminate with their joint PM barrier"]
pub(crate) struct PreparedOrdinaryPmPreparedChildren {
    owner: ObjectRef,
    source: HandleTableSnapshotId,
    terminals: [Option<PreparedOrdinaryStartPermitWaitTerminal>; MAX_HANDLES_PER_PROCESS],
    count: usize,
}

impl PreparedOrdinaryPmPreparedChildren {
    pub(crate) const fn len(&self) -> usize {
        self.count
    }

    pub(crate) const fn owner(&self) -> ObjectRef {
        self.owner
    }

    pub(crate) fn permits(&self) -> impl Iterator<Item = ObjectRef> + '_ {
        self.terminals[..self.count].iter().flatten().map(|token| token.permit())
    }

    pub(crate) fn events(&self) -> impl Iterator<Item = crate::wait::WaitEvent> + '_ {
        self.terminals[..self.count].iter().flatten().map(|token| token.event())
    }

    pub(super) fn contains(&self, permit: ObjectRef) -> bool {
        self.permits().any(|found| found == permit)
    }
}

/// Effect-free proof that one ordinary StartPermit is still in the only state
/// eligible for the first PM transfer: its target is Prepared, the target has no
/// staged initial handles, and neither lifecycle nor HandleTable has pinned the
/// permit to a coordinator.
///
/// The caller/current-machine and endpoint policy must be authenticated by the
/// enclosing production IPC composite. This proof only binds that composite to
/// lifecycle's exact existing permit/process/authority generations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryNamespaceMove {
    source_handle: RawHandle,
    object: ObjectRef,
    grant: GrantCeiling,
    plan: shared::namespace::CoreInitialPlan,
}
impl OrdinaryNamespaceMove {
    pub(crate) const fn source_handle(self) -> RawHandle { self.source_handle }
    pub(crate) const fn object(self) -> ObjectRef { self.object }
    pub(crate) const fn grant(self) -> GrantCeiling { self.grant }
    pub(crate) const fn plan(self) -> shared::namespace::CoreInitialPlan { self.plan }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryInitialMove {
    pub(crate) source_handle: RawHandle,
    pub(crate) object: ObjectRef,
    pub(crate) grant: GrantCeiling,
}

#[must_use = "ordinary StartPermit Move must commit in the same IPC authority gate"]
pub(crate) struct PreparedOrdinaryStartPermitMove {
    permit: ObjectRef,
    permit_slot: usize,
    process: ObjectRef,
    process_slot: usize,
    address_space: AddressSpaceId,
    lifecycle_epoch: LifecycleEpoch,
    launch: LaunchOperationId,
    authority: ObjectRef,
    authority_generation: AuthorityGeneration,
    revocation_epoch: u32,
    source_table: HandleTableSnapshotId,
    source_handle: RawHandle,
    assembler: ObjectRef,
    destination: ObjectRef,
    namespace: Option<OrdinaryNamespaceMove>,
    initial_moves: [Option<OrdinaryInitialMove>; shared::namespace::MAX_INITIAL_EXTRAS],
}

impl PreparedOrdinaryStartPermitMove {
    pub(crate) fn initial_moves(&self) -> impl Iterator<Item = OrdinaryInitialMove> + '_ { self.initial_moves.iter().flatten().copied() }
    pub(crate) const fn namespace_move(&self) -> Option<OrdinaryNamespaceMove> { self.namespace }
    pub(crate) const fn permit(&self) -> ObjectRef {
        self.permit
    }
    pub(crate) const fn permit_slot(&self) -> usize {
        self.permit_slot
    }
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }
    pub(crate) const fn process_slot(&self) -> usize {
        self.process_slot
    }
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }
    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }
    pub(crate) const fn authority(&self) -> ObjectRef {
        self.authority
    }
    pub(crate) const fn launch(&self) -> LaunchOperationId {
        self.launch
    }
    pub(crate) const fn authority_generation(&self) -> AuthorityGeneration {
        self.authority_generation
    }
    pub(crate) const fn revocation_epoch(&self) -> u32 {
        self.revocation_epoch
    }
    pub(crate) const fn source_table_snapshot(&self) -> HandleTableSnapshotId {
        self.source_table
    }
    pub(crate) const fn source_handle(&self) -> RawHandle {
        self.source_handle
    }
    pub(crate) const fn assembler(&self) -> ObjectRef {
        self.assembler
    }
    pub(crate) const fn destination(&self) -> ObjectRef {
        self.destination
    }
}

/// Typed permission to close the exact ordinary permit observation after lifecycle
/// already reached StartCommit or the ordinary D90 StartFailed terminal path.
/// This token does not advance lifecycle or release a handle by itself.
#[must_use = "terminal StartPermit observation close must use the exact prepared proof"]
#[derive(PartialEq, Eq)]
pub(crate) struct PreparedOrdinaryStartPermitTerminalRelease {
    permit: ObjectRef,
    process: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
}

impl PreparedOrdinaryStartPermitTerminalRelease {
    pub(crate) const fn permit(&self) -> ObjectRef {
        self.permit
    }
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }
    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }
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

/// Prepared terminal cleanup for a request Move that was published to an Invocation but was
/// never Receive-delivered. The original IPC reservation is the only custody record.
#[must_use = "reserved ordinary StartPermit cleanup must commit with its Invocation terminal"]
pub(crate) struct PreparedOrdinaryStartPermitReservedFailure {
    target: PreparedReservedFailureTarget,
    provider: ObjectRef,
    request_custody: crate::capability::OrdinaryStartPermitRequestCustody,
    request_release: crate::capability::PreparedRequestAttachmentRelease,
    exit: ExitOperationId,
    status: KernelStatus,
}

impl PreparedOrdinaryStartPermitReservedFailure {
    pub(crate) const fn process(&self) -> ObjectRef {
        match self.target {
            PreparedReservedFailureTarget::Fresh(ref abort) => abort.process,
            PreparedReservedFailureTarget::Existing { process, .. } => process,
        }
    }
}

#[derive(PartialEq, Eq)]
enum PreparedReservedFailureTarget {
    Fresh(AbortPlan),
    Existing {
        permit: ObjectRef,
        process: ObjectRef,
        launch: LaunchOperationId,
        authority: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        termination: Option<TerminationFact>,
        target_finalized: bool,
    },
}

/// Exact publication-owned ordinary observation close. The outer production composite
/// authenticates the retained ordinary lease and request/PM-death cause before preparing
/// this token. It does not admit generic ObjectAccess release or BootServiceSet permits.
#[must_use = "owned ordinary permit Close must commit in the same lifecycle authority gate"]
pub(crate) struct PreparedOrdinaryStartPermitOwnedClose {
    owner: ObjectRef,
    raw: RawHandle,
    permit: ObjectRef,
    table_snapshot: HandleTableSnapshotId,
    target: PreparedOrdinaryStartPermitOwnedCloseTarget,
    status: KernelStatus,
}

#[derive(PartialEq, Eq)]
enum PreparedOrdinaryStartPermitOwnedCloseTarget {
    Terminal(PreparedOrdinaryStartPermitTerminalRelease),
    Failure {
        target: PreparedReservedFailureTarget,
        exit: ExitOperationId,
    },
}

impl PreparedOrdinaryStartPermitOwnedClose {
    pub(crate) const fn permit(&self) -> ObjectRef {
        self.permit
    }

    pub(crate) const fn owner(&self) -> ObjectRef {
        self.owner
    }
}

/// Exact ordinary StartCommit effect classification. `FailurePending` means only that this
/// very attempt terminally aborted the original Prepared permit; it is not the PM wire
/// TargetFailed result until the outer ordinary D130 composite closes the retained owner.
pub(crate) enum OrdinaryStartCommitAttempt {
    Commit(CommitPlan),
    FailurePending(OrdinaryStartCommitFailurePending),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryStartCommitFailurePending {
    permit: ObjectRef,
    process: ObjectRef,
    launch: LaunchOperationId,
    authority: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    exit: ExitOperationId,
    status: KernelStatus,
}

impl OrdinaryStartCommitFailurePending {
    pub(crate) const fn permit(self) -> ObjectRef {
        self.permit
    }
    pub(crate) const fn process(self) -> ObjectRef {
        self.process
    }
    pub(crate) const fn launch(self) -> LaunchOperationId {
        self.launch
    }
    pub(crate) const fn authority(self) -> ObjectRef {
        self.authority
    }
    pub(crate) const fn lifecycle_epoch(self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }
    pub(crate) const fn exit(self) -> ExitOperationId {
        self.exit
    }
    pub(crate) const fn status(self) -> KernelStatus {
        self.status
    }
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

/// Receipt for the exact no-Receive ordinary StartPermit failure cleanup. `failure` is present
/// only when this composite created or recovered a real StartFailed TerminationFact; an already
/// finalized Aborted target can have no retained term to return.
#[must_use = "reserved ordinary permit cleanup receipt must be consumed by the same IPC terminal"]
pub(crate) struct OrdinaryStartPermitRequestTerminal {
    failure: Option<OrdinaryStartFailedIpcFact>,
    invocation: ObjectRef,
    status: KernelStatus,
    provider_snapshot_after: HandleTableSnapshotId,
}

impl OrdinaryStartPermitRequestTerminal {
    pub(crate) const fn failure(&self) -> Option<OrdinaryStartFailedIpcFact> {
        self.failure
    }
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }
    pub(crate) const fn status(&self) -> KernelStatus {
        self.status
    }
    pub(crate) const fn provider_snapshot_after(&self) -> HandleTableSnapshotId {
        self.provider_snapshot_after
    }
}

impl OrdinaryStartFailedIpcFact {
    pub(crate) const fn permit(self) -> ObjectRef {
        self.permit
    }
    pub(crate) const fn process(self) -> ObjectRef {
        self.process
    }
    pub(crate) const fn launch(self) -> LaunchOperationId {
        self.launch
    }
    pub(crate) const fn authority(self) -> ObjectRef {
        self.authority
    }
    pub(crate) const fn lifecycle_epoch(self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }
    pub(crate) const fn exit(self) -> ExitOperationId {
        self.exit
    }
    pub(crate) const fn termination(self) -> TerminationFact {
        self.termination
    }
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
    /// Fill the caller's operation storage without a second stack-sized plan array.
    ///
    /// # Safety
    /// `output` must be writable, aligned and disjoint from these authorities. Only a
    /// successful return initializes the proof for use by the same mutation gate.
    pub(crate) unsafe fn preflight_ordinary_pm_prepared_children_into<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        owner: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
        output: *mut PreparedOrdinaryPmPreparedChildren,
    ) -> Result<(), KernelStatus> {
        let source = self.publication.handles(self.locate_process(owner)?);
        let mut owned = [None; H];
        let owned_count = source.snapshot_owned_start_permits(&mut owned)?;
        source.preflight_unpublished_staging_covered_by(&owned[..owned_count])?;
        core::ptr::addr_of_mut!((*output).owner).write(owner);
        core::ptr::addr_of_mut!((*output).source).write(source.snapshot_id());
        core::ptr::addr_of_mut!((*output).count).write(0);
        let terminals = core::ptr::addr_of_mut!((*output).terminals)
            .cast::<Option<PreparedOrdinaryStartPermitWaitTerminal>>();
        for index in 0..MAX_HANDLES_PER_PROCESS {
            terminals.add(index).write(None);
        }
        let mut count = 0;
        for permit in owned[..owned_count].iter().flatten().copied() {
            let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
            if !matches!(self.permits[slot], PermitSlot::Prepared {
                issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary, ..
            }) {
                continue;
            }
            self.preflight_ordinary_pm_prepared_child(owner, permit)?;
            if count == MAX_HANDLES_PER_PROCESS {
                return Err(KernelStatus::ResourceExhausted);
            }
            terminals.add(count).write(Some(
                self.preflight_ordinary_start_permit_wait_terminal(permit, waits)?,
            ));
            count += 1;
        }
        core::ptr::addr_of_mut!((*output).count).write(count);
        Ok(())
    }

    fn preflight_ordinary_pm_prepared_child(
        &self,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<(AbortPlan, ExitOperationId), KernelStatus> {
        self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
        let (PreparedReservedFailureTarget::Fresh(abort), exit) =
            self.preflight_ordinary_start_permit_failure_target_with_source(permit, Some(owner))?
        else {
            return Err(KernelStatus::StalePermit);
        };
        let thread_slot = self.locate_thread(abort.image.thread)?;
        if owner == abort.process || !matches!(self.threads[thread_slot],
            ThreadSlot::Created { generation, process, .. }
                if generation == abort.image.thread.generation && process == abort.process)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((abort, exit))
    }

    /// Recheck complete selection and the original permit-to-WaitSource binding before
    /// provider Closing, ordinary abort or any Boot child cleanup can have effects.
    pub(crate) fn revalidate_ordinary_pm_prepared_children<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        prepared: &PreparedOrdinaryPmPreparedChildren,
        owner: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        let source = self.publication.handles(self.locate_process(owner)?);
        if owner != prepared.owner || source.snapshot_id() != prepared.source {
            return Err(KernelStatus::StalePermit);
        }
        let mut owned = [None; H];
        let owned_count = source.snapshot_owned_start_permits(&mut owned)?;
        source.preflight_unpublished_staging_covered_by(&owned[..owned_count])?;
        let mut count = 0;
        for permit in owned[..owned_count].iter().flatten().copied() {
            let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
            if !matches!(self.permits[slot], PermitSlot::Prepared {
                issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary, ..
            }) {
                continue;
            }
            let token = prepared.terminals.get(count).and_then(Option::as_ref)
                .filter(|token| token.permit() == permit)
                .ok_or(KernelStatus::StalePermit)?;
            self.preflight_ordinary_pm_prepared_child(owner, permit)?;
            self.revalidate_ordinary_start_permit_wait_terminal(token, waits)?;
            count += 1;
        }
        if count != prepared.count {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// The whole transaction already checked each target pair, MC lease and Wait binding.
    /// Targets are disjoint; earlier rollback changes only its own operation's source escrow
    /// and control pin. A nested fresh control may become Occupied, preserving its original
    /// generation/capability and zero-stage plan. Staged controls remain Occupied and pinned
    /// until their own rollback. Parent draft custody prevents issuer recycling here. Thus
    /// reconstruction needs no new authorization or fallible source discovery after Closing.
    /// Delegate release uses the actual same-gate object authority, never a no-op adapter.
    pub(crate) fn commit_ordinary_pm_prepared_children<O: ObjectAccess>(
        &mut self,
        prepared: &PreparedOrdinaryPmPreparedChildren,
        objects: &mut O,
    ) {
        let source_slot = prepared.owner.slot as usize;
        for permit in prepared.permits() {
            let (abort, exit) = self.preflight_ordinary_pm_prepared_child(prepared.owner, permit)
                .expect("the same gate retains every disjoint target and original source pair");
            self.commit_ordinary_start_permit_failure_target_with_abort(
                PreparedReservedFailureTarget::Fresh(abort), exit, KernelStatus::ProviderDead,
                |life, abort| life.commit_owned_prepared_abort(source_slot, abort, objects),
            );
        }
    }

    pub(crate) fn ordinary_namespace_birth(
        &self, permit: ObjectRef,
    ) -> Result<Option<OrdinaryNamespaceBirth>, KernelStatus> {
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        match self.permits[slot] {
            PermitSlot::Prepared { namespace_birth, .. } => Ok(namespace_birth),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Original checked plan for an exact live ordinary SYSTEM start. This is a weak
    /// provenance receipt, never another capability or permission to rebuild its slots.
    pub(crate) fn ordinary_live_namespace_birth(
        &self, process: ObjectRef, epoch: LifecycleEpoch,
    ) -> Result<Option<(OrdinaryNamespaceBirth, Option<SystemLaunchParent>)>, KernelStatus> {
        let live = self.start_fact(process)?;
        if live.lifecycle_epoch != epoch { return Err(KernelStatus::StalePermit); }
        Ok(self.permits.iter().find_map(|slot| match slot {
            PermitSlot::Consumed { fact, namespace_birth: Some(birth),
                system_parent, .. } if *fact == live => Some((*birth, *system_parent)),
            _ => None,
        }))
    }

    /// Find the unique Live checked SYSTEM ordinary provider for a machine-approved peer export.
    /// The signed source/instance and the retained initial plan select a candidate; they never
    /// supply the provider Endpoint or capability. Callers must resolve the live table slot and
    /// revalidate its actual published route before use.
    pub(crate) fn ordinary_peer_provider_start(
        &self,
        source: [u8; 32],
        instance: u16,
        entry_contract: shared::startup_abi::EntryContractId,
        provider_slot: u32,
    ) -> Result<Option<StartFact>, KernelStatus> {
        let mut found = None;
        for slot in &self.permits {
            let PermitSlot::Consumed { fact, namespace_birth: Some(birth), .. } = slot else {
                continue;
            };
            if birth.checked_target != Some((source, instance))
                || birth.plan.entry_contract_id() != entry_contract
                || !(0..birth.plan.extra_count()).any(|index| {
                    birth.plan.extra(index).is_some_and(|extra| {
                        extra.slot == provider_slot
                            && extra.kind == HandleType::Endpoint
                            && extra.rights & shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE != 0
                    })
                })
            {
                continue;
            }
            let Ok(live) = self.start_fact(fact.process) else { continue; };
            if live != *fact || !matches!(live.context.subject, ExecutionSubject::System { .. })
                || !matches!(live.issuer, PermitIssuer::Assembler { .. })
            {
                continue;
            }
            if found.replace(live).is_some() {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(found)
    }

    /// Extend the original fresh-permit fact with its exact source-owned Namespace
    /// and complete plan before the batch Move. No second capability is minted here.
    pub(crate) fn complete_ordinary_pm_namespace_move<O: ObjectAccess, const SOURCE_HANDLES: usize>(
        &self, source: &HandleTable<SOURCE_HANDLES>, mut proof: PreparedOrdinaryStartPermitMove,
        raw: RawHandle, requested: GrantBounds, plan: shared::namespace::CoreInitialPlan,
        extras: &[crate::capability::TransferRequest], objects: &O, now: Deadline,
    ) -> Result<PreparedOrdinaryStartPermitMove, KernelStatus> {
        let birth = self.ordinary_namespace_birth(proof.permit)?.ok_or(KernelStatus::OperationDenied)?;
        if proof.namespace.is_some() || source.snapshot_id() != proof.source_table
            || birth.source_owner != proof.assembler || birth.source_handle != raw || birth.plan != plan
            || birth.grant.bounds != requested
        { return Err(KernelStatus::StalePermit); }
        let required = Rights::from_bits(plan.namespace_rights());
        let capability = *source.resolve(raw, HandleType::Namespace, required)?;
        if capability.is_borrowed() || capability.object != birth.namespace || capability.grant != birth.grant {
            return Err(KernelStatus::OperationDenied);
        }
        let end = plan.deadline();
        if now.clock_epoch != end.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if now.ticks >= end.ticks { return Err(KernelStatus::DeadlineExceeded); }
        capability.grant.permits(required,
            Deadline::new(end.ticks, end.clock_epoch), 1, objects.current_revocation(capability.object)?)
            .map_err(crate::capability::map_grant_use_error)?;
        if extras.len() != plan.moved_extra_count() { return Err(KernelStatus::InvalidDescriptor); }
        for (index, request) in extras.iter().enumerate() {
            let spec = plan.moved_extra(index).ok_or(KernelStatus::InvalidDescriptor)?;
            let expected = GrantBounds::new(Rights::from_bits(spec.rights),
                Deadline::new(end.ticks, end.clock_epoch), spec.operation_budget, 0);
            if request.mode != shared::kernel_abi::TransferMode::Move || request.requested != expected {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let cap = *source.resolve(request.source, spec.kind, Rights::from_bits(spec.rights))?;
            if cap.is_borrowed() || cap.is_coordinator_pinned() { return Err(KernelStatus::OperationDenied); }
            let grant = cap.grant.restrict(expected).map_err(|_| KernelStatus::OperationDenied)?;
            cap.grant.permits(Rights::from_bits(spec.rights), now, spec.operation_budget,
                objects.current_revocation(cap.object)?).map_err(crate::capability::map_grant_use_error)?;
            proof.initial_moves[index] = Some(OrdinaryInitialMove {
                source_handle: request.source, object: cap.object, grant });
        }
        proof.namespace = Some(OrdinaryNamespaceMove { source_handle: raw,
            object: capability.object, grant: capability.grant, plan });
        Ok(proof)
    }

    /// This is only the lifecycle half. The production gate proves the actual canonical
    /// Assembler, its published Namespace provider and source/core-profile correspondence.
    /// The producer retains the exact fresh permit/LA/AS gate; no Live identity is invented.
    pub(crate) fn ordinary_prepared_publication_context(
        &self, proof: &PreparedOrdinaryStartPermitMove, assembler: StartFact,
    ) -> Result<OrdinaryPreparedPublication, KernelStatus> {
        self.revalidate_ordinary_start_permit_ipc_move(proof, assembler)?;
        let PermitSlot::Prepared { process, context, issuer, .. } = self.permits[proof.permit_slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if process != proof.process || !matches!(context.subject, ExecutionSubject::System { .. } | ExecutionSubject::User(_))
            || !context.subject.matches_issuer(issuer, context.package_instance)
            || !matches!(issuer, PermitIssuer::Assembler { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(OrdinaryPreparedPublication { permit: proof.permit, issuer,
            context: BoundExecutionContext { process, subject: context.subject,
                workspace: context.workspace, package_instance: context.package_instance } })
    }

    pub(crate) fn preflight_ordinary_namespace_binding(
        &self,
        proof: &PreparedOrdinaryStartPermitMove,
        assembler: StartFact,
        plan: shared::namespace::CoreInitialPlan,
        selector: u64,
        now: Deadline,
    ) -> Result<crate::endpoint::NamespaceBinding, KernelStatus> {
        self.revalidate_ordinary_start_permit_ipc_move(proof, assembler)?;
        if proof.assembler != assembler.process || self.start_fact(assembler.process)? != assembler
            || selector != proof.launch.raw() || plan.process_self_slot() as usize >= MAX_HANDLES_PER_PROCESS
            || plan.namespace_slot() as usize >= MAX_HANDLES_PER_PROCESS
        { return Err(KernelStatus::OperationDenied); }
        let ExecutionSubject::BootRoot { generation, .. } = assembler.context.subject else {
            return Err(KernelStatus::OperationDenied);
        };
        let PermitSlot::Prepared { context, authority, issuer: PermitIssuer::Assembler { assembly }, .. } = self.permits[proof.permit_slot] else {
            return Err(KernelStatus::StalePermit);
        };
        let package_instance = context.package_instance;
        let authority_slot = self.locate_launch_authority(authority)?;
        let LaunchAuthoritySlot::Occupied { scope, system_parent, .. } = self.authorities[authority_slot] else {
            return Err(KernelStatus::OperationDenied);
        };
        let end = plan.deadline();
        if context.workspace != assembler.context.workspace || scope.subject != context.subject
            || end.clock_epoch != now.clock_epoch || end.clock_epoch != scope.deadline.clock_epoch
            || end.ticks <= now.ticks || end.ticks > scope.deadline.ticks || scope.resource_budget < plan.initial_handle_count() as u32
        { return Err(KernelStatus::OperationDenied); }
        match (context.subject, system_parent) {
            (ExecutionSubject::System { .. }, Some(parent)) => {
                if self.system_launch_issuer_revocation(assembler.process, parent.issuer())?.epoch
                    != u64::from(parent.revocation_epoch()) { return Err(KernelStatus::StalePermit); }
            }
            (ExecutionSubject::User(_), None) => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        Ok(crate::endpoint::NamespaceBinding {
            owner: assembler.process, boot_generation: generation, target: proof.process,
            assembly_revision: assembly.raw(), package_instance: package_instance.raw(), owner_selector: selector,
        })
    }

    pub(crate) fn commit_ordinary_namespace_birth(
        &mut self, proof: &PreparedOrdinaryStartPermitMove, birth: OrdinaryNamespaceBirth,
    ) {
        let assembler = self.start_fact(proof.assembler)
            .expect("namespace birth keeps the actual Assembler live in the original gate");
        self.revalidate_ordinary_start_permit_ipc_move(proof, assembler)
            .expect("namespace birth stays in the original fresh-permit gate");
        assert_eq!(birth.source_owner, proof.assembler);
        assert_eq!(birth.namespace.kind, HandleType::Namespace);
        let PermitSlot::Prepared { namespace_birth, .. } = &mut self.permits[proof.permit_slot] else {
            unreachable!();
        };
        assert!(namespace_birth.is_none(), "one original permit has exactly one birth");
        *namespace_birth = Some(birth);
    }

    pub(crate) fn validate_ordinary_staged_provider(&self, prepared: OrdinaryPreparedPublication,
        target_slot: u32, endpoint: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_permit(prepared.permit()).map_err(map_permit_locate_error)?;
        let PermitSlot::Prepared { process, context, issuer, .. } = self.permits[slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if process != prepared.context().process || issuer != prepared.issuer()
            || context.subject != prepared.context().subject { return Err(KernelStatus::StalePermit); }
        let mut found = false;
        crate::capability::for_each_staged_grant(self.publication.handles(self.locate_process(process)?),
            prepared.permit(), |view| {
                if view.target_slot == target_slot {
                    if view.capability.object != endpoint || view.mode != Some(shared::kernel_abi::TransferMode::Move)
                        || !view.capability.grant.bounds.rights.contains(crate::endpoint::ENDPOINT_RECEIVE) {
                        return Err(KernelStatus::StalePermit);
                    }
                    found = true;
                }
                Ok(())
            })?;
        if found { Ok(()) } else { Err(KernelStatus::StalePermit) }
    }

    /// Validate only original target staging/custody. After the PM tuple Move the
    /// old Assembler source raw is spent and is deliberately not consulted here.
    pub(crate) fn validate_ordinary_namespace_initial_pair(
        &self, permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let Some(birth) = self.ordinary_namespace_birth(permit)? else { return Ok(()); };
        let PermitSlot::Prepared { process, .. } = self.permits[self.locate_permit(permit).map_err(map_permit_locate_error)?] else {
            return Err(KernelStatus::StalePermit);
        };
        let end = birth.plan.deadline();
        let deadline = Deadline::new(end.ticks, end.clock_epoch);
        let mut seen = 0u16;
        let count = crate::capability::for_each_staged_grant(
            self.publication.handles(self.locate_process(process)?), permit, |view| {
                let expected = if view.target_slot == birth.plan.process_self_slot() && view.mode.is_none()
                    && view.capability.object == process {
                    seen |= 1;
                    GrantBounds::new(Rights::from_bits(birth.plan.process_self_rights()), deadline, 1, 0)
                } else if view.target_slot == birth.plan.namespace_slot()
                    && view.mode == Some(shared::kernel_abi::TransferMode::Move)
                    && view.capability.object == birth.namespace {
                    seen |= 2;
                    birth.grant.bounds
                } else if let Some((index, spec)) = (0..birth.plan.extra_count())
                    .filter_map(|index| birth.plan.extra(index).map(|spec| (index, spec)))
                    .find(|(_, spec)| spec.slot == view.target_slot) {
                    let expected_mode = if spec.kind == HandleType::Clock { None }
                        else { Some(shared::kernel_abi::TransferMode::Move) };
                    if view.mode != expected_mode || view.capability.object.kind != spec.kind {
                        return Err(KernelStatus::OperationDenied);
                    }
                    seen |= 1 << (index + 2);
                    GrantBounds::new(Rights::from_bits(spec.rights), deadline, spec.operation_budget, 0)
                } else { return Err(KernelStatus::OperationDenied); };
                if view.capability.grant.bounds != expected { return Err(KernelStatus::OperationDenied); }
                Ok(())
            })?;
        if count != birth.plan.initial_handle_count()
            || seen != ((1u16 << birth.plan.initial_handle_count()) - 1)
        { return Err(KernelStatus::OperationDenied); }
        Ok(())
    }

    /// Lifecycle half of the ordinary PM IPC Move gate. The outer composite must
    /// independently prove that `current_assembler` is the current approved M1
    /// assembler and that `destination` is that machine's approved PM endpoint.
    /// The source raw handle and every lifecycle generation are checked here.
    pub(crate) fn preflight_ordinary_start_permit_ipc_move<const SOURCE: usize>(
        &self,
        source: &HandleTable<SOURCE>,
        source_handle: RawHandle,
        current_assembler: StartFact,
        destination: ObjectRef,
        permit: ObjectRef,
    ) -> Result<PreparedOrdinaryStartPermitMove, KernelStatus> {
        if destination.kind != HandleType::Endpoint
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

        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (
            issuer,
            launch,
            process,
            lifecycle_epoch,
            authority,
            authority_generation,
            revocation_epoch,
            boot_observation,
            coordinator,
            address_space,
        ) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer,
                launch,
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                boot_observation,
                coordinator,
                address_space,
                ..
            } => (
                issuer,
                launch,
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                boot_observation,
                coordinator,
                address_space,
            ),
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
                generation,
                lifecycle_epoch: found_epoch,
                image,
                permit: Some(found_permit),
            } if generation == process.generation
                && found_epoch == lifecycle_epoch
                && found_permit == permit =>
            {
                image
            }
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting);
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if image.address_space != address_space
            || !image
                .context
                .subject
                .matches_issuer(issuer, image.context.package_instance)
            || matches!(image.context.subject, ExecutionSubject::BootRoot { .. })
        {
            return Err(KernelStatus::OperationDenied);
        }
        let target_table = self.publication.handles(process_slot);
        if target_table.pending() != 0 || !target_table.is_quiescent() {
            return Err(KernelStatus::OperationDenied);
        }

        let authority_slot = self.locate_launch_authority(authority)?;
        match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: current_revocation,
                scope,
                system_parent,
                ..
            } if generation == authority.generation
                && generation as u64 == authority_generation.raw()
                && current_revocation == revocation_epoch
                && scope.issuer == IssuerClass::Assembler =>
            {
                // System-issued children must still be owned by this exact live
                // assembler. Direct assembler authorities are authenticated by
                // the enclosing current-role/authority-source gate.
                if let Some(parent) = system_parent {
                    let stamp = self.system_launch_issuer_revocation(
                        current_assembler.process,
                        parent.issuer(),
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
            || !matches!(
                self.address_space_mutations[space_slot],
                AddressSpaceMutationSlot::Idle
            )
        {
            return Err(KernelStatus::StalePermit);
        }

        Ok(PreparedOrdinaryStartPermitMove {
            permit,
            permit_slot,
            process,
            process_slot,
            address_space,
            lifecycle_epoch,
            launch,
            authority,
            authority_generation,
            revocation_epoch,
            source_table: source.snapshot_id(),
            source_handle,
            assembler: current_assembler.process,
            destination,
            namespace: None,
            initial_moves: [None; shared::namespace::MAX_INITIAL_EXTRAS],
        })
    }

    /// Revalidate the lifecycle half immediately before publishing the exact Invocation
    /// request reservation. The source Move is already Escrowed at this point, so its raw
    /// source snapshot/object identity is checked by capability's typed reservation proof.
    pub(crate) fn revalidate_ordinary_start_permit_ipc_move(
        &self,
        proof: &PreparedOrdinaryStartPermitMove,
        current_assembler: StartFact,
    ) -> Result<(), KernelStatus> {
        if proof.assembler != current_assembler.process
            || current_assembler.process.kind != HandleType::Process
        {
            return Err(KernelStatus::OperationDenied);
        }
        if self.start_fact(current_assembler.process)? != current_assembler {
            return Err(KernelStatus::StalePermit);
        }
        let permit_slot = self
            .locate_permit(proof.permit)
            .map_err(map_permit_locate_error)?;
        if permit_slot != proof.permit_slot {
            return Err(KernelStatus::StalePermit);
        }
        let (
            issuer,
            process,
            launch,
            lifecycle_epoch,
            authority,
            authority_generation,
            revocation_epoch,
            boot_observation,
            coordinator,
            address_space,
        ) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer,
                process,
                launch,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                boot_observation,
                coordinator,
                address_space,
                ..
            } => (
                issuer,
                process,
                launch,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                boot_observation,
                coordinator,
                address_space,
            ),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
        if !matches!(issuer, PermitIssuer::Assembler { .. })
            || process != proof.process
            || launch != proof.launch
            || lifecycle_epoch != proof.lifecycle_epoch
            || authority != proof.authority
            || authority_generation != proof.authority_generation
            || revocation_epoch != proof.revocation_epoch
            || boot_observation != BootPermitObservation::Ordinary
            || coordinator.is_some()
            || address_space != proof.address_space
        {
            return Err(KernelStatus::StalePermit);
        }

        if let Some(namespace) = proof.namespace {
            let birth = self.ordinary_namespace_birth(proof.permit)?.ok_or(KernelStatus::StalePermit)?;
            if birth.source_owner != proof.assembler || birth.source_handle != namespace.source_handle
                || birth.namespace != namespace.object || birth.grant != namespace.grant || birth.plan != namespace.plan
            { return Err(KernelStatus::StalePermit); }
        }
        let process_slot = self.locate_process(process)?;
        if process_slot != proof.process_slot {
            return Err(KernelStatus::StalePermit);
        }
        let image = match self.processes[process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch: found_epoch,
                image,
                permit: Some(found_permit),
            } if generation == process.generation
                && found_epoch == lifecycle_epoch
                && found_permit == proof.permit =>
            {
                image
            }
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting);
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if image.address_space != proof.address_space
            || !image
                .context
                .subject
                .matches_issuer(issuer, image.context.package_instance)
            || matches!(image.context.subject, ExecutionSubject::BootRoot { .. })
            || self.publication.handles(process_slot).pending() != 0
            || !self.publication.handles(process_slot).is_quiescent()
        {
            return Err(KernelStatus::OperationDenied);
        }

        let authority_slot = self.locate_launch_authority(authority)?;
        let system_parent = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: current_revocation,
                scope,
                system_parent,
                ..
            } if generation == authority.generation
                && generation as u64 == authority_generation.raw()
                && current_revocation == revocation_epoch
                && scope.issuer == IssuerClass::Assembler =>
            {
                system_parent
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if let Some(parent) = system_parent {
            let stamp =
                self.system_launch_issuer_revocation(current_assembler.process, parent.issuer())?;
            if stamp.epoch != u64::from(parent.revocation_epoch()) {
                return Err(KernelStatus::StalePermit);
            }
        }
        let space_slot = self.locate_address_space(address_space)?;
        if !matches!(self.address_spaces[space_slot],
            AddressSpaceSlot::DraftBound { process: owner, .. } if owner == process)
            || !matches!(
                self.address_space_mutations[space_slot],
                AddressSpaceMutationSlot::Idle
            )
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Run an already outer-validated ordinary StartCommit attempt and classify only a
    /// Prepared→Aborted transition caused by this call. Pre-effect errors remain errors;
    /// an older Aborted permit can never be mistaken for this attempt's TargetFailed.
    /// `FailurePending` still requires the enclosing D130 owner/reclaim composite before the
    /// PM may receive its terminal TargetFailed reply.
    pub(crate) fn preflight_ordinary_start_commit_attempt<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        permit: ObjectRef,
        objects: &mut O,
        now: Deadline,
    ) -> Result<OrdinaryStartCommitAttempt, KernelStatus> {
        #[derive(Clone, Copy)]
        struct Before {
            permit: ObjectRef,
            process: ObjectRef,
            launch: LaunchOperationId,
            epoch: LifecycleEpoch,
            issuer: PermitIssuer,
            authority: ObjectRef,
            revocation_epoch: u32,
            address_space: AddressSpaceId,
            context: ExecutionContext,
        }
        let before = self
            .locate_permit(permit)
            .ok()
            .and_then(|slot| match self.permits[slot] {
                PermitSlot::Prepared {
                    issuer: issuer @ PermitIssuer::Assembler { .. },
                    boot_observation: BootPermitObservation::Ordinary,
                    coordinator: None,
                    process,
                    launch,
                    lifecycle_epoch,
                    authority,
                    revocation_epoch,
                    address_space,
                    ..
                } => {
                    let process_slot = self.locate_process(process).ok()?;
                    let context = match self.processes[process_slot] {
                        ProcessSlot::Prepared {
                            lifecycle_epoch: found_epoch,
                            image,
                            permit: Some(found_permit),
                            ..
                        } if found_epoch == lifecycle_epoch
                            && found_permit == permit
                            && image.address_space == address_space =>
                        {
                            image.context
                        }
                        _ => return None,
                    };
                    Some(Before {
                        permit,
                        process,
                        launch,
                        epoch: lifecycle_epoch,
                        issuer,
                        authority,
                        revocation_epoch,
                        address_space,
                        context,
                    })
                }
                _ => None,
            });

        let plan = match self.start_commit_preflight(source, permit, objects, now) {
            Ok(plan) => plan,
            Err(status) => {
                let Some(before) = before else {
                    return Err(status);
                };
                let permit_slot = self
                    .locate_permit(before.permit)
                    .map_err(map_permit_locate_error)?;
                let exact_abort = matches!(self.permits[permit_slot],
                    PermitSlot::Aborted {
                        generation,
                        process,
                        issuer,
                        launch,
                        lifecycle_epoch,
                        authority,
                        revocation_epoch,
                        observation_open: true,
                        ..
                    } if generation == before.permit.generation
                        && process == before.process
                        && issuer == before.issuer
                        && launch == before.launch
                        && lifecycle_epoch == before.epoch
                        && authority == before.authority
                        && revocation_epoch == before.revocation_epoch);
                let process_slot = self.locate_process(before.process)?;
                let exact_failed = matches!(self.processes[process_slot],
                    ProcessSlot::StartFailed {
                        generation,
                        lifecycle_epoch,
                        launch: Some(launch),
                        address_space: Some(address_space),
                        context: Some(context),
                        ..
                    } if generation == before.process.generation
                        && lifecycle_epoch == before.epoch
                        && launch == before.launch
                        && address_space == before.address_space
                        && context == before.context);
                if !exact_abort || !exact_failed {
                    return Err(status);
                }
                let exit =
                    ExitOperationId::new(before.epoch.raw()).ok_or(KernelStatus::StalePermit)?;
                return Ok(OrdinaryStartCommitAttempt::FailurePending(
                    OrdinaryStartCommitFailurePending {
                        permit: before.permit,
                        process: before.process,
                        launch: before.launch,
                        authority: before.authority,
                        lifecycle_epoch: before.epoch,
                        exit,
                        status,
                    },
                ));
            }
        };
        Ok(OrdinaryStartCommitAttempt::Commit(plan))
    }

    /// Validate the original owned staging invariant without reauthorizing historical LA custody.
    fn preflight_ordinary_owned_prepared_custody(
        &self,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let owner_slot = self.locate_process(owner)?;
        let source = self.publication.handles(owner_slot);
        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let (process, coordinator) = match self.permits[permit_slot] {
            PermitSlot::Prepared { issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary, process, coordinator, .. }
                => (process, coordinator),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if process == owner { return Err(KernelStatus::OperationDenied); }
        let target_slot = self.require_prepared_with_permit(process, permit)?;
        let target = self.publication.handles(target_slot);
        let pending = target.pending();
        let pinned = source.start_permit_is_coordinator_pinned(permit)?;
        match coordinator {
            None if !pinned && pending == 0 && target.is_quiescent() => Ok(()),
            Some(found) if found == owner && pinned && pending != 0 => {
                source.preflight_pin_start_permit(permit)?;
                let found = preflight_abort_initial_handles(source, target, permit)?;
                if found == pending { Ok(()) } else { Err(KernelStatus::StalePermit) }
            }
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    /// Read-only source selection for original retained MC lineage. Fresh observations may
    /// be nested in another selected child's escrow; actual new Stage still resolves its
    /// caller's Occupied RawHandle before reaching this helper.
    pub(super) fn ordinary_start_permit_owned_coordinator(
        &self,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        let source = self.publication.handles(self.locate_process(owner)?);
        let pinned = source.start_permit_is_coordinator_pinned(permit)?;
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        if let PermitSlot::Prepared { issuer: PermitIssuer::Assembler { .. },
            boot_observation: BootPermitObservation::Ordinary, coordinator, .. } = self.permits[slot]
        {
            self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
            Ok(coordinator)
        } else {
            if pinned { return Err(KernelStatus::OperationDenied); }
            self.ordinary_start_permit_retained_space(permit)?;
            Ok(None)
        }
    }

    fn ordinary_owned_stage_source(
        &self,
        owner: ObjectRef,
        raw: RawHandle,
    ) -> Result<(usize, ObjectRef), KernelStatus> {
        let owner_slot = self.live_table_slot(owner)?;
        let permit = self.publication.handles(owner_slot)
            .resolve(raw, HandleType::StartPermit, Rights::NONE)?.object;
        self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
        let PermitSlot::Prepared { coordinator, .. } = self.permits[self.locate_permit(permit)
            .expect("owned stage custody fixed the exact Prepared permit")] else { unreachable!() };
        self.ordinary_start_permit_retained_space_with_coordinator(permit, coordinator)?;
        Ok((owner_slot, permit))
    }

    pub(crate) fn ordinary_clock_binding(&self, permit: ObjectRef, generation: BootGenerationId, timebase_frequency: u64)
        -> Result<Option<crate::boot_machine_facets::OrdinaryClockBinding>, KernelStatus> {
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let PermitSlot::Prepared { process, lifecycle_epoch, launch, context,
            namespace_birth: Some(birth), .. } = self.permits[slot] else { return Ok(None); };
        if birth.plan.kernel_clock().is_none() { return Ok(None); }
        Ok(Some(crate::boot_machine_facets::OrdinaryClockBinding {
            generation, timebase_frequency, permit, process, lifecycle_epoch, launch, context, plan: birth.plan }))
    }

    /// Reserve both kernel-produced slots and their original LA charge before minting a Clock.
    pub(crate) fn preflight_ordinary_clock_stage(&self, owner: ObjectRef, raw: RawHandle,
        generation: BootGenerationId, timebase_frequency: u64,
    ) -> Result<Option<crate::boot_machine_facets::OrdinaryClockBinding>, KernelStatus> {
        let (_, permit) = self.ordinary_owned_stage_source(owner, raw)?;
        let Some(binding) = self.ordinary_clock_binding(permit, generation, timebase_frequency)? else { return Ok(None); };
        let spec = binding.plan.kernel_clock().expect("checked Clock plan");
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let PermitSlot::Prepared { authority, .. } = self.permits[slot] else { unreachable!() };
        let authority_slot = self.locate_launch_authority(authority)?;
        let LaunchAuthoritySlot::Occupied { scope, staged, .. } = self.authorities[authority_slot] else { unreachable!() };
        if staged.checked_add(2).is_none_or(|total| total > scope.resource_budget) {
            return Err(KernelStatus::ResourceExhausted);
        }
        self.preflight_system_launch_charge(self.system_launch_parent(authority), 0, 2)?;
        let table = self.publication.handles(self.locate_process(binding.process)?);
        crate::capability::preflight_kernel_initial_slot(table, spec.slot, HandleType::Clock)?;
        crate::capability::preflight_kernel_initial_slot(table, binding.plan.process_self_slot(), HandleType::Process)?;
        Ok(Some(binding))
    }

    pub(crate) fn commit_ordinary_clock_stage(&mut self, owner: ObjectRef, raw: RawHandle,
        binding: crate::boot_machine_facets::OrdinaryClockBinding, object: ObjectRef, grant: GrantCeiling,
    ) -> usize {
        let (_, permit) = self.ordinary_owned_stage_source(owner, raw).expect("same owned Stage gate");
        assert_eq!(self.ordinary_clock_binding(permit, binding.generation, binding.timebase_frequency).unwrap(), Some(binding));
        let spec = binding.plan.kernel_clock().expect("same checked Clock spec");
        assert_eq!(object.kind, HandleType::Clock);
        assert_eq!(grant.bounds, GrantBounds::new(Rights::from_bits(spec.rights),
            Deadline::new(binding.plan.deadline().ticks, binding.plan.deadline().clock_epoch), spec.operation_budget, 0));
        let slot = self.locate_permit(permit).expect("same original permit");
        let PermitSlot::Prepared { authority, .. } = self.permits[slot] else { unreachable!() };
        let authority_slot = self.locate_launch_authority(authority).expect("same LA");
        let process_slot = self.locate_process(binding.process).expect("same target");
        crate::capability::stage_kernel_initial_handle(self.publication.handles_mut(process_slot),
            permit, spec.slot, object, grant).expect("both target slots were reserved before mint");
        if let LaunchAuthoritySlot::Occupied { staged, .. } = &mut self.authorities[authority_slot] {
            *staged += 1;
        } else { unreachable!() }
        self.commit_system_launch_charge(self.system_launch_parent(authority), 0, 1);
        self.publication.handles(process_slot).pending()
    }

    pub(crate) fn ordinary_staged_clock(&self, permit: ObjectRef, generation: BootGenerationId, timebase_frequency: u64)
        -> Result<Option<(ObjectRef, crate::boot_machine_facets::OrdinaryClockBinding)>, KernelStatus> {
        let Some(binding) = self.ordinary_clock_binding(permit, generation, timebase_frequency)? else { return Ok(None); };
        let spec = binding.plan.kernel_clock().expect("same Clock spec");
        let mut found = None;
        crate::capability::for_each_staged_grant(
            self.publication.handles(self.locate_process(binding.process)?), permit, |view| {
                if view.target_slot == spec.slot {
                    if view.mode.is_some() || view.capability.object.kind != HandleType::Clock
                        || view.capability.grant.bounds != GrantBounds::new(Rights::from_bits(spec.rights),
                            Deadline::new(binding.plan.deadline().ticks, binding.plan.deadline().clock_epoch), spec.operation_budget, 0)
                    { return Err(KernelStatus::StalePermit); }
                    found = Some((view.capability.object, binding));
                }
                Ok(())
            })?;
        found.map(Some).ok_or(KernelStatus::StalePermit)
    }

    /// Internal table mechanism only; Native PM stage dispatch remains separately gated.
    pub(crate) fn start_stage_ordinary_owned_process_self(
        &mut self,
        owner: ObjectRef,
        raw: RawHandle,
        target_slot: u32,
        bounds: GrantBounds,
        now: Deadline,
    ) -> Result<usize, KernelStatus> {
        let (owner_slot, permit) = self.ordinary_owned_stage_source(owner, raw)?;
        self.start_stage_process_self_with_source::<H>(None, Some(owner_slot), owner,
            permit, target_slot, bounds, now)
    }

    /// Use only the original owner's actual source slots and the target's hidden table.
    pub(crate) fn start_stage_ordinary_owned_handles<O: ObjectAccess>(
        &mut self,
        owner: ObjectRef,
        raw: RawHandle,
        requests: &[TransferRequest],
        target_slots: &[u32],
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let (owner_slot, permit) = self.ordinary_owned_stage_source(owner, raw)?;
        self.start_stage_handles_with_source::<O, H>(None, Some(owner_slot), owner,
            permit, requests, target_slots, objects)
    }

    /// Use the actual publication-owned PM observation without borrowing a mutable
    /// table through Lifecycle. The shared read-only core performs every original
    /// StartCommit check; only its typed terminal rejection can abort this target.
    pub(crate) fn preflight_ordinary_owned_start_commit<O: ObjectAccess>(
        &mut self,
        owner: ObjectRef,
        raw: RawHandle,
        objects: &mut O,
        now: Deadline,
    ) -> Result<OrdinaryStartCommitAttempt, KernelStatus> {
        let owner_slot = self.live_table_slot(owner)?;
        let table = self.publication.handles(owner_slot);
        let permit = table.resolve(raw, HandleType::StartPermit, Rights::NONE)?.object;
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let target = match self.permits[slot] {
            PermitSlot::Prepared { process, .. } => process,
            PermitSlot::Consumed { fact, .. } => fact.process,
            _ => return Err(KernelStatus::StalePermit),
        };
        if target == owner { return Err(KernelStatus::OperationDenied); }
        if let PermitSlot::Prepared { coordinator, .. } = self.permits[slot] {
            self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
            self.ordinary_start_permit_retained_space_with_coordinator(permit, coordinator)?;
        } else {
            self.ordinary_start_permit_retained_space(permit)?;
            if table.start_permit_is_coordinator_pinned(permit)? {
                return Err(KernelStatus::OperationDenied);
            }
        }
        match self.start_commit_preflight_readonly(table, permit, objects, now) {
            Ok(plan) => Ok(OrdinaryStartCommitAttempt::Commit(plan)),
            Err(StartCommitPreflightFailure::NoEffect(status)) => Err(status),
            Err(StartCommitPreflightFailure::Terminal(status)) => {
                let (failure, exit) = self.preflight_ordinary_start_permit_failure_target_with_source(permit, Some(owner))?;
                let PreparedReservedFailureTarget::Fresh(abort) = failure else {
                    return Err(KernelStatus::StalePermit);
                };
                self.commit_owned_prepared_abort(owner_slot, abort, objects);
                if let PermitSlot::Aborted { terminal_status, .. } = &mut self.permits[slot] {
                    *terminal_status = Some(status);
                }
                Ok(OrdinaryStartCommitAttempt::FailurePending(OrdinaryStartCommitFailurePending {
                    permit, process: abort.process, launch: abort.launch,
                    authority: abort.authority, lifecycle_epoch: abort.lifecycle_epoch,
                    exit, status,
                }))
            }
        }
    }

    pub(crate) fn commit_ordinary_owned_start_with(
        &mut self,
        owner: ObjectRef,
        raw: RawHandle,
        plan: CommitPlan,
        commit_auxiliary: impl FnOnce(StartFact),
    ) -> StartFact {
        let owner_slot = self.locate_process(owner).expect("same ordinary PM owner");
        let permit = self.publication.handles(owner_slot)
            .resolve(raw, HandleType::StartPermit, Rights::NONE)
            .expect("same actual occupied ordinary observation").object;
        match &plan.inner {
            CommitPlanInner::Pending(pending) => {
                assert_eq!(pending.permit, permit);
                assert_ne!(pending.process, owner);
                self.preflight_ordinary_owned_prepared_custody(owner, permit)
                    .expect("same owned source/coordinator and target staging");
                assert_eq!(pending.staged_count,
                    self.publication.handles(pending.process_slot).pending());
            }
            CommitPlanInner::AlreadyCommitted(fact) => {
                let slot = self.locate_permit(permit).expect("retained exact permit");
                assert!(matches!(self.permits[slot], PermitSlot::Consumed { fact: actual, .. }
                    if actual == *fact));
            }
        }
        self.commit_start_with_source::<H>(None, Some(owner_slot), plan, commit_auxiliary)
    }

    /// Establish the real original StartFailed exit without dropping its PM observation.
    /// This is the failure half of a Commit attempt, never a physical-closure receipt.
    pub(crate) fn commit_ordinary_start_failed_attempt(
        &mut self,
        pending: OrdinaryStartCommitFailurePending,
    ) -> OrdinaryStartFailedIpcFact {
        let (target, exit) = self.preflight_ordinary_start_permit_failure_target(pending.permit)
            .expect("this same Commit attempt retained its exact Aborted target");
        assert_eq!(exit, pending.exit);
        let failure = self.commit_ordinary_start_permit_failure_target(target, exit, pending.status)
            .expect("a fresh Commit failure has not finalized its target");
        assert_eq!(failure.process, pending.process);
        assert_eq!(failure.lifecycle_epoch, pending.lifecycle_epoch);
        assert_eq!(failure.launch, pending.launch);
        assert_eq!(failure.authority, pending.authority);
        failure
    }

    /// Retain the actual canonical abort reason across D130 and Process-slot reuse.
    /// Only an original Aborted slot plus its real terminal fact (or target-finalized
    /// bit) can supply this wire outcome; a raw syscall status cannot.
    pub(crate) fn observe_ordinary_start_failed_outcome(
        &self,
        permit: ObjectRef,
    ) -> Result<Option<(LifecycleEpoch, KernelStatus)>, KernelStatus> {
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        match self.permits[slot] {
            PermitSlot::Aborted { issuer: PermitIssuer::Assembler { .. },
                lifecycle_epoch, terminal_status: Some(status), observation_open: true, .. }
                if status != KernelStatus::Success => {
                self.preflight_ordinary_start_permit_terminal_release(permit)?;
                if let Some(space) = self.ordinary_start_permit_retained_space(permit)? {
                    let process = match self.permits[slot] {
                        PermitSlot::Aborted { process, .. } => process,
                        _ => unreachable!(),
                    };
                    let term = self.termination_fact(process)?;
                    if term.address_space != Some(space) || term.status != status as u64 {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                Ok(Some((lifecycle_epoch, status)))
            }
            PermitSlot::Prepared { .. } | PermitSlot::Consumed { .. } => Ok(None),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Only the enclosing Runtime may authenticate PM. This lookup exposes the original
    /// operation witness, never a way to claim an unrelated target by Process identity.
    pub(crate) fn ordinary_target_process_observation(
        &self,
        permit: ObjectRef,
    ) -> Result<Option<RawHandle>, KernelStatus> {
        let slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let observation = match self.permits[slot] {
            PermitSlot::Prepared {
                ordinary_target, ..
            }
            | PermitSlot::Consumed {
                ordinary_target, ..
            }
            | PermitSlot::Aborted {
                ordinary_target, ..
            } => ordinary_target,
            _ => return Err(KernelStatus::OperationDenied),
        };
        Ok(observation.map(|observation| observation.handle))
    }

    /// Acquire exactly once in the original PM table. Caller/current-generation/PM-role and
    /// physical retained-owner authorization belong to Runtime's enclosing mutation gate.
    /// Fresh acquisition precedes Commit. Only its cached result survives terminal transitions.
    pub(crate) fn acquire_ordinary_target_process(
        &mut self,
        coordinator: ObjectRef,
        raw: RawHandle,
    ) -> Result<(RawHandle, LifecycleEpoch), KernelStatus> {
        let caller = self.start_fact(coordinator)?;
        let caller_slot = self.locate_process(coordinator)?;
        let table = self.publication.handles(caller_slot);
        let permit = table
            .resolve(raw, HandleType::StartPermit, Rights::NONE)?
            .object;
        table.preflight_pin_start_permit(permit)?;
        if table.start_permit_is_coordinator_pinned(permit)? {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (process, epoch, observation) = match self.permits[slot] {
            PermitSlot::Prepared {
                process,
                lifecycle_epoch,
                ordinary_target,
                issuer: PermitIssuer::Assembler { .. },
                boot_observation: BootPermitObservation::Ordinary,
                coordinator: None,
                ..
            } => (process, lifecycle_epoch, ordinary_target),
            PermitSlot::Consumed {
                fact,
                ordinary_target,
                observation_open: true,
                ..
            } if fact.issuer.is_assembler() => (fact.process, fact.lifecycle_epoch, ordinary_target),
            PermitSlot::Aborted {
                process,
                lifecycle_epoch,
                ordinary_target,
                issuer: PermitIssuer::Assembler { .. },
                observation_open: true,
                ..
            } => (process, lifecycle_epoch, ordinary_target),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let grant = crate::capability::process_reclaim_coordinator_grant();
        if let Some(observation) = observation {
            Self::validate_ordinary_target_process_observation(table, coordinator, process, observation)?;
            return Ok((observation.handle, epoch));
        }
        let context = match self.permits[slot] {
            PermitSlot::Prepared { context, .. } => context,
            _ => return Err(KernelStatus::OperationDenied),
        };
        self.ordinary_start_permit_retained_space(permit)?;
        if context.workspace != caller.context.workspace {
            return Err(KernelStatus::OperationDenied);
        }
        // Issue fails before publishing anything if this original table is full. The permit
        // slot and current caller cannot change between installation and witness capture.
        let handle = self
            .publication
            .handles_mut(caller_slot)
            .issue(process, grant)?;
        match &mut self.permits[slot] {
            PermitSlot::Prepared {
                ordinary_target, ..
            } => {
                *ordinary_target = Some(OrdinaryTargetProcess {
                    coordinator,
                    handle,
                });
            }
            _ => unreachable!("fresh target acquisition preflight fixed Prepared permit"),
        }
        Ok((handle, epoch))
    }

    fn validate_ordinary_target_process_observation(
        table: &HandleTable<H>,
        coordinator: ObjectRef,
        process: ObjectRef,
        observation: OrdinaryTargetProcess,
    ) -> Result<(), KernelStatus> {
        let grant = crate::capability::process_reclaim_coordinator_grant();
        if observation.coordinator != coordinator {
            return Err(KernelStatus::OperationDenied);
        }
        let capability = table.resolve(observation.handle, HandleType::Process, grant.bounds.rights)?;
        if capability.object != process || capability.grant != grant || capability.is_borrowed() {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Actual PM staging requires the exact still-installed result of its earlier Acquire.
    /// Mere presence of a historical RawHandle in the Permit is insufficient after local Close.
    pub(crate) fn preflight_ordinary_owned_stage_target(
        &self,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let (process, observation) = match self.permits[slot] {
            PermitSlot::Prepared { process, ordinary_target: Some(observation), .. } => (process, observation),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let source = self.publication.handles(self.locate_process(owner)?);
        Self::validate_ordinary_target_process_observation(source, owner, process, observation)
    }

    pub(crate) fn observe_ordinary_start_committed(
        &self,
        permit: ObjectRef,
    ) -> Result<Option<StartFact>, KernelStatus> {
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        match self.permits[slot] {
            PermitSlot::Consumed { fact, .. } => {
                self.preflight_ordinary_start_permit_terminal_release(permit)?;
                Ok(Some(fact))
            }
            PermitSlot::Prepared { .. } | PermitSlot::Aborted { .. } => Ok(None),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Prepare the typed last-observation close only after the same ordinary permit
    /// reached a terminal lifecycle state. An Aborted slot carries the original
    /// issuer/epoch so StartFailed can be checked without inferring its ownership
    /// from a Process tombstone that may later be replaced.
    pub(crate) fn preflight_ordinary_start_permit_terminal_release(
        &self,
        permit: ObjectRef,
    ) -> Result<PreparedOrdinaryStartPermitTerminalRelease, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        match self.permits[permit_slot] {
            PermitSlot::Consumed {
                generation,
                fact,
                observation_open: true,
                target_finalized,
                ..
            } if generation == permit.generation && fact.issuer.is_assembler() => {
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
                    permit,
                    process,
                    lifecycle_epoch: fact.lifecycle_epoch,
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
                            && context
                                .subject
                                .matches_issuer(issuer, context.package_instance)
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
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (process, issuer, boot_observation, coordinator) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                process,
                issuer,
                boot_observation,
                coordinator,
                ..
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
        let exit =
            ExitOperationId::new(abort.lifecycle_epoch.raw()).ok_or(KernelStatus::StalePermit)?;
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
            .resolve(
                prepared.source_handle,
                HandleType::StartPermit,
                Rights::NONE,
            )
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

    /// Prepare Close for the sole actual Receive-delivered ordinary permit observation.
    /// The owner may already be ExitPending during PM D90; its original publication table,
    /// rather than a current service actor or current LA revocation, establishes custody.
    /// Root must additionally bind this permit to its retained ordinary lease.
    pub(crate) fn preflight_ordinary_start_permit_owned_close(
        &self,
        owner: ObjectRef,
        raw: RawHandle,
        status: KernelStatus,
    ) -> Result<PreparedOrdinaryStartPermitOwnedClose, KernelStatus> {
        if status == KernelStatus::Success || owner.kind != HandleType::Process {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let owner_slot = self.locate_process(owner)?;
        let table = self.publication.handles(owner_slot);
        let permit = table
            .resolve(raw, HandleType::StartPermit, Rights::NONE)?
            .object;
        table.preflight_pin_start_permit(permit)?;
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        if matches!(self.permits[permit_slot], PermitSlot::Prepared { .. }) {
            self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
        } else if table.start_permit_is_coordinator_pinned(permit)? {
            return Err(KernelStatus::OperationDenied);
        }
        let target = match self.permits[permit_slot] {
            PermitSlot::Consumed { fact, .. }
                if fact.issuer.is_assembler()
                    && !matches!(fact.context.subject, ExecutionSubject::BootRoot { .. }) =>
            {
                PreparedOrdinaryStartPermitOwnedCloseTarget::Terminal(
                    self.preflight_ordinary_start_permit_terminal_release(permit)?,
                )
            }
            PermitSlot::Consumed { .. } => return Err(KernelStatus::OperationDenied),
            _ => {
                let (target, exit) = self.preflight_ordinary_start_permit_failure_target_with_source(permit, Some(owner))?;
                PreparedOrdinaryStartPermitOwnedCloseTarget::Failure { target, exit }
            }
        };
        let target_process = match &target {
            PreparedOrdinaryStartPermitOwnedCloseTarget::Terminal(terminal) => terminal.process,
            PreparedOrdinaryStartPermitOwnedCloseTarget::Failure {
                target: PreparedReservedFailureTarget::Fresh(abort),
                ..
            } => abort.process,
            PreparedOrdinaryStartPermitOwnedCloseTarget::Failure {
                target: PreparedReservedFailureTarget::Existing { process, .. },
                ..
            } => *process,
        };
        if owner == target_process {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedOrdinaryStartPermitOwnedClose {
            owner,
            raw,
            permit,
            table_snapshot: table.snapshot_id(),
            target,
            status,
        })
    }

    pub(crate) fn revalidate_ordinary_start_permit_owned_close(
        &self,
        prepared: &PreparedOrdinaryStartPermitOwnedClose,
    ) -> Result<(), KernelStatus> {
        let current = self.preflight_ordinary_start_permit_owned_close(
            prepared.owner,
            prepared.raw,
            prepared.status,
        )?;
        if current.permit != prepared.permit
            || current.table_snapshot != prepared.table_snapshot
            || current.target != prepared.target
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Terminalize the original Prepared target before removing the unique Occupied
    /// observation. Target finalization and the original D130 backing owner remain separate;
    /// this returns their real failure identity without finalizing or refunding them.
    pub(crate) fn commit_ordinary_start_permit_owned_close<O: ObjectAccess>(
        &mut self,
        prepared: PreparedOrdinaryStartPermitOwnedClose,
        objects: &mut O,
    ) -> Option<OrdinaryStartFailedIpcFact> {
        self.commit_ordinary_start_permit_owned_close_with_terminal(prepared, objects, |life, permit, _| {
            assert!(!life.ordinary_start_permit_has_wait_source(permit),
                "a retained ordinary WaitCore source requires the joint terminal composite");
        })
    }

    pub(crate) fn commit_ordinary_start_permit_owned_close_with_terminal<O: ObjectAccess>(
        &mut self,
        prepared: PreparedOrdinaryStartPermitOwnedClose,
        objects: &mut O,
        commit_terminal: impl FnOnce(&mut Self, ObjectRef, &mut O),
    ) -> Option<OrdinaryStartFailedIpcFact> {
        self.revalidate_ordinary_start_permit_owned_close(&prepared)
            .expect("owned ordinary observation close commits its exact prepared table and target");
        let owner_slot = self.locate_process(prepared.owner)
            .expect("owned Close retains the exact publication owner");
        let failure = match prepared.target {
            PreparedOrdinaryStartPermitOwnedCloseTarget::Terminal(_) => None,
            PreparedOrdinaryStartPermitOwnedCloseTarget::Failure { target, exit } => {
                self.commit_ordinary_start_permit_failure_target_with_abort(
                    target, exit, prepared.status,
                    |life, abort| life.commit_owned_prepared_abort(owner_slot, abort, objects))
            }
        };
        self.preflight_ordinary_start_permit_terminal_release(prepared.permit)
            .expect("owned Close first establishes the real ordinary terminal state");
        commit_terminal(self, prepared.permit, objects);

        self.publication
            .handles_mut(owner_slot)
            .close_terminal_start_permit_observation(prepared.raw, &mut TerminalBootPermitRelease)
            .expect("owned Close mechanically removes its sole exact raw observation");
        self.commit_terminal_permit_observation_release(prepared.permit);
        failure
    }

    /// Preflight exact undelivered ordinary permit cleanup against the provider's original
    /// request table. `provider` is the actual Invocation host; its table is read from the one
    /// publication owner, so a dead/unavailable PM need not be a current lifecycle actor.
    pub(crate) fn preflight_ordinary_start_permit_reserved_failure_for_process(
        &self,
        provider: ObjectRef,
        request_custody: crate::capability::OrdinaryStartPermitRequestCustody,
        request_release: crate::capability::PreparedRequestAttachmentRelease,
        status: KernelStatus,
    ) -> Result<Option<PreparedOrdinaryStartPermitReservedFailure>, KernelStatus> {
        if status == KernelStatus::Success || provider.kind != HandleType::Process {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let provider_slot = self.locate_process(provider)?;
        crate::capability::revalidate_ordinary_start_permit_request_custody(
            self.publication.handles(provider_slot),
            &request_custody,
            &request_release,
        )?;
        let invocation = request_custody.invocation();
        let permit = request_custody.permit();
        if invocation != request_release.invocation()
            || invocation.kind != HandleType::Invocation
            || permit.kind != HandleType::StartPermit
        {
            return Err(KernelStatus::StalePermit);
        }
        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        if let PermitSlot::Prepared { namespace_birth, .. } = self.permits[permit_slot] {
            let birth = namespace_birth.ok_or(KernelStatus::OperationDenied)?;
            if birth.namespace != request_custody.namespace()
                || birth.grant != request_custody.namespace_grant()
            { return Err(KernelStatus::StalePermit); }
            if request_custody.extra_count() != birth.plan.moved_extra_count() {
                return Err(KernelStatus::StalePermit);
            }
            for (index, (kind, grant)) in request_custody.initial_grants().enumerate() {
                let spec = birth.plan.moved_extra(index).ok_or(KernelStatus::StalePermit)?;
                let end = birth.plan.deadline();
                if kind != spec.kind || grant.bounds != GrantBounds::new(Rights::from_bits(spec.rights),
                    Deadline::new(end.ticks, end.clock_epoch), spec.operation_budget, 0) {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        let (target, exit) = self.preflight_ordinary_start_permit_failure_target(permit)?;
        Ok(Some(PreparedOrdinaryStartPermitReservedFailure {
            target,
            provider,
            request_custody,
            request_release,
            exit,
            status,
        }))
    }

    /// Select the original ordinary target without reauthorizing its now historical LA.
    /// This is cleanup custody, not new Move or StartCommit admission.
    fn preflight_ordinary_start_permit_failure_target(
        &self,
        permit: ObjectRef,
    ) -> Result<(PreparedReservedFailureTarget, ExitOperationId), KernelStatus> {
        self.preflight_ordinary_start_permit_failure_target_with_source(permit, None)
    }

    fn preflight_ordinary_start_permit_failure_target_with_source(
        &self,
        permit: ObjectRef,
        source_owner: Option<ObjectRef>,
    ) -> Result<(PreparedReservedFailureTarget, ExitOperationId), KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let exit;
        let target = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer: issuer @ PermitIssuer::Assembler { .. },
                process,
                launch,
                lifecycle_epoch,
                authority,
                system_parent,
                revocation_epoch,
                boot_observation: BootPermitObservation::Ordinary,
                coordinator,
                ..
            } if coordinator.is_none() || coordinator == source_owner => {
                let process_slot = self.locate_process(process)?;
                let image = match self.processes[process_slot] {
                    ProcessSlot::Prepared {
                        generation,
                        lifecycle_epoch: found_epoch,
                        image,
                        permit: Some(found_permit),
                    } if generation == process.generation
                        && found_epoch == lifecycle_epoch
                        && found_permit == permit =>
                    {
                        image
                    }
                    _ => return Err(KernelStatus::StalePermit),
                };
                let table = self.publication.handles(process_slot);
                if coordinator.is_none() && (table.pending() != 0 || !table.is_quiescent()) {
                    return Err(KernelStatus::OperationDenied);
                }
                let space_slot = self.locate_address_space(image.address_space)?;
                if !matches!(
                    self.address_space_mutations[space_slot],
                    AddressSpaceMutationSlot::Idle
                ) || !matches!(self.address_spaces[space_slot],
                        AddressSpaceSlot::DraftBound { process: owner, .. } if owner == process)
                    || matches!(image.context.subject, ExecutionSubject::BootRoot { .. })
                    || !image
                        .context
                        .subject
                        .matches_issuer(issuer, image.context.package_instance)
                {
                    return Err(KernelStatus::StalePermit);
                }
                let abort = if let Some(owner) = coordinator {
                    self.preflight_ordinary_owned_prepared_custody(owner, permit)?;
                    let source_slot = self.locate_process(owner)?;
                    self.preflight_prepared_abort(self.publication.handles(source_slot), process)?
                } else {
                    AbortPlan {
                        process_slot,
                        process,
                        process_generation: process.generation,
                        lifecycle_epoch,
                        permit,
                        permit_slot,
                        launch,
                        authority,
                        system_parent,
                        revocation_epoch,
                        image,
                        staged_count: 0,
                    }
                };
                exit =
                    ExitOperationId::new(lifecycle_epoch.raw()).ok_or(KernelStatus::StalePermit)?;
                PreparedReservedFailureTarget::Fresh(abort)
            }
            PermitSlot::Aborted {
                generation,
                process,
                issuer,
                launch,
                lifecycle_epoch,
                authority,
                observation_open: true,
                target_finalized,
                ..
            } if generation == permit.generation && issuer.is_assembler() => {
                exit =
                    ExitOperationId::new(lifecycle_epoch.raw()).ok_or(KernelStatus::StalePermit)?;
                let process_slot = if target_finalized {
                    let slot = process.slot as usize;
                    if slot >= P {
                        return Err(KernelStatus::StalePermit);
                    }
                    slot
                } else {
                    self.locate_process(process)?
                };
                let termination = if target_finalized {
                    self.completion_of(process).and_then(|completion| {
                        let term = completion.termination;
                        (term.process == process
                            && term.exit == exit
                            && term.lifecycle_epoch == lifecycle_epoch
                            && term.cause == TerminationCause::StartFailed
                            && term.actor == TerminationActor::Kernel
                            && term.context.is_some_and(|context| {
                                context.process == process
                                    && context
                                        .subject
                                        .matches_issuer(issuer, context.package_instance)
                            }))
                        .then_some(term)
                    })
                } else {
                    match self.processes[process_slot] {
                        ProcessSlot::ExitPending { exit: record, .. }
                        | ProcessSlot::Reclaiming { exit: record, .. } => {
                            let term = record.termination;
                            if record.operation != exit
                                || term.process != process
                                || term.exit != exit
                                || term.lifecycle_epoch != lifecycle_epoch
                                || term.cause != TerminationCause::StartFailed
                                || term.actor != TerminationActor::Kernel
                                || !term.context.is_some_and(|context| {
                                    context.process == process
                                        && context
                                            .subject
                                            .matches_issuer(issuer, context.package_instance)
                                })
                            {
                                return Err(KernelStatus::StalePermit);
                            }
                            Some(term)
                        }
                        ProcessSlot::StartFailed {
                            generation: process_generation,
                            lifecycle_epoch: process_epoch,
                            launch: Some(process_launch),
                            address_space: Some(_),
                            context: Some(context),
                            ..
                        } if process_generation == process.generation
                            && process_epoch == lifecycle_epoch
                            && process_launch == launch
                            && context
                                .subject
                                .matches_issuer(issuer, context.package_instance)
                            && !matches!(context.subject, ExecutionSubject::BootRoot { .. }) =>
                        {
                            None
                        }
                        _ => return Err(KernelStatus::StalePermit),
                    }
                };
                PreparedReservedFailureTarget::Existing {
                    permit,
                    process,
                    launch,
                    authority,
                    lifecycle_epoch,
                    termination,
                    target_finalized,
                }
            }
            PermitSlot::Prepared { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
        Ok((target, exit))
    }

    fn commit_ordinary_start_permit_failure_target(
        &mut self,
        target: PreparedReservedFailureTarget,
        exit: ExitOperationId,
        status: KernelStatus,
    ) -> Option<OrdinaryStartFailedIpcFact> {
        self.commit_ordinary_start_permit_failure_target_with_abort(target, exit, status,
            |life, abort| {
                assert_eq!(abort.staged_count, 0);
                life.commit_prepared_abort_state(abort);
            })
    }

    fn commit_ordinary_start_permit_failure_target_with_abort(
        &mut self,
        target: PreparedReservedFailureTarget,
        exit: ExitOperationId,
        status: KernelStatus,
        commit_abort: impl FnOnce(&mut Self, AbortPlan),
    ) -> Option<OrdinaryStartFailedIpcFact> {
        let (permit, process, launch, authority, lifecycle_epoch, termination) = match target {
            PreparedReservedFailureTarget::Fresh(abort) => {
                commit_abort(self, abort);
                let term = self
                    .declare_exit_core(
                        abort.process,
                        exit,
                        TerminationCause::StartFailed,
                        TerminationActor::Kernel,
                        status as u64,
                    )
                    .expect("reserved ordinary failure preflight fixes the StartFailed transition");
                (
                    abort.permit,
                    abort.process,
                    abort.launch,
                    abort.authority,
                    abort.lifecycle_epoch,
                    Some(term),
                )
            }
            PreparedReservedFailureTarget::Existing {
                permit,
                process,
                launch,
                authority,
                lifecycle_epoch,
                termination: existing_termination,
                target_finalized,
                ..
            } => {
                let term = if let Some(term) = existing_termination {
                    Some(term)
                } else if target_finalized {
                    None
                } else {
                    let slot = self.locate_permit(permit).expect("same original Aborted permit");
                    let status = match self.permits[slot] {
                        PermitSlot::Aborted { terminal_status: Some(original), .. } => original,
                        _ => status,
                    };
                    Some(
                        self.declare_exit_core(
                            process,
                            exit,
                            TerminationCause::StartFailed,
                            TerminationActor::Kernel,
                            status as u64,
                        )
                        .expect("existing StartFailed process can only replay its exact exit"),
                    )
                };
                (permit, process, launch, authority, lifecycle_epoch, term)
            }
        };
        termination.map(|termination| OrdinaryStartFailedIpcFact {
            permit,
            process,
            launch,
            authority,
            lifecycle_epoch,
            exit,
            termination,
        })
    }

    /// Commit the lifecycle terminal first, then mechanically release the sole original
    /// pair in the publication-owned provider table, and finally close the permit
    /// observation. The returned receipt contains no fabricated target outcome.
    pub(crate) fn commit_ordinary_start_permit_reserved_failure_owned<O: ObjectAccess>(
        &mut self,
        prepared: PreparedOrdinaryStartPermitReservedFailure,
        objects: &mut O,
    ) -> OrdinaryStartPermitRequestTerminal {
        self.commit_ordinary_start_permit_reserved_failure_owned_with_terminal(prepared, objects, |life, permit, _| {
            assert!(!life.ordinary_start_permit_has_wait_source(permit),
                "a retained ordinary WaitCore source requires the joint terminal composite");
        })
    }

    pub(crate) fn commit_ordinary_start_permit_reserved_failure_owned_with_terminal<O: ObjectAccess>(
        &mut self,
        prepared: PreparedOrdinaryStartPermitReservedFailure,
        objects: &mut O,
        commit_terminal: impl FnOnce(&mut Self, ObjectRef, &mut O),
    ) -> OrdinaryStartPermitRequestTerminal {
        let permit = prepared.request_custody.permit();
        let provider_slot = self.locate_process(prepared.provider)
            .expect("reserved failure retains its original provider generation");
        crate::capability::revalidate_ordinary_start_permit_request_custody(
            self.publication.handles(provider_slot), &prepared.request_custody, &prepared.request_release,
        ).expect("the whole pair remains exact before the first terminal effect");
        objects.preflight_final_reference_release(prepared.request_custody.namespace(), 1)
            .expect("the real Namespace and inner Endpoint release was preflighted");
        for (_, object, _) in prepared.request_custody.initial_attachments() {
            objects.preflight_final_reference_release(object, 1)
                .expect("the original initial Move release remains valid in the terminal gate");
        }
        let failure = self.commit_ordinary_start_permit_failure_target(
            prepared.target,
            prepared.exit,
            prepared.status,
        );
        commit_terminal(self, permit, objects);
        let invocation = prepared.request_custody.invocation();
        assert_eq!(prepared.request_custody.permit(), permit);
        assert_eq!(invocation, prepared.request_release.invocation());
        let provider_slot = self
            .locate_process(prepared.provider)
            .expect("reserved failure retains the exact provider process");
        let provider = self.publication.handles_mut(provider_slot);
        crate::capability::commit_release_ordinary_start_permit_request_attachments(
            provider,
            prepared.request_custody,
            prepared.request_release,
            objects,
        );
        self.commit_terminal_permit_observation_release(permit);
        let provider_snapshot_after = self.publication.handles(provider_slot).snapshot_id();
        OrdinaryStartPermitRequestTerminal {
            failure,
            invocation,
            status: prepared.status,
            provider_snapshot_after,
        }
    }
}

impl PermitIssuer {
    const fn is_assembler(self) -> bool {
        matches!(self, Self::Assembler { .. })
    }
}
