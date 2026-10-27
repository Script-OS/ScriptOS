//! Anonymous projections in the original lifecycle runtime-mapping slots. The MemoryControl
//! composite owns the HS operation journal; these records own address occupancy and target facts.

use super::*;
use crate::fault::{
    AnonymousResidentPageIdentity, FaultContext, FaultInstallCommit, FaultInstallRequest,
    FaultReplyOutcome, FaultReplyResult, InstallPage, MappingViewPerms, PageMaterialization,
    PreparedResidentInstall, ResidentPageAuthority, ResidentPageHandle,
};
use crate::memory_control::CommittedAnonymousPage;
use shared::memory_control_anonymous::{
    MemoryControlAnonymousMethod, MemoryControlAnonymousRequest,
};

/// The anonymous Preserve reply bridge is intentionally only a short-lived adapter around the
/// existing resident and VM gates. It owns no registry, backing or scheduler state.
struct AnonymousFaultInstallCommit<
    'vm,
    'resident,
    'terminal,
    F,
    const VM_POOL: usize,
    const PAGES: usize,
    const ATTACHMENTS: usize,
> {
    vm: &'vm mut vm::VmCore<VM_POOL>,
    resident: &'resident mut ResidentPageAuthority<PAGES, ATTACHMENTS>,
    terminal: &'terminal mut F,
    thread: ObjectRef,
    address_space: AddressSpaceId,
    mapping: MappingId,
    mapping_epoch: u32,
    fault_page_gva: u64,
    object_page_index: u64,
    view: KernelMappingView,
    view_root: vm::TableRef,
    expected_resident: ResidentPageHandle,
    resolved: vm::ResolvedResidentPage,
    committed: &'vm CommittedAnonymousPage,
}

struct PreparedAnonymousFaultInstall {
    resident: PreparedResidentInstall,
    vm: vm::PreparedPageMap,
}

impl<
        F: FnMut(ObjectRef, FaultReplyOutcome),
        const VM_POOL: usize,
        const PAGES: usize,
        const ATTACHMENTS: usize,
    > FaultInstallCommit
    for AnonymousFaultInstallCommit<'_, '_, '_, F, VM_POOL, PAGES, ATTACHMENTS>
{
    type Prepared = Option<PreparedAnonymousFaultInstall>;

    fn prepare_install(
        &mut self,
        request: FaultInstallRequest,
    ) -> Result<Self::Prepared, KernelStatus> {
        let expected_perms = MappingViewPerms {
            read: true,
            write: true,
            execute: false,
        };
        if request.thread != self.thread
            || request.address_space != self.address_space
            || request.mapping != self.mapping
            || request.mapping_epoch != self.mapping_epoch
            || request.fault_page_gva != self.fault_page_gva
            || request.object_page_index != self.object_page_index
            || request.final_permissions != expected_perms
            || request.materialization != PageMaterialization::ExistingResident
            || request.resident != self.expected_resident
            || request.expected_object != self.view.object
            || request.expected_object_kind != MappingObjectKind::Anonymous
            || request.expected_share != self.view.share
            || request.expected_security_class != self.view.security_class
            || request.expected_security_scope != self.view.security_scope
            || request.expected_workspace != self.view.workspace
            || request.charge_owner != self.view.charge_owner
        {
            return Err(KernelStatus::StalePermit);
        }
        prepare_anonymous_page_install(
            self.vm,
            self.resident,
            self.view_root,
            self.committed,
            self.view,
            self.fault_page_gva,
            self.resolved,
        )
    }

    fn commit_install(&mut self, prepared: Self::Prepared) {
        if let Some(prepared) = prepared {
            prepared.commit(self.vm, self.resident);
        }
    }

    fn publish_terminal(&mut self, thread: ObjectRef, outcome: FaultReplyOutcome) {
        assert_eq!(thread, self.thread);
        assert_eq!(outcome, FaultReplyOutcome::Installed);
        (self.terminal)(thread, outcome);
    }
}

impl PreparedAnonymousFaultInstall {
    fn commit<const VM: usize, const RP: usize, const RA: usize>(
        self,
        vm: &mut vm::VmCore<VM>,
        resident: &mut ResidentPageAuthority<RP, RA>,
    ) {
        let expected = self.resident.resolved();
        let resolved = resident.commit_fault_install(self.resident);
        assert_eq!(resolved, expected);
        vm.commit_prepared_map(self.vm);
    }
}

/// Shared mechanical install/replay under the original runtime gate. No FaultContext or reply
/// capability is manufactured: explicit CommitResident and authenticated FaultReply supply
/// their own authorization before reaching this retained resident/VM projection.
fn prepare_anonymous_page_install<const VM: usize, const RP: usize, const RA: usize>(
    vm: &mut vm::VmCore<VM>,
    resident: &mut ResidentPageAuthority<RP, RA>,
    root: vm::TableRef,
    committed: &CommittedAnonymousPage,
    view: KernelMappingView,
    gva: u64,
    resolved: vm::ResolvedResidentPage,
) -> Result<Option<PreparedAnonymousFaultInstall>, KernelStatus> {
    let mapping = committed.mapping();
    let expected_gva = mapping
        .base
        .checked_add(
            committed
                .page_index()
                .checked_mul(vm::PAGE_SIZE)
                .ok_or(KernelStatus::InvalidDescriptor)?,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if gva != expected_gva
        || resolved.resident_id() != committed.page()
        || view.state != MappingViewState::Reserved
        || !view.matches_record(mapping)
    {
        return Err(KernelStatus::StalePermit);
    }
    let (page, attachment) = resident.preflight_anonymous_page_release(
        committed.identity(),
        committed.request().workspace,
        committed.start().address_space,
        mapping,
        view.epoch,
    )?;
    if page != committed.page() {
        return Err(KernelStatus::StalePermit);
    }
    let perms = vm::PagePerms {
        read: true,
        write: true,
        execute: false,
    };
    if attachment.is_some() {
        vm.validate_existing_anonymous_map(root, gva, resolved, perms)
            .map_err(vm_status)?;
        return Ok(None);
    }
    vm.preflight_anonymous_leaf_release(root, gva, page, false)
        .map_err(vm_status)?;
    let prepared_resident = resident.prepare_anonymous_install(
        resolved,
        committed.start().address_space,
        mapping,
        view,
        gva,
    )?;
    if prepared_resident.requires_zero() || prepared_resident.resolved() != resolved {
        resident.abort_fault_install(prepared_resident);
        return Err(KernelStatus::OperationDenied);
    }
    let leaf = match vm.prepare_retained_resident_leaf(root, gva, page, perms) {
        Ok(leaf) => leaf,
        Err(error) => {
            resident.abort_fault_install(prepared_resident);
            return Err(vm_status(error));
        }
    };
    let prepared_vm = match vm.bind_resolved_page(leaf, resolved) {
        Ok(prepared) => prepared,
        Err((error, leaf)) => {
            vm.abort_leaf_reservation(leaf);
            resident.abort_fault_install(prepared_resident);
            return Err(vm_status(error));
        }
    };
    Ok(Some(PreparedAnonymousFaultInstall {
        resident: prepared_resident,
        vm: prepared_vm,
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnonymousVirtualLayoutReservation {
    pub(super) id: VirtualLayoutReservationId,
    pub(super) start: StartFact,
    // The active MC generation is retained for ordinary subjects, whose subject has no boot id.
    pub(super) generation: BootGenerationId,
    pub(super) mapping: MappingRecord,
}

impl AnonymousVirtualLayoutReservation {
    pub(crate) const fn generation(self) -> BootGenerationId { self.generation }

    pub(crate) const fn start(self) -> StartFact {
        self.start
    }

    pub(crate) const fn mapping(self) -> MappingRecord {
        self.mapping
    }

    fn matches(self, request: MemoryControlAnonymousRequest) -> bool {
        self.id == request.reservation
            && self.start.process.slot == request.process.slot()
            && self.start.process.generation == request.process.generation()
            && self.start.address_space.slot == request.address_space.slot()
            && self.start.address_space.generation == request.address_space.generation()
            && self.mapping.binding.object.slot == request.object.slot
            && self.mapping.binding.object.generation == request.object.generation
            && self.mapping.id.raw() == u64::from(request.mapping_id)
            && self.mapping.generation == request.mapping_epoch
            && self.mapping.base == request.gva
            && self.mapping.size == request.length
    }

    fn page_identity(self, operation_id: u64, page_index: u64) -> AnonymousResidentPageIdentity {
        let generation = self.generation;
        AnonymousResidentPageIdentity {
            boot_generation: generation,
            operation_id,
            object: self.mapping.binding.object,
            page_index,
        }
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >
    StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    /// Re-read the exact live target and its sealed initial root layout. The immutable MM
    /// descriptor selects only ordinary ids and a placement; it cannot choose scope or class.
    pub(crate) fn derive_anonymous_mapping(
        &self,
        start: StartFact,
        request: MemoryControlAnonymousRequest,
    ) -> Result<MappingRecord, KernelStatus> {
        request.validate()?;
        if self.start_fact(start.process)? != start
            || start.context.process != start.process
            || start.process.slot != request.process.slot()
            || start.process.generation != request.process.generation()
            || start.address_space.slot != request.address_space.slot()
            || start.address_space.generation != request.address_space.generation()
        {
            return Err(KernelStatus::StalePermit);
        }
        let ordinary = match (start.context.subject, start.issuer) {
            (ExecutionSubject::BootRoot { generation, .. }, PermitIssuer::BootServiceSet { generation: issued })
                if generation == issued => false,
            (ExecutionSubject::System { assembly, .. }, PermitIssuer::Assembler { assembly: issued })
                if assembly == issued => true,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let slot = self.locate_address_space(start.address_space)?;
        let layout = match &self.address_spaces[slot] {
            AddressSpaceSlot::Live {
                process, layout, ..
            } if *process == start.process => layout,
            AddressSpaceSlot::Frozen { .. } | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::ProcessExiting);
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let pager_matches = match (start.context.subject, layout.seal.pager) {
            (ExecutionSubject::BootRoot { generation, role }, InitialPagerMode::BootWired { generation: found, role: found_role }) =>
                generation == found && role == found_role,
            (ExecutionSubject::System { .. }, InitialPagerMode::ServicePager(_)) => true,
            _ => false,
        };
        if !pager_matches
            || initial_layout_seal_digest(&layout.seal) != start.initial_layout_seal_digest
            || layout.seal.layout_generation != request.mapping_epoch
        {
            return Err(KernelStatus::StalePermit);
        }
        let owner = ChargeOwner {
            subject: start.context.subject,
            workspace: start.context.workspace.workspace,
            package_instance: start.context.package_instance,
        };
        let mut scope = None;
        let mut class = MemorySecurityClass::Ordinary;
        for initial in layout.mappings.iter().flatten().filter(|record| {
            matches!(
                record.binding.kind,
                MappingObjectKind::Anonymous | MappingObjectKind::Stack
            )
        }) {
            if initial.binding.share != PageShareMode::Private
                || initial.binding.workspace != owner.workspace
                || initial.charge_owner != owner
                || (!ordinary && scope.is_some_and(|found| found != initial.binding.security_scope))
            {
                return Err(KernelStatus::StalePermit);
            }
            if !ordinary || initial.binding.kind == MappingObjectKind::Stack {
                scope = Some(initial.binding.security_scope);
            }
            if initial.binding.security_class == MemorySecurityClass::SystemSecret {
                class = MemorySecurityClass::SystemSecret;
            }
        }
        let mapping = MappingRecord {
            id: MappingId::new(u64::from(request.mapping_id))
                .ok_or(KernelStatus::InvalidDescriptor)?,
            generation: request.mapping_epoch,
            binding: MappingObjectBinding {
                object: MemoryObjectId::new(request.object.slot, request.object.generation)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
                object_page_base: 0,
                kind: MappingObjectKind::Anonymous,
                share: PageShareMode::Private,
                security_scope: scope.ok_or(KernelStatus::StalePermit)?,
                workspace: owner.workspace,
                security_class: class,
            },
            charge_owner: owner,
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: request.gva,
            size: request.length,
            population: MappingPopulation::AnonymousReserved,
            alignment: vm::PAGE_SIZE,
            guard_low_size: vm::PAGE_SIZE,
            guard_high_size: vm::PAGE_SIZE,
        };
        validate_mapping_object_binding(&mapping)?;
        guard_ranges(&mapping)?;
        Ok(mapping)
    }

    fn anonymous_target_generation(&self, start: StartFact) -> Result<BootGenerationId, KernelStatus> {
        if let ExecutionSubject::BootRoot { generation, .. } = start.context.subject { return Ok(generation); }
        let slot = self.locate_address_space(start.address_space)?;
        let AddressSpaceSlot::Live { layout, process, .. } = &self.address_spaces[slot]
            else { return Err(KernelStatus::StalePermit); };
        if *process != start.process { return Err(KernelStatus::StalePermit); }
        let InitialPagerMode::ServicePager(pager) = layout.seal.pager
            else { return Err(KernelStatus::OperationDenied); };
        let mm = self.start_fact(pager.pager)?;
        let ExecutionSubject::BootRoot { generation, .. } = mm.context.subject
            else { return Err(KernelStatus::StalePermit); };
        Ok(generation)
    }

    /// Before HS Prepare, reserve the same slot/generation used by device and bulk layouts.
    /// Exact repeats are effect-free. No PTE, view, resident or commitment is published here.
    pub(crate) fn prepare_anonymous_layout<const FAULT_VIEWS: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
        start: StartFact,
        request: MemoryControlAnonymousRequest,
    ) -> Result<AnonymousVirtualLayoutReservation, KernelStatus> {
        if request.method != MemoryControlAnonymousMethod::Reserve {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mapping = self.derive_anonymous_mapping(start, request)?;
        let record = AnonymousVirtualLayoutReservation {
            id: request.reservation,
            start,
            generation: self.anonymous_target_generation(start)?,
            mapping,
        };
        let slot = request.reservation.slot() as usize;
        match self.runtime_mappings.get(slot).copied() {
            Some(RuntimeAddressMappingSlot::Vacant {
                next_generation, ..
            }) if next_generation == request.reservation.generation() => {}
            Some(
                RuntimeAddressMappingSlot::AnonymousPrepared(found)
                | RuntimeAddressMappingSlot::AnonymousReserved(found),
            ) if found == record => {
                fault.retained_anonymous_view(start, mapping)?;
                return Ok(record);
            }
            Some(RuntimeAddressMappingSlot::Vacant { .. }) => {
                return Err(KernelStatus::StaleHandle)
            }
            Some(RuntimeAddressMappingSlot::Retired(_)) => {
                return Err(KernelStatus::ResourceExhausted)
            }
            Some(_) => return Err(KernelStatus::AlreadyCompleted),
            None => return Err(KernelStatus::InvalidDescriptor),
        }
        let range = RuntimeVirtualLayoutReservation::Anonymous(record).occupied_range();
        let process =
            self.validate_runtime_mapping_range(start.address_space, mapping.id, range)?;
        if process != start.process {
            return Err(KernelStatus::StalePermit);
        }
        let view = fault.preflight_anonymous_view_reservation(start, mapping)?;
        // Both original arenas were checked before this first effect. View capacity, range and
        // epoch stay owned across HS retries; no free-count promise can be stolen by another view.
        fault.commit_dynamic_view_install(view);
        self.runtime_mappings[slot] = RuntimeAddressMappingSlot::AnonymousPrepared(record);
        Ok(record)
    }

    /// Preserve/Decommit address an already committed virtual reservation of the current target.
    /// Exact page ownership belongs to the resident slots and original MemoryControl journal.
    pub(crate) fn committed_anonymous_layout(
        &self,
        start: StartFact,
        request: MemoryControlAnonymousRequest,
    ) -> Result<AnonymousVirtualLayoutReservation, KernelStatus> {
        if !matches!(
            request.method,
            MemoryControlAnonymousMethod::Preserve | MemoryControlAnonymousMethod::Decommit
        ) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mapping = self.derive_anonymous_mapping(start, request)?;
        match self
            .runtime_mappings
            .get(request.reservation.slot() as usize)
            .copied()
        {
            Some(RuntimeAddressMappingSlot::AnonymousReserved(found))
                if found.start == start && found.matches(request) && found.mapping == mapping =>
            {
                Ok(found)
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Reserve actual metadata before HS sees Prepare. The original resident/VM arenas hold
    /// capacity across retries; a free-count snapshot cannot establish this promise.
    pub(crate) fn prepare_anonymous_preserve<const PAGES: usize, const ATTACHMENTS: usize>(
        &mut self,
        resident: &mut ResidentPageAuthority<PAGES, ATTACHMENTS>,
        start: StartFact,
        request: MemoryControlAnonymousRequest,
    ) -> Result<AnonymousVirtualLayoutReservation, KernelStatus> {
        if request.method != MemoryControlAnonymousMethod::Preserve {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let record = self.committed_anonymous_layout(start, request)?;
        if request.page_count > PAGES as u64 {
            return Err(KernelStatus::ResourceExhausted);
        }
        let root = self.anonymous_retained_root(record)?;
        for offset in 0..request.page_count {
            let page_index = request.base_page + offset;
            let identity = record.page_identity(request.operation_id, page_index);
            let result = (|| {
                let page = resident.reserve_anonymous_page(identity)?;
                match self.vm.reserve_resident_leaf(
                    root,
                    record.mapping.base + page_index * vm::PAGE_SIZE,
                    page,
                    vm::PagePerms {
                        read: true,
                        write: true,
                        execute: false,
                    },
                ) {
                    Ok(leaf) => self.vm.retain_resident_leaf(leaf),
                    Err(error) => {
                        resident.release_reserved_anonymous_page(identity, page);
                        return Err(vm_status(error));
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                self.release_anonymous_preserve_pages(resident, record, request, offset);
                return Err(error);
            }
        }
        Ok(record)
    }

    /// Recovery may run after target freeze. The original layout keeps its exact root alive;
    /// no current-process lookup, fresh placement or page allocation is permitted here.
    fn anonymous_retained_root(
        &self,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<vm::TableRef, KernelStatus> {
        if !matches!(self.runtime_mappings.get(record.id.slot() as usize),
            Some(RuntimeAddressMappingSlot::AnonymousReserved(found)) if *found == record)
        {
            return Err(KernelStatus::StalePermit);
        }
        let slot = self.locate_address_space(record.start.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Live { root, process, .. }
            | AddressSpaceSlot::Frozen { root, process, .. }
            | AddressSpaceSlot::TerminalRollback { root, process, .. }
                if process == record.start.process =>
            {
                Ok(root)
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn anonymous_bulk_projection_live(&self, record: AnonymousVirtualLayoutReservation) -> bool {
        self.runtime_mappings.iter().any(|slot| matches!(slot,
            RuntimeAddressMappingSlot::BulkReserved(found)
                if found.owner_space == record.start.address_space && found.owner_mapping == record.mapping))
    }

    fn preflight_consumed_anonymous_page<const RP: usize, const RA: usize>(
        &self, resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation, identity: AnonymousResidentPageIdentity,
    ) -> Result<bool, KernelStatus> {
        let Some(fact) = resident.anonymous_bulk_revoked(identity)? else {
            // A live Buffer still owns its provider projection. Its final public Close (or
            // real owner termination) must retire that projection before anonymous discard.
            if self.anonymous_bulk_projection_live(record)
            { return Err(KernelStatus::WouldBlock); }
            return Ok(false);
        };
        let journal = match self.runtime_mappings.get(fact.reservation().slot() as usize) {
            Some(RuntimeAddressMappingSlot::BulkRevoked(journal)) => journal,
            _ => return Err(KernelStatus::StalePermit),
        };
        let reservation = journal.mapping.reservation;
        if journal.mapping.page_count != 1 || journal.next_page_index != 0
            || journal.scrubbed_page_count != 0 || fact.canonical_page_index() != 0
            || journal.mapping.resident_pages[0] != Some(fact.page())
            || journal.mapping.identity.invocation != fact.invocation()
            || journal.mapping.identity.operation_sequence != fact.operation_sequence()
            || journal.mapping.resident_set_digest != fact.resident_set_digest()
            || journal.mapping.mode != PageShareMode::WriteTransferred
            || reservation.buffer != fact.buffer() || reservation.id != fact.reservation()
            || reservation.owner_space != record.start.address_space
            || reservation.owner_mapping != record.mapping
            || fact.owner_attachment().address_space != record.start.address_space
            || fact.owner_attachment().mapping != record.mapping.id
            || fact.claims().object != identity.object || fact.claims().object_page_index != identity.page_index
            || self.vm.has_resident_leaf(fact.page())
        { return Err(KernelStatus::OperationDenied); }
        Ok(true)
    }

    /// The original MC Decommit/Preserve Release success tail calls this after HS confirms
    /// physical discard. Keep terminal custody until that real response, then finish both old
    /// journals in the same gate. Anonymous ACK still retires the original HS replay state.
    pub(crate) fn finish_consumed_anonymous_page<const RP: usize, const RA: usize>(
        &mut self, resident: &mut ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation, identity: AnonymousResidentPageIdentity,
    ) -> Option<BulkVirtualLayoutReservation> {
        let mut released = None;
        if self.preflight_consumed_anonymous_page(resident, record, identity)
            .expect("HS success retains exact closed anonymous/bulk owners") {
            let fact = resident.anonymous_bulk_revoked(identity).unwrap().unwrap();
            resident.closed_anonymous_page(identity).expect("physical closure follows local closure");
            let reservation = match self.runtime_mappings[fact.reservation().slot() as usize] {
                RuntimeAddressMappingSlot::BulkRevoked(journal) => journal.mapping.reservation,
                _ => unreachable!(),
            };
            self.runtime_mappings[fact.reservation().slot() as usize] =
                RuntimeAddressMappingSlot::Released(RuntimeVirtualLayoutReservation::Bulk(reservation));
            self.acknowledge_bulk_layout_release(reservation.owner_space,
                reservation.provider_space, reservation.buffer, reservation.id)
                .expect("HS-closed anonymous bulk releases its exact original projection");
            released = Some(reservation);
        }
        resident.finish_anonymous_page_release(identity);
        released
    }

    /// Live discard closes only the requested pages under the caller's sole runtime gate.
    /// The original journal supplies each source identity; no plan or range owner is persisted here.
    pub(crate) fn close_live_anonymous_range<const FV: usize, const RP: usize, const RA: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
        range: shared::workspace_memory_gateway::PageRange,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
        source: impl Fn(
            &ResidentPageAuthority<RP, RA>,
            u64,
        ) -> Result<AnonymousResidentPageIdentity, KernelStatus>,
    ) -> Result<u32, KernelStatus> {
        if self.start_fact(record.start.process)? != record.start {
            return Err(KernelStatus::StalePermit);
        }
        let space = self.locate_address_space(record.start.address_space)?;
        if !matches!(
            self.address_space_mutations[space],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let root = self.anonymous_retained_root(record)?;
        let view = fault.preflight_live_anonymous_range(
            record.start,
            record.mapping,
            range.base_page,
            range.page_count,
        )?;
        let mut mapped = 0u32;
        for page_index in range.base_page..range.base_page + range.page_count {
            let identity = source(resident, page_index)?;
            let (page, attachment) = resident.preflight_anonymous_page_release(
                identity,
                workspace,
                record.start.address_space,
                record.mapping,
                view.epoch,
            )?;
            let consumed = self.preflight_consumed_anonymous_page(resident, record, identity)?;
            if consumed {
                let fact = resident.anonymous_bulk_revoked(identity)?.ok_or(KernelStatus::StalePermit)?;
                let reservation = match self.runtime_mappings[fact.reservation().slot() as usize] {
                    RuntimeAddressMappingSlot::BulkRevoked(journal) => journal.mapping.reservation, _ => unreachable!(),
                };
                let _ = self.preflight_idle_bulk_provider_view(fault, resident, reservation, false)?;
            }
            if !consumed {
                self.vm.preflight_anonymous_leaf_release(root,
                    record.mapping.base + page_index * vm::PAGE_SIZE, page, attachment.is_some())
                    .map_err(vm_status)?;
            }
            if attachment.is_some() || consumed {
                mapped = mapped
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
            }
        }
        // No fault cancellation is needed or permitted: this exact range has no pending fault.
        // All fallible work precedes the first unmap, including pages in later extents.
        for page_index in range.base_page..range.base_page + range.page_count {
            let identity = source(resident, page_index)
                .expect("complete live range preflight retained the source");
            let (page, attachment) = resident
                .preflight_anonymous_page_release(
                    identity,
                    workspace,
                    record.start.address_space,
                    record.mapping,
                    view.epoch,
                )
                .expect("complete live range preflight retained the resident");
            let gva = record.mapping.base + page_index * vm::PAGE_SIZE;
            if attachment.is_some() {
                let unmap = self
                    .vm
                    .prepare_unmap_resident_4k(root, gva, page)
                    .expect("complete live range preflight retained the mapped leaf");
                assert_eq!(self.vm.commit_prepared_unmap(unmap), page);
            } else if !self.preflight_consumed_anonymous_page(resident, record, identity)
                .expect("full range preflight fixed consumed anonymous identity") {
                self.vm
                    .release_retained_resident_leaf(root, gva, page)
                    .expect("complete live range preflight retained the dormant leaf");
            }
            if let Some(fact) = resident.anonymous_bulk_revoked(identity)
                .expect("complete-range preflight fixed original source") {
                let reservation = match self.runtime_mappings[fact.reservation().slot() as usize] {
                    RuntimeAddressMappingSlot::BulkRevoked(journal) => journal.mapping.reservation, _ => unreachable!(),
                };
                if let Some(prepared) = self.preflight_idle_bulk_provider_view(fault, resident, reservation, false)
                    .expect("same gate retains preflighted empty provider window") {
                    let gate = self.prepare_dynamic_view_revoke_mutation(fault, &prepared)
                        .expect("same gate retains provider AS mutation owner");
                    self.commit_dynamic_view_revoke(gate, fault, prepared, resident)
                        .expect("provider PTE and resident absence were checked before closure");
                }
            }
            resident.commit_anonymous_page_release(identity, page, attachment);
        }
        Ok(mapped)
    }

    /// Whole-reservation Release is admitted only after every anonymous page has already been
    /// decommitted. This proof is effect-free: it checks the live owner, empty PTE range and
    /// resident/attachment absence, but never walks the range to release pages implicitly.
    pub(crate) fn preflight_live_anonymous_virtual_release<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<(), KernelStatus> {
        if self.start_fact(record.start.process)? != record.start {
            return Err(KernelStatus::StalePermit);
        }
        let space_slot = self.locate_address_space(record.start.address_space)?;
        let root = match self.address_spaces[space_slot] {
            AddressSpaceSlot::Live {
                generation,
                process,
                root,
                ..
            } if generation == record.start.address_space.generation
                && process == record.start.process =>
            {
                root
            }
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if !matches!(
            self.address_space_mutations[space_slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        if !matches!(
            self.runtime_mappings.get(record.id.slot() as usize),
            Some(RuntimeAddressMappingSlot::AnonymousReserved(found)) if *found == record
        ) {
            return Err(KernelStatus::StalePermit);
        }
        fault.preflight_live_anonymous_layout_release(record.start, record.mapping)?;
        let occupied = RuntimeVirtualLayoutReservation::Anonymous(record).occupied_range();
        let occupied_size = occupied
            .1
            .checked_sub(occupied.0)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        vm::validate_page_range(occupied.0, occupied_size).map_err(vm_status)?;
        // Scan only the allocated page-table tree. A large sparse reservation therefore costs
        // O(real leaf/table pages), never O(reservation page count); guards are included in the
        // occupied range so a malformed guard mapping also blocks Release.
        let mut mapped = false;
        self.vm
            .for_each_4k_leaf(root, &mut |gva, _| {
                if gva >= occupied.0 && gva < occupied.1 {
                    mapped = true;
                }
                Ok(())
            })
            .map_err(vm_status)?;
        if mapped
            || resident.has_attachment_in_range(record.start.address_space, occupied.0, occupied.1)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let generation = record.generation;
        if resident.has_anonymous_object(generation, record.mapping.binding.object) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// Mark the exact live view Closing before sending HS Release. The original runtime slot and
    /// all range guards remain occupied while HS outcome is unknown, blocking new fault/install.
    pub(crate) fn begin_live_anonymous_virtual_release<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<(), KernelStatus> {
        self.preflight_live_anonymous_virtual_release(fault, resident, record)?;
        fault.commit_live_anonymous_layout_release(record.start, record.mapping);
        Ok(())
    }

    fn retire_anonymous_layout_release(&mut self, record: AnonymousVirtualLayoutReservation) {
        let slot = record.id.slot() as usize;
        let retired = RuntimeVirtualLayoutReservation::Anonymous(record);
        self.runtime_mappings[slot] = match record.id.generation().checked_add(1) {
            Some(next_generation) => RuntimeAddressMappingSlot::Vacant {
                next_generation,
                last_release: Some(retired),
            },
            None => RuntimeAddressMappingSlot::Retired(retired),
        };
    }

    /// Consume exact HS Released for a live empty reservation. The view is removed and the
    /// original slot generation advances only at this terminal point.
    pub(crate) fn finish_live_anonymous_virtual_release<const FV: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        record: AnonymousVirtualLayoutReservation,
    ) {
        assert!(matches!(
            self.runtime_mappings.get(record.id.slot() as usize),
            Some(RuntimeAddressMappingSlot::AnonymousReserved(found)) if *found == record
        ));
        fault.finish_live_anonymous_layout_release(record.start, record.mapping);
        self.retire_anonymous_layout_release(record);
    }

    /// Commit retries may run after target exit. A newly captured fault remains blocked by the
    /// original journal; it does not invalidate already completed PTE/TLB/attachment closure.
    pub(crate) fn preflight_closed_anonymous_range<const RP: usize, const RA: usize>(
        &self,
        resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
        range: shared::workspace_memory_gateway::PageRange,
        source: impl Fn(u64) -> Result<AnonymousResidentPageIdentity, KernelStatus>,
    ) -> Result<(), KernelStatus> {
        if range.page_count == 0
            || range
                .base_page
                .checked_add(range.page_count)
                .is_none_or(|end| end > record.mapping.size / vm::PAGE_SIZE)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let root = self.anonymous_retained_root(record)?;
        for page_index in range.base_page..range.base_page + range.page_count {
            let page = resident.closed_anonymous_page(source(page_index)?)?;
            if self.vm.has_resident_leaf(page)
                || self
                    .vm
                    .query_perms(root, record.mapping.base + page_index * vm::PAGE_SIZE)
                    .map_err(vm_status)?
                    .is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    /// Terminal journal retirement still authenticates the frozen target after its view and
    /// runtime slot have already been removed by exact Release.
    pub(crate) fn preflight_exited_anonymous_target(
        &self,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<(), KernelStatus> {
        let generation = record.generation;
        if matches!(record.start.context.subject, ExecutionSubject::BootRoot { .. }) {
            if self.frozen_generation_layout_owner(generation, record.start.address_space)? != record.start.process {
                return Err(KernelStatus::StalePermit);
            }
        } else {
            let slot = self.locate_address_space(record.start.address_space)?;
            let AddressSpaceSlot::Frozen { process, root, layout, .. } = &self.address_spaces[slot]
                else { return Err(KernelStatus::ProcessExiting); };
            if *process != record.start.process
                || initial_layout_seal_digest(&layout.seal) != record.start.initial_layout_seal_digest
                || !matches!(record.start.context.subject, ExecutionSubject::System { .. })
                || !matches!(record.start.issuer, PermitIssuer::Assembler { .. })
                || self.vm.active_harts_for_root(*root).map_err(vm_status)? != 0
            { return Err(KernelStatus::StalePermit); }
            if !matches!(self.address_space_mutations[slot], AddressSpaceMutationSlot::Idle) {
                return Err(KernelStatus::WouldBlock);
            }
        }
        let termination = self.termination_fact(record.start.process)?;
        if termination.lifecycle_epoch != record.start.lifecycle_epoch
            || termination.context != Some(record.start.context)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// D90 closure keeps the original StartFact and placement, even after MM has revoked.
    pub(crate) fn preflight_exited_anonymous_layout<const FV: usize>(
        &self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<KernelMappingView, KernelStatus> {
        self.preflight_exited_anonymous_target(record)?;
        if !matches!(self.runtime_mappings.get(record.id.slot() as usize),
                Some(RuntimeAddressMappingSlot::AnonymousPrepared(found)
                    | RuntimeAddressMappingSlot::AnonymousReserved(found)) if *found == record)
        {
            return Err(KernelStatus::StalePermit);
        }
        fault.preflight_exited_anonymous_view(record.start, record.mapping)
    }

    /// Complete-range preflight precedes the first fault/PTE effect. The caller owns the sole
    /// runtime mutation gate, and the frozen owner cannot resume between this scan and commit.
    pub(crate) fn close_exited_anonymous_preserve<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
        request: MemoryControlAnonymousRequest,
        workspace: shared::device_gateway::WorkspaceResourceIdentity,
        discarded_pages: u64,
    ) -> Result<(), KernelStatus> {
        request.validate()?;
        if !record.matches(request) || request.method != MemoryControlAnonymousMethod::Preserve {
            return Err(KernelStatus::StalePermit);
        }
        let view = self.preflight_exited_anonymous_layout(fault, record)?;
        let root = self.anonymous_retained_root(record)?;
        let identity = record.page_identity(request.operation_id, request.base_page);
        let owned = resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            request.operation_id,
            request.base_page,
            request.page_count,
        )?;
        if owned.checked_add(discarded_pages) != Some(request.page_count) {
            return Err(KernelStatus::StalePermit);
        }
        for page_index in request.base_page..request.base_page + request.page_count {
            let identity = record.page_identity(request.operation_id, page_index);
            if !resident
                .anonymous_page_owner(identity.boot_generation, identity.object, page_index)?
                .is_some_and(|(owner, _)| owner == identity)
            {
                continue;
            }
            let (page, attachment) = resident.preflight_anonymous_page_release(
                identity,
                workspace,
                record.start.address_space,
                record.mapping,
                view.epoch,
            )?;
            let consumed = self.preflight_consumed_anonymous_page(resident, record, identity)?;
            if consumed {
                let fact = resident.anonymous_bulk_revoked(identity)?.ok_or(KernelStatus::StalePermit)?;
                let reservation = match self.runtime_mappings[fact.reservation().slot() as usize] {
                    RuntimeAddressMappingSlot::BulkRevoked(journal) => journal.mapping.reservation, _ => unreachable!(),
                };
                let _ = self.preflight_idle_bulk_provider_view(fault, resident, reservation, false)?;
            }
            if !consumed {
                self.vm.preflight_anonymous_leaf_release(root,
                    record.mapping.base + page_index * vm::PAGE_SIZE, page, attachment.is_some())
                    .map_err(vm_status)?;
            }
        }
        fault.commit_exited_anonymous_faults(record.start, record.mapping);
        for page_index in request.base_page..request.base_page + request.page_count {
            let identity = record.page_identity(request.operation_id, page_index);
            if !resident
                .anonymous_page_owner(identity.boot_generation, identity.object, page_index)
                .expect("whole source preflight retained each owner")
                .is_some_and(|(owner, _)| owner == identity)
            {
                continue;
            }
            let (page, attachment) = resident
                .preflight_anonymous_page_release(
                    identity,
                    workspace,
                    record.start.address_space,
                    record.mapping,
                    view.epoch,
                )
                .expect("complete-range preflight fixed each anonymous resident");
            let gva = record.mapping.base + page_index * vm::PAGE_SIZE;
            if attachment.is_some() {
                let unmap = self
                    .vm
                    .prepare_unmap_resident_4k(root, gva, page)
                    .expect("complete-range preflight fixed the exact mapped leaf");
                assert_eq!(self.vm.commit_prepared_unmap(unmap), page);
            } else if !self.preflight_consumed_anonymous_page(resident, record, identity)
                .expect("full range preflight fixed consumed anonymous identity") {
                self.vm
                    .release_retained_resident_leaf(root, gva, page)
                    .expect("complete-range preflight fixed the exact dormant leaf");
            }
            if let Some(fact) = resident.anonymous_bulk_revoked(identity)
                .expect("complete-range preflight fixed original source") {
                let reservation = match self.runtime_mappings[fact.reservation().slot() as usize] {
                    RuntimeAddressMappingSlot::BulkRevoked(journal) => journal.mapping.reservation, _ => unreachable!(),
                };
                if let Some(prepared) = self.preflight_idle_bulk_provider_view(fault, resident, reservation, false)
                    .expect("same gate retains preflighted empty provider window") {
                    let gate = self.prepare_dynamic_view_revoke_mutation(fault, &prepared)
                        .expect("same gate retains provider AS mutation owner");
                    self.commit_dynamic_view_revoke(gate, fault, prepared, resident)
                        .expect("provider PTE and resident absence were checked before closure");
                }
            }
            resident.commit_anonymous_page_release(identity, page, attachment);
        }
        Ok(())
    }

    /// Unknown HS replies keep closed resident identities and the original placement. A retry
    /// cannot allocate, remap, refund, or borrow a generic boot scrub receipt.
    pub(crate) fn preflight_closed_anonymous_preserve<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
        request: MemoryControlAnonymousRequest,
        discarded_pages: u64,
    ) -> Result<(), KernelStatus> {
        request.validate()?;
        if !record.matches(request) || request.method != MemoryControlAnonymousMethod::Preserve {
            return Err(KernelStatus::StalePermit);
        }
        self.preflight_exited_anonymous_layout(fault, record)?;
        let root = self.anonymous_retained_root(record)?;
        let identity = record.page_identity(request.operation_id, request.base_page);
        let owned = resident.anonymous_source_page_count(
            identity.boot_generation,
            identity.object,
            request.operation_id,
            request.base_page,
            request.page_count,
        )?;
        if owned.checked_add(discarded_pages) != Some(request.page_count) {
            return Err(KernelStatus::StalePermit);
        }
        for page_index in request.base_page..request.base_page + request.page_count {
            let identity = record.page_identity(request.operation_id, page_index);
            if !resident
                .anonymous_page_owner(identity.boot_generation, identity.object, page_index)?
                .is_some_and(|(owner, _)| owner == identity)
            {
                continue;
            }
            let page = resident.closed_anonymous_page(identity)?;
            if self.vm.has_resident_leaf(page)
                || self
                    .vm
                    .query_perms(root, record.mapping.base + page_index * vm::PAGE_SIZE)
                    .map_err(vm_status)?
                    .is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    pub(crate) fn finish_exited_anonymous_preserve<const RP: usize, const RA: usize>(
        &mut self,
        resident: &mut ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
        request: MemoryControlAnonymousRequest,
        mut consumed: impl FnMut(AnonymousResidentPageIdentity, Option<BulkVirtualLayoutReservation>),
    ) {
        assert!(
            record.matches(request) && request.method == MemoryControlAnonymousMethod::Preserve
        );
        for page_index in request.base_page..request.base_page + request.page_count {
            let identity = record.page_identity(request.operation_id, page_index);
            if resident
                .anonymous_page_owner(identity.boot_generation, identity.object, page_index)
                .expect("closed source preflight retained each owner")
                .is_some_and(|(owner, _)| owner == identity)
            {
                let released = self.finish_consumed_anonymous_page(resident, record, identity);
                consumed(identity, released);
            }
        }
    }

    pub(crate) fn preflight_exited_anonymous_virtual_release<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &ResidentPageAuthority<RP, RA>,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<(), KernelStatus> {
        self.preflight_exited_anonymous_layout(fault, record)?;
        // Check the resident owner as well as the operation journal: a mismatched or orphan
        // dormant promise must not disappear behind an empty-PTE observation.
        let generation = record.generation;
        if resident.has_anonymous_object(generation, record.mapping.binding.object) {
            return Err(KernelStatus::OperationDenied);
        }
        self.preflight_empty_runtime_layout(
            RuntimeVirtualLayoutReservation::Anonymous(record),
            resident,
        )
    }

    pub(crate) fn finish_exited_anonymous_layout<const FV: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        record: AnonymousVirtualLayoutReservation,
    ) {
        assert!(self
            .preflight_exited_anonymous_layout(fault, record)
            .is_ok());
        fault.release_exited_anonymous_view(record.start, record.mapping);
        self.retire_anonymous_layout_release(record);
    }

    /// Called only after HS terminal Abort or a proven-absent Prepare. An uncertain exchange
    /// retains both owners' capacity, even when the target has exited.
    pub(crate) fn abort_anonymous_preserve<const PAGES: usize, const ATTACHMENTS: usize>(
        &mut self,
        resident: &mut ResidentPageAuthority<PAGES, ATTACHMENTS>,
        record: AnonymousVirtualLayoutReservation,
        request: MemoryControlAnonymousRequest,
    ) {
        assert!(
            record.matches(request) && request.method == MemoryControlAnonymousMethod::Preserve
        );
        self.release_anonymous_preserve_pages(resident, record, request, request.page_count);
    }

    fn release_anonymous_preserve_pages<const PAGES: usize, const ATTACHMENTS: usize>(
        &mut self,
        resident: &mut ResidentPageAuthority<PAGES, ATTACHMENTS>,
        record: AnonymousVirtualLayoutReservation,
        request: MemoryControlAnonymousRequest,
        count: u64,
    ) {
        let root = self
            .anonymous_retained_root(record)
            .expect("original anonymous projection must retain its exact root");
        for offset in (0..count).rev() {
            let page_index = request.base_page + offset;
            let identity = record.page_identity(request.operation_id, page_index);
            let page = resident
                .anonymous_reserved_page(identity)
                .expect("original anonymous operation must retain its exact resident capacity");
            self.vm
                .release_retained_resident_leaf(
                    root,
                    record.mapping.base + page_index * vm::PAGE_SIZE,
                    page,
                )
                .expect("anonymous abort must own a dormant leaf without backing or PTE");
            resident.release_reserved_anonymous_page(identity, page);
        }
    }

    /// Called only by the original MemoryControl journal after an exact terminal HS commit.
    /// The retained projection prevents AS reuse even if the target exited during recovery.
    pub(crate) fn commit_anonymous_layout(&mut self, record: AnonymousVirtualLayoutReservation) {
        let slot = record.id.slot() as usize;
        assert!(matches!(self.runtime_mappings[slot],
            RuntimeAddressMappingSlot::AnonymousPrepared(found)
                | RuntimeAddressMappingSlot::AnonymousReserved(found) if found == record));
        self.runtime_mappings[slot] = RuntimeAddressMappingSlot::AnonymousReserved(record);
    }

    /// A successful HS Commit does not itself publish a fault view. The formal Ready-MM outer
    /// must finish this gate before exposing a live reservation to its caller. A frozen target
    /// retains the committed resource and its Prepared view solely for H4; it cannot resume.
    pub(crate) fn preflight_anonymous_layout_publication<const FV: usize>(
        &self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        record: AnonymousVirtualLayoutReservation,
    ) -> Result<bool, KernelStatus> {
        let root = self.anonymous_retained_root(record)?;
        let view = fault.retained_anonymous_view(record.start, record.mapping)?;
        let slot = self.locate_address_space(record.start.address_space)?;
        if !matches!(
            self.address_space_mutations[slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        if matches!(
            self.address_spaces[slot],
            AddressSpaceSlot::Frozen { .. } | AddressSpaceSlot::TerminalRollback { .. }
        ) {
            return Ok(false);
        }
        if self.start_fact(record.start.process)? != record.start {
            return Err(KernelStatus::StalePermit);
        }
        if view.state == MappingViewState::Reserved {
            // Exact published replay remains successful after Preserve/fault installs its PTEs.
            return Ok(true);
        }
        let reservation = RuntimeVirtualLayoutReservation::Anonymous(record);
        let process = self.validate_runtime_mapping_range_except(
            record.start.address_space,
            record.mapping.id,
            reservation.occupied_range(),
            Some(reservation),
        )?;
        if process != record.start.process || self.anonymous_retained_root(record)? != root {
            return Err(KernelStatus::StalePermit);
        }
        Ok(true)
    }

    /// Publish one explicitly committed resident page under the original MM runtime gate.
    /// This does not capture, deliver or complete a fault, and cannot publish for a frozen owner.
    pub(crate) fn install_committed_anonymous_page<
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        committed: &CommittedAnonymousPage,
        resolved: vm::ResolvedResidentPage,
    ) -> Result<(), KernelStatus> {
        let start = committed.start();
        let mapping = committed.mapping();
        if self.start_fact(start.process)? != start {
            return Err(KernelStatus::StalePermit);
        }
        let retained = committed.layout();
        if !matches!(self.runtime_mappings.get(retained.id.slot() as usize),
            Some(RuntimeAddressMappingSlot::AnonymousReserved(found)) if *found == retained)
        {
            return Err(KernelStatus::StalePermit);
        }
        let root = self.anonymous_retained_root(retained)?;
        let space = self.locate_address_space(start.address_space)?;
        if !matches!(self.address_spaces[space], AddressSpaceSlot::Live { process, .. } if process == start.process)
            || !matches!(
                self.address_space_mutations[space],
                AddressSpaceMutationSlot::Idle
            )
        {
            return Err(KernelStatus::WouldBlock);
        }
        let view = fault.retained_anonymous_view(start, mapping)?;
        if fault.published_view_observation(start.address_space, mapping.id)? != view {
            return Err(KernelStatus::StalePermit);
        }
        let gva = mapping
            .base
            .checked_add(
                committed
                    .page_index()
                    .checked_mul(vm::PAGE_SIZE)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            )
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if let Some(prepared) = prepare_anonymous_page_install(
            &mut self.vm,
            resident,
            root,
            committed,
            view,
            gva,
            resolved,
        )? {
            prepared.commit(&mut self.vm, resident);
        }
        Ok(())
    }

    /// Consume one authenticated MM Install reply for an already committed anonymous page.
    /// The caller supplies the pager identity and a terminal callback whose FaultBlocked/D90
    /// checks have already been performed. This bridge only admits ExistingResident RW/NX
    /// installs and reuses the original retained leaf and resident slot.
    pub(crate) fn reply_anonymous_fault_install<
        const FV: usize,
        const PAGES: usize,
        const ATTACHMENTS: usize,
        F: FnMut(ObjectRef, FaultReplyOutcome),
    >(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        resident: &mut ResidentPageAuthority<PAGES, ATTACHMENTS>,
        caller: ObjectRef,
        start: StartFact,
        context: FaultContext,
        committed: &CommittedAnonymousPage,
        resolved: vm::ResolvedResidentPage,
        mut publish_terminal: F,
    ) -> Result<FaultReplyOutcome, KernelStatus> {
        if self.start_fact(start.process)? != start
            || committed.start() != start
            || context.process != start.process
            || context.thread != start.thread
            || context.lifecycle_epoch != start.lifecycle_epoch
            || context.address_space != start.address_space
        {
            return Err(KernelStatus::StalePermit);
        }
        let mapping = committed.mapping();
        if mapping.population != MappingPopulation::AnonymousReserved
            || mapping.binding.kind != MappingObjectKind::Anonymous
            || mapping.binding.share != PageShareMode::Private
            || !mapping.read
            || !mapping.write
            || mapping.execute
            || mapping.content_sealed
            || resolved.resident_id() != committed.page()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let mut retained_slot = None;
        for slot in self.runtime_mappings.iter().copied() {
            if let RuntimeAddressMappingSlot::AnonymousReserved(found) = slot {
                if found.start == start && found.mapping == mapping {
                    if retained_slot.is_some() {
                        return Err(KernelStatus::StalePermit);
                    }
                    retained_slot = Some(found);
                }
            }
        }
        let retained = retained_slot.ok_or(KernelStatus::StalePermit)?;
        let space_slot = self.locate_address_space(start.address_space)?;
        let root = match self.address_spaces[space_slot] {
            AddressSpaceSlot::Live { process, root, .. } if process == start.process => root,
            _ => return Err(KernelStatus::StalePermit),
        };
        if !matches!(
            self.address_space_mutations[space_slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let view = fault.retained_anonymous_view(start, mapping)?;
        if view.state != MappingViewState::Reserved
            || view.mapping != context.mapping
            || view.epoch != context.mapping_epoch
            || context.fault_page_gva < view.base
        {
            return Err(KernelStatus::StalePermit);
        }
        let offset = context
            .fault_page_gva
            .checked_sub(view.base)
            .ok_or(KernelStatus::StalePermit)?;
        if offset % vm::PAGE_SIZE != 0
            || offset >= view.size
            || offset / vm::PAGE_SIZE != committed.page_index()
            || context.mapping != mapping.id
            || context.charge_owner != view.charge_owner
            || context.origin
                != (FaultOrigin {
                    subject: start.context.subject,
                    workspace: start.context.workspace.workspace,
                    package_instance: start.context.package_instance,
                })
        {
            return Err(KernelStatus::StalePermit);
        }
        if retained.start != start || retained.mapping != mapping {
            return Err(KernelStatus::StalePermit);
        }
        let reply = resident.authorize_install(committed.page())?;
        let mut adapter = AnonymousFaultInstallCommit {
            vm: &mut self.vm,
            resident,
            terminal: &mut publish_terminal,
            thread: context.thread,
            address_space: context.address_space,
            mapping: context.mapping,
            mapping_epoch: context.mapping_epoch,
            fault_page_gva: context.fault_page_gva,
            object_page_index: view
                .object_page_base
                .checked_add(committed.page_index())
                .ok_or(KernelStatus::InvalidDescriptor)?,
            view,
            view_root: root,
            expected_resident: reply,
            resolved,
            committed,
        };
        fault.reply_fault_authorized(
            caller,
            context.reply,
            FaultReplyResult::Install(InstallPage {
                object_page_index: adapter.object_page_index,
                final_permissions: MappingViewPerms {
                    read: true,
                    write: true,
                    execute: false,
                },
                expected_mapping_epoch: context.mapping_epoch,
                materialization: PageMaterialization::ExistingResident,
                resident: reply,
            }),
            &mut adapter,
        )
    }

    /// No PTE was installed. Release placement only after the journal proves terminal abort
    /// (or proves this operation was never sent). The journal retains the exact abort tombstone.
    pub(crate) fn abort_anonymous_layout<const FV: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FV>,
        record: AnonymousVirtualLayoutReservation,
    ) {
        let slot = record.id.slot() as usize;
        assert!(matches!(self.runtime_mappings[slot],
            RuntimeAddressMappingSlot::AnonymousPrepared(found) if found == record));
        fault.abort_anonymous_view_reservation(record.start, record.mapping);
        let retired = RuntimeVirtualLayoutReservation::Anonymous(record);
        self.runtime_mappings[slot] = match record.id.generation().checked_add(1) {
            Some(next_generation) => RuntimeAddressMappingSlot::Vacant {
                next_generation,
                last_release: Some(retired),
            },
            None => RuntimeAddressMappingSlot::Retired(retired),
        };
    }
}

#[cfg(test)]
#[path = "lifecycle_anonymous_tests.rs"]
pub(crate) mod tests;
