//! Ordinary output custody in the original creator lease and MM namespace.
//! No Source, public wire, second request journal or pool is added.
use super::*;
use crate::{
    lifecycle::{OrdinaryInitialViewOwner, SecurityScopeId, MAX_LAYOUT_MAPPINGS},
    objects::{ObjectAuthority, OrdinaryOutputCreation, OrdinaryOutputId},
};
use shared::{device_gateway::WorkspaceResourceIdentity, workspace_memory_gateway::MemoryMethod};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryOutputBinding {
    pub(crate) id: OrdinaryOutputId,
    // Consumed by the same namespace as Stack/Source/anonymous admission, retained
    // for the eventual canonical mapping record rather than allocating another scope.
    pub(crate) security_scope: SecurityScopeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryOutputSpec {
    pub(crate) canonical_slot: usize,
    pub(crate) byte_length: u64,
    pub(crate) object_hash: [u8; 32],
    pub(crate) execute: bool,
}

/// Metadata for the one shared MemoryControl page body. Original CacheObject/RP
/// writing state still owns the only write journal and content digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryOutputPageIntent {
    active: ActiveMemoryControlFact,
    key: u64,
    slot: usize,
    output: OrdinaryOutputId,
    owner: OrdinaryInitialViewOwner,
    index: u64,
    residency_commitment: [u8; 32],
    staging_va: u64,
    bytes: usize,
}

/// Transient target witness from the current original creator, not a caller's
/// claims struct or an install capability. Promotion alone never publishes PTEs.
pub(crate) struct OrdinaryOutputPageTarget<'a> {
    _lease: &'a crate::lifecycle::OrdinaryCreatorLease,
    owner: OrdinaryInitialViewOwner,
    output: OrdinaryOutputId,
    security_scope: SecurityScopeId,
    workspace: crate::lifecycle::WorkspaceGeneration,
    generation: BootGenerationId,
}
impl OrdinaryOutputPageTarget<'_> {
    pub(crate) fn owner(&self) -> OrdinaryInitialViewOwner {
        self.owner
    }
    pub(crate) fn output(&self) -> OrdinaryOutputId {
        self.output
    }
    pub(crate) fn security_scope(&self) -> SecurityScopeId {
        self.security_scope
    }
    pub(crate) fn workspace(&self) -> crate::lifecycle::WorkspaceGeneration {
        self.workspace
    }
    pub(crate) fn generation(&self) -> BootGenerationId {
        self.generation
    }
}

/// Original Prepared mapping and retained-view witness. It borrows the current
/// creator and both authorities, so no layout/view/Close mutation can interleave.
pub(crate) struct OrdinaryOutputMappingTarget<'a> {
    target: OrdinaryOutputPageTarget<'a>,
    mapping: &'a crate::lifecycle::PreparedInitialMapping,
    view: crate::fault::KernelMappingView,
    gva: u64,
}
impl OrdinaryOutputMappingTarget<'_> {
    pub(crate) fn target(&self) -> &OrdinaryOutputPageTarget<'_> {
        &self.target
    }
    pub(crate) fn record(&self) -> crate::lifecycle::MappingRecord {
        self.mapping.record()
    }
    pub(crate) fn view(&self) -> crate::fault::KernelMappingView {
        self.view
    }
    pub(crate) fn gva(&self) -> u64 {
        self.gva
    }
}

impl MemoryControlAuthority {
    #[cfg(target_arch = "riscv64")]
    pub(crate) fn snapshot_current_ordinary_output_page<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        index: u64,
        staging_va: u64,
        bytes: usize,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        lifecycle.preflight_current_ordinary_staging_owner(active.start())?;
        self.snapshot_ordinary_output_page_with(
            lifecycle,
            objects,
            active,
            key,
            slot,
            index,
            staging_va,
            bytes,
            now,
            |body| {
                for (part, chunk) in body
                    .chunks_mut(shared::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES as usize)
                    .enumerate()
                {
                    let va = staging_va
                        .checked_add(
                            (part * shared::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES as usize)
                                as u64,
                        )
                        .ok_or(KernelStatus::InvalidDescriptor)?;
                    let permit =
                        lifecycle.prepare_current_ordinary_staging_read(va, chunk.len())?;
                    if permit.process() != active.start().process {
                        return Err(KernelStatus::OperationDenied);
                    }
                    crate::uaccess::copy_from_current_user(permit, chunk)?;
                }
                Ok(())
            },
        )
    }

    fn snapshot_ordinary_output_page_with<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        index: u64,
        staging_va: u64,
        bytes: usize,
        now: Deadline,
        fill: impl FnOnce(&mut [u8; 4096]) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        if bytes != 4096 || staging_va == 0 || staging_va.checked_add(bytes as u64).is_none() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let binding = lease
            .ordinary_output(slot)
            .ok_or(KernelStatus::StalePermit)?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        let creation = objects.ordinary_output_creation(binding.id)?;
        if creation.owner != owner || index >= creation.byte_length / 4096 {
            return Err(KernelStatus::StalePermit);
        }
        let commitment = shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
            shared::workspace_memory_gateway::WorkspaceMemoryAction::Prepare,
            creation.residency,
        )
        .map_err(|_| KernelStatus::InvalidDescriptor)?
        .message_digest();
        let intent = OrdinaryOutputPageIntent {
            active,
            key,
            slot,
            output: binding.id,
            owner,
            index,
            residency_commitment: commitment,
            staging_va,
            bytes,
        };
        if let Some(held) = self.ordinary_page_intent {
            return match held {
                OrdinaryInitialPageIntent::Output(held) if held == intent => Ok(()),
                OrdinaryInitialPageIntent::Output(held)
                    if held.active == active
                        && held.key == key
                        && held.slot == slot
                        && held.index == index =>
                {
                    Err(KernelStatus::StalePermit)
                }
                _ => Err(KernelStatus::WouldBlock),
            };
        }
        self.ordinary_page_bytes.fill(0);
        if let Err(status) = fill(&mut self.ordinary_page_bytes) {
            self.ordinary_page_bytes.fill(0);
            return Err(status);
        }
        self.ordinary_page_intent = Some(OrdinaryInitialPageIntent::Output(intent));
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn snapshot_ordinary_output_page_for_test<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        index: u64,
        staging_va: u64,
        bytes: &[u8],
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.snapshot_ordinary_output_page_with(
            lifecycle,
            objects,
            active,
            key,
            slot,
            index,
            staging_va,
            bytes.len(),
            now,
            |body| {
                body.copy_from_slice(bytes);
                Ok(())
            },
        )
    }

    pub(crate) fn drive_retained_ordinary_output_write<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const RP: usize,
        const RA: usize,
        G: crate::boot_resident_gateway::BootResidentExchangeTransport,
        const W: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        resident: &mut crate::fault::ResidentPageAuthority<RP, RA>,
        gateway: &mut crate::boot_resident_gateway::BootResidentGatewayAdapter<G, W>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
        index: u64,
        now: Deadline,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)
            .map_err(NotSent)?;
        let Some(OrdinaryInitialPageIntent::Output(intent)) = self.ordinary_page_intent else {
            return Err(NotSent(KernelStatus::WouldBlock));
        };
        if intent.active != active
            || intent.key != key
            || intent.slot != slot
            || intent.index != index
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        let lease = self
            .retained_ordinary_creator_lease_mut(active, key)
            .map_err(NotSent)?;
        let binding = lease
            .ordinary_output(slot)
            .ok_or(NotSent(KernelStatus::StalePermit))?;
        let creation = objects
            .ordinary_output_creation(binding.id)
            .map_err(NotSent)?;
        let owner = lifecycle
            .ordinary_initial_view_owner(lease, key)
            .map_err(NotSent)?;
        let commitment = shared::workspace_memory_gateway::WorkspaceMemoryPage::request(
            shared::workspace_memory_gateway::WorkspaceMemoryAction::Prepare,
            creation.residency,
        )
        .map_err(|_| NotSent(KernelStatus::InvalidDescriptor))?
        .message_digest();
        if binding.id != intent.output
            || creation.owner != owner
            || owner != intent.owner
            || commitment != intent.residency_commitment
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        objects.drive_ordinary_output(
            binding.id,
            owner,
            crate::objects::SealedCacheAction::Write {
                page_index: index,
                bytes: &self.ordinary_page_bytes,
            },
            resident,
            gateway,
        )?;
        self.ordinary_page_intent = None;
        self.ordinary_page_bytes.fill(0);
        Ok(())
    }

    pub(crate) fn ordinary_output_mapping_record<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        canonical_slot: usize,
        base: u64,
        now: Deadline,
    ) -> Result<crate::lifecycle::MappingRecord, KernelStatus> {
        let target =
            self.ordinary_output_page_target(lifecycle, active, key, canonical_slot, now)?;
        let sealed = objects.sealed_ordinary_output_page(target.output, target.owner, 0)?;
        lifecycle.ordinary_output_record(
            target._lease,
            sealed.creation(),
            target.security_scope,
            base,
        )
    }

    pub(crate) fn ordinary_output_mapping_target<
        'a,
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
    >(
        &'a mut self,
        lifecycle: &'a StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        fault: &'a crate::fault::FaultDispatchAuthority<FT, FA, FV>,
        active: ActiveMemoryControlFact,
        key: u64,
        canonical_slot: usize,
        mapping: &'a crate::lifecycle::PreparedInitialMapping,
        gva: u64,
        now: Deadline,
    ) -> Result<OrdinaryOutputMappingTarget<'a>, KernelStatus> {
        let target =
            self.ordinary_output_page_target(lifecycle, active, key, canonical_slot, now)?;
        let record =
            lifecycle.ordinary_output_prepared_mapping(target._lease, canonical_slot, mapping)?;
        if gva & (crate::vm::PAGE_SIZE - 1) != 0
            || gva < record.base
            || record
                .base
                .checked_add(record.size)
                .is_none_or(|end| gva >= end)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let custody = fault.retained_ordinary_initial_views(target.owner)?;
        let view = fault.initial_views_custody_view(&custody, record.id)?;
        if !view.matches_record(record) || view.state != crate::fault::MappingViewState::Active {
            return Err(KernelStatus::StalePermit);
        }
        Ok(OrdinaryOutputMappingTarget {
            target,
            mapping,
            view,
            gva,
        })
    }

    pub(crate) fn ordinary_output_page_target<
        'a,
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
    >(
        &'a mut self,
        lifecycle: &'a StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        active: ActiveMemoryControlFact,
        key: u64,
        canonical_slot: usize,
        now: Deadline,
    ) -> Result<OrdinaryOutputPageTarget<'a>, KernelStatus> {
        self.rechecked_retained_ordinary_creator_inputs(lifecycle, active, key, now)?;
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        // The old singleton Stack consumer has already published its own layout.
        // It cannot stand in for the forthcoming whole-image unpublished layout.
        if lease.initial_stack.is_some() {
            return Err(KernelStatus::WrongState);
        }
        if lease.has_ordinary_private() {
            lifecycle.ordinary_initial_layout_prepared_set(lease)?;
        }
        let binding = lease
            .ordinary_output(canonical_slot)
            .ok_or(KernelStatus::StalePermit)?;
        Ok(OrdinaryOutputPageTarget {
            _lease: lease,
            owner: lifecycle.ordinary_initial_view_owner(lease, key)?,
            output: binding.id,
            security_scope: binding.security_scope,
            workspace: lifecycle.ordinary_creator_workspace(lease)?,
            generation: active.generation(),
        })
    }
    /// The actual dispatcher must hold its current grant/execution gate through this
    /// composite. Independently recheck the original creator/LA before reserving names.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_retained_ordinary_output<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        assembler: ObjectRef,
        authority: RawHandle,
        launch: crate::lifecycle::LaunchOperationId,
        now: Deadline,
        workspace: WorkspaceResourceIdentity,
        spec: OrdinaryOutputSpec,
    ) -> Result<OrdinaryOutputId, KernelStatus> {
        self.recheck_retained_ordinary_creator(
            lifecycle, active, key, assembler, authority, launch, now,
        )?;
        if spec.canonical_slot >= MAX_LAYOUT_MAPPINGS
            || spec.byte_length == 0
            || spec.byte_length % 4096 != 0
            || spec.object_hash == [0; 32]
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let owner = lifecycle.ordinary_initial_view_owner(lease, key)?;
        // Resolve exact replay before the shared pending gate, including our own unknown.
        if let Some(binding) = lease.ordinary_output(spec.canonical_slot) {
            let creation = objects.ordinary_output_creation(binding.id)?;
            if creation.owner != owner
                || creation.byte_length != spec.byte_length
                || creation.object_hash != spec.object_hash
                || creation.residency.workspace != workspace
                || creation.residency.method
                    != (MemoryMethod::CacheResident {
                        execute: spec.execute,
                    })
            {
                return Err(KernelStatus::StalePermit);
            }
            let id = objects.begin_ordinary_output(creation)?;
            assert_eq!(id, binding.id);
            return Ok(id);
        }
        if lease.initial_backings[spec.canonical_slot].is_some() {
            return Err(KernelStatus::StalePermit);
        }
        let namespace = self.prepare_ordinary_output_namespace(
            active,
            workspace,
            spec.byte_length / 4096,
            spec.execute,
        )?;
        lifecycle.preflight_new_ordinary_output(
            self.retained_ordinary_creator_lease_mut(active, key)?,
        )?;
        let security_scope = namespace.security_scope();
        let creation = OrdinaryOutputCreation {
            owner,
            virtual_reservation: namespace.virtual_reservation(),
            residency: namespace.backing(),
            byte_length: spec.byte_length,
            object_hash: spec.object_hash,
        };
        // All fallible owner/name/capacity checks finish in begin before its slot
        // mutation. Under this same gate, the remaining two commits cannot fail.
        let id = objects.begin_ordinary_output(creation)?;
        self.commit_ordinary_output_namespace(namespace, id);
        let lease = self
            .retained_ordinary_creator_lease_mut(active, key)
            .expect("same retained creator under the composite gate");
        lease.initial_backings[spec.canonical_slot] = Some(
            crate::memory_control::ordinary_private::OrdinaryInitialBacking::Output(
                OrdinaryOutputBinding { id, security_scope },
            ),
        );
        Ok(id)
    }

    #[cfg(test)]
    pub(crate) fn ordinary_output_test_intent(
        &self,
    ) -> (
        Option<(OrdinaryOutputId, usize, u64, u64, usize)>,
        &[u8; 4096],
    ) {
        let intent = match self.ordinary_page_intent {
            Some(OrdinaryInitialPageIntent::Output(held)) => Some((
                held.output,
                held.slot,
                held.index,
                held.staging_va,
                held.bytes,
            )),
            _ => None,
        };
        (intent, &self.ordinary_page_bytes)
    }

    /// Mechanical cleanup uses original custody, even after LA expiry or MM revocation.
    /// Current creating authority is never required to relinquish an existing object.
    pub(crate) fn next_retained_ordinary_output<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
    ) -> Result<Option<(usize, OrdinaryOutputId, OrdinaryInitialViewOwner)>, KernelStatus> {
        if self.query_retained_ordinary_creator(lifecycle, active, key)?.address_space.is_none() {
            return Ok(None);
        }
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        Self::next_ordinary_output_owner(lifecycle, objects, lease, key)
    }

    pub(crate) fn next_ordinary_output_owner<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &ObjectAuthority<B, BYTES, D, DA>,
        lease: &crate::lifecycle::OrdinaryCreatorLease,
        key: u64,
    ) -> Result<Option<(usize, OrdinaryOutputId, OrdinaryInitialViewOwner)>, KernelStatus> {
        let Some((slot, binding)) = lease.ordinary_outputs().next() else {
            return Ok(None);
        };
        let owner = objects.ordinary_output_creation(binding.id)?.owner;
        lifecycle.validate_ordinary_output_cleanup_owner(lease, key, owner)?;
        Ok(Some((slot, binding.id, owner)))
    }

    /// Retire the original owner first; only its actual PhysicalClosed state permits
    /// removal from the lease. No absent lookup or elapsed time can clear custody.
    pub(crate) fn retire_retained_ordinary_output<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        key: u64,
        canonical_slot: usize,
        id: OrdinaryOutputId,
    ) -> Result<(), KernelStatus> {
        let lease = self.retained_ordinary_creator_lease_mut(active, key)?;
        let address_space = lease.address_space();
        Self::retire_ordinary_output_backing(lifecycle, objects, lease, key, canonical_slot, id)?;
        self.forget_ordinary_output_close_intent(address_space, key, canonical_slot, id);
        Ok(())
    }

    fn retire_ordinary_output_backing<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        key: u64,
        canonical_slot: usize,
        id: OrdinaryOutputId,
    ) -> Result<(), KernelStatus> {
        let binding = lease
            .ordinary_output(canonical_slot)
            .filter(|binding| binding.id == id)
            .ok_or(KernelStatus::StalePermit)?;
        let owner = objects.ordinary_output_creation(binding.id)?.owner;
        lifecycle.validate_ordinary_output_cleanup_owner(lease, key, owner)?;
        objects.retire_ordinary_output(binding.id, owner)?;
        lease.initial_backings[canonical_slot] = None;
        Ok(())
    }

    pub(crate) fn retire_ordinary_output_owner<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const V: usize,
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        lifecycle: &StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        lease: &mut crate::lifecycle::OrdinaryCreatorLease,
        key: u64,
        canonical_slot: usize,
        id: OrdinaryOutputId,
    ) -> Result<(), KernelStatus> {
        let address_space = lease.address_space();
        Self::retire_ordinary_output_backing(lifecycle, objects, lease, key, canonical_slot, id)?;
        self.forget_ordinary_output_close_intent(address_space, key, canonical_slot, id);
        Ok(())
    }

    fn forget_ordinary_output_close_intent(
        &mut self,
        address_space: crate::lifecycle::AddressSpaceId,
        key: u64,
        canonical_slot: usize,
        id: OrdinaryOutputId,
    ) {
        if self.ordinary_page_intent.is_some_and(|intent| {
            matches!(intent,
            OrdinaryInitialPageIntent::Output(held) if held.owner.address_space() == address_space
                && held.key == key && held.slot == canonical_slot && held.output == id)
        }) {
            self.ordinary_page_intent = None;
            self.ordinary_page_bytes.fill(0);
        }
        self.forget_retired_ordinary_output_namespace(id);
    }

}
