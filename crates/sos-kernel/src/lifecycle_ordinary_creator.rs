//! Ordinary launch resource custody in the original AddressSpace arena. This internal
//! mechanism does not authenticate an IPC request or introduce a Native creation operation.
//! The runtime composite must authenticate the current MM capability and the assembler's
//! sealed request before entry; the owners below independently recheck their retained facts.

use super::*;
use crate::memory_control::{ActiveMemoryControlFact, MemoryControlAuthority, MemoryControlPhase};

#[cfg(feature = "c4-memory-import")]
#[path = "lifecycle_ordinary_layout.rs"]
mod layout;
#[cfg(feature = "c4-memory-import")]
#[path = "lifecycle_ordinary_private.rs"]
mod private;

/// Resource creator and business caller are different incarnations. Neither is a target
/// Process: a sealed-unbound target has no Process or ExitOperation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryCreatorIdentity {
    memory_control: ObjectRef,
    control_epoch: u64,
    mm: ObjectRef,
    mm_epoch: LifecycleEpoch,
    assembler: ObjectRef,
    assembler_epoch: LifecycleEpoch,
    authority: ObjectRef,
    authority_handle: RawHandle,
    authority_epoch: u32,
    parent: Option<SystemLaunchParent>,
    subject: ExecutionSubject,
    launch: LaunchOperationId,
    assembly: AssemblyRevision,
    workspace: WorkspaceGeneration,
    package_instance: PackageInstanceId,
}

impl OrdinaryCreatorIdentity {
    // User identity comes only from the actual LA. Assembly/package are checked target
    // metadata; SYSTEM additionally binds them in that LA's original child scope.
    fn target(self) -> ExecutionContext {
        ExecutionContext {
            subject: self.subject,
            workspace: self.workspace,
            package_instance: self.package_instance,
        }
    }

    pub(crate) fn digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        self.hash_into(&mut hasher);
        *hasher.finalize().as_bytes()
    }

    fn hash_into(self, hasher: &mut blake3::Hasher) {
        hasher.update(b"ScriptOS Ordinary Launch Creator v2\0");
        for object in [self.memory_control, self.mm, self.assembler, self.authority] {
            hasher.update(&(object.kind as u16).to_le_bytes());
            hasher.update(&object.slot.to_le_bytes());
            hasher.update(&object.generation.to_le_bytes());
        }
        hasher.update(&self.control_epoch.to_le_bytes());
        hasher.update(&self.mm_epoch.raw().to_le_bytes());
        hasher.update(&self.assembler_epoch.raw().to_le_bytes());
        hasher.update(&self.authority_handle.raw().to_le_bytes());
        hasher.update(&self.authority_epoch.to_le_bytes());
        hasher.update(&[u8::from(self.parent.is_some())]);
        if let Some(parent) = self.parent {
            let issuer = parent.issuer();
            hasher.update(&(issuer.kind as u16).to_le_bytes());
            hasher.update(&issuer.slot.to_le_bytes());
            hasher.update(&issuer.generation.to_le_bytes());
            hasher.update(&parent.revocation_epoch().to_le_bytes());
        }
        hasher.update(&self.launch.raw().to_le_bytes());
        hasher.update(&self.assembly.raw().to_le_bytes());
        hasher.update(&self.workspace.workspace.raw().to_le_bytes());
        hasher.update(&self.workspace.generation.to_le_bytes());
        match self.subject {
            ExecutionSubject::System { .. } => { hasher.update(&[1]); }
            ExecutionSubject::User(user) => { hasher.update(&[2]); hasher.update(&user.raw().to_le_bytes()); }
            ExecutionSubject::BootRoot { .. } => unreachable!("ordinary LA cannot confer a root role"),
        }
        hasher.update(&self.package_instance.raw().to_le_bytes());
    }

    pub(super) fn matches_seal(self, seal: InitialLayoutSeal) -> bool {
        seal.launch_operation == self.launch
            && seal.assembly_revision == self.assembly
            && matches!(seal.pager, InitialPagerMode::ServicePager(binding) if binding.pager == self.mm)
            && seal.boot_import_window.is_none()
    }

    pub(super) fn matches_charge(self, charge: ChargeOwner) -> bool {
        charge.subject == self.target().subject
            && charge.workspace == self.workspace.workspace
            && charge.package_instance == self.package_instance
    }

    pub(super) fn matches_caller<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        self,
        caller: Option<ObjectRef>,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
    ) -> bool {
        caller == Some(self.assembler)
            && lifecycle
                .start_fact(self.assembler)
                .is_ok_and(|start| start.lifecycle_epoch == self.assembler_epoch)
    }

    pub(super) fn matches_prepare(
        self,
        authority: ObjectRef,
        authority_epoch: u32,
        scope: LaunchAuthorityScope,
        descriptor: StartPrepareDescriptor,
    ) -> bool {
        self.authority == authority
            && self.authority_epoch == authority_epoch
            && self.launch == descriptor.launch_operation
            && self.assembly == descriptor.assembly_revision
            && self.target().subject == scope.subject
            && self.workspace == scope.workspace
            && self.package_instance == descriptor.package_instance
    }
}

/// Scalar provenance for original initial-view custody; only the original creator lease
/// and Building AS can mint it. It is not a replacement lease or current-owner admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryInitialViewOwner {
    identity_digest: [u8; 32],
    address_space: AddressSpaceId,
    layout_generation: u32,
    operation_key: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OrdinaryCreatorLogicalCustody {
    MmOwned,
    AddressSpaceOwned,
}

/// One-use proof that the original retained AddressSpace moved only after its real
/// StartPrepare metadata was checked and the corresponding Invocation published both result
/// attachments. The fields stay private so this cannot be minted from wire selectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryAddressSpaceTransfer {
    key: u64,
    identity: OrdinaryCreatorIdentity,
    address_space: AddressSpaceId,
    invocation: ObjectRef,
    initial_layout_seal_digest: [u8; 32],
}

/// The original lifecycle journal, rather than a caller-supplied Process selector,
/// fixes which published D130 owner may close this lease's backing objects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OrdinaryAddressSpaceReclaimWitness {
    process: ObjectRef,
    exit: ExitOperationId,
    lifecycle_epoch: LifecycleEpoch,
    prepare_digest: [u8; 32],
    unpublished: Option<OrdinaryStartFailedViewsRollback>,
}

/// Admission for physical rollback only. It does not reconstruct an IPC failure
/// result or authorize closing a permit observation. The original lease, failed
/// Process, Aborted permit and DraftBound seal jointly mint this same-gate fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryStartFailedReclaim {
    teardown: ResidentTeardownKey,
    owner: OrdinaryInitialViewOwner,
    permit: ObjectRef,
}

impl OrdinaryStartFailedReclaim {
    pub(crate) const fn teardown(self) -> ResidentTeardownKey { self.teardown }
    pub(crate) const fn view_owner(self) -> OrdinaryInitialViewOwner { self.owner }
}

/// Compact evidence retained only after the actual Fault rollback commit. All
/// backing state and the one scrub cursor remain in their original owners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OrdinaryStartFailedViewsRollback {
    permit: ObjectRef,
    lease_digest: [u8; 32],
    lease_count: u32,
    fault_closure_digest: [u8; 32],
}

#[must_use = "ordinary unpublished final release must commit under the same authority gate"]
pub(crate) struct PreparedOrdinaryStartFailedFinalRelease {
    process: ObjectRef,
    exit: ExitOperationId,
    address_space: AddressSpaceId,
    epoch: LifecycleEpoch,
    handle_snapshot: HandleTableSnapshotId,
    details: OrdinaryUnpublishedRollbackAddressSpaceClosureDetails,
}

impl OrdinaryAddressSpaceTransfer {
    pub(crate) const fn address_space(&self) -> AddressSpaceId { self.address_space }
    pub(crate) const fn key(&self) -> u64 { self.key }
    pub(crate) const fn invocation(&self) -> ObjectRef { self.invocation }
}

impl OrdinaryInitialViewOwner {
    pub(crate) const fn address_space(self) -> AddressSpaceId {
        self.address_space
    }
    pub(crate) const fn layout_generation(self) -> u32 {
        self.layout_generation
    }
}

/// Move-only local resource lease. A retained observation cannot recreate it from selectors.
/// It remains with the original runtime operation across refusal, lost reply or MM death.
#[must_use = "retain the creator lease until original custody moves or terminal resources close"]
#[derive(Debug)]
pub(crate) struct OrdinaryCreatorLease {
    identity: OrdinaryCreatorIdentity,
    address_space: AddressSpaceId,
    logical_custody: OrdinaryCreatorLogicalCustody,
    transferred_seal_digest: Option<[u8; 32]>,
    address_space_reclaim: Option<OrdinaryAddressSpaceReclaimWitness>,
    physical_closure: Option<OrdinaryCreatorClosureFact>,
    // Monotonic original-owner cancellation intent. Unknown physical cleanup
    // must not leave Building available for new initialization work.
    closing: bool,
    #[cfg(feature = "c4-memory-import")]
    pub(crate) initial_stack:
        Option<crate::memory_control::initial_stack::OrdinaryInitialStackState>,
    // Original Output and Private backing owners occupy one canonical namespace. This
    // lease retains their typed custody until the corresponding physical close.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) initial_backings: [Option<
        crate::memory_control::ordinary_private::OrdinaryInitialBacking,
    >; MAX_LAYOUT_MAPPINGS],
}

impl OrdinaryCreatorLease {
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output(
        &self,
        slot: usize,
    ) -> Option<crate::memory_control::ordinary_output::OrdinaryOutputBinding> {
        self.initial_backings
            .get(slot)
            .and_then(|entry| match entry {
                Some(crate::memory_control::ordinary_private::OrdinaryInitialBacking::Output(
                    binding,
                )) => Some(*binding),
                _ => None,
            })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_outputs(
        &self,
    ) -> impl Iterator<
        Item = (
            usize,
            crate::memory_control::ordinary_output::OrdinaryOutputBinding,
        ),
    > + '_ {
        self.initial_backings
            .iter()
            .enumerate()
            .filter_map(|(slot, entry)| match entry {
                Some(crate::memory_control::ordinary_private::OrdinaryInitialBacking::Output(
                    binding,
                )) => Some((slot, *binding)),
                _ => None,
            })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn has_ordinary_private(&self) -> bool {
        self.initial_backings.iter().any(|entry| {
            matches!(
                entry,
                Some(crate::memory_control::ordinary_private::OrdinaryInitialBacking::Private(_))
            )
        })
    }

    pub(crate) fn initial_backings_complete(&self) -> bool {
        #[cfg(feature = "c4-memory-import")]
        {
            self.initial_backings.iter().all(Option::is_none)
        }
        #[cfg(not(feature = "c4-memory-import"))]
        {
            true
        }
    }
    pub(crate) const fn is_address_space_owned(&self) -> bool {
        matches!(
            self.logical_custody,
            OrdinaryCreatorLogicalCustody::AddressSpaceOwned
        )
    }
    pub(crate) const fn is_physically_closed(&self) -> bool {
        self.physical_closure.is_some()
    }
    pub(crate) const fn is_closing(&self) -> bool {
        self.closing
    }
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    /// Observation of the actual bound lifecycle owner, never a caller-selected grant.
    pub(crate) fn address_space_cleanup_exit(&self) -> Option<(ObjectRef, ExitOperationId)> {
        self.address_space_reclaim.map(|witness| (witness.process, witness.exit))
    }

    pub(crate) const fn address_space_object(&self) -> ObjectRef {
        ObjectRef {
            kind: HandleType::AddressSpace,
            slot: self.address_space.slot,
            generation: self.address_space.generation,
        }
    }
}

impl MemoryControlAuthority {
    /// Project the retained transaction itself; namespace admission must not overtake
    /// an older request whose original HS result is still unknown.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn has_pending_ordinary_initial_stack(&self) -> bool {
        self.ordinary_creator_operations.iter().flatten().any(|operation| {
            matches!(&operation.phase, OrdinaryCreatorOperationPhase::Created(lease)
                if lease.initial_stack.as_ref().is_some_and(|state| state.is_pending())
                    || lease.initial_backings.iter().flatten().any(|backing| matches!(backing,
                        crate::memory_control::ordinary_private::OrdinaryInitialBacking::Private(state)
                            if state.namespace_pending())))
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn retained_ordinary_initial_stack_pending(
        &self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<Option<bool>, KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        Ok(
            match &self.ordinary_creator_operations[slot]
                .as_ref()
                .unwrap()
                .phase
            {
                OrdinaryCreatorOperationPhase::Created(lease) => {
                    lease.initial_stack.as_ref().map(|state| state.is_pending())
                }
                OrdinaryCreatorOperationPhase::Reserved(_)
                | OrdinaryCreatorOperationPhase::ConsumedNoCreator(_)
                | OrdinaryCreatorOperationPhase::Transferred { .. } => None,
            },
        )
    }

    /// Validate the same current owner, LA, parent and target facts used by Begin, without
    /// allocating an AddressSpace. The returned identity is only a comparison value; it cannot
    /// recreate the move-only lease or authorize a later Begin by itself.
    pub(crate) fn preflight_ordinary_launch_identity<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        target: Option<(AssemblyRevision, PackageInstanceId)>,
        now: Deadline,
    ) -> Result<OrdinaryCreatorIdentity, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active
            || lifecycle.start_fact(active.start().process)? != active.start()
        {
            return Err(KernelStatus::StalePermit);
        }
        lifecycle.preflight_ordinary_creator(active, assembler, authority_handle, launch, target, now)
    }

    pub(crate) fn recheck_retained_ordinary_creator<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let retained = self.ordinary_creator_operations[slot].as_ref().unwrap().identity();
        let identity = self.preflight_ordinary_launch_identity(
            lifecycle,
            active,
            assembler,
            authority_handle,
            launch,
            Some((retained.assembly, retained.package_instance)),
            now,
        )?;
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        if entry.identity() != identity {
            return Err(KernelStatus::StalePermit);
        }
        let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
            return Err(KernelStatus::WrongState);
        };
        if lease.closing || lease.logical_custody != OrdinaryCreatorLogicalCustody::MmOwned {
            return Err(KernelStatus::WrongState);
        }
        lifecycle.validate_ordinary_creator_custody(lease)?;
        // Sealed-unbound calls can only replay original facts; every fresh
        // window/init/install entry independently requires Building. This keeps
        // a lost Seal result observable without reopening construction.
        if !matches!(
            lifecycle.ordinary_creator_progress(lease)?,
            OrdinaryCreatorProgress::Building | OrdinaryCreatorProgress::Unbound
        ) {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    pub(crate) fn rechecked_retained_ordinary_creator_inputs<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        now: Deadline,
    ) -> Result<(ObjectRef, RawHandle, LaunchOperationId, AddressSpaceId), KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        let identity = entry.identity();
        self.recheck_retained_ordinary_creator(
            lifecycle,
            active,
            key,
            identity.assembler,
            identity.authority_handle,
            identity.launch,
            now,
        )?;
        let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
            return Err(KernelStatus::WrongState);
        };
        Ok((
            identity.assembler,
            identity.authority_handle,
            identity.launch,
            lease.address_space,
        ))
    }

    /// Validate the exact original MM-owned, sealed-unbound target before publishing its
    /// result Move. No caller-provided MappingId or seal projection is trusted: the Start
    /// descriptor is decoded from canonical metadata and checked against the retained AS.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_ordinary_address_space_transfer<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: StartFact,
        invocation: ObjectRef,
        metadata: shared::memory_service::MmOrdinaryPreparedMetadata,
        now: Deadline,
    ) -> Result<OrdinaryAddressSpaceTransfer, KernelStatus> {
        if invocation.kind != HandleType::Invocation {
            return Err(KernelStatus::InvalidDescriptor);
        }
        metadata
            .validate()
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
            return Err(KernelStatus::WrongState);
        };
        let identity = lease.identity;
        if lease.logical_custody != OrdinaryCreatorLogicalCustody::MmOwned
            || lease.closing
            || assembler.process != identity.assembler
            || assembler.lifecycle_epoch != identity.assembler_epoch
            || lifecycle.start_fact(assembler.process)? != assembler
            || metadata.creator_key != key
            || metadata.address_space.slot() != lease.address_space.slot
            || metadata.address_space.generation() != lease.address_space.generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let (owner_key, owner_lease) = self
            .ordinary_address_space_owner(lease.address_space_object())?
            .ok_or(KernelStatus::StalePermit)?;
        if owner_key != key || owner_lease.identity != identity {
            return Err(KernelStatus::OperationDenied);
        }
        let descriptor = parse_start_prepare_words(&metadata.start_words)?;
        self.recheck_retained_ordinary_creator(
            lifecycle,
            active,
            key,
            identity.assembler,
            identity.authority_handle,
            identity.launch,
            now,
        )?;
        let LaunchAuthoritySlot::Occupied {
            scope,
            revocation_epoch,
            ..
        } = lifecycle.authorities[identity.authority.slot as usize]
        else {
            return Err(KernelStatus::StalePermit);
        };
        if !identity.matches_prepare(identity.authority, revocation_epoch, scope, descriptor)
            || scope.issuer != IssuerClass::Assembler
            || descriptor.abi_revision != scope.abi_revision
            || descriptor.execution_class != scope.execution_class
            || metadata.seal_generation == 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        lifecycle.validate_ordinary_creator_custody(lease)?;
        let as_slot = lifecycle.locate_address_space(lease.address_space)?;
        let AddressSpaceSlot::InitialLayoutSealed {
            creator: Some(found),
            root,
            layout,
            ..
        } = &lifecycle.address_spaces[as_slot]
        else {
            return Err(KernelStatus::WrongState);
        };
        if *found != identity
            || layout.seal.generation != metadata.seal_generation
            || layout.seal.layout_generation != metadata.layout_generation
            || !identity.matches_seal(layout.seal)
        {
            return Err(KernelStatus::StalePermit);
        }
        let plan = InitialThreadPlan {
            entry: descriptor.entry,
            entry_offset: descriptor.entry_offset,
            stack: descriptor.stack,
            initial_sp_offset: descriptor.initial_sp_offset,
            tls: descriptor.tls,
            tls_offset: descriptor.tls_offset,
            execution_class: descriptor.execution_class,
            layout_seal_generation: layout.seal.generation,
            layout_seal_digest: initial_layout_seal_digest(&layout.seal),
            pager: layout.seal.pager,
        };
        // Reuse Start's exact seal, record and real-PTE checks; metadata cannot choose a
        // weaker Entry/SP/TLS interpretation than the original StartPrepare path.
        lifecycle.validate_layout_snapshot(layout, *root, &plan, identity.launch)?;
        Ok(OrdinaryAddressSpaceTransfer {
            key,
            identity,
            address_space: lease.address_space,
            invocation,
            initial_layout_seal_digest: plan.layout_seal_digest,
        })
    }

    /// Consume the original MM custody only after the real IPC result publication committed
    /// exactly the two original StartPrepare handles on this invocation.
    pub(crate) fn commit_ordinary_address_space_transfer(
        &mut self,
        transfer: OrdinaryAddressSpaceTransfer,
        published: &crate::capability::PublishedResultAttachments,
    ) {
        assert_ne!(transfer.key, 0);
        assert_eq!(published.invocation(), transfer.invocation);
        assert_eq!(published.count(), 2);
        let entry = self
            .ordinary_creator_operations
            .iter_mut()
            .flatten()
            .find(|entry| entry.key == transfer.key)
            .expect("preflighted original creator operation remains retained");
        assert_eq!(entry.identity(), transfer.identity);
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            unreachable!("preflighted transfer retains its created lease")
        };
        assert_eq!(lease.address_space, transfer.address_space);
        assert_eq!(
            lease.logical_custody,
            OrdinaryCreatorLogicalCustody::MmOwned
        );
        assert!(!lease.closing);
        lease.logical_custody = OrdinaryCreatorLogicalCustody::AddressSpaceOwned;
        lease.transferred_seal_digest = Some(transfer.initial_layout_seal_digest);
    }

    /// Bounded same-lease lookup for the original AddressSpace object owner route.
    pub(crate) fn ordinary_address_space_owner(
        &self,
        object: ObjectRef,
    ) -> Result<Option<(u64, &OrdinaryCreatorLease)>, KernelStatus> {
        if object.kind != HandleType::AddressSpace || object.generation == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut found = None;
        for entry in self.ordinary_creator_operations.iter().flatten() {
            let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
                continue;
            };
            if lease.address_space_object() == object {
                if found.is_some() {
                    return Err(KernelStatus::OperationDenied);
                }
                found = Some((entry.key, lease));
            }
        }
        Ok(found)
    }

    /// Join the original live AS owner to the exact MM Ready fact retained by the ledger.
    /// Revoking retains physical lineage for terminal-only work after MM death; it grants no
    /// fresh MemoryControl operation. Runtime must separately prove generation/user execution
    /// admission and the current publication/VM tuple before restoring this child.
    pub(crate) fn preflight_ordinary_execution_owner<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        start: &StartFact,
        expected: ActiveMemoryControlFact,
    ) -> Result<MemoryControlPhase, KernelStatus> {
        let object = ObjectRef::new(HandleType::AddressSpace,
            start.address_space.slot, start.address_space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let (_, lease) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        lifecycle.preflight_ordinary_live_execution(lease, start)?;
        if lease.identity.memory_control != expected.object()
            || lease.identity.control_epoch != expected.control_epoch()
            || lease.identity.mm != expected.start().process
            || lease.identity.mm_epoch != expected.start().lifecycle_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        match self.phase() {
            MemoryControlPhase::Active => {
                if self.active_fact(expected.object(), expected.start())? != expected {
                    return Err(KernelStatus::StalePermit);
                }
                Ok(MemoryControlPhase::Active)
            }
            MemoryControlPhase::Revoking => {
                self.prepare_d90_revocation(expected, true)?;
                Ok(MemoryControlPhase::Revoking)
            }
            MemoryControlPhase::Minted | MemoryControlPhase::Prepared => Err(KernelStatus::WrongState),
            MemoryControlPhase::Vacant | MemoryControlPhase::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    /// Read an unstarted target through its original permit and unique physical lease.
    /// The Process selector is already authenticated by Runtime; it grants no fresh operation.
    pub(crate) fn preflight_ordinary_unstarted_owner<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        process: ObjectRef,
        space: AddressSpaceId,
        expected: ActiveMemoryControlFact,
    ) -> Result<(), KernelStatus> {
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let (key, lease) = self
            .ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        self.retained_ordinary_slot(expected, key)?;
        lifecycle.preflight_ordinary_unstarted_owner(lease, process)
    }

    #[cfg(test)]
    pub(crate) fn ordinary_creator_authority_for_test(&self, object: ObjectRef) -> ObjectRef {
        self.ordinary_address_space_owner(object)
            .unwrap()
            .unwrap()
            .1
            .identity
            .authority
    }

    #[cfg(test)]
    pub(crate) fn replace_ordinary_control_epoch_for_test(
        &mut self,
        object: ObjectRef,
        epoch: u64,
    ) -> u64 {
        let (key, _) = self.ordinary_address_space_owner(object).unwrap().unwrap();
        let entry = self
            .ordinary_creator_operations
            .iter_mut()
            .flatten()
            .find(|entry| entry.key == key)
            .unwrap();
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            panic!()
        };
        core::mem::replace(&mut lease.identity.control_epoch, epoch)
    }

    /// Terminal provenance uses the same original operation and retained MM incarnation;
    /// it grants no fresh LA/Permit/MM operation and does not require a Live child.
    pub(crate) fn preflight_ordinary_termination_owner<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        termination: TerminationFact,
        expected: ActiveMemoryControlFact,
    ) -> Result<(), KernelStatus> {
        let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let (key, lease) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        self.retained_ordinary_slot(expected, key)?;
        lifecycle.preflight_ordinary_terminal_payload(lease, key, termination)
    }

    pub(crate) fn ordinary_address_space_revocation(
        &self,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        let (_, lease) = self
            .ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        if lease.physical_closure.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        Ok(RevocationStamp::new(0, 0))
    }

    pub(crate) fn preflight_ordinary_address_space_reference_release(
        &self,
        object: ObjectRef,
        count: u32,
    ) -> Result<(), KernelStatus> {
        if count != 1 {
            return Err(KernelStatus::OperationDenied);
        }
        let (_, lease) = self
            .ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        if lease.physical_closure.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Infallible half paired with the exact-reference preflight; this is only a monotonic
    /// cancellation trigger and performs no refund, MM settlement or D90 closure itself.
    pub(crate) fn release_ordinary_address_space_reference(&mut self, object: ObjectRef) {
        assert_eq!(object.kind, HandleType::AddressSpace);
        let mut found = None;
        for (slot, entry) in self.ordinary_creator_operations.iter().enumerate() {
            let Some(entry) = entry else { continue };
            let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
                continue;
            };
            if lease.address_space_object() == object {
                assert!(
                    found.replace(slot).is_none(),
                    "AddressSpace has unique original lease"
                );
            }
        }
        let slot = found.expect("preflighted exact AddressSpace owner remains retained");
        let entry = self.ordinary_creator_operations[slot].as_mut().unwrap();
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            unreachable!()
        };
        assert!(lease.physical_closure.is_none());
        lease.closing = true;
    }

    /// Select only real owner-triggered cleanup. MM death and MM Cancel do not
    /// select an AddressSpace-owned live payload through this entry.
    pub(crate) fn next_ordinary_address_space_cleanup(&self) -> Option<ObjectRef> {
        self.ordinary_creator_operations.iter().flatten().find_map(|entry| {
            let OrdinaryCreatorOperationPhase::Created(lease) = &entry.phase else {
                return None;
            };
            let awaiting_d90 = lease.address_space_reclaim.is_some()
                && lease.initial_backings_complete() && !lease.is_physically_closed();
            (lease.is_address_space_owned() && lease.closing && !awaiting_d90)
                .then_some(lease.address_space_object())
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn detach_retained_ordinary_start_failed<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize,
        const FT: usize, const FA: usize, const FV: usize,
        const RP: usize, const RA: usize,
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        object: ObjectRef,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<(), KernelStatus> {
        let (key, _) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        let entry = self.ordinary_creator_operations.iter_mut().flatten()
            .find(|entry| entry.key == key).ok_or(KernelStatus::StalePermit)?;
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            return Err(KernelStatus::WrongState);
        };
        lifecycle.detach_ordinary_start_failed_owner(lease, key, objects, fault, resident)
    }

    pub(crate) fn bind_retained_ordinary_address_space_reclaim<
        const P: usize, const T: usize, const Q: usize, const H: usize,
        const AS: usize, const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let (key, _) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        let entry = self.ordinary_creator_operations.iter_mut().flatten()
            .find(|entry| entry.key == key).ok_or(KernelStatus::StalePermit)?;
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            return Err(KernelStatus::WrongState);
        };
        lifecycle.bind_ordinary_address_space_reclaim(lease)
    }

    /// Borrow the one original payload for mechanical owner cleanup, without
    /// making its old MM selector authorized again. The runtime holds its unique
    /// mutation gate throughout; the callback performs only physical cleanup and
    /// must not admit another namespace operation while this slot is borrowed.
    /// Every ordinary Result, including WouldBlock, returns the same payload.
    pub(crate) fn with_retained_ordinary_creator<R>(
        &mut self,
        object: ObjectRef,
        drive: impl FnOnce(&mut Self, u64, &mut OrdinaryCreatorLease)
            -> Result<R, KernelStatus>,
    ) -> Result<R, KernelStatus> {
        let (key, lease) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        if !lease.is_address_space_owned() || !lease.closing {
            return Err(KernelStatus::WrongState);
        }
        let slot = self.ordinary_creator_operations.iter()
            .position(|entry| entry.as_ref().is_some_and(|entry| entry.key == key))
            .ok_or(KernelStatus::StalePermit)?;
        let mut entry = self.ordinary_creator_operations[slot].take().unwrap();
        let OrdinaryCreatorOperationPhase::Created(lease) = &mut entry.phase else {
            unreachable!("exact original AS owner selected a created payload")
        };
        let result = drive(self, key, lease);
        assert!(self.ordinary_creator_operations[slot].is_none(),
            "mechanical owner cleanup cannot allocate its borrowed namespace slot");
        self.ordinary_creator_operations[slot] = Some(entry);
        result
    }

    /// The kernel owner may relinquish a physically closed AS payload without a
    /// now-unauthorized MM Acknowledge. A still-live transferred lease never passes.
    pub(crate) fn retire_closed_ordinary_address_space(
        &mut self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let (key, lease) = self.ordinary_address_space_owner(object)?
            .ok_or(KernelStatus::StalePermit)?;
        if !lease.is_address_space_owned() || !lease.closing
            || !lease.is_physically_closed() || !lease.initial_backings_complete()
        {
            return Err(KernelStatus::WouldBlock);
        }
        #[cfg(feature = "c4-memory-import")]
        if lease.initial_stack.as_ref().is_some_and(|state| !state.is_acknowledged()) {
            return Err(KernelStatus::WouldBlock);
        }
        let slot = self.ordinary_creator_operations.iter()
            .position(|entry| entry.as_ref().is_some_and(|entry| entry.key == key))
            .ok_or(KernelStatus::StalePermit)?;
        let entry = self.ordinary_creator_operations[slot].as_mut().unwrap();
        let identity = entry.identity();
        entry.phase = OrdinaryCreatorOperationPhase::Transferred {
            identity, address_space: AddressSpaceId::new(object.slot, object.generation)
                .expect("original owner lookup fixed a nonzero AS generation"),
        };
        entry.acknowledged = true;
        Ok(())
    }

    /// Host fixture entry for the original linear AS custody core. Production creates only
    /// through retained Begin below, so a consumed NoCreator cannot bypass its original owner.
    #[cfg(test)]
    pub(crate) fn begin_ordinary_launch_address_space<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
        self.preflight_ordinary_launch_identity(
            lifecycle,
            active,
            assembler,
            authority_handle,
            launch,
            None,
            now,
        )?;
        lifecycle.begin_ordinary_creator(active, assembler, authority_handle, launch, now)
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
    #[cfg(test)]
    fn begin_ordinary_creator(
        &mut self,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
        let identity =
            self.preflight_ordinary_creator(active, assembler, authority_handle, launch, None, now)?;
        self.preflight_ordinary_creator_first_allocation(identity)?;
        self.allocate_ordinary_creator(identity)
    }

    fn allocate_ordinary_creator(
        &mut self,
        identity: OrdinaryCreatorIdentity,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
        let object = self.address_space_begin()?;
        let AddressSpaceSlot::Building { creator, .. } =
            &mut self.address_spaces[object.slot as usize]
        else {
            unreachable!("fresh AddressSpace is Building");
        };
        *creator = Some(identity);
        Ok(OrdinaryCreatorLease {
            identity,
            physical_closure: None,
            logical_custody: OrdinaryCreatorLogicalCustody::MmOwned,
            transferred_seal_digest: None,
            address_space_reclaim: None,
            closing: false,
            #[cfg(feature = "c4-memory-import")]
            initial_stack: None,
            #[cfg(feature = "c4-memory-import")]
            initial_backings: [const { None }; MAX_LAYOUT_MAPPINGS],
            address_space: AddressSpaceId::new(object.slot, object.generation).unwrap(),
        })
    }

    fn preflight_ordinary_creator(
        &self,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        target: Option<(AssemblyRevision, PackageInstanceId)>,
        now: Deadline,
    ) -> Result<OrdinaryCreatorIdentity, KernelStatus> {
        let assembler_start = self.start_fact(assembler)?;
        if assembler == active.start().process {
            return Err(KernelStatus::OperationDenied);
        }
        let capability = *self.handles(assembler)?.resolve(
            authority_handle,
            HandleType::LaunchAuthority,
            Rights::NONE,
        )?;
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self.locate_launch_authority(capability.object)?;
        let (scope, authority_epoch) = match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                scope,
                revocation_epoch,
                ..
            } => (scope, revocation_epoch),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let (assembly, package_instance, parent) = match scope.subject {
            ExecutionSubject::System { assembly, package_instance } => {
                if target.is_some_and(|metadata| metadata != (assembly, package_instance)) {
                    return Err(KernelStatus::OperationDenied);
                }
                let parent = self.system_launch_parent(capability.object)
                    .ok_or(KernelStatus::OperationDenied)?;
                self.system_launch_issuer_revocation(assembler, parent.issuer())?;
                self.preflight_system_launch_charge(Some(parent), 0, 0)?;
                (assembly, package_instance, Some(parent))
            }
            ExecutionSubject::User(_) => {
                if !matches!(assembler_start.context.subject, ExecutionSubject::BootRoot { .. })
                    || self.system_launch_parent(capability.object).is_some()
                { return Err(KernelStatus::OperationDenied); }
                let (assembly, package_instance) = target.ok_or(KernelStatus::InvalidDescriptor)?;
                (assembly, package_instance, None)
            }
            ExecutionSubject::BootRoot { .. } => return Err(KernelStatus::OperationDenied),
        };
        if scope.issuer != IssuerClass::Assembler
            || scope.workspace != assembler_start.context.workspace
            || scope.deadline.clock_epoch != now.clock_epoch
            || now.ticks >= scope.deadline.ticks
        {
            return Err(KernelStatus::OperationDenied);
        }
        let identity = OrdinaryCreatorIdentity {
            memory_control: active.object(),
            control_epoch: active.control_epoch(),
            mm: active.start().process,
            mm_epoch: active.start().lifecycle_epoch,
            assembler,
            assembler_epoch: assembler_start.lifecycle_epoch,
            authority: capability.object,
            authority_handle,
            authority_epoch,
            parent,
            subject: scope.subject,
            launch,
            assembly,
            workspace: scope.workspace,
            package_instance,
        };
        Ok(identity)
    }

    fn preflight_ordinary_creator_first_allocation(
        &self,
        identity: OrdinaryCreatorIdentity,
    ) -> Result<(), KernelStatus> {
        // The same operation cannot allocate a second target while the first retains custody.
        if self.address_spaces.iter().any(|space| match space {
            AddressSpaceSlot::Building {
                creator: Some(found),
                ..
            }
            | AddressSpaceSlot::InitialLayoutSealed {
                creator: Some(found),
                ..
            } => found.authority == identity.authority && found.launch == identity.launch,
            AddressSpaceSlot::DetachPrepared { reclaim }
            | AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. } => matches!(reclaim.owner,
                AddressSpaceReclaimOwner::OrdinaryCreator(found)
                if found.authority == identity.authority && found.launch == identity.launch),
            _ => false,
        }) || self.launch_operation_in_use(identity.authority, identity.launch)
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        Ok(())
    }

    fn ordinary_creator_namespace_retired(&self, identity: OrdinaryCreatorIdentity) -> bool {
        match self.authorities.get(identity.authority.slot as usize) {
            Some(LaunchAuthoritySlot::Vacant { next_generation }) => {
                *next_generation > identity.authority.generation
            }
            Some(LaunchAuthoritySlot::Retired) => true,
            Some(
                LaunchAuthoritySlot::Occupied { generation, .. }
                | LaunchAuthoritySlot::SystemIssuer { generation, .. }
                | LaunchAuthoritySlot::BootReserved { generation, .. }
                | LaunchAuthoritySlot::BootIssuerReserved { generation, .. },
            ) => *generation > identity.authority.generation,
            None => false,
        }
    }

    /// The held original lease survives MM/assembler death and deadline expiry. Cleanup must
    /// not require a new Active/Live provider, but must still prove exact unmoved AS custody.
    pub(crate) fn validate_ordinary_creator_custody(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space(lease.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                creator: Some(found),
                ..
            }
            | AddressSpaceSlot::InitialLayoutSealed {
                creator: Some(found),
                ..
            } if found == lease.identity => Ok(()),
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    /// Locate only the actual ordinary permit's retained target AS. `None` is the original
    /// permit's target-finalized fact, not evidence that an undelivered request was cleaned.
    /// The caller must already own the exact raw observation or original IPC custody.
    pub(crate) fn ordinary_start_permit_retained_space(
        &self,
        permit: ObjectRef,
    ) -> Result<Option<AddressSpaceId>, KernelStatus> {
        self.ordinary_start_permit_retained_space_with_coordinator(permit, None)
    }

    /// Internal projection after the caller proves the exact source/coordinator custody.
    pub(super) fn ordinary_start_permit_retained_space_with_coordinator(
        &self,
        permit: ObjectRef,
        expected_coordinator: Option<ObjectRef>,
    ) -> Result<Option<AddressSpaceId>, KernelStatus> {
        let slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        let space = match self.permits[slot] {
            PermitSlot::Prepared {
                issuer: issuer @ PermitIssuer::Assembler { .. }, process, lifecycle_epoch,
                boot_observation: BootPermitObservation::Ordinary, coordinator,
                address_space, context, plan, abi_revision, ..
            } if coordinator == expected_coordinator => {
                let process_slot = self.locate_process(process)?;
                if matches!(context.subject, ExecutionSubject::BootRoot { .. })
                    || !context.subject.matches_issuer(issuer, context.package_instance)
                    || !matches!(self.processes[process_slot], ProcessSlot::Prepared {
                        generation, lifecycle_epoch: epoch, image, permit: Some(found),
                    } if generation == process.generation && epoch == lifecycle_epoch
                        && found == permit && image.address_space == address_space
                        && image.context == context && image.plan == plan
                        && image.abi_revision == abi_revision)
                { return Err(KernelStatus::StalePermit); }
                address_space
            }
            PermitSlot::Consumed {
                fact, observation_open: true, target_finalized, ..
            } if matches!(fact.issuer, PermitIssuer::Assembler { .. })
                && !matches!(fact.context.subject, ExecutionSubject::BootRoot { .. }) =>
            {
                self.preflight_ordinary_start_permit_terminal_release(permit)?;
                if target_finalized { return Ok(None); }
                fact.address_space
            }
            PermitSlot::Aborted {
                issuer: issuer @ PermitIssuer::Assembler { .. }, process, launch,
                lifecycle_epoch, observation_open: true, target_finalized, ..
            } => {
                if target_finalized {
                    self.preflight_ordinary_start_permit_terminal_release(permit)?;
                    return Ok(None);
                }
                let process_slot = self.locate_process(process)?;
                match self.processes[process_slot] {
                    ProcessSlot::StartFailed {
                        generation, lifecycle_epoch: epoch, launch: Some(found_launch),
                        address_space: Some(space), context: Some(context), ..
                    } if generation == process.generation && epoch == lifecycle_epoch
                        && found_launch == launch
                        && context.subject.matches_issuer(issuer, context.package_instance)
                        && !matches!(context.subject, ExecutionSubject::BootRoot { .. }) => space,
                    ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. } => {
                        self.preflight_ordinary_start_permit_terminal_release(permit)?;
                        exit.termination.address_space.ok_or(KernelStatus::StalePermit)?
                    }
                    _ => return Err(KernelStatus::StalePermit),
                }
            }
            _ => return Err(KernelStatus::OperationDenied),
        };
        self.locate_address_space(space)?;
        Ok(Some(space))
    }

    /// Bind a retained original lease to the actual ordinary PermitSlot, rather than treating
    /// a Process/AS selector as ordinary provenance. Cleanup uses captured identities and does
    /// not authorize a new action through the current LA, assembler or parent revocation.
    /// Finalized/reclaimed targets require the separate captured terminal-observation proof.
    pub(crate) fn validate_ordinary_start_permit_retained_owner(
        &self,
        lease: &OrdinaryCreatorLease,
        permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        self.validate_ordinary_start_permit_retained_owner_with_coordinator(lease, permit, None)
    }

    /// The exact source observation and complete staged pair are checked before selecting
    /// the retained original AS. Cleanup does not reauthorize its historical LaunchAuthority.
    pub(crate) fn ordinary_start_permit_owned_retained_space(
        &self,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<Option<AddressSpaceId>, KernelStatus> {
        let coordinator = self.ordinary_start_permit_owned_coordinator(owner, permit)?;
        self.ordinary_start_permit_retained_space_with_coordinator(permit, coordinator)
    }

    pub(crate) fn validate_ordinary_start_permit_owned_retained_owner(
        &self,
        lease: &OrdinaryCreatorLease,
        owner: ObjectRef,
        permit: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let coordinator = self.ordinary_start_permit_owned_coordinator(owner, permit)?;
        self.validate_ordinary_start_permit_retained_owner_with_coordinator(lease, permit, coordinator)
    }

    fn validate_ordinary_start_permit_retained_owner_with_coordinator(
        &self,
        lease: &OrdinaryCreatorLease,
        permit: ObjectRef,
        expected_coordinator: Option<ObjectRef>,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || lease.is_physically_closed()
            || self.ordinary_start_permit_retained_space_with_coordinator(permit, expected_coordinator)? != Some(lease.address_space)
        { return Err(KernelStatus::StalePermit); }
        let seal_digest = lease.transferred_seal_digest.ok_or(KernelStatus::StalePermit)?;
        let space_slot = self.locate_address_space(lease.address_space)?;
        let (process, detached) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { process, layout, .. }
            | AddressSpaceSlot::Live { process, layout, .. }
            | AddressSpaceSlot::Frozen { process, layout, .. } => {
                if !lease.identity.matches_seal(layout.seal)
                    || initial_layout_seal_digest(&layout.seal) != seal_digest
                { return Err(KernelStatus::StalePermit); }
                (process, false)
            }
            AddressSpaceSlot::DetachPrepared { reclaim }
            | AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. } => {
                let held = lease.address_space_reclaim.ok_or(KernelStatus::StalePermit)?;
                if reclaim.address_space != lease.address_space
                    || reclaim.lifecycle_identity() != Some((held.process, held.exit,
                        held.lifecycle_epoch))
                    || reclaim.layout_binding_digest != seal_digest
                    || reclaim.prepare_digest == [0; 32]
                    || reclaim.prepare_digest != held.prepare_digest
                    || held.unpublished.is_some_and(|rollback| rollback.permit != permit)
                    || !reclaim.matches_termination(held.process, held.exit,
                        self.termination_fact(held.process)?)
                { return Err(KernelStatus::StalePermit); }
                (held.process, true)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let context = lease.identity.target();
        let bound_context = BoundExecutionContext {
            process, subject: context.subject, workspace: context.workspace,
            package_instance: context.package_instance,
        };
        let expected_issuer = PermitIssuer::Assembler { assembly: lease.identity.assembly };
        let permit_slot = self.locate_permit(permit).map_err(map_permit_locate_error)?;
        match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer, process: found, launch, authority, authority_generation,
                system_parent, revocation_epoch, address_space, context: found_context,
                plan, ..
            } if !detached && found == process && issuer == expected_issuer
                && launch == lease.identity.launch && authority == lease.identity.authority
                && authority_generation.raw() == u64::from(lease.identity.authority.generation)
                && revocation_epoch == lease.identity.authority_epoch
                && system_parent == lease.identity.parent
                && address_space == lease.address_space && found_context == context
                && plan.layout_seal_digest == seal_digest
                && matches!(self.address_spaces[space_slot], AddressSpaceSlot::DraftBound { .. }) => {}
            PermitSlot::Consumed {
                fact, authority, system_parent, revocation_epoch,
                observation_open: true, target_finalized: false, ..
            } if fact.process == process && fact.issuer == expected_issuer
                && fact.launch == lease.identity.launch && authority == lease.identity.authority
                && revocation_epoch == lease.identity.authority_epoch
                && system_parent == lease.identity.parent
                && fact.address_space == lease.address_space && fact.context == bound_context
                && fact.initial_layout_seal_digest == seal_digest
                && (detached || matches!(self.address_spaces[space_slot],
                    AddressSpaceSlot::Live { .. } | AddressSpaceSlot::Frozen { .. })) => {}
            PermitSlot::Aborted {
                process: found, issuer, launch, lifecycle_epoch, authority, system_parent,
                revocation_epoch, observation_open: true, target_finalized: false, ..
            } if found == process && issuer == expected_issuer
                && launch == lease.identity.launch && authority == lease.identity.authority
                && revocation_epoch == lease.identity.authority_epoch
                && system_parent == lease.identity.parent
                && (detached || matches!(self.address_spaces[space_slot],
                    AddressSpaceSlot::DraftBound { .. })) =>
            {
                let process_slot = self.locate_process(process)?;
                match self.processes[process_slot] {
                    ProcessSlot::StartFailed { lifecycle_epoch: epoch, context: Some(found), .. }
                        if epoch == lifecycle_epoch && found == context => {}
                    ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. }
                        if exit.termination.lifecycle_epoch == lifecycle_epoch
                            && exit.termination.context == Some(bound_context)
                            && exit.termination.address_space == Some(lease.address_space) => {}
                    _ => return Err(KernelStatus::StalePermit),
                }
            }
            _ => return Err(KernelStatus::StalePermit),
        }
        Ok(())
    }

    /// Locate the permit from original authority state, never from a client parameter.
    /// Bare StartFailed is the typed abort/Term intermediate state inside the same gate.
    fn preflight_ordinary_unstarted_owner(
        &self,
        lease: &OrdinaryCreatorLease,
        process: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_process(process)?;
        let permit = match self.processes[slot] {
            ProcessSlot::Prepared {
                permit: Some(permit),
                ..
            } => {
                let permit_slot = self
                    .locate_permit(permit)
                    .map_err(map_permit_locate_error)?;
                if !matches!(self.permits[permit_slot], PermitSlot::Prepared { process: target, .. }
                    if target == process)
                {
                    return Err(KernelStatus::StalePermit);
                }
                permit
            }
            ProcessSlot::StartFailed { .. } => {
                let mut found = None;
                for (index, permit) in self.permits.iter().enumerate() {
                    if let PermitSlot::Aborted {
                        generation,
                        process: target,
                        target_finalized: false,
                        ..
                    } = permit
                    {
                        if *target != process {
                            continue;
                        }
                        if found.is_some() {
                            return Err(KernelStatus::StalePermit);
                        }
                        found = Some(
                            ObjectRef::new(HandleType::StartPermit, index as u32, *generation)
                                .ok_or(KernelStatus::StalePermit)?,
                        );
                    }
                }
                found.ok_or(KernelStatus::StalePermit)?
            }
            _ => return Err(KernelStatus::WrongState),
        };
        self.validate_ordinary_start_permit_retained_owner(lease, permit)
    }

    #[cfg(test)]
    pub(crate) fn replace_ordinary_prepared_permit_process_for_test(
        &mut self,
        process: ObjectRef,
        target: ObjectRef,
    ) -> ObjectRef {
        let slot = self.locate_process(process).unwrap();
        let ProcessSlot::Prepared {
            permit: Some(permit),
            ..
        } = self.processes[slot]
        else {
            panic!("only an original Prepared binding")
        };
        let index = self.locate_permit(permit).unwrap();
        let PermitSlot::Prepared {
            process: original, ..
        } = &mut self.permits[index]
        else {
            panic!("only an original Prepared permit")
        };
        core::mem::replace(original, target)
    }

    #[cfg(test)]
    pub(crate) fn replace_ordinary_unstarted_epoch_for_test(
        &mut self,
        process: ObjectRef,
        epoch: LifecycleEpoch,
    ) -> LifecycleEpoch {
        let slot = self.locate_process(process).unwrap();
        match &mut self.processes[slot] {
            ProcessSlot::Prepared {
                lifecycle_epoch, ..
            }
            | ProcessSlot::StartFailed {
                lifecycle_epoch, ..
            } => core::mem::replace(lifecycle_epoch, epoch),
            _ => panic!("only an original unstarted process"),
        }
    }

    /// Prove this original transferred backing owner still belongs to the exact live child.
    /// This is physical provenance, not a fresh launch grant: a closed Permit observation,
    /// expired LA, or dead creator cannot change the already committed child's identity.
    /// Runtime separately joins the original control/MM incarnation to generation health
    /// and current scheduler/VM publication. MM need not remain Live for an Unhealthy
    /// child's terminal-only exit. Do not rescan immutable mappings or Fault views.
    pub(crate) fn preflight_ordinary_live_execution(
        &self,
        lease: &OrdinaryCreatorLease,
        start: &StartFact,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || lease.is_closing() || lease.is_physically_closed()
            || lease.address_space_reclaim.is_some()
            || start.address_space != lease.address_space
            || self.start_fact_ref(start.process)? != start
        {
            return Err(KernelStatus::StalePermit);
        }
        let context = lease.identity.target();
        if start.issuer != (PermitIssuer::Assembler { assembly: lease.identity.assembly })
            || start.launch != lease.identity.launch
            || start.context != (BoundExecutionContext {
                process: start.process,
                subject: context.subject,
                workspace: context.workspace,
                package_instance: context.package_instance,
            })
            || lease.transferred_seal_digest != Some(start.initial_layout_seal_digest)
        {
            return Err(KernelStatus::StalePermit);
        }
        let space_slot = self.locate_address_space(lease.address_space)?;
        let layout = match &self.address_spaces[space_slot] {
            AddressSpaceSlot::Live { process, layout, .. } if *process == start.process => layout,
            _ => return Err(KernelStatus::StalePermit),
        };
        if !lease.identity.matches_seal(layout.seal)
            || !matches!(layout.seal.pager, InitialPagerMode::ServicePager(pager)
                if pager.address_space == lease.address_space && pager.pager == lease.identity.mm)
            || initial_layout_seal_digest(&layout.seal) != start.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let thread_slot = self.locate_thread(start.thread)?;
        if !matches!(self.threads[thread_slot], ThreadSlot::Ready {
            generation, process, execution_class: ExecutionClass::NativeRv64Integer,
        } if generation == start.thread.generation && process == start.process)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Authenticate a real exit against the transferred payload before IPC/Device or D130.
    /// Closed observations and revoked launch grants cannot erase physical ownership.
    fn preflight_ordinary_terminal_payload(
        &self,
        lease: &OrdinaryCreatorLease,
        key: u64,
        termination: TerminationFact,
    ) -> Result<(), KernelStatus> {
        let context = lease.identity.target();
        if !lease.is_address_space_owned() || lease.is_physically_closed()
            || termination.address_space != Some(lease.address_space)
            || termination.context != Some(BoundExecutionContext {
                process: termination.process, subject: context.subject,
                workspace: context.workspace, package_instance: context.package_instance,
            })
            || self.termination_fact(termination.process)? != termination
        { return Err(KernelStatus::StalePermit); }
        let slot = self.locate_address_space(lease.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound { process, .. }
                if termination.cause == TerminationCause::StartFailed && process == termination.process => {
                self.ordinary_start_failed_reclaim(lease, key)?;
            }
            AddressSpaceSlot::Frozen { process, layout, .. }
                if termination.cause != TerminationCause::StartFailed && process == termination.process =>
            {
                if !lease.identity.matches_seal(layout.seal)
                    || lease.transferred_seal_digest != Some(initial_layout_seal_digest(&layout.seal))
                    || !matches!(layout.seal.pager, InitialPagerMode::ServicePager(pager)
                        if pager.address_space == lease.address_space && pager.pager == lease.identity.mm)
                { return Err(KernelStatus::StalePermit); }
            }
            AddressSpaceSlot::DetachPrepared { reclaim }
            | AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. } => {
                let held = lease.address_space_reclaim.ok_or(KernelStatus::StalePermit)?;
                if !lease.closing || held.process != termination.process
                    || held.exit != termination.exit || held.lifecycle_epoch != termination.lifecycle_epoch
                    || reclaim.address_space != lease.address_space
                    || reclaim.prepare_digest == [0; 32] || reclaim.prepare_digest != held.prepare_digest
                    || lease.transferred_seal_digest != Some(reclaim.layout_binding_digest)
                    || !reclaim.matches_termination(termination.process, termination.exit, termination)
                { return Err(KernelStatus::StalePermit); }
            }
            _ => return Err(KernelStatus::StalePermit),
        }
        Ok(())
    }

    /// Consume only the original assembler's authoritative local table. The legacy external
    /// table entry cannot bypass this caller lineage for an AS with creator custody.
    pub(crate) fn start_prepare_ordinary_creator(
        &mut self,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        words: &[u64],
        address_space_handle: RawHandle,
        now: Deadline,
    ) -> Result<PreparedLaunch, KernelStatus> {
        self.start_fact(assembler)?;
        let capability = *self.handles(assembler)?.resolve(
            authority_handle,
            HandleType::LaunchAuthority,
            Rights::NONE,
        )?;
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        self.start_prepare_core::<H>(
            None,
            Some(assembler),
            capability.object,
            words,
            address_space_handle,
            TransferMode::Move,
            now,
        )
    }

    /// Bind an already-preflighted ordinary StartCommit to the exact view set
    /// retained before StartPrepare consumed the original AddressSpace handle.
    /// A duplicate Commit uses its retained StartFact and publishes nothing again.
    pub(crate) fn preflight_ordinary_start_views<const FT: usize, const FAS: usize>(
        &self,
        plan: &CommitPlan,
        lease: &OrdinaryCreatorLease,
        key: u64,
        fault: &FaultDispatchAuthority<FT, FAS, MAX_LAYOUT_MAPPINGS>,
    ) -> Result<Option<crate::fault::PreparedOrdinaryInitialPublish<MAX_LAYOUT_MAPPINGS>>, KernelStatus> {
        let pending = match &plan.inner {
            CommitPlanInner::AlreadyCommitted(fact) => {
                if fact.address_space != lease.address_space
                    || lease.transferred_seal_digest != Some(fact.initial_layout_seal_digest)
                { return Err(KernelStatus::StalePermit); }
                return Ok(None);
            }
            CommitPlanInner::Pending(pending) => pending,
        };
        if !lease.is_address_space_owned() || lease.is_closing() || key == 0
            || pending.address_space != lease.address_space
            || pending.launch != lease.identity.launch
            || pending.authority != lease.identity.authority
            || pending.revocation_epoch != lease.identity.authority_epoch
            || pending.issuer != (PermitIssuer::Assembler { assembly: lease.identity.assembly })
            || pending.context != lease.identity.target()
            || lease.transferred_seal_digest != Some(pending.plan.layout_seal_digest)
        { return Err(KernelStatus::StalePermit); }
        let slot = self.locate_address_space(lease.address_space)?;
        let layout = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound { layout, process, .. }
                if process == pending.process => layout,
            _ => return Err(KernelStatus::StalePermit),
        };
        if !lease.identity.matches_seal(layout.seal)
            || initial_layout_seal_digest(&layout.seal) != pending.plan.layout_seal_digest
        { return Err(KernelStatus::StalePermit); }
        let owner = OrdinaryInitialViewOwner {
            identity_digest: lease.identity.digest(), address_space: lease.address_space,
            layout_generation: layout.seal.layout_generation, operation_key: key,
        };
        fault.preflight_publish_ordinary_initial_views(
            owner,
            ThreadKey::new(pending.thread.slot, pending.thread.generation)
                .ok_or(KernelStatus::StalePermit)?,
            pending.process, pending.epoch,
            crate::fault::FaultOrigin {
                subject: pending.context.subject,
                workspace: pending.context.workspace.workspace,
                package_instance: pending.context.package_instance,
            },
        ).map(Some)
    }

    /// Identity for the original resident transactions, minted only from retained custody and
    /// the exact immutable seal. This key is not a Process/Exit or a Native cancellation grant.
    pub(crate) fn ordinary_creator_teardown_key(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<ResidentTeardownKey, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let slot = lease.address_space.slot as usize;
        let AddressSpaceSlot::InitialLayoutSealed { layout, .. } = self.address_spaces[slot] else {
            return Err(KernelStatus::WrongState);
        };
        Ok(ResidentTeardownKey::ordinary_creator(
            lease.identity,
            lease.address_space,
            initial_layout_seal_digest(&layout.seal),
        ))
    }
}

use crate::fault::{InitialViewsCustody, InitialViewsRollbackFact};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryCreatorClosureFact {
    identity_digest: [u8; 32],
    address_space: AddressSpaceId,
    outcome: AddressSpaceClosureOutcome,
    closure_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OrdinaryCreatorProgress {
    Building,
    Unbound,
    AwaitingScrub { remaining_pages: u32 },
    PhysicalClosed(OrdinaryCreatorClosureFact),
}

/// Only physical AS/fault/resident custody. The original MM operation still owns its source
/// leases and resource settlement; this fact is neither a Process completion nor a refund.
#[must_use = "commit or abort the original creator reservation under the runtime gate"]
pub(crate) struct PreparedOrdinaryCreatorCancel {
    reclaim: AddressSpaceReclaimIdentity,
    fault_fact: InitialViewsRollbackFact,
    vm_detach: vm::PreparedResidentRootDetach,
    fault_reservation: PreparedFaultD130Reservation,
    resident_reservation: PreparedResidentD130Reservation,
    reservation_digest: [u8; 32],
    start_failed: Option<OrdinaryStartFailedReclaim>,
}

#[derive(Clone, Copy)]
struct OrdinaryCreatorTarget {
    asid: u16,
    root: vm::TableRef,
    layout_binding_digest: [u8; 32],
}

impl OrdinaryCreatorTarget {
    fn hash_into(
        self,
        hasher: &mut blake3::Hasher,
        lease: &OrdinaryCreatorLease,
        fact: InitialViewsRollbackFact,
        start_failed: Option<OrdinaryStartFailedReclaim>,
    ) {
        hasher.update(b"ScriptOS Ordinary Creator Cancel v1\0");
        hasher.update(&lease.identity.digest());
        hasher.update(&lease.address_space.slot.to_le_bytes());
        hasher.update(&lease.address_space.generation.to_le_bytes());
        hasher.update(&self.asid.to_le_bytes());
        hasher.update(&self.root.slot_for_authority().to_le_bytes());
        hasher.update(&self.root.generation_for_authority().to_le_bytes());
        hasher.update(&self.layout_binding_digest);
        hasher.update(&fact.closure_digest);
        if let Some(witness) = start_failed {
            hasher.update(b"ScriptOS Ordinary StartFailed D130 v1\0");
            let (process, exit, epoch) = witness.teardown.lifecycle_identity()
                .expect("StartFailed admission has the actual lifecycle owner");
            for object in [process, witness.permit] {
                hasher.update(&(object.kind as u16).to_le_bytes());
                hasher.update(&object.slot.to_le_bytes());
                hasher.update(&object.generation.to_le_bytes());
            }
            hasher.update(&exit.raw().to_le_bytes());
            hasher.update(&epoch.raw().to_le_bytes());
        }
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
    pub(crate) fn ordinary_start_failed_reclaim(
        &self,
        lease: &OrdinaryCreatorLease,
        operation_key: u64,
    ) -> Result<OrdinaryStartFailedReclaim, KernelStatus> {
        if operation_key == 0 || !lease.is_address_space_owned() || lease.is_physically_closed() {
            return Err(KernelStatus::WrongState);
        }
        let slot = self.locate_address_space(lease.address_space)?;
        let (process, layout) = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound { process, layout, .. } => (process, layout),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let process_slot = self.locate_process(process)?;
        let termination = match self.processes[process_slot] {
            ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. } => exit.termination,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let expected_context = BoundExecutionContext {
            process, subject: lease.identity.target().subject,
            workspace: lease.identity.workspace, package_instance: lease.identity.package_instance,
        };
        if termination.process != process || termination.cause != TerminationCause::StartFailed
            || termination.actor != TerminationActor::Kernel
            || termination.exit.raw() != termination.lifecycle_epoch.raw()
            || termination.address_space != Some(lease.address_space)
            || termination.context != Some(expected_context)
            || !lease.identity.matches_seal(layout.seal)
            || lease.transferred_seal_digest != Some(initial_layout_seal_digest(&layout.seal))
            || !self.publication.handles(process_slot).is_quiescent()
            || self.publication.handles(process_slot).occupied() != 0
        { return Err(KernelStatus::StalePermit); }
        let mut found = None;
        for (index, permit) in self.permits.iter().enumerate() {
            if let PermitSlot::Aborted { generation, process: target, launch, authority,
                issuer, lifecycle_epoch, revocation_epoch, system_parent,
                target_finalized: false, .. } = *permit
            {
                if target != process { continue; }
                if launch != lease.identity.launch || authority != lease.identity.authority
                    || issuer != (PermitIssuer::Assembler { assembly: lease.identity.assembly })
                    || lifecycle_epoch != termination.lifecycle_epoch
                    || revocation_epoch != lease.identity.authority_epoch
                    || system_parent != lease.identity.parent || found.is_some()
                { return Err(KernelStatus::StalePermit); }
                found = Some(ObjectRef::new(HandleType::StartPermit, index as u32, generation)
                    .ok_or(KernelStatus::StalePermit)?);
            }
        }
        let permit = found.ok_or(KernelStatus::StalePermit)?;
        Ok(OrdinaryStartFailedReclaim {
            teardown: ResidentTeardownKey::new(process, termination.exit, termination.lifecycle_epoch,
                lease.address_space).ok_or(KernelStatus::StalePermit)?,
            owner: OrdinaryInitialViewOwner { identity_digest: lease.identity.digest(),
                address_space: lease.address_space, layout_generation: layout.seal.layout_generation,
                operation_key },
            permit,
        })
    }

    fn recheck_ordinary_start_failed_reclaim(
        &self, lease: &OrdinaryCreatorLease, witness: OrdinaryStartFailedReclaim,
    ) -> Result<(), KernelStatus> {
        if self.ordinary_start_failed_reclaim(lease, witness.owner.operation_key)? != witness {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn ordinary_creator_target(
        &self,
        lease: &OrdinaryCreatorLease,
        reservation: Option<(ResidentTeardownKey, [u8; 32])>,
        start_failed: Option<OrdinaryStartFailedReclaim>,
    ) -> Result<OrdinaryCreatorTarget, KernelStatus> {
        match start_failed {
            Some(witness) => self.recheck_ordinary_start_failed_reclaim(lease, witness)?,
            None => self.validate_ordinary_creator_custody(lease)?,
        }
        let slot = lease.address_space.slot as usize;
        let marker_matches = match (reservation, self.address_space_mutations[slot]) {
            (None, AddressSpaceMutationSlot::Idle) => true,
            (
                Some((key, digest)),
                AddressSpaceMutationSlot::OrdinaryCreator {
                    generation,
                    teardown_key,
                    reservation_digest,
                },
            ) => {
                generation == lease.address_space.generation
                    && teardown_key == key
                    && reservation_digest == digest
            }
            _ => false,
        };
        if !marker_matches {
            return Err(KernelStatus::WouldBlock);
        }
        if self
            .runtime_mappings
            .iter()
            .filter_map(|slot| slot.reservation())
            .any(|record| record.touches_space(lease.address_space))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (asid, root, mappings, layout_generation, layout_binding_digest) =
            match &self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    asid,
                    root,
                    mappings,
                    layout_generation,
                    initial_reservations,
                    ..
                } => {
                    // These are bookkeeping tokens. Their original MM owner must first close
                    // its actual leaf/install/backing tokens; they are never cleared here.
                    if initial_reservations
                        .iter()
                        .any(|token| !matches!(token, InitialMappingReservation::Vacant))
                    {
                        return Err(KernelStatus::WouldBlock);
                    }
                    verify_layout_pte_consistency(&self.vm, *root, mappings, None)?;
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(b"ScriptOS Building Creator Layout v1\0");
                    hasher.update(&layout_generation.to_le_bytes());
                    hasher.update(&layout_mapping_digest(mappings));
                    (
                        *asid,
                        *root,
                        mappings,
                        *layout_generation,
                        *hasher.finalize().as_bytes(),
                    )
                }
                AddressSpaceSlot::InitialLayoutSealed {
                    asid, root, layout, ..
                } | AddressSpaceSlot::DraftBound { asid, root, layout, .. } if start_failed.is_some()
                    || matches!(self.address_spaces[slot], AddressSpaceSlot::InitialLayoutSealed { .. }) => {
                    if !lease.identity.matches_seal(layout.seal) {
                        return Err(KernelStatus::OperationDenied);
                    }
                    verify_layout_pte_consistency(&self.vm, *root, &layout.mappings, None)?;
                    (
                        *asid,
                        *root,
                        &layout.mappings,
                        layout.seal.layout_generation,
                        initial_layout_seal_digest(&layout.seal),
                    )
                }
                _ => return Err(KernelStatus::OperationDenied),
            };
        if mappings.iter().flatten().any(|record| {
            record.generation != layout_generation
                || !lease.identity.matches_charge(record.charge_owner)
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(OrdinaryCreatorTarget {
            asid,
            root,
            layout_binding_digest,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_initial_stack_record(
        &self,
        lease: &OrdinaryCreatorLease,
        spec: crate::memory_control::OrdinaryInitialStackSpec,
        object: MemoryObjectId,
        mapping: MappingId,
        security_scope: SecurityScopeId,
    ) -> Result<MappingRecord, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let AddressSpaceSlot::Building {
            layout_generation, ..
        } = self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        spec.validate()?;
        let target = lease.identity.target();
        Ok(MappingRecord {
            id: mapping,
            generation: layout_generation,
            binding: MappingObjectBinding {
                object,
                object_page_base: 0,
                kind: MappingObjectKind::Stack,
                share: PageShareMode::Private,
                security_scope,
                workspace: target.workspace.workspace,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary,
            },
            charge_owner: ChargeOwner {
                subject: target.subject,
                workspace: target.workspace.workspace,
                package_instance: target.package_instance,
            },
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: spec.base,
            size: vm::PAGE_SIZE,
            population: MappingPopulation::FullyMapped,
            alignment: vm::PAGE_SIZE,
            guard_low_size: spec.guard_low_pages * vm::PAGE_SIZE,
            guard_high_size: spec.guard_high_pages * vm::PAGE_SIZE,
        })
    }

    pub(crate) fn ordinary_initial_view_owner(
        &self,
        lease: &OrdinaryCreatorLease,
        operation_key: u64,
    ) -> Result<OrdinaryInitialViewOwner, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let layout_generation = match &self.address_spaces[lease.address_space.slot as usize] {
            AddressSpaceSlot::Building {
                layout_generation, ..
            } => *layout_generation,
            AddressSpaceSlot::InitialLayoutSealed { layout, .. } => layout.seal.layout_generation,
            _ => return Err(KernelStatus::WrongState),
        };
        if operation_key == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(OrdinaryInitialViewOwner {
            identity_digest: lease.identity.digest(),
            address_space: lease.address_space,
            layout_generation,
            operation_key,
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_creator_workspace(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<WorkspaceGeneration, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        Ok(lease.identity.workspace)
    }

    /// Construct the Output record from original creator and namespace custody.
    /// It is still a plan until the original mapping-slot gate accepts it.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output_record(
        &self,
        lease: &OrdinaryCreatorLease,
        creation: crate::objects::OrdinaryOutputCreation,
        security_scope: SecurityScopeId,
        base: u64,
    ) -> Result<MappingRecord, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let AddressSpaceSlot::Building {
            layout_generation, ..
        } = self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        let target = lease.identity.target();
        let execute = match creation.residency.method {
            shared::workspace_memory_gateway::MemoryMethod::CacheResident { execute } => execute,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let record = MappingRecord {
            id: MappingId::new(creation.residency.mapping.id)
                .ok_or(KernelStatus::InvalidDescriptor)?,
            generation: layout_generation,
            binding: MappingObjectBinding {
                object: MemoryObjectId::new(
                    creation.residency.object.slot,
                    creation.residency.object.generation,
                )
                .ok_or(KernelStatus::InvalidDescriptor)?,
                object_page_base: 0,
                kind: MappingObjectKind::OrdinaryOutput,
                share: PageShareMode::ReadBorrowed,
                security_scope,
                workspace: target.workspace.workspace,
                security_class: MemorySecurityClass::Ordinary,
            },
            charge_owner: ChargeOwner {
                subject: target.subject,
                workspace: target.workspace.workspace,
                package_instance: target.package_instance,
            },
            read: true,
            write: false,
            execute,
            content_sealed: true,
            base,
            size: creation.byte_length,
            population: MappingPopulation::FullyMapped,
            alignment: vm::PAGE_SIZE,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        validate_new_mapping_record(&record, layout_generation, core::iter::empty())?;
        Ok(record)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_output_prepared_mapping(
        &self,
        lease: &OrdinaryCreatorLease,
        canonical_slot: usize,
        prepared: &PreparedInitialMapping,
    ) -> Result<MappingRecord, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        if prepared.address_space != lease.address_space
            || prepared.canonical_slot != canonical_slot
        {
            return Err(KernelStatus::StalePermit);
        }
        let AddressSpaceSlot::Building {
            root,
            layout_generation,
            initial_reservations,
            ..
        } = &self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        if *root != prepared.root
            || prepared.record.generation != *layout_generation
            || !lease.identity.matches_charge(prepared.record.charge_owner)
            || !matches!(initial_reservations.get(canonical_slot),
            Some(InitialMappingReservation::Prepared { record, expected_pages, committed_pages: 0, .. })
                if *record == prepared.record && *expected_pages == prepared.expected_pages)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(prepared.record)
    }

    /// A prepared or installed record fixes this AS's complete initial backing set.
    /// Exact existing replay remains valid; the old singleton Stack lane keeps its contract.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn preflight_new_ordinary_output(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<(), KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
        let AddressSpaceSlot::Building {
            mappings,
            initial_reservations,
            ..
        } = &self.address_spaces[lease.address_space.slot as usize]
        else {
            return Err(KernelStatus::WrongState);
        };
        if mappings
            .iter()
            .flatten()
            .chain(initial_reservations.iter().filter_map(|v| v.record()))
            .any(|record| {
                record.binding.kind == MappingObjectKind::OrdinaryOutput
                    || lease.has_ordinary_private()
            })
        {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    pub(crate) fn ordinary_creator_cancel_key(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<ResidentTeardownKey, KernelStatus> {
        let target = self.ordinary_creator_target(lease, None, None)?;
        Ok(ResidentTeardownKey::ordinary_creator(
            lease.identity,
            lease.address_space,
            target.layout_binding_digest,
        ))
    }

    fn ordinary_creator_mapping(
        &self,
        lease: &OrdinaryCreatorLease,
        gva: u64,
        start_failed: Option<OrdinaryStartFailedReclaim>,
    ) -> Result<MappingRecord, KernelStatus> {
        let (mappings, generation) = match &self.address_spaces[lease.address_space.slot as usize] {
            AddressSpaceSlot::Building {
                mappings,
                layout_generation,
                ..
            } => (mappings, *layout_generation),
            AddressSpaceSlot::InitialLayoutSealed { layout, .. } => {
                (&layout.mappings, layout.seal.layout_generation)
            }
            AddressSpaceSlot::DraftBound { layout, process, .. }
                if start_failed.is_some_and(|witness|
                    witness.teardown.lifecycle_identity().is_some_and(|identity| identity.0 == *process)) =>
                (&layout.mappings, layout.seal.layout_generation),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let mut found = None;
        for record in mappings.iter().flatten().copied() {
            let end = record
                .base
                .checked_add(record.size)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            if gva >= record.base && gva < end {
                if found.is_some() || record.generation != generation {
                    return Err(KernelStatus::OperationDenied);
                }
                found = Some(record);
            }
        }
        found.ok_or(KernelStatus::OperationDenied)
    }

    fn scan_ordinary_creator<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        key: ResidentTeardownKey,
        custody: &InitialViewsCustody<FV>,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        fault_reservation: Option<&PreparedFaultD130Reservation>,
        resident_reservation: Option<&PreparedResidentD130Reservation>,
        reservation: Option<(ResidentTeardownKey, [u8; 32])>,
        start_failed: Option<OrdinaryStartFailedReclaim>,
    ) -> Result<
        (
            OrdinaryCreatorTarget,
            InitialViewsRollbackFact,
            D130ReclaimScan<AS>,
        ),
        KernelStatus,
    > {
        let target = self.ordinary_creator_target(lease, reservation, start_failed)?;
        let expected_key = match start_failed {
            Some(witness) => witness.teardown,
            None => ResidentTeardownKey::ordinary_creator(
                lease.identity,
                lease.address_space,
                target.layout_binding_digest,
            ),
        };
        if key != expected_key {
            return Err(KernelStatus::StalePermit);
        }
        let fact = match start_failed {
            Some(witness) => fault.preflight_ordinary_start_failed_views_rollback(witness, custody, fault_reservation),
            None => fault.preflight_initial_views_rollback(lease.address_space, custody, fault_reservation),
        }?;
        if fact.pager_mode.is_some_and(|mode| {
            !matches!(mode,
            InitialPagerMode::ServicePager(binding) if binding.pager == lease.identity.mm
                && binding.address_space == lease.address_space)
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        if let AddressSpaceSlot::InitialLayoutSealed { layout, .. }
            | AddressSpaceSlot::DraftBound { layout, .. } =
            self.address_spaces[lease.address_space.slot as usize]
        {
            if fact.pager_mode != Some(layout.seal.pager)
                || fact.count as usize != layout.mappings.iter().flatten().count()
            {
                return Err(KernelStatus::OperationDenied);
            }
            for record in layout.mappings.iter().flatten().copied() {
                if !boot_unpublished_view_matches_record(
                    fault.initial_views_custody_view(custody, record.id)?,
                    record,
                ) {
                    return Err(KernelStatus::OperationDenied);
                }
            }
        }
        let mut target_leaf_count = 0u32;
        self.vm
            .for_each_4k_leaf_resident(target.root, &mut |_, _, _| {
                target_leaf_count = target_leaf_count
                    .checked_add(1)
                    .ok_or(vm::VmError::Overflow)?;
                Ok(())
            })
            .map_err(vm_status)?;
        let scan = self.scan_reclaim_attachments(
            key,
            lease.address_space,
            target_leaf_count,
            [None; AS],
            resident,
            resident_reservation,
            |hasher| target.hash_into(hasher, lease, fact, start_failed),
            |attachment| {
                if attachment.address_space != lease.address_space {
                    return self
                        .d130_observe_attachment(fault, attachment, fault_reservation, reservation)
                        .map(|(owner, view, perms)| (Some(owner), view, perms));
                }
                let record = self.ordinary_creator_mapping(lease, attachment.gva, start_failed)?;
                let view = fault.initial_views_custody_view(custody, record.id)?;
                let perms = self
                    .vm
                    .query_perms(target.root, attachment.gva)
                    .map_err(vm_status)?
                    .ok_or(KernelStatus::OperationDenied)?;
                if self
                    .vm
                    .query_resident(target.root, attachment.gva)
                    .map_err(vm_status)?
                    != Some(attachment.page)
                    || attachment.mapping != record.id
                    || attachment.mapping_epoch != view.epoch
                    || attachment.charge_owner != record.charge_owner
                    || !boot_unpublished_view_matches_record(view, record)
                    || perms != mapping_page_perms(&record)
                {
                    return Err(KernelStatus::OperationDenied);
                }
                Ok((
                    None,
                    D130FaultViewObservation {
                        phase: fact.phase,
                        view,
                    },
                    perms,
                ))
            },
        )?;
        Ok((target, fact, scan))
    }

    fn cleanup_ordinary_creator_cancel<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        prepared: PreparedOrdinaryCreatorCancel,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) {
        resident.abort_d130_reservation(prepared.resident_reservation);
        fault.release_d130_fault_reservation(prepared.fault_reservation);
        self.release_d130_address_space_reservations_exact(
            prepared.reclaim.teardown_key,
            prepared.reservation_digest,
            prepared.reclaim.remaining_owner_count,
        );
        let marker =
            &mut self.address_space_mutations[prepared.reclaim.address_space.slot as usize];
        assert!(
            matches!(*marker, AddressSpaceMutationSlot::OrdinaryCreator {
            generation, teardown_key, reservation_digest,
        } if generation == prepared.reclaim.address_space.generation
            && teardown_key == prepared.reclaim.teardown_key
            && reservation_digest == prepared.reservation_digest)
        );
        *marker = AddressSpaceMutationSlot::Idle;
    }

    /// Borrow the original linear views. Refusal cannot consume them or the creator lease.
    /// The production caller holds the same runtime gate through prepare/commit or abort.
    pub(crate) fn prepare_ordinary_creator_cancel<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lease: &OrdinaryCreatorLease,
        key: ResidentTeardownKey,
        custody: &InitialViewsCustody<FV>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<PreparedOrdinaryCreatorCancel, KernelStatus> {
        if !lease.initial_backings_complete() {
            return Err(KernelStatus::WouldBlock);
        }
        self.prepare_ordinary_creator_cancel_inner(lease, key, custody, fault, resident, None)
    }

    /// The runtime has closed admission in both original owners. Validate every
    /// retained Output before entering the very same whole-AS D130 transaction.
    #[cfg(feature = "c4-memory-import")]
    fn prepare_ordinary_creator_cancel_with_outputs<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lease: &OrdinaryCreatorLease,
        operation_key: u64,
        key: ResidentTeardownKey,
        custody: &InitialViewsCustody<FV>,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<PreparedOrdinaryCreatorCancel, KernelStatus> {
        if !lease.closing {
            return Err(KernelStatus::WrongState);
        }
        let owner = self.ordinary_initial_view_owner(lease, operation_key)?;
        for (_, binding) in lease.ordinary_outputs() {
            objects.preflight_ordinary_output_closing(binding.id, owner)?;
        }
        self.prepare_ordinary_creator_cancel_inner(lease, key, custody, fault, resident, None)
    }

    fn prepare_ordinary_creator_cancel_inner<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lease: &OrdinaryCreatorLease,
        key: ResidentTeardownKey,
        custody: &InitialViewsCustody<FV>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        start_failed: Option<OrdinaryStartFailedReclaim>,
    ) -> Result<PreparedOrdinaryCreatorCancel, KernelStatus> {
        let (target, fact, scan) =
            self.scan_ordinary_creator(lease, key, custody, fault, resident, None, None, None, start_failed)?;
        let pages = resident.preflight_d130_reservation(key)?;
        if pages.page_count() != scan.unique_page_count
            || pages.attachment_count() != scan.leaf_count
        {
            return Err(KernelStatus::OperationDenied);
        }
        // VM's pure preflight rejects active harts and snapshots the exact complete leaf set.
        let vm_detach = self
            .vm
            .prepare_detach_resident_root(target.root)
            .map_err(vm_status)?;
        if vm_detach.asid() != target.asid
            || vm_detach.leaf_count() != scan.leaf_count
            || vm_detach.target_harts() != 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        let root_gpa = u64::try_from(self.vm.root_gpa(target.root).map_err(vm_status)?)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let mut hasher = blake3::Hasher::new();
        target.hash_into(&mut hasher, lease, fact, start_failed);
        hasher.update(&root_gpa.to_le_bytes());
        hasher.update(&scan.page_set_digest);
        hasher.update(&scan.owner_set_digest);
        hasher.update(&scan.disposition_digest);
        hasher.update(&vm_detach.leaf_digest());
        let digest = *hasher.finalize().as_bytes();
        assert_ne!(digest, [0; 32]);
        self.install_d130_address_space_reservations(&scan, key, digest);
        self.address_space_mutations[lease.address_space.slot as usize] =
            AddressSpaceMutationSlot::OrdinaryCreator {
                generation: lease.address_space.generation,
                teardown_key: key,
                reservation_digest: digest,
            };
        for owner in scan.owners.iter().flatten().copied() {
            fault.commit_d130_owner_reservation(
                owner.address_space,
                owner.process,
                owner.lifecycle_epoch,
                owner.fault_phase,
                key,
                digest,
            );
        }
        match start_failed {
            Some(witness) => fault.commit_ordinary_start_failed_views_reservation(witness, custody, digest),
            None => fault.commit_initial_views_reservation(lease.address_space, custody, key, digest),
        }
        let prepared = PreparedOrdinaryCreatorCancel {
            reclaim: AddressSpaceReclaimIdentity {
                teardown_key: key,
                address_space: lease.address_space,
                asid: target.asid,
                root: target.root,
                root_gpa,
                owner: match start_failed {
                    Some(witness) => {
                        let (process, exit, lifecycle_epoch) = witness.teardown.lifecycle_identity().unwrap();
                        AddressSpaceReclaimOwner::Lifecycle { process, exit, lifecycle_epoch }
                    }
                    None => AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity),
                },
                layout_binding_digest: target.layout_binding_digest,
                page_set_digest: scan.page_set_digest,
                owner_set_digest: scan.owner_set_digest,
                disposition_digest: scan.disposition_digest,
                prepare_digest: digest,
                leaf_count: scan.leaf_count,
                unique_page_count: scan.unique_page_count,
                scrub_page_count: scan.scrub_page_count,
                retained_page_count: scan.retained_page_count,
                remaining_attachment_count: scan.remaining_attachment_count,
                remaining_owner_count: scan.remaining_owner_count,
            },
            fault_fact: fact,
            vm_detach,
            fault_reservation: fault.finish_d130_reservation(
                key,
                digest,
                scan.remaining_owner_count + 1,
            ),
            resident_reservation: resident.commit_d130_reservation(key, pages, digest),
            reservation_digest: digest,
            start_failed,
        };
        let validation = self.scan_ordinary_creator(
            lease,
            key,
            custody,
            fault,
            resident,
            Some(&prepared.fault_reservation),
            Some(&prepared.resident_reservation),
            Some((key, digest)),
            start_failed,
        );
        match validation {
            Ok((_, found_fact, found_scan))
                if found_fact == fact && Self::same_d130_scan(&scan, &found_scan) =>
            {
                Ok(prepared)
            }
            result => {
                let error = result.err().unwrap_or(KernelStatus::StalePermit);
                self.cleanup_ordinary_creator_cancel(prepared, fault, resident);
                Err(error)
            }
        }
    }

    pub(crate) fn abort_ordinary_creator_cancel<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        prepared: PreparedOrdinaryCreatorCancel,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) {
        self.cleanup_ordinary_creator_cancel(prepared, fault, resident);
    }

    pub(crate) fn commit_ordinary_creator_cancel<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lease: &OrdinaryCreatorLease,
        prepared: PreparedOrdinaryCreatorCancel,
        custody: InitialViewsCustody<FV>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<ResidentD130DetachSummary, (KernelStatus, InitialViewsCustody<FV>)> {
        let reclaim = prepared.reclaim;
        let start_failed = prepared.start_failed;
        let validation = (|| {
            resident.validate_d130_reservation(&prepared.resident_reservation)?;
            fault.validate_d130_fault_reservation(&prepared.fault_reservation)?;
            let expected_owner = match start_failed {
                Some(witness) => {
                    let (process, exit, lifecycle_epoch) = witness.teardown.lifecycle_identity().unwrap();
                    AddressSpaceReclaimOwner::Lifecycle { process, exit, lifecycle_epoch }
                }
                None => AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity),
            };
            if reclaim.owner != expected_owner
                || reclaim.address_space != lease.address_space
            {
                return Err(KernelStatus::StalePermit);
            }
            let (target, fact, scan) = self.scan_ordinary_creator(
                lease,
                reclaim.teardown_key,
                &custody,
                fault,
                resident,
                Some(&prepared.fault_reservation),
                Some(&prepared.resident_reservation),
                Some((reclaim.teardown_key, prepared.reservation_digest)),
                start_failed,
            )?;
            let fresh_vm = self
                .vm
                .prepare_detach_resident_root(target.root)
                .map_err(vm_status)?;
            if fact != prepared.fault_fact
                || scan.page_set_digest != reclaim.page_set_digest
                || scan.owner_set_digest != reclaim.owner_set_digest
                || scan.disposition_digest != reclaim.disposition_digest
                || fresh_vm.root() != prepared.vm_detach.root()
                || fresh_vm.asid() != prepared.vm_detach.asid()
                || fresh_vm.target_harts() != 0
                || fresh_vm.leaf_count() != reclaim.leaf_count
                || fresh_vm.leaf_digest() != prepared.vm_detach.leaf_digest()
                || u64::try_from(self.vm.root_gpa(target.root).map_err(vm_status)?).ok()
                    != Some(reclaim.root_gpa)
            {
                return Err(KernelStatus::StalePermit);
            }
            Ok(())
        })();
        if let Err(status) = validation {
            self.cleanup_ordinary_creator_cancel(prepared, fault, resident);
            return Err((status, custody));
        }
        let slot = reclaim.address_space.slot as usize;
        // Original AS custody linearizes first. From here all local effects are assertion-only.
        self.address_spaces[slot] = AddressSpaceSlot::DetachPrepared { reclaim };
        let target_harts = prepared.vm_detach.target_harts();
        let vm_leaf_digest = prepared.vm_detach.leaf_digest();
        let detached = self
            .vm
            .commit_prepared_detach_resident_root(prepared.vm_detach);
        assert_eq!(detached.leaf_count(), reclaim.leaf_count);
        let summary = resident.commit_d130_target_detach_set(prepared.resident_reservation);
        assert_eq!(summary.detached_page_count, reclaim.scrub_page_count);
        assert_eq!(summary.retained_page_count, reclaim.retained_page_count);
        assert_eq!(summary.detached_attachment_count, reclaim.leaf_count);
        assert_eq!(
            summary.remaining_attachment_count,
            reclaim.remaining_attachment_count
        );
        // Keep every remaining owner/fault reservation through the actual VM and resident
        // detach. Only then can the original views close and external bounded scrub begin.
        fault.release_d130_fault_reservation(prepared.fault_reservation);
        self.release_d130_address_space_reservations_exact(
            reclaim.teardown_key,
            prepared.reservation_digest,
            reclaim.remaining_owner_count,
        );
        self.address_space_mutations[slot] = AddressSpaceMutationSlot::Idle;
        match start_failed {
            Some(witness) => { fault.commit_ordinary_start_failed_views_rollback(witness, custody, prepared.fault_fact); }
            None => { fault.commit_initial_views_rollback(custody, prepared.fault_fact); }
        }
        let scrubbed_digest = detached_scrubbed_seed_digest(
            &reclaim,
            target_harts,
            vm_leaf_digest,
            summary.detach_digest,
            summary.detached_page_count,
            summary.detached_attachment_count,
        );
        self.address_spaces[slot] = AddressSpaceSlot::DetachedAwaitingScrub {
            reclaim,
            target_harts,
            vm_leaf_digest,
            resident_detach_digest: summary.detach_digest,
            detached_page_count: summary.detached_page_count,
            detached_attachment_count: summary.detached_attachment_count,
            next_scrub_page_slot: 0,
            scrubbed_page_count: 0,
            scrubbed_digest,
            remaining_scrub_page_count: summary.detached_page_count,
            retained_page_count: summary.retained_page_count,
        };
        Ok(summary)
    }

    /// An abandoned, transferred but never-started AS still has original unpublished
    /// view custody. Use its existing whole-AS transaction without inventing a Process.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn detach_ordinary_address_space_owner<
        const FT: usize, const FA: usize, const FV: usize,
        const RP: usize, const RA: usize,
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
    >(
        &mut self,
        lease: &mut OrdinaryCreatorLease,
        key: u64,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || !lease.closing {
            return Err(KernelStatus::WrongState);
        }
        if lease.physical_closure.is_some() || self.ordinary_creator_detached(lease).is_ok() {
            return Ok(());
        }
        self.validate_ordinary_creator_custody(lease)?;
        let target = self.ordinary_creator_target(lease, None, None)?;
        if lease.transferred_seal_digest != Some(target.layout_binding_digest) {
            return Err(KernelStatus::StalePermit);
        }
        let owner = self.ordinary_initial_view_owner(lease, key)?;
        for (_, binding) in lease.ordinary_outputs() {
            objects.close_ordinary_output(binding.id, owner)?;
        }
        let teardown = self.ordinary_creator_cancel_key(lease)?;
        let custody = fault.ordinary_creator_views_custody(owner)?;
        let prepared = self.prepare_ordinary_creator_cancel_with_outputs(
            lease, key, teardown, &custody, objects, fault, resident,
        )?;
        self.commit_ordinary_creator_cancel(lease, prepared, custody, fault, resident)
            .map_err(|(status, _custody)| status)?;
        Ok(())
    }

    /// Detach a genuinely never-started ordinary Process with the same whole-AS
    /// reverse closure and reservation transaction used by creator cancellation.
    /// It cannot publish a completion or release backing resources by itself.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn detach_ordinary_start_failed_owner<
        const FT: usize, const FA: usize, const FV: usize,
        const RP: usize, const RA: usize,
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
    >(
        &mut self,
        lease: &mut OrdinaryCreatorLease,
        operation_key: u64,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<(), KernelStatus> {
        if lease.address_space_reclaim.is_some_and(|held| held.unpublished.is_some()) {
            self.ordinary_creator_detached(lease)?;
            return Ok(());
        }
        let witness = self.ordinary_start_failed_reclaim(lease, operation_key)?;
        fault.retained_ordinary_initial_views(witness.owner)?;
        let (process, exit, _) = witness.teardown.lifecycle_identity().unwrap();
        self.prepare_reclaim_step(process, exit)?;
        self.begin_reclaim(process, exit)?;
        for (_, binding) in lease.ordinary_outputs() {
            match objects.preflight_ordinary_output_closing(binding.id, witness.owner) {
                Ok(()) => {}
                Err(KernelStatus::WrongState) => {
                    let next = self.prepare_reclaim_step(process, exit)?;
                    objects.close_ordinary_output(binding.id, witness.owner)?;
                    self.commit_reclaim_step(process, exit, next);
                }
                Err(error) => return Err(error),
            }
        }
        self.detach_preclosed_ordinary_start_failed_owner(lease, operation_key, objects, fault, resident)
    }

    /// One unpublished detach after the original Output owners are already Closing.
    /// No provider/Output close may be hidden in this unit.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn detach_preclosed_ordinary_start_failed_owner<
        const FT: usize, const FA: usize, const FV: usize,
        const RP: usize, const RA: usize,
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
    >(
        &mut self,
        lease: &mut OrdinaryCreatorLease,
        operation_key: u64,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<(), KernelStatus> {
        if lease.address_space_reclaim.is_some_and(|held| held.unpublished.is_some()) {
            self.ordinary_creator_detached(lease)?;
            return Ok(());
        }
        let witness = self.ordinary_start_failed_reclaim(lease, operation_key)?;
        let custody = fault.retained_ordinary_initial_views(witness.owner)?;
        let (process, exit, epoch) = witness.teardown.lifecycle_identity().unwrap();
        for (_, binding) in lease.ordinary_outputs() {
            objects.preflight_ordinary_output_closing(binding.id, witness.owner)?;
        }
        let next = self.prepare_reclaim_step(process, exit)?;
        self.begin_reclaim(process, exit)?;
        let prepared = self.prepare_ordinary_creator_cancel_inner(
            lease, witness.teardown, &custody, fault, resident, Some(witness))?;
        let prepare_digest = prepared.reclaim.prepare_digest;
        let rollback = prepared.fault_fact;
        self.commit_ordinary_creator_cancel(lease, prepared, custody, fault, resident)
            .map_err(|(status, _custody)| status)?;
        // The exact original views have now been consumed. Preserve their compact
        // actual rollback receipt before yielding; a Vacant fault slot cannot
        // reconstruct the old digest after a lost HS cleanup response.
        lease.closing = true;
        lease.address_space_reclaim = Some(OrdinaryAddressSpaceReclaimWitness {
            process, exit, lifecycle_epoch: epoch, prepare_digest,
            unpublished: Some(OrdinaryStartFailedViewsRollback {
                permit: witness.permit, lease_digest: rollback.digest,
                lease_count: rollback.count, fault_closure_digest: rollback.closure_digest,
            }),
        });
        self.commit_reclaim_step(process, exit, next);
        Ok(())
    }

    /// Bind backing cleanup to an already-committed, actual Process/Exit D130 journal.
    /// This does not detach, scrub, close the AS, or manufacture a D90 completion.
    pub(crate) fn bind_ordinary_address_space_reclaim(
        &self,
        lease: &mut OrdinaryCreatorLease,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || lease.physical_closure.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let slot = self.locate_address_space(lease.address_space)?;
        let AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. } = self.address_spaces[slot]
        else {
            return Err(KernelStatus::WrongState);
        };
        let Some((process, exit, lifecycle_epoch)) = reclaim.lifecycle_identity() else {
            return Err(KernelStatus::OperationDenied);
        };
        let termination = self.termination_fact(process)?;
        if !reclaim.matches_termination(process, exit, termination)
            || termination.context != Some(BoundExecutionContext {
                subject: lease.identity.target().subject,
                workspace: lease.identity.target().workspace,
                package_instance: lease.identity.target().package_instance,
                process,
            })
            || lease.transferred_seal_digest != Some(reclaim.layout_binding_digest)
            || reclaim.prepare_digest == [0; 32]
        {
            return Err(KernelStatus::StalePermit);
        }
        let witness = OrdinaryAddressSpaceReclaimWitness {
            process, exit, lifecycle_epoch, prepare_digest: reclaim.prepare_digest,
            unpublished: lease.address_space_reclaim.and_then(|held| held.unpublished),
        };
        if lease.address_space_reclaim.is_some_and(|held| held != witness) {
            return Err(KernelStatus::StalePermit);
        }
        lease.address_space_reclaim = Some(witness);
        lease.closing = true;
        Ok(())
    }

    fn ordinary_creator_detached(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<AddressSpaceReclaimIdentity, KernelStatus> {
        let slot = self.locate_address_space(lease.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. }
                if reclaim.address_space == lease.address_space
                    && (reclaim.owner == AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity)
                        || lease.address_space_reclaim.is_some_and(|witness| {
                            lease.is_address_space_owned()
                                && reclaim.lifecycle_identity() == Some((witness.process,
                                    witness.exit, witness.lifecycle_epoch))
                                && reclaim.prepare_digest == witness.prepare_digest
                                && lease.transferred_seal_digest == Some(reclaim.layout_binding_digest)
                        })) =>
            {
                Ok(reclaim)
            }
            _ => Err(KernelStatus::OperationDenied),
        }
    }

    pub(crate) fn ordinary_creator_progress(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<OrdinaryCreatorProgress, KernelStatus> {
        if let Some(fact) = lease.physical_closure {
            if !lease.initial_backings_complete() {
                return Err(KernelStatus::WouldBlock);
            }
            return Ok(OrdinaryCreatorProgress::PhysicalClosed(fact));
        }
        if self.validate_ordinary_creator_custody(lease).is_ok() {
            return Ok(
                match self.address_spaces[lease.address_space.slot as usize] {
                    AddressSpaceSlot::Building { .. } => OrdinaryCreatorProgress::Building,
                    AddressSpaceSlot::InitialLayoutSealed { .. } => {
                        OrdinaryCreatorProgress::Unbound
                    }
                    _ => unreachable!("validated original creator custody"),
                },
            );
        }
        self.ordinary_creator_detached(lease)?;
        let AddressSpaceSlot::DetachedAwaitingScrub {
            remaining_scrub_page_count,
            ..
        } = self.address_spaces[lease.address_space.slot as usize]
        else {
            unreachable!()
        };
        Ok(OrdinaryCreatorProgress::AwaitingScrub {
            remaining_pages: remaining_scrub_page_count,
        })
    }

    pub(crate) fn ordinary_creator_detached_key(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<ResidentTeardownKey, KernelStatus> {
        Ok(self.ordinary_creator_detached(lease)?.teardown_key)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn validate_ordinary_output_cleanup_owner(
        &self,
        lease: &OrdinaryCreatorLease,
        key: u64,
        owner: OrdinaryInitialViewOwner,
    ) -> Result<(), KernelStatus> {
        if owner.identity_digest != lease.identity.digest()
            || owner.address_space != lease.address_space
            || owner.operation_key != key
        {
            return Err(KernelStatus::StalePermit);
        }
        if self.validate_ordinary_creator_custody(lease).is_ok() {
            if self.ordinary_initial_view_owner(lease, key)? != owner {
                return Err(KernelStatus::StalePermit);
            }
        } else {
            self.ordinary_creator_detached(lease)?;
        }
        Ok(())
    }

    /// A real Cache Release closes Output backing, while the existing D130 ledger
    /// accounts for each exact detached page before the original cache ACK. This
    /// route cannot accept a generic scrub receipt or advance a separate cursor.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_ordinary_output_cache_release<const RP: usize, const RA: usize>(
        &mut self,
        lease: &OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        page: vm::ResidentPageId,
        released: &crate::objects::ReleasedOrdinaryOutput<'_>,
    ) -> Result<(), KernelStatus> {
        let reclaim = self.ordinary_creator_detached(lease)?;
        let creation = released.creation();
        if creation.owner.address_space() != lease.address_space
            || creation.owner.identity_digest != lease.identity.digest()
            || !lease
                .ordinary_outputs()
                .any(|(_, binding)| binding.id == released.id())
        {
            return Err(KernelStatus::StalePermit);
        }
        let prepared =
            resident.prepare_detached_output_cache_closure(reclaim.teardown_key, page, released)?;
        let progress = self.prepare_resident_closure_progress(
            lease.address_space,
            reclaim.teardown_key,
            resident,
            page,
            creation.residency.operation_id,
        )?;
        resident.commit_detached_output_cache_closure(prepared);
        self.commit_resident_closure_progress(progress);
        Ok(())
    }

    /// Anonymous origin is also used by the original singleton Stack. Select a
    /// Private cleanup owner only when the exact Detached identity belongs to a
    /// Private window retained by this same creator lease.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_creator_private_release_slot<const RP: usize, const RA: usize>(
        &self,
        lease: &OrdinaryCreatorLease,
        resident: &ResidentPageAuthority<RP, RA>,
        page: vm::ResidentPageId,
    ) -> Result<Option<usize>, KernelStatus> {
        let key = self.ordinary_creator_detached_key(lease)?;
        let Some(identity) = resident.detached_ordinary_private_identity(key, page)? else {
            return Ok(None);
        };
        Ok((0..MAX_LAYOUT_MAPPINGS).find(|slot| {
            lease.ordinary_private_identity(*slot, identity.page_index) == Ok(identity)
        }))
    }

    /// The original Preserve's real Released custody closes exactly the next
    /// D130 page. Retain its RP identity until the original terminal ACK; no
    /// synthetic scrub receipt or second reclaim cursor is involved.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_ordinary_private_preserve_release<const RP: usize, const RA: usize>(
        &mut self,
        lease: &OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        page: vm::ResidentPageId,
        released: &crate::memory_control::ordinary_private::OrdinaryPrivatePreserveReleased<'_>,
    ) -> Result<(), KernelStatus> {
        let reclaim = self.ordinary_creator_detached(lease)?;
        let owner = released.owner();
        if owner.address_space() != lease.address_space
            || owner.identity_digest != lease.identity.digest()
        {
            return Err(KernelStatus::StalePermit);
        }
        let held = lease.ordinary_private_preserve_released(released.slot())?;
        if held.owner() != owner
            || held.request() != released.request()
            || held.mapping() != released.mapping()
        {
            return Err(KernelStatus::StalePermit);
        }
        let identity = resident
            .detached_ordinary_private_identity(reclaim.teardown_key, page)?
            .ok_or(KernelStatus::StalePermit)?;
        if lease.ordinary_private_identity(released.slot(), identity.page_index)? != identity
            || released.identity(identity.page_index)? != identity
        {
            return Err(KernelStatus::StalePermit);
        }
        let prepared = resident.prepare_detached_ordinary_private_release(
            released,
            reclaim.teardown_key,
            page,
            identity.page_index,
        )?;
        let progress = self.prepare_resident_closure_progress(
            lease.address_space,
            reclaim.teardown_key,
            resident,
            page,
            released.request().operation_id,
        )?;
        resident.commit_detached_ordinary_private_release(prepared);
        self.commit_resident_closure_progress(progress);
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_ordinary_initial_stack_release<const RP: usize, const RA: usize>(
        &mut self,
        lease: &OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        receipt: crate::memory_control::initial_stack::OrdinaryInitialStackReleaseReceipt,
    ) -> Result<
        (),
        (
            KernelStatus,
            crate::memory_control::initial_stack::OrdinaryInitialStackReleaseReceipt,
        ),
    > {
        let release = receipt.release();
        let result = (|| {
            let reclaim = self.ordinary_creator_detached(lease)?;
            if reclaim.teardown_key != release.teardown_key() {
                return Err(KernelStatus::StalePermit);
            }
            let recycle = resident.prepare_detached_ordinary_stack_recycle(&receipt)?;
            let scrubbed = ScrubbedResidentReceipt::from_hivebase(
                release.page(),
                release.preserve().operation_id,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?;
            self.commit_resident_scrub_for_space_with_recycle(
                lease.address_space,
                reclaim.teardown_key,
                resident,
                scrubbed,
                Some(recycle),
            )
            .map_err(|(status, _)| status)
        })();
        result.map_err(|status| (status, receipt))
    }

    pub(crate) fn next_ordinary_creator_scrub<const RP: usize, const RA: usize>(
        &self,
        lease: &OrdinaryCreatorLease,
        resident: &ResidentPageAuthority<RP, RA>,
    ) -> Result<Option<ResidentScrubRequest>, KernelStatus> {
        let reclaim = self.ordinary_creator_detached(lease)?;
        self.next_resident_scrub_for_space(lease.address_space, reclaim.teardown_key, resident)
    }

    pub(crate) fn commit_ordinary_creator_scrub<const RP: usize, const RA: usize>(
        &mut self,
        lease: &OrdinaryCreatorLease,
        resident: &mut ResidentPageAuthority<RP, RA>,
        receipt: ScrubbedResidentReceipt,
    ) -> Result<(), (KernelStatus, ScrubbedResidentReceipt)> {
        let reclaim = match self.ordinary_creator_detached(lease) {
            Ok(reclaim) => reclaim,
            Err(status) => return Err((status, receipt)),
        };
        self.commit_resident_scrub_for_space(
            lease.address_space,
            reclaim.teardown_key,
            resident,
            receipt,
        )
    }

    /// Retain the original physical terminal fact in the move-only operation lease. Repeated
    /// completion/query returns it without touching a later AS incarnation or settling charges.
    pub(crate) fn close_ordinary_creator_physical<
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lease: &mut OrdinaryCreatorLease,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<OrdinaryCreatorClosureFact, KernelStatus> {
        if !lease.initial_backings_complete() {
            return Err(KernelStatus::WouldBlock);
        }
        if let Some(fact) = lease.physical_closure {
            return Ok(fact);
        }
        let reclaim = self.ordinary_creator_detached(lease)?;
        // Published root/ASID closure belongs exclusively to the original typed D90
        // final-release path. Backing cleanup may advance its cursor, never replace it.
        if reclaim.owner != AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity) {
            return Err(KernelStatus::OperationDenied);
        }
        fault.validate_initial_views_terminal(lease.address_space)?;
        self.preflight_detached_address_space_closure(lease.address_space)?;
        let observation = self.detached_address_space_closure_observation(lease.address_space)?;
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Ordinary Creator Physical Closure v1\0");
        hash_reclaim_identity(&mut hasher, &reclaim);
        hasher.update(&observation.vm_leaf_digest);
        hasher.update(&observation.resident_detach_digest);
        hasher.update(&observation.scrubbed_digest);
        let closure_digest = *hasher.finalize().as_bytes();
        let outcome =
            self.commit_reclaim_address_space_with_resident(lease.address_space, resident);
        let fact = OrdinaryCreatorClosureFact {
            identity_digest: lease.identity.digest(),
            address_space: lease.address_space,
            outcome,
            closure_digest,
        };
        lease.physical_closure = Some(fact);
        Ok(fact)
    }

    pub(crate) fn prepare_ordinary_start_failed_final_release<
        R: ResidentPageLifecycle,
        const FT: usize, const FA: usize, const FV: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &R,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<PreparedOrdinaryStartFailedFinalRelease, KernelStatus> {
        let held = lease.address_space_reclaim.ok_or(KernelStatus::WrongState)?;
        let rollback = held.unpublished.ok_or(KernelStatus::OperationDenied)?;
        let slot = self.locate_process(held.process)?;
        let prepared = PreparedOrdinaryStartFailedFinalRelease {
            process: held.process, exit: held.exit, address_space: lease.address_space,
            epoch: held.lifecycle_epoch,
            handle_snapshot: self.publication.handles(slot).snapshot_id(),
            details: OrdinaryUnpublishedRollbackAddressSpaceClosureDetails {
                permit: rollback.permit, authority: lease.identity.authority,
                launch: lease.identity.launch, lease_digest: rollback.lease_digest,
                lease_count: rollback.lease_count, fault_closure_digest: rollback.fault_closure_digest,
            },
        };
        self.validate_ordinary_start_failed_final_release(lease, &prepared, fault, resident, waits)?;
        Ok(prepared)
    }

    fn validate_ordinary_start_failed_final_release<
        R: ResidentPageLifecycle,
        const FT: usize, const FA: usize, const FV: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &self,
        lease: &OrdinaryCreatorLease,
        prepared: &PreparedOrdinaryStartFailedFinalRelease,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &R,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || !lease.closing || !lease.initial_backings_complete()
            || lease.is_physically_closed() || lease.address_space != prepared.address_space
        { return Err(KernelStatus::WouldBlock); }
        let held = lease.address_space_reclaim.ok_or(KernelStatus::WrongState)?;
        let rollback = held.unpublished.ok_or(KernelStatus::OperationDenied)?;
        let details = OrdinaryUnpublishedRollbackAddressSpaceClosureDetails {
            permit: rollback.permit, authority: lease.identity.authority, launch: lease.identity.launch,
            lease_digest: rollback.lease_digest, lease_count: rollback.lease_count,
            fault_closure_digest: rollback.fault_closure_digest,
        };
        if held.process != prepared.process || held.exit != prepared.exit
            || held.lifecycle_epoch != prepared.epoch || prepared.details != details
            || details.lease_digest == [0; 32] || details.lease_count == 0
            || details.fault_closure_digest == [0; 32]
        { return Err(KernelStatus::StalePermit); }
        let record = self.preflight_typed_final_release(prepared.process, prepared.exit, resident, false)?;
        if record.termination.cause != TerminationCause::StartFailed
            || record.termination.actor != TerminationActor::Kernel
            || record.termination.lifecycle_epoch != prepared.epoch
            || record.termination.address_space != Some(prepared.address_space)
            || record.termination.context != Some(BoundExecutionContext {
                process: prepared.process, subject: lease.identity.target().subject,
                workspace: lease.identity.workspace, package_instance: lease.identity.package_instance,
            })
        { return Err(KernelStatus::StalePermit); }
        let permit_slot = self.locate_permit(details.permit).map_err(map_permit_locate_error)?;
        if !matches!(self.permits[permit_slot], PermitSlot::Aborted {
            generation, process, launch, authority, revocation_epoch, system_parent,
            issuer, lifecycle_epoch, target_finalized: false, ..
        } if generation == details.permit.generation && process == prepared.process
            && launch == details.launch && authority == details.authority
            && revocation_epoch == lease.identity.authority_epoch
            && issuer == (PermitIssuer::Assembler { assembly: lease.identity.assembly })
            && lifecycle_epoch == prepared.epoch
            && system_parent == lease.identity.parent)
        { return Err(KernelStatus::StalePermit); }
        self.ordinary_creator_detached(lease)?;
        let mut thread_count = 0usize;
        self.for_process_threads(prepared.process, |thread| {
            if !matches!(self.threads[thread.slot as usize], ThreadSlot::Frozen {
                generation, process, ..
            } if generation == thread.generation && process == prepared.process) {
                return Err(KernelStatus::StalePermit);
            }
            thread_count += 1;
            Ok(())
        })?;
        if thread_count != 1 { return Err(KernelStatus::StalePermit); }
        self.preflight_unbind_waiters(prepared.process, waits)?;
        fault.validate_initial_views_terminal(prepared.address_space)?;
        let process_slot = self.locate_process(prepared.process)?;
        preflight_unpublished_quiescent_handle_table(self.publication.handles(process_slot),
            Some(prepared.handle_snapshot))?;
        Ok(())
    }

    /// Every fallible authority/backing/AS/fault check precedes this tail. The
    /// ordinary child LA remains with its original assembler; it is not a Boot LA.
    pub(crate) fn commit_ordinary_start_failed_final_release<
        R: ResidentPageLifecycle,
        const FT: usize, const FA: usize, const FV: usize,
        const WT: usize, const WS: usize, const WR: usize,
    >(
        &mut self,
        lease: &mut OrdinaryCreatorLease,
        prepared: PreparedOrdinaryStartFailedFinalRelease,
        fault: &FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut R,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> CompletionRecord {
        self.validate_ordinary_start_failed_final_release(lease, &prepared, fault, resident, waits)
            .expect("same gate retains the exact actual ordinary rollback and terminal backing facts");
        self.commit_unbind_waiters(prepared.process, waits);
        let closure = self.commit_address_space_closure(prepared.address_space, resident,
            AddressSpaceClosureDetails::OrdinaryUnpublishedRollback(prepared.details));
        let completion = self.commit_unpublished_typed_completion_record(prepared.process,
            prepared.exit, prepared.handle_snapshot, closure);
        self.record_ordinary_address_space_closure(lease, &completion.address_space_closure)
            .expect("the just-committed ordinary completion retains this original lease's closure");
        completion
    }

    /// Retain only the identity of a real AS closure already committed by D90. The
    /// actual receipt remains the lifecycle completion's receipt; this is no signer.
    pub(crate) fn record_ordinary_address_space_closure(
        &self,
        lease: &mut OrdinaryCreatorLease,
        closure: &AddressSpaceClosureFact,
    ) -> Result<(), KernelStatus> {
        if !lease.is_address_space_owned() || !lease.initial_backings_complete() {
            return Err(KernelStatus::WouldBlock);
        }
        let witness = lease.address_space_reclaim.ok_or(KernelStatus::WrongState)?;
        if closure.address_space() != lease.address_space
            || closure.previous_generation() != lease.address_space.generation
            || closure.process() != witness.process
            || closure.exit() != witness.exit
            || closure.lifecycle_epoch() != witness.lifecycle_epoch
            || lease.transferred_seal_digest != Some(closure.initial_layout_seal_digest())
            || closure.closure_digest() == [0; 32]
        {
            return Err(KernelStatus::StalePermit);
        }
        // The authoritative completion, including PublishedD90 versus unpublished
        // rollback, must retain this exact receipt after its AS arena slot advances.
        if self.completion_of(witness.process).is_none_or(|completion| {
            completion.exit != witness.exit || completion.address_space_closure != *closure
        }) {
            return Err(KernelStatus::StalePermit);
        }
        let fact = OrdinaryCreatorClosureFact {
            identity_digest: lease.identity.digest(), address_space: lease.address_space,
            outcome: closure.outcome(), closure_digest: closure.closure_digest(),
        };
        if lease.physical_closure.is_some_and(|held| held != fact) {
            return Err(KernelStatus::StalePermit);
        }
        lease.physical_closure = Some(fact);
        Ok(())
    }
}

/// Bounded storage in the original MemoryControl owner, including unknown/lost replies.
/// Production has fourteen AS slots; reservations and retained terminal results share this
/// bound and may exhaust it earlier. This is not a consumer quota or a wire admission promise.
pub(crate) const ORDINARY_CREATOR_OPERATION_CAPACITY: usize = 16;

pub(crate) struct OrdinaryCreatorOperation {
    key: u64,
    phase: OrdinaryCreatorOperationPhase,
    acknowledged: bool,
}

enum OrdinaryCreatorOperationPhase {
    Reserved(OrdinaryCreatorIdentity),
    Created(OrdinaryCreatorLease),
    ConsumedNoCreator(OrdinaryCreatorIdentity),
    // Physical payload has retired, but the original consumed launch remains
    // observable until the existing LA-namespace retirement rule permits reuse.
    Transferred { identity: OrdinaryCreatorIdentity, address_space: AddressSpaceId },
}

impl OrdinaryCreatorOperation {
    fn identity(&self) -> OrdinaryCreatorIdentity {
        match &self.phase {
            OrdinaryCreatorOperationPhase::Reserved(identity)
            | OrdinaryCreatorOperationPhase::ConsumedNoCreator(identity) => *identity,
            OrdinaryCreatorOperationPhase::Transferred { identity, .. } => *identity,
            OrdinaryCreatorOperationPhase::Created(lease) => lease.identity,
        }
    }

    fn terminal(&self) -> bool {
        match &self.phase {
            OrdinaryCreatorOperationPhase::ConsumedNoCreator(_)
            | OrdinaryCreatorOperationPhase::Transferred { .. } => true,
            OrdinaryCreatorOperationPhase::Created(lease) => {
                lease.physical_closure.is_some() && lease.initial_backings_complete()
            }
            OrdinaryCreatorOperationPhase::Reserved(_) => false,
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn has_unacknowledged_initial_stack(&self) -> bool {
        matches!(&self.phase,OrdinaryCreatorOperationPhase::Created(lease)
            if lease.initial_stack.as_ref().is_some_and(|state| !state.is_acknowledged()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RetainedOrdinaryCreatorPhase {
    Reserved,
    Created(OrdinaryCreatorProgress),
    Transferred,
    ConsumedNoCreator,
}

/// Observation only. It never contains a lease or authorizes reconstruction from an AS id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RetainedOrdinaryCreatorObservation {
    pub(crate) key: u64,
    pub(crate) address_space: Option<AddressSpaceId>,
    pub(crate) phase: RetainedOrdinaryCreatorPhase,
}

impl MemoryControlAuthority {
    fn validate_retained_ordinary_control(
        &self,
        active: ActiveMemoryControlFact,
    ) -> Result<(), KernelStatus> {
        if self.active_fact(active.object(), active.start()) == Ok(active)
            || matches!(self.prepare_d90_revocation(active, true), Ok(None))
        {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    fn retained_ordinary_slot(
        &self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<usize, KernelStatus> {
        self.validate_retained_ordinary_control(active)?;
        let slot = self
            .ordinary_creator_operations
            .iter()
            .position(|entry| {
                entry
                    .as_ref()
                    .is_some_and(|entry| entry.key == key && key != 0)
            })
            .ok_or(KernelStatus::StalePermit)?;
        let identity = self.ordinary_creator_operations[slot]
            .as_ref()
            .unwrap()
            .identity();
        if identity.memory_control != active.object()
            || identity.control_epoch != active.control_epoch()
            || identity.mm != active.start().process
            || identity.mm_epoch != active.start().lifecycle_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(slot)
    }

    /// Internal mechanical admission. The runtime joint must supply the current direct
    /// assembler from an authenticated Reply/Invocation, never from caller descriptor words.
    /// Exact replay rechecks current authority without repeating first-allocation duplicate scan.
    pub(crate) fn validate_retained_ordinary_creator<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        target: Option<(AssemblyRevision, PackageInstanceId)>,
        now: Deadline,
    ) -> Result<u64, KernelStatus> {
        let identity = self.preflight_ordinary_launch_identity(
            lifecycle,
            active,
            assembler,
            authority_handle,
            launch,
            target,
            now,
        )?;
        if let Some(entry) = self
            .ordinary_creator_operations
            .iter()
            .flatten()
            .find(|entry| {
                let found = entry.identity();
                found.assembler == identity.assembler
                    && found.assembler_epoch == identity.assembler_epoch
                    && found.authority == identity.authority
                    && found.launch == identity.launch
            })
        {
            return if entry.identity() == identity {
                Ok(entry.key)
            } else {
                Err(KernelStatus::OperationDenied)
            };
        }
        lifecycle.preflight_ordinary_creator_first_allocation(identity)?;
        let next = self
            .next_ordinary_creator_key
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        // Only a successfully admitted successor from the same actual assembler can
        // relinquish ACKed outcomes, and only after their original child LA generation
        // retired. Live LA namespaces retain exact consumed launches; numeric launch IDs
        // have no global ordering. A live/unknown oldest entry blocks the consumed prefix.
        let mut reclaim = [false; ORDINARY_CREATOR_OPERATION_CAPACITY];
        loop {
            let oldest = self
                .ordinary_creator_operations
                .iter()
                .enumerate()
                .filter(|(slot, entry)| !reclaim[*slot] && entry.is_some())
                .min_by_key(|(_, entry)| entry.as_ref().unwrap().key);
            let Some((slot, Some(entry))) = oldest else {
                break;
            };
            let found = entry.identity();
            if !entry.acknowledged
                || !entry.terminal()
                || found.assembler != identity.assembler
                || found.assembler_epoch != identity.assembler_epoch
                || !lifecycle.ordinary_creator_namespace_retired(found)
            {
                break;
            }
            reclaim[slot] = true;
        }
        let slot = self
            .ordinary_creator_operations
            .iter()
            .enumerate()
            .position(|(slot, entry)| entry.is_none() || reclaim[slot])
            .ok_or(KernelStatus::ResourceExhausted)?;
        for (slot, entry) in self.ordinary_creator_operations.iter_mut().enumerate() {
            if reclaim[slot] {
                *entry = None;
            }
        }
        let key = self.next_ordinary_creator_key;
        self.ordinary_creator_operations[slot] = Some(OrdinaryCreatorOperation {
            key,
            phase: OrdinaryCreatorOperationPhase::Reserved(identity),
            acknowledged: false,
        });
        self.next_ordinary_creator_key = next;
        Ok(key)
    }

    pub(crate) fn begin_retained_ordinary_creator<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<RetainedOrdinaryCreatorObservation, KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let retained = self.ordinary_creator_operations[slot].as_ref().unwrap().identity();
        let identity = self.preflight_ordinary_launch_identity(
            lifecycle,
            active,
            assembler,
            authority_handle,
            launch,
            Some((retained.assembly, retained.package_instance)),
            now,
        )?;
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        if entry.identity() != identity {
            return Err(KernelStatus::OperationDenied);
        }
        match &entry.phase {
            OrdinaryCreatorOperationPhase::Reserved(_) => {
                lifecycle.preflight_ordinary_creator_first_allocation(identity)?;
                let lease = lifecycle.allocate_ordinary_creator(identity)?;
                // Original owner publication immediately follows the only fallible allocation.
                self.ordinary_creator_operations[slot]
                    .as_mut()
                    .unwrap()
                    .phase = OrdinaryCreatorOperationPhase::Created(lease);
            }
            OrdinaryCreatorOperationPhase::Created(_) => {}
            OrdinaryCreatorOperationPhase::ConsumedNoCreator(_)
            | OrdinaryCreatorOperationPhase::Transferred { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
        }
        self.query_retained_ordinary_creator(lifecycle, active, key)
    }

    pub(crate) fn query_retained_ordinary_creator<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<RetainedOrdinaryCreatorObservation, KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        let (address_space, phase) = match &entry.phase {
            OrdinaryCreatorOperationPhase::Reserved(_) => {
                (None, RetainedOrdinaryCreatorPhase::Reserved)
            }
            OrdinaryCreatorOperationPhase::ConsumedNoCreator(_) => {
                (None, RetainedOrdinaryCreatorPhase::ConsumedNoCreator)
            }
            OrdinaryCreatorOperationPhase::Transferred { address_space, .. } => {
                (Some(*address_space), RetainedOrdinaryCreatorPhase::Transferred)
            }
            OrdinaryCreatorOperationPhase::Created(lease) => (
                Some(lease.address_space),
                if lease.logical_custody == OrdinaryCreatorLogicalCustody::AddressSpaceOwned {
                    RetainedOrdinaryCreatorPhase::Transferred
                } else {
                    RetainedOrdinaryCreatorPhase::Created(
                        lifecycle.ordinary_creator_progress(lease)?,
                    )
                },
            ),
        };
        Ok(RetainedOrdinaryCreatorObservation {
            key,
            address_space,
            phase,
        })
    }

    /// Lost Validate lookup from the actual current assembler incarnation. Lookup neither
    /// requires the old LA to remain live nor reserves anything; absence is only stale.
    pub(crate) fn lookup_retained_ordinary_creator(
        &self,
        active: ActiveMemoryControlFact,
        assembler: StartFact,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        assembly: AssemblyRevision,
        package_instance: PackageInstanceId,
    ) -> Result<u64, KernelStatus> {
        self.validate_retained_ordinary_control(active)?;
        let entry = self
            .ordinary_creator_operations
            .iter()
            .flatten()
            .find(|entry| {
                let found = entry.identity();
                found.assembler == assembler.process
                    && found.assembler_epoch == assembler.lifecycle_epoch
                    && found.authority_handle == authority_handle
                    && found.launch == launch
                    && found.assembly == assembly
                    && found.package_instance == package_instance
            })
            .ok_or(KernelStatus::StalePermit)?;
        self.retained_ordinary_slot(active, entry.key)?;
        Ok(entry.key)
    }

    pub(crate) fn cancel_retained_ordinary_creator_before_begin(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_mut().unwrap();
        match entry.phase {
            OrdinaryCreatorOperationPhase::Reserved(identity) => {
                entry.phase = OrdinaryCreatorOperationPhase::ConsumedNoCreator(identity);
                Ok(())
            }
            OrdinaryCreatorOperationPhase::ConsumedNoCreator(_) => Ok(()),
            OrdinaryCreatorOperationPhase::Created(_)
            | OrdinaryCreatorOperationPhase::Transferred { .. } => Err(KernelStatus::WrongState),
        }
    }

    /// The same-gate runtime cleanup borrows the original lease to prepare/commit cancellation,
    /// scrub and close through the existing lifecycle/fault/resident owners. No take/rebuild.
    pub(crate) fn retained_ordinary_creator_lease_mut(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<&mut OrdinaryCreatorLease, KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        match &mut self.ordinary_creator_operations[slot]
            .as_mut()
            .unwrap()
            .phase
        {
            OrdinaryCreatorOperationPhase::Created(lease) => Ok(lease),
            _ => Err(KernelStatus::WrongState),
        }
    }

    pub(crate) fn acknowledge_retained_ordinary_creator(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_mut().unwrap();
        if !entry.terminal() {
            return Err(KernelStatus::WouldBlock);
        }
        #[cfg(feature = "c4-memory-import")]
        if matches!(&entry.phase,OrdinaryCreatorOperationPhase::Created(lease)
            if lease.initial_stack.as_ref().is_some_and(|state| !state.is_acknowledged()))
        {
            return Err(KernelStatus::WouldBlock);
        }
        entry.acknowledged = true;
        Ok(())
    }

    pub(crate) fn mark_retained_ordinary_creator_closing(
        &mut self,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<(), KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        if let OrdinaryCreatorOperationPhase::Created(lease) = &mut self.ordinary_creator_operations
            [slot]
            .as_mut()
            .unwrap()
            .phase
        {
            if lease.logical_custody != OrdinaryCreatorLogicalCustody::MmOwned {
                return Err(KernelStatus::WrongState);
            }
            lease.closing = true;
        }
        Ok(())
    }

    pub(crate) fn ordinary_creator_retirement_ready(&self) -> bool {
        self.ordinary_creator_operations
            .iter()
            .flatten()
            .all(|entry| entry.terminal() && entry.acknowledged)
    }
}

#[cfg(feature = "c4-memory-import")]
impl RetainedOrdinaryCreatorObservation {
    pub(crate) fn wire(self) -> shared::memory_control_ordinary::MemoryControlOrdinaryObservation {
        use shared::memory_control_ordinary::MemoryControlOrdinaryPhase as Wire;
        let phase = match self.phase {
            RetainedOrdinaryCreatorPhase::Reserved => Wire::Reserved,
            RetainedOrdinaryCreatorPhase::ConsumedNoCreator => Wire::ConsumedNoCreator,
            RetainedOrdinaryCreatorPhase::Transferred => Wire::Transferred,
            RetainedOrdinaryCreatorPhase::Created(progress) => match progress {
                OrdinaryCreatorProgress::Building => Wire::Building,
                OrdinaryCreatorProgress::Unbound => Wire::Unbound,
                OrdinaryCreatorProgress::AwaitingScrub { .. } => Wire::AwaitingScrub,
                OrdinaryCreatorProgress::PhysicalClosed(_) => Wire::PhysicalClosed,
            },
        };
        shared::memory_control_ordinary::MemoryControlOrdinaryObservation {
            creator_key: self.key,
            phase,
            address_space: self.address_space.map(|id| {
                shared::kernel_abi::MemoryControlAddressSpaceIdentity::new(id.slot, id.generation)
                    .unwrap()
            }),
        }
    }
}

#[cfg(feature = "c4-memory-import")]
impl MemoryControlAuthority {
    /// Compare the actual invocation's immutable Header with the same current original LA
    /// whose parent, incarnation and SYSTEM scope the creator core authenticates.
    pub(crate) fn preflight_ordinary_creator_header<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        launch: LaunchOperationId,
        header: shared::memory_service::MmOrdinaryHeader,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        header
            .validate()
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let target = shared::native_action::NativeTargetReference::parse(&header.target)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let identity = self.preflight_ordinary_launch_identity(
            lifecycle,
            active,
            assembler,
            header.caller_local_la,
            launch,
            Some((AssemblyRevision::new(header.assembly_revision).ok_or(KernelStatus::InvalidDescriptor)?,
                PackageInstanceId::new(header.package_instance).ok_or(KernelStatus::InvalidDescriptor)?)),
            now,
        )?;
        let LaunchAuthoritySlot::Occupied { scope, .. } =
            lifecycle.authorities[identity.authority.slot as usize]
        else {
            return Err(KernelStatus::StalePermit);
        };
        if let Some(parent)=lifecycle.system_launch_parent(identity.authority) {
            if lifecycle.system_launch_checked_source(parent.issuer())?
                .is_some_and(|approved| approved!=target.action.source_object_id) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        let expected_realm = match scope.subject {
            ExecutionSubject::System { .. } => shared::native_action::DeploymentRealm::System,
            ExecutionSubject::User(user) => shared::native_action::DeploymentRealm::User(user.raw()),
            ExecutionSubject::BootRoot { .. } => return Err(KernelStatus::OperationDenied),
        };
        // The launch RPC may end before the authority held by its initial plan.
        if identity.assembly.raw() != header.assembly_revision
            || identity.package_instance.raw() != header.package_instance
            || target.action.realm != expected_realm
            || scope.deadline.clock_epoch != header.outer_end.clock_epoch
            || header.outer_end.ticks > scope.deadline.ticks
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Close admission in the actual Output owners, then detach the original complete AS.
    /// No backing release, ACK, Output retirement or physical AS closure occurs here.
    pub(crate) fn detach_retained_ordinary_creator_with_outputs<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<RetainedOrdinaryCreatorObservation, KernelStatus> {
        self.mark_retained_ordinary_creator_closing(active, key)?;
        self.abort_retained_ordinary_initial_layout(
            lifecycle, fault, resident, objects, active, key,
        )?;
        let observed = self.query_retained_ordinary_creator(lifecycle, active, key)?;
        match observed.phase {
            RetainedOrdinaryCreatorPhase::Created(
                OrdinaryCreatorProgress::Building | OrdinaryCreatorProgress::Unbound,
            ) => {
                let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
                let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
                for (_, binding) in lease.ordinary_outputs() {
                    objects.close_ordinary_output(binding.id, owner)?;
                }
                let cancel_key = lifecycle.ordinary_creator_cancel_key(lease)?;
                let custody = fault.ordinary_creator_views_custody(owner)?;
                let prepared = lifecycle.prepare_ordinary_creator_cancel_with_outputs(
                    lease, key, cancel_key, &custody, objects, fault, resident,
                )?;
                lifecycle
                    .commit_ordinary_creator_cancel(lease, prepared, custody, fault, resident)
                    .map_err(|(status, _custody)| status)?;
            }
            RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::AwaitingScrub {
                ..
            }) => {}
            RetainedOrdinaryCreatorPhase::Transferred => return Err(KernelStatus::WrongState),
            _ => return Err(KernelStatus::WrongState),
        }
        self.query_retained_ordinary_creator(lifecycle, active, key)
    }

    /// Cancel the original Building target with its actual Vacant or retained unpublished
    /// view custody. Pending mapping tokens require typed unmapped cleanup first; live
    /// private pages proceed through the original detach and scrub cursor.
    pub(crate) fn cancel_retained_building_ordinary_creator<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<RetainedOrdinaryCreatorObservation, KernelStatus> {
        self.mark_retained_ordinary_creator_closing(active, key)?;
        let observed = self.query_retained_ordinary_creator(lifecycle, active, key)?;
        match observed.phase {
            RetainedOrdinaryCreatorPhase::Reserved => {
                self.cancel_retained_ordinary_creator_before_begin(active, key)?;
            }
            RetainedOrdinaryCreatorPhase::ConsumedNoCreator
            | RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_)) => {
            }
            RetainedOrdinaryCreatorPhase::Transferred => return Err(KernelStatus::WrongState),
            RetainedOrdinaryCreatorPhase::Created(
                OrdinaryCreatorProgress::Building | OrdinaryCreatorProgress::Unbound,
            ) => {
                let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
                // Outputs here are still uninstalled cache owners. Their real Close/ACK
                // must finish in the runtime before any AS detach or terminal report.
                if !lease.initial_backings_complete() {
                    return Err(KernelStatus::WouldBlock);
                }
                let cancel_key = lifecycle.ordinary_creator_cancel_key(lease)?;
                let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
                let custody = fault.ordinary_creator_views_custody(owner)?;
                let prepared = lifecycle.prepare_ordinary_creator_cancel(
                    lease, cancel_key, &custody, fault, resident,
                )?;
                lifecycle
                    .commit_ordinary_creator_cancel(lease, prepared, custody, fault, resident)
                    .map_err(|(status, _vacant)| status)?;
                if matches!(lifecycle.ordinary_creator_progress(lease)?,
                    OrdinaryCreatorProgress::AwaitingScrub { remaining_pages } if remaining_pages != 0)
                {
                    return Err(KernelStatus::WouldBlock);
                }
                lifecycle.close_ordinary_creator_physical(lease, fault, resident)?;
            }
            RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::AwaitingScrub {
                remaining_pages: 0,
            }) => {
                let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
                lifecycle.close_ordinary_creator_physical(lease, fault, resident)?;
            }
            RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::AwaitingScrub {
                ..
            }) => return Err(KernelStatus::WouldBlock),
        }
        self.query_retained_ordinary_creator(lifecycle, active, key)
    }
}

#[cfg(feature = "c4-memory-import")]
impl MemoryControlAuthority {
    fn preflight_ordinary_creator_mm_death(
        &self,
        active: ActiveMemoryControlFact,
        termination: &TerminationFact,
    ) -> Result<(), KernelStatus> {
        if !matches!(self.prepare_d90_revocation(active, true), Ok(None))
            || termination.process != active.start().process
            || termination.lifecycle_epoch != active.start().lifecycle_epoch
            || termination.context != Some(active.start().context)
            || termination.address_space != Some(active.start().address_space)
            || termination.cause == TerminationCause::StartFailed
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn next_ordinary_creator_mm_death_key(
        &self,
        active: ActiveMemoryControlFact,
        termination: &TerminationFact,
    ) -> Result<Option<u64>, KernelStatus> {
        self.preflight_ordinary_creator_mm_death(active, termination)?;
        Ok(self
            .ordinary_creator_operations
            .iter()
            .flatten()
            .filter(|entry| {
                let mm_owned = match &entry.phase {
                    OrdinaryCreatorOperationPhase::Reserved(_) => true,
                    OrdinaryCreatorOperationPhase::ConsumedNoCreator(_) => false,
                    OrdinaryCreatorOperationPhase::Transferred { .. } => false,
                    OrdinaryCreatorOperationPhase::Created(lease) => {
                        lease.logical_custody == OrdinaryCreatorLogicalCustody::MmOwned
                    }
                };
                mm_owned && (!entry.terminal() || entry.has_unacknowledged_initial_stack())
            })
            .map(|entry| entry.key)
            .min())
    }

    /// Loss/expiry is a mechanical trigger, never a terminal/refund fact. Query's original
    /// owner must still execute real NoCreator consumption or physical AS closure afterward.
    pub(crate) fn retained_ordinary_creator_requires_cancel<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        now: Deadline,
    ) -> Result<bool, KernelStatus> {
        let slot = self.retained_ordinary_slot(active, key)?;
        let entry = self.ordinary_creator_operations[slot].as_ref().unwrap();
        if !matches!(
            self.query_retained_ordinary_creator(lifecycle, active, key)?
                .phase,
            RetainedOrdinaryCreatorPhase::Reserved
                | RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::Building)
                | RetainedOrdinaryCreatorPhase::Created(
                    OrdinaryCreatorProgress::AwaitingScrub { .. }
                )
        ) {
            return Ok(false);
        }
        let identity = entry.identity();
        let Ok(caller) = lifecycle.start_fact(identity.assembler) else {
            return Ok(true);
        };
        if caller.lifecycle_epoch != identity.assembler_epoch {
            return Ok(true);
        }
        let Ok(table) = lifecycle.process_handle_table(identity.assembler) else {
            return Ok(true);
        };
        let Ok(cap) = table.resolve(
            identity.authority_handle,
            HandleType::LaunchAuthority,
            Rights::NONE,
        ) else {
            return Ok(true);
        };
        if cap.object != identity.authority || cap.is_borrowed() {
            return Ok(true);
        }
        let Ok(la) = lifecycle.locate_launch_authority(identity.authority) else {
            return Ok(true);
        };
        let LaunchAuthoritySlot::Occupied {
            scope,
            revocation_epoch,
            ..
        } = lifecycle.authorities[la]
        else {
            return Ok(true);
        };
        if revocation_epoch != identity.authority_epoch
            || lifecycle.system_launch_parent(identity.authority) != identity.parent
            || scope.subject != identity.target().subject
            || scope.workspace != identity.workspace
            || scope.deadline.clock_epoch != now.clock_epoch
            || now.ticks >= scope.deadline.ticks
            || lifecycle
                .preflight_system_launch_charge(identity.parent, 0, 0)
                .is_err()
        {
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn progress_retained_ordinary_creator_query<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const FT: usize,
        const FA: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        now: Deadline,
        fault: &mut FaultDispatchAuthority<FT, FA, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) -> Result<RetainedOrdinaryCreatorObservation, KernelStatus> {
        if self.retained_ordinary_creator_requires_cancel(lifecycle, active, key, now)? {
            match self
                .cancel_retained_building_ordinary_creator(lifecycle, active, key, fault, resident)
            {
                Ok(observed) => return Ok(observed),
                // A real staged token or remaining physical scrub retains original custody.
                // Query still reports that actual phase so MM can keep its bounded fair work.
                Err(KernelStatus::WouldBlock) => {}
                Err(status) => return Err(status),
            }
        }
        self.query_retained_ordinary_creator(lifecycle, active, key)
    }

    /// D90 consumption is distinct from Native ACK. The runtime first fixes the original
    /// ledger/lifecycle TerminationFact, freezes execution and physically closes the original
    /// Source generation. This leaf can consume only actual creator terminals, never unknown.
    pub(crate) fn consume_ordinary_creator_mm_death<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        active: ActiveMemoryControlFact,
        termination: &TerminationFact,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
    ) -> Result<(), KernelStatus> {
        self.preflight_ordinary_creator_mm_death(active, termination)?;
        if !objects.source_generation_complete(active.generation().raw())
            || self
                .ordinary_creator_operations
                .iter()
                .flatten()
                .any(|entry| {
                    let mm_owned = match &entry.phase {
                        OrdinaryCreatorOperationPhase::Reserved(_)
                        | OrdinaryCreatorOperationPhase::ConsumedNoCreator(_) => true,
                        OrdinaryCreatorOperationPhase::Created(lease) => {
                            lease.logical_custody == OrdinaryCreatorLogicalCustody::MmOwned
                        }
                        OrdinaryCreatorOperationPhase::Transferred { .. } => false,
                    };
                    mm_owned && (!entry.terminal() || entry.has_unacknowledged_initial_stack())
                })
        {
            return Err(KernelStatus::WouldBlock);
        }
        for entry in &mut self.ordinary_creator_operations {
            let mm_owned = entry.as_ref().is_some_and(|entry| match &entry.phase {
                OrdinaryCreatorOperationPhase::Reserved(_)
                | OrdinaryCreatorOperationPhase::ConsumedNoCreator(_) => true,
                OrdinaryCreatorOperationPhase::Created(lease) => {
                    lease.logical_custody == OrdinaryCreatorLogicalCustody::MmOwned
                }
                OrdinaryCreatorOperationPhase::Transferred { .. } => false,
            });
            if mm_owned {
                *entry = None;
            }
        }
        Ok(())
    }
}
