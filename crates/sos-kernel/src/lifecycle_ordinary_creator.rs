//! Ordinary launch resource custody in the original AddressSpace arena. This internal
//! mechanism does not authenticate an IPC request or introduce a Native creation operation.
//! The runtime composite must authenticate the current MM capability and the assembler's
//! sealed request before entry; the owners below independently recheck their retained facts.

use super::*;
use crate::memory_control::{ActiveMemoryControlFact, MemoryControlAuthority};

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
    authority_epoch: u32,
    launch: LaunchOperationId,
    assembly: AssemblyRevision,
    target: ExecutionContext,
}

impl OrdinaryCreatorIdentity {
    pub(crate) fn digest(self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        self.hash_into(&mut hasher);
        *hasher.finalize().as_bytes()
    }

    fn hash_into(self, hasher: &mut blake3::Hasher) {
        hasher.update(b"ScriptOS Ordinary Launch Creator v1\0");
        for object in [self.memory_control, self.mm, self.assembler, self.authority] {
            hasher.update(&(object.kind as u16).to_le_bytes());
            hasher.update(&object.slot.to_le_bytes());
            hasher.update(&object.generation.to_le_bytes());
        }
        hasher.update(&self.control_epoch.to_le_bytes());
        hasher.update(&self.mm_epoch.raw().to_le_bytes());
        hasher.update(&self.assembler_epoch.raw().to_le_bytes());
        hasher.update(&self.authority_epoch.to_le_bytes());
        hasher.update(&self.launch.raw().to_le_bytes());
        hasher.update(&self.assembly.raw().to_le_bytes());
        hasher.update(&self.target.workspace.workspace.raw().to_le_bytes());
        hasher.update(&self.target.workspace.generation.to_le_bytes());
        // This first ordinary SYSTEM slice binds the exact target subject below.
        let ExecutionSubject::System {
            assembly,
            package_instance,
        } = self.target.subject
        else {
            unreachable!("ordinary creator identity is minted only for SYSTEM targets");
        };
        hasher.update(&assembly.raw().to_le_bytes());
        hasher.update(&package_instance.raw().to_le_bytes());
        hasher.update(&self.target.package_instance.raw().to_le_bytes());
    }

    pub(super) fn matches_seal(self, seal: InitialLayoutSeal) -> bool {
        seal.launch_operation == self.launch
            && seal.assembly_revision == self.assembly
            && matches!(seal.pager, InitialPagerMode::ServicePager(binding) if binding.pager == self.mm)
            && seal.boot_import_window.is_none()
    }

    pub(super) fn matches_charge(self, charge: ChargeOwner) -> bool {
        charge.subject == self.target.subject
            && charge.workspace == self.target.workspace.workspace
            && charge.package_instance == self.target.package_instance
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
            && self.target.subject == scope.subject
            && self.target.workspace == scope.workspace
            && self.target.package_instance == descriptor.package_instance
    }
}

/// Move-only local resource lease. A retained observation cannot recreate it from selectors.
/// It remains with the original runtime operation across refusal, lost reply or MM death.
#[must_use = "retain the creator lease until original custody moves or terminal resources close"]
#[derive(Debug)]
pub(crate) struct OrdinaryCreatorLease {
    identity: OrdinaryCreatorIdentity,
    address_space: AddressSpaceId,
    physical_closure: Option<OrdinaryCreatorClosureFact>,
}

impl OrdinaryCreatorLease {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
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
    /// Trusted runtime primitive, not a wire dispatcher. Recheck the original Active MM owner
    /// before allocating any target resource; a stale held Active observation cannot create.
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
        if self.active_fact(active.object(), active.start())? != active
            || lifecycle.start_fact(active.start().process)? != active.start()
        {
            return Err(KernelStatus::StalePermit);
        }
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
    fn begin_ordinary_creator(
        &mut self,
        active: ActiveMemoryControlFact,
        assembler: ObjectRef,
        authority_handle: RawHandle,
        launch: LaunchOperationId,
        now: Deadline,
    ) -> Result<OrdinaryCreatorLease, KernelStatus> {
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
        let ExecutionSubject::System {
            assembly,
            package_instance,
        } = scope.subject
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if scope.issuer != IssuerClass::Assembler
            || scope.workspace != assembler_start.context.workspace
            || scope.deadline.clock_epoch != now.clock_epoch
            || now.ticks >= scope.deadline.ticks
        {
            return Err(KernelStatus::OperationDenied);
        }
        // Exact child custody must belong to the actual assembler, including its current
        // issuer revocation. Closing an issuer cannot authorize a new resource operation.
        let parent = self
            .system_launch_parent(capability.object)
            .ok_or(KernelStatus::OperationDenied)?;
        self.system_launch_issuer_revocation(assembler, parent.issuer())?;
        self.preflight_system_launch_charge(Some(parent), 0, 0)?;

        let identity = OrdinaryCreatorIdentity {
            memory_control: active.object(),
            control_epoch: active.control_epoch(),
            mm: active.start().process,
            mm_epoch: active.start().lifecycle_epoch,
            assembler,
            assembler_epoch: assembler_start.lifecycle_epoch,
            authority: capability.object,
            authority_epoch,
            launch,
            assembly,
            target: ExecutionContext {
                subject: scope.subject,
                workspace: scope.workspace,
                package_instance,
            },
        };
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
            address_space: AddressSpaceId::new(object.slot, object.generation).unwrap(),
        })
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
    fn ordinary_creator_target(
        &self,
        lease: &OrdinaryCreatorLease,
        reservation: Option<(ResidentTeardownKey, [u8; 32])>,
    ) -> Result<OrdinaryCreatorTarget, KernelStatus> {
        self.validate_ordinary_creator_custody(lease)?;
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
                } => {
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

    pub(crate) fn ordinary_creator_cancel_key(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<ResidentTeardownKey, KernelStatus> {
        let target = self.ordinary_creator_target(lease, None)?;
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
    ) -> Result<
        (
            OrdinaryCreatorTarget,
            InitialViewsRollbackFact,
            D130ReclaimScan<AS>,
        ),
        KernelStatus,
    > {
        let target = self.ordinary_creator_target(lease, reservation)?;
        if key
            != ResidentTeardownKey::ordinary_creator(
                lease.identity,
                lease.address_space,
                target.layout_binding_digest,
            )
        {
            return Err(KernelStatus::StalePermit);
        }
        let fact = fault.preflight_initial_views_rollback(
            lease.address_space,
            custody,
            fault_reservation,
        )?;
        if fact.pager_mode.is_some_and(|mode| {
            !matches!(mode,
            InitialPagerMode::ServicePager(binding) if binding.pager == lease.identity.mm
                && binding.address_space == lease.address_space)
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        if let AddressSpaceSlot::InitialLayoutSealed { layout, .. } =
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
            |hasher| target.hash_into(hasher, lease, fact),
            |attachment| {
                if attachment.address_space != lease.address_space {
                    return self
                        .d130_observe_attachment(fault, attachment, fault_reservation, reservation)
                        .map(|(owner, view, perms)| (Some(owner), view, perms));
                }
                let record = self.ordinary_creator_mapping(lease, attachment.gva)?;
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
        let (target, fact, scan) =
            self.scan_ordinary_creator(lease, key, custody, fault, resident, None, None, None)?;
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
        target.hash_into(&mut hasher, lease, fact);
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
        fault.commit_initial_views_reservation(lease.address_space, custody, key, digest);
        let prepared = PreparedOrdinaryCreatorCancel {
            reclaim: AddressSpaceReclaimIdentity {
                teardown_key: key,
                address_space: lease.address_space,
                asid: target.asid,
                root: target.root,
                root_gpa,
                owner: AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity),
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
        let validation = (|| {
            resident.validate_d130_reservation(&prepared.resident_reservation)?;
            fault.validate_d130_fault_reservation(&prepared.fault_reservation)?;
            if reclaim.owner != AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity)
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
        fault.commit_initial_views_rollback(custody, prepared.fault_fact);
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

    fn ordinary_creator_detached(
        &self,
        lease: &OrdinaryCreatorLease,
    ) -> Result<AddressSpaceReclaimIdentity, KernelStatus> {
        let slot = self.locate_address_space(lease.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. }
                if reclaim.owner == AddressSpaceReclaimOwner::OrdinaryCreator(lease.identity)
                    && reclaim.address_space == lease.address_space =>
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
            return Ok(OrdinaryCreatorProgress::PhysicalClosed(fact));
        }
        if self.validate_ordinary_creator_custody(lease).is_ok() {
            return Ok(OrdinaryCreatorProgress::Unbound);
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
        if let Some(fact) = lease.physical_closure {
            return Ok(fact);
        }
        let reclaim = self.ordinary_creator_detached(lease)?;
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
}
