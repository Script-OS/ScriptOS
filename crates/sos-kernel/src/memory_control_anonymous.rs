//! Anonymous transactions belong to the original Active MemoryControl owner. The journal
//! retains request identity and recovery intent, never a second workspace quota or allocator.

use super::*;
use crate::{
    boot_resident_gateway::{AnonymousResidentBackingReceipt, WorkspaceMemoryExchangeFailure},
    fault::ResidentPageAuthority,
    lifecycle::AnonymousVirtualLayoutReservation,
};
use shared::{
    boot_memory_import::BootMemoryImportPolicy,
    device_gateway::WorkspaceResourceIdentity,
    memory_control_anonymous::{
        MemoryControlAnonymousMethod, MemoryControlAnonymousObservation,
        MemoryControlAnonymousRequest,
    },
    workspace_memory_gateway::{
        MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest,
        MemoryOperationState, PageRange, WorkspaceMemoryAction, WorkspaceMemoryStatus,
    },
};

pub(super) const ANONYMOUS_OPERATION_CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SourceNoOwner {
    producer: crate::capability::SourceProducerKey,
    virtual_operation: u64,
    object: MemoryObjectIdentity,
    mapping_id: u64,
}

impl SourceNoOwner {
    fn key(active: ActiveMemoryControlFact, request: shared::memory_control_source::MemoryControlSourceRequest) -> Self {
        Self {
            producer: crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(), control: active.object(),
                control_epoch: active.control_epoch(), process: active.start().process,
                lifecycle_epoch: active.start().lifecycle_epoch.raw(), operation_id: request.residency_operation,
            },
            virtual_operation: request.virtual_operation, object: request.object, mapping_id: request.mapping_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CacheNamespacePending {
    Preparing(crate::objects::SourceId),
    Output {
        id: crate::objects::OrdinaryOutputId,
        // Unrelated ordinary output work must preserve the original exact Source
        // absence receipt. Keep that one tag in this same namespace slot.
        source_absence: Option<SourceNoOwner>,
    },
    // One exact consumed negative outcome in the original namespace. This has no backing,
    // Source or fee owner; an absent lookup or a consumed prefix cannot construct it.
    NoOwner(SourceNoOwner),
}

impl CacheNamespacePending {
    fn source_id(self) -> Option<crate::objects::SourceId> {
        match self { Self::Preparing(id) => Some(id), Self::NoOwner(_) | Self::Output { .. } => None }
    }

    fn is_preparing(self) -> bool { !matches!(self, Self::NoOwner(_)) }

    fn source_absence(self) -> Option<SourceNoOwner> {
        match self { Self::NoOwner(key) => Some(key), Self::Output { source_absence, .. } => source_absence,
            Self::Preparing(_) => None }
    }

    fn output(self) -> Option<crate::objects::OrdinaryOutputId> {
        match self { Self::Output { id, .. } => Some(id), _ => None }
    }
}

/// Sealed namespace and its consumed identifier bounds. Parent/child limits remain in HS/MM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AnonymousImportBinding {
    machine_policy_epoch: u64,
    workspace_id: u64,
    workspace_generation: u32,
    transfer_digest: [u8; 32],
    next_object_slot: u64,
    object_generation: u32,
    next_mapping_id: u64,
    next_security_scope: u64,
    last_operation_id: u64,
    // One original cache namespace outcome: typed preparing owner or exact Source absence.
    pending_cache: Option<CacheNamespacePending>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnonymousPhase {
    PreparePending {
        uncertain: bool,
        abort: Option<KernelStatus>,
    },
    Prepared,
    CommitPending,
    AbortPending(KernelStatus),
    Committed,
    ReleasePending,
    Released,
    Aborted(KernelStatus),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AnonymousOperation {
    // Action is normalized to Prepare: subsequent actions cannot change any request fact.
    request: MemoryControlAnonymousRequest,
    projection: Option<AnonymousVirtualLayoutReservation>,
    workspace: Option<WorkspaceResourceIdentity>,
    phase: AnonymousPhase,
    // Completed discard receipts for this original Preserve, never a rewritten request range.
    discarded_pages: u64,
    // Exact mapped attachments closed by this Decommit. Published only with HS Committed.
    refunded_resident_pages: u32,
    // Acknowledging Commit does not erase an operation which still owns pages or a layout.
    // A later explicit Release starts a new result lifetime and clears this bit.
    upstream_acknowledged: bool,
}

/// A short-lived projection of the original committed operation and its reserved page. The
/// caller retains the sole runtime mutation gate through HS exchange and local publication;
/// this value is not a persistable authorization or a Native-provided page selector.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CommittedAnonymousPage {
    active: ActiveMemoryControlFact,
    projection: AnonymousVirtualLayoutReservation,
    request: MemoryOperationRequest,
    page_index: u64,
    page: crate::vm::ResidentPageId,
}

impl CommittedAnonymousPage {
    pub(crate) fn layout(&self) -> AnonymousVirtualLayoutReservation {
        self.projection
    }
    pub(crate) fn active(&self) -> ActiveMemoryControlFact {
        self.active
    }
    pub(crate) fn request(&self) -> MemoryOperationRequest {
        self.request
    }
    pub(crate) fn page_index(&self) -> u64 {
        self.page_index
    }
    pub(crate) fn page(&self) -> crate::vm::ResidentPageId {
        self.page
    }
    pub(crate) fn mapping(&self) -> crate::lifecycle::MappingRecord {
        self.projection.mapping()
    }
    pub(crate) fn start(&self) -> StartFact {
        self.projection.start()
    }
    pub(crate) fn identity(&self) -> crate::fault::AnonymousResidentPageIdentity {
        crate::fault::AnonymousResidentPageIdentity {
            boot_generation: self.active.generation(),
            operation_id: self.request.operation_id,
            object: self.projection.mapping().binding.object,
            page_index: self.page_index,
        }
    }
}

impl AnonymousOperation {
    fn workspace_request(
        self,
        binding: AnonymousImportBinding,
        generation: BootGenerationId,
    ) -> Result<MemoryOperationRequest, KernelStatus> {
        let canonical = self.request;
        Ok(MemoryOperationRequest {
            operation_id: canonical.operation_id,
            machine_policy_epoch: binding.machine_policy_epoch,
            boot_generation: generation.raw(),
            logical_workspace_id: binding.workspace_id,
            logical_workspace_generation: binding.workspace_generation,
            workspace: self.workspace.ok_or(KernelStatus::StalePermit)?,
            object: MemoryObjectIdentity {
                slot: canonical.object.slot,
                generation: canonical.object.generation,
            },
            mapping: MappingIdentity {
                id: u64::from(canonical.mapping_id),
                epoch: u64::from(canonical.mapping_epoch),
            },
            range: PageRange {
                base_page: canonical.base_page,
                page_count: canonical.page_count,
            },
            method: match canonical.method {
                MemoryControlAnonymousMethod::Reserve => MemoryMethod::VirtualReserve {
                    guard_low_pages: 1,
                    guard_high_pages: 1,
                },
                MemoryControlAnonymousMethod::Preserve => MemoryMethod::PreserveCommit,
                MemoryControlAnonymousMethod::Decommit => MemoryMethod::Decommit,
            },
        })
    }
}

/// A move-only reservation of the original MM namespace for one ordinary initial object.
/// It carries no op7 projection, public anonymous grant, or physical backing receipt.
pub(crate) struct PreparedOrdinaryInitialNamespace {
    virtual_reservation: MemoryOperationRequest,
    preserve: MemoryOperationRequest,
    previous_object_slot: u64,
    previous_mapping_id: u64,
    previous_operation_id: u64,
    security_scope: crate::lifecycle::SecurityScopeId,
}

impl PreparedOrdinaryInitialNamespace {
    pub(crate) const fn backing(&self) -> MemoryOperationRequest { self.preserve }
    pub(crate) const fn security_scope(&self) -> crate::lifecycle::SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn virtual_reservation(&self) -> MemoryOperationRequest {
        self.virtual_reservation
    }

    pub(crate) const fn preserve(&self) -> MemoryOperationRequest {
        self.preserve
    }
}

impl MemoryControlAuthority {
    /// The ordinary creator composite rechecks the current MM/assembler/LA before this pure
    /// namespace preflight. Source and anonymous admission consume these same imported bounds.
    pub(crate) fn prepare_ordinary_initial_namespace(
        &self,
        active: ActiveMemoryControlFact,
        workspace: WorkspaceResourceIdentity,
        page_count: u64,
        guard_low_pages: u64,
        guard_high_pages: u64,
    ) -> Result<PreparedOrdinaryInitialNamespace, KernelStatus> {
        if guard_low_pages == 0 || guard_high_pages == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.prepare_initial_namespace(active, workspace, page_count, guard_low_pages,
            guard_high_pages, MemoryMethod::PreserveCommit)
    }

    pub(crate) fn prepare_ordinary_private_namespace(
        &self, active: ActiveMemoryControlFact, workspace: WorkspaceResourceIdentity, page_count: u64,
    ) -> Result<PreparedOrdinaryInitialNamespace, KernelStatus> {
        self.prepare_initial_namespace(active, workspace, page_count, 0, 0, MemoryMethod::PreserveCommit)
    }

    pub(crate) fn prepare_ordinary_output_namespace(
        &self, active: ActiveMemoryControlFact, workspace: WorkspaceResourceIdentity,
        page_count: u64, execute: bool,
    ) -> Result<PreparedOrdinaryInitialNamespace, KernelStatus> {
        self.prepare_initial_namespace(active, workspace, page_count, 0, 0,
            MemoryMethod::CacheResident { execute })
    }

    fn prepare_initial_namespace(
        &self, active: ActiveMemoryControlFact, workspace: WorkspaceResourceIdentity,
        page_count: u64, guard_low_pages: u64, guard_high_pages: u64,
        backing: MemoryMethod,
    ) -> Result<PreparedOrdinaryInitialNamespace, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active {
            return Err(KernelStatus::StalePermit);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        if page_count == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.namespace_prepare_pending()
        {
            return Err(KernelStatus::WouldBlock);
        }
        let object_slot = u32::try_from(binding.next_object_slot)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        let mapping_id = u32::try_from(binding.next_mapping_id)
            .ok().filter(|id| *id != 0)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let security_scope = crate::lifecycle::SecurityScopeId::new(binding.next_security_scope)
            .filter(|_| binding.next_security_scope.checked_add(1).is_some())
            .ok_or(KernelStatus::ResourceExhausted)?;
        let virtual_operation = binding.last_operation_id.checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let preserve_operation = virtual_operation.checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let virtual_reservation = MemoryOperationRequest {
            operation_id: virtual_operation,
            machine_policy_epoch: binding.machine_policy_epoch,
            boot_generation: active.generation().raw(),
            logical_workspace_id: binding.workspace_id,
            logical_workspace_generation: binding.workspace_generation,
            workspace,
            object: MemoryObjectIdentity { slot: object_slot, generation: binding.object_generation },
            mapping: MappingIdentity { id: u64::from(mapping_id), epoch: 1 },
            range: PageRange { base_page: 0, page_count },
            method: MemoryMethod::VirtualReserve { guard_low_pages, guard_high_pages },
        };
        let preserve = MemoryOperationRequest {
            operation_id: preserve_operation,
            method: backing,
            ..virtual_reservation
        };
        Ok(PreparedOrdinaryInitialNamespace {
            virtual_reservation,
            preserve,
            previous_object_slot: binding.next_object_slot,
            previous_mapping_id: binding.next_mapping_id,
            previous_operation_id: binding.last_operation_id,
            security_scope,
        })
    }

    /// Consume before the first possible HS effect under the same runtime gate. Unknown HS
    /// results retain the original creator key; these identifiers are never rolled back.
    pub(crate) fn commit_ordinary_initial_namespace(
        &mut self,
        prepared: PreparedOrdinaryInitialNamespace,
    ) -> (MemoryOperationRequest, MemoryOperationRequest) {
        let binding = self.anonymous_import.as_mut().expect("namespace preflight retained import");
        assert_eq!(binding.next_object_slot, prepared.previous_object_slot);
        assert_eq!(binding.next_mapping_id, prepared.previous_mapping_id);
        assert_eq!(binding.last_operation_id, prepared.previous_operation_id);
        assert_eq!(binding.next_security_scope, prepared.security_scope.raw());
        assert!(!binding.pending_cache.is_some_and(CacheNamespacePending::is_preparing));
        binding.next_object_slot = u64::from(prepared.virtual_reservation.object.slot) + 1;
        binding.next_mapping_id = prepared.virtual_reservation.mapping.id + 1;
        binding.last_operation_id = prepared.preserve.operation_id;
        binding.next_security_scope += 1;
        (prepared.virtual_reservation, prepared.preserve)
    }

    pub(crate) fn commit_ordinary_output_namespace(
        &mut self, prepared: PreparedOrdinaryInitialNamespace, id: crate::objects::OrdinaryOutputId,
    ) {
        self.commit_ordinary_initial_namespace(prepared);
        let binding = self.anonymous_import.as_mut().unwrap();
        let source_absence = binding.pending_cache.and_then(CacheNamespacePending::source_absence);
        binding.pending_cache = Some(CacheNamespacePending::Output { id, source_absence });
    }

    pub(crate) fn preflight_ordinary_output_prepare_barrier(&self) -> Result<(), KernelStatus> {
        self.anonymous_import.as_ref().ok_or(KernelStatus::WrongState)?;
        Ok(())
    }

    pub(crate) fn settle_ordinary_output_prepare_barrier<
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
    >(&mut self, objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        id: crate::objects::OrdinaryOutputId,
    ) -> Result<(), KernelStatus> {
        let binding = self.anonymous_import.as_mut().ok_or(KernelStatus::WrongState)?;
        if binding.pending_cache.and_then(CacheNamespacePending::output) == Some(id)
            && !objects.ordinary_output_prepare_may_be_absent(id)?
        {
            binding.pending_cache = binding.pending_cache.and_then(CacheNamespacePending::source_absence)
                .map(CacheNamespacePending::NoOwner);
        }
        Ok(())
    }

    // Only called after the original object owner successfully retired from
    // PhysicalClosed. There can no longer be an absent/replayable Prepare.
    pub(crate) fn forget_retired_ordinary_output_namespace(&mut self, id: crate::objects::OrdinaryOutputId) {
        if let Some(binding) = self.anonymous_import.as_mut() {
            if binding.pending_cache.and_then(CacheNamespacePending::output) == Some(id) {
                binding.pending_cache = binding.pending_cache.and_then(CacheNamespacePending::source_absence)
                    .map(CacheNamespacePending::NoOwner);
            }
        }
    }
}

impl MemoryControlAuthority {
    fn anonymous_range_locked(
        &self,
        projection: AnonymousVirtualLayoutReservation,
        range: PageRange,
    ) -> bool {
        self.anonymous_operations.iter().flatten().any(|op| {
            op.request.method == MemoryControlAnonymousMethod::Decommit
                && op.projection == Some(projection)
                && !matches!(
                    op.phase,
                    AnonymousPhase::Committed | AnonymousPhase::Aborted(_)
                )
                && op.request.base_page < range.base_page + range.page_count
                && range.base_page < op.request.base_page + op.request.page_count
        })
    }

    fn anonymous_preserve_source<const RP: usize, const RA: usize>(
        &self,
        resident: &ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        projection: AnonymousVirtualLayoutReservation,
        page_index: u64,
    ) -> Result<
        (
            usize,
            crate::fault::AnonymousResidentPageIdentity,
            crate::vm::ResidentPageId,
        ),
        KernelStatus,
    > {
        let (identity, page) = resident
            .anonymous_page_owner(generation, projection.mapping().binding.object, page_index)?
            .ok_or(KernelStatus::WrongState)?;
        let mut sources = self
            .anonymous_operations
            .iter()
            .enumerate()
            .filter_map(|(i, op)| {
                op.as_ref()
                    .filter(|op| op.request.operation_id == identity.operation_id)
                    .map(|op| (i, op))
            });
        let (index, op) = sources.next().ok_or(KernelStatus::OperationDenied)?;
        if sources.next().is_some() {
            return Err(KernelStatus::StalePermit);
        }
        if op.phase != AnonymousPhase::Committed
            || op.request.method != MemoryControlAnonymousMethod::Preserve
        {
            return Err(KernelStatus::OperationDenied);
        }
        if op.projection != Some(projection)
            || page_index < op.request.base_page
            || page_index >= op.request.base_page + op.request.page_count
            || op.discarded_pages >= op.request.page_count
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((index, identity, page))
    }

    fn preflight_anonymous_source_receipts<const RP: usize, const RA: usize>(
        &self,
        resident: &ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        projection: AnonymousVirtualLayoutReservation,
    ) -> Result<(), KernelStatus> {
        for op in self.anonymous_operations.iter().flatten().filter(|op| {
            op.request.method == MemoryControlAnonymousMethod::Preserve
                && op.projection == Some(projection)
                && matches!(
                    op.phase,
                    AnonymousPhase::Committed | AnonymousPhase::Released
                )
        }) {
            let owned = resident.anonymous_source_page_count(
                generation,
                projection.mapping().binding.object,
                op.request.operation_id,
                op.request.base_page,
                op.request.page_count,
            )?;
            if owned.checked_add(op.discarded_pages) != Some(op.request.page_count)
                || (op.phase == AnonymousPhase::Released && owned != 0)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    /// Called by the formal outer using the operation id from this authority's successful
    /// observation. The HS journal, not the caller's descriptor, supplies the original layout.
    pub(crate) fn committed_anonymous_layout_to_publish(
        &self,
        operation_id: u64,
    ) -> Result<Option<AnonymousVirtualLayoutReservation>, KernelStatus> {
        let op = self
            .anonymous_operations
            .iter()
            .flatten()
            .find(|op| op.request.operation_id == operation_id)
            .ok_or(KernelStatus::StalePermit)?;
        if op.phase != AnonymousPhase::Committed {
            return Err(KernelStatus::WrongState);
        }
        if op.request.method == MemoryControlAnonymousMethod::Reserve {
            Ok(Some(op.projection.ok_or(KernelStatus::StalePermit)?))
        } else {
            Ok(None)
        }
    }

    /// Read-only Preserve-Commit journal projection for one successful observation: the
    /// original caller StartFact, the reservation's virtual base gva plus the exact
    /// committed page range. The dispatch owner supplies boot/resident and runs the
    /// per-page materialization (D415); this authority never reaches HS itself and
    /// publishes no backing or PTE here. The caller StartFact comes from the Reserve
    /// projection, never from the driving thread: MM may advance the final Commit on
    /// the caller's behalf (D426), so only the journal names the materialization target.
    pub(crate) fn committed_anonymous_preserve_to_materialize(
        &self,
        operation_id: u64,
    ) -> Result<Option<(StartFact, u64, PageRange)>, KernelStatus> {
        let op = self
            .anonymous_operations
            .iter()
            .flatten()
            .find(|op| op.request.operation_id == operation_id)
            .ok_or(KernelStatus::StalePermit)?;
        if op.phase != AnonymousPhase::Committed {
            return Err(KernelStatus::WrongState);
        }
        if op.request.method != MemoryControlAnonymousMethod::Preserve {
            return Ok(None);
        }
        let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
        Ok(Some((
            projection.start(),
            projection.mapping().base,
            PageRange {
                base_page: op.request.base_page,
                page_count: op.request.page_count,
            },
        )))
    }

    /// Resolve the touched page from the current MM control, live lifecycle and exact original
    /// Preserve journal. No caller-selected operation, object, physical workspace or page id.
    pub(crate) fn committed_anonymous_page<
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
        const RP: usize,
        const RA: usize,
    >(
        &self,
        lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        resident: &ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        target: StartFact,
        page_gva: u64,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<CommittedAnonymousPage, KernelStatus> {
        if page_gva % crate::vm::PAGE_SIZE != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (object_generation, mm_start) = match self.slot {
            MemoryControlSlot::Active {
                object_generation,
                start,
                ..
            } => (object_generation, start),
            MemoryControlSlot::Revoking { .. } => return Err(KernelStatus::ProviderDead),
            _ => return Err(KernelStatus::WrongState),
        };
        let object = ObjectRef::new(
            HandleType::MemoryControl,
            MEMORY_CONTROL_SLOT,
            object_generation,
        )
        .ok_or(KernelStatus::StaleHandle)?;
        let active = self.active_fact(object, mm_start)?;
        if active.generation() != generation
            || lifecycle.start_fact(mm_start.process)? != mm_start
            || lifecycle.start_fact(target.process)? != target
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_active(active)?;
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        // The virtual reservation chooses the object; the original resident slot chooses its
        // current source. An immutable historical Commit range cannot select a recommitted hole.
        let mut selected = None;
        for op in self.anonymous_operations.iter().flatten() {
            if op.phase != AnonymousPhase::Committed
                || op.request.method != MemoryControlAnonymousMethod::Reserve
                || !op.projection.is_some_and(|p| p.start() == target)
            {
                continue;
            }
            let projection = op.projection.unwrap();
            let Some(offset) = page_gva.checked_sub(projection.mapping().base) else {
                continue;
            };
            if offset >= projection.mapping().size {
                continue;
            }
            if selected.is_some() {
                return Err(KernelStatus::StalePermit);
            }
            selected = Some((projection, offset / crate::vm::PAGE_SIZE));
        }
        let (projection, page_index) = selected.ok_or(KernelStatus::OperationDenied)?;
        if self.anonymous_range_locked(
            projection,
            PageRange {
                base_page: page_index,
                page_count: 1,
            },
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let (index, identity, page) =
            self.anonymous_preserve_source(resident, generation, projection, page_index)?;
        let op = self.anonymous_operations[index].unwrap();
        if op.projection != Some(projection)
            || page_index < op.request.base_page
            || page_index >= op.request.base_page + op.request.page_count
            || lifecycle.committed_anonymous_layout(target, op.request)? != projection
            || resident.anonymous_materialization_page(identity)? != page
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(CommittedAnonymousPage {
            active,
            projection,
            request: op.workspace_request(binding, generation)?,
            page_index,
            page,
        })
    }

    /// An approved anonymous bulk profile supplies no Native page selector. The original
    /// current caller reservation and resident lineage choose its single committed page.
    pub(crate) fn unique_committed_anonymous_bulk_page<
        const P: usize, const T: usize, const L: usize, const H: usize, const A: usize,
        const U: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize, const RP: usize, const RA: usize,
    >(&self, lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        resident: &ResidentPageAuthority<RP, RA>, generation: BootGenerationId, target: StartFact,
        validate_active: impl Fn(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<CommittedAnonymousPage, KernelStatus> {
        let mut selected = None;
        for op in self.anonymous_operations.iter().flatten() {
            if op.phase != AnonymousPhase::Committed
                || op.request.method != MemoryControlAnonymousMethod::Reserve
                || op.request.page_count != 1 { continue; }
            let Some(projection) = op.projection else { continue; };
            if projection.start() != target || projection.generation() != generation
                || projection.mapping().size != crate::vm::PAGE_SIZE
                || projection.mapping().binding.security_class != MemorySecurityClass::SystemSecret
            { continue; }
            if resident.anonymous_page_owner(generation, projection.mapping().binding.object, 0)?.is_none() {
                continue;
            }
            let source = self.committed_anonymous_page(lifecycle, resident, generation, target,
                projection.mapping().base, &validate_active)?;
            if selected.replace(source).is_some() { return Err(KernelStatus::OperationDenied); }
        }
        selected.ok_or(KernelStatus::OperationDenied)
    }

    pub(super) fn close_consumed_bulk_publication(&mut self,
        identity: crate::fault::AnonymousResidentPageIdentity,
        reservation: Option<crate::lifecycle::BulkVirtualLayoutReservation>,
        physical_operation: u64,
    ) {
        for binding in self.bulk_profiles.iter_mut().flatten() {
            if let MemoryControlBulkProfileBinding::Ordinary { publication: Some(published), .. } = binding {
                if published.anonymous_source == Some(identity) {
                    if let Some(reservation) = reservation {
                        assert_eq!(published.buffer, reservation.buffer());
                        assert_eq!(published.reservation, Some(reservation.id()));
                        assert_eq!(published.owner_address_space, reservation.owner_space());
                        published.projection_closed = true;
                    }
                    if published.projection_closed { published.physical_close_operation = Some(physical_operation); }
                }
            }
        }
    }

    pub(crate) fn has_anonymous_bulk_publication(&self, owner: StartFact, buffer: ObjectRef) -> bool {
        self.bulk_profiles.iter().flatten().any(|binding| matches!(binding,
            MemoryControlBulkProfileBinding::Ordinary { publication: Some(p), .. }
                if p.owner == owner.process && p.owner_address_space == owner.address_space
                    && p.buffer == buffer && p.anonymous_source.is_some() && !p.projection_closed))
    }

    pub(crate) fn close_idle_anonymous_bulk_publication(&mut self,
        reservation: crate::lifecycle::BulkVirtualLayoutReservation,
    ) {
        for binding in self.bulk_profiles.iter_mut().flatten() {
            if let MemoryControlBulkProfileBinding::Ordinary { publication: Some(p), .. } = binding {
                if p.buffer == reservation.buffer() && p.reservation == Some(reservation.id())
                    && p.owner_address_space == reservation.owner_space() && p.anonymous_source.is_some()
                { p.projection_closed = true; }
            }
        }
    }

    pub(crate) fn observe_exited_anonymous_bulk_projections<
        const P: usize, const T: usize, const L: usize, const H: usize, const A: usize,
        const U: usize, PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const VM: usize,
    >(&mut self, lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>, target: TerminationFact) {
        for binding in self.bulk_profiles.iter_mut().flatten() {
            if let MemoryControlBulkProfileBinding::Ordinary { publication: Some(p), .. } = binding {
                if p.owner == target.process && Some(p.owner_address_space) == target.address_space
                    && p.anonymous_source.is_some()
                    && p.reservation.is_some_and(|reservation| lifecycle.bulk_projection_acknowledged(p.buffer, reservation, p.owner_address_space))
                { p.projection_closed = true; }
            }
        }
    }

    fn acknowledge_consumed_bulk_publications(&mut self, generation: BootGenerationId, op: AnonymousOperation) {
        let Some(projection) = op.projection else { return; };
        for binding in self.bulk_profiles.iter_mut().flatten() {
            let MemoryControlBulkProfileBinding::Ordinary { publication, .. } = binding else { continue; };
            let Some(published) = *publication else { continue; };
            let Some(source) = published.anonymous_source else { continue; };
            if published.physical_close_operation != Some(op.request.operation_id) || source.boot_generation != generation
                || published.owner != projection.start().process
                || published.owner_address_space != projection.start().address_space
                || source.object != projection.mapping().binding.object
                || source.page_index < op.request.base_page
                || source.page_index >= op.request.base_page + op.request.page_count
            { continue; }
            if (op.request.method == MemoryControlAnonymousMethod::Decommit && op.phase == AnonymousPhase::Committed)
                || (op.request.method == MemoryControlAnonymousMethod::Preserve && op.phase == AnonymousPhase::Released
                    && source.operation_id == op.request.operation_id)
            { *publication = None; }
        }
    }

    /// D415: one committed Preserve range becomes caller-visible Success only after every
    /// page in the exact committed range carries its resident backing. The per-page
    /// sequence is the same three-step as the fault path — journal selector
    /// ([`Self::committed_anonymous_page`]), HS exact-page materialization, resident bind —
    /// with the boot step supplied by the dispatch owner that owns the gateway. The
    /// selector target is the Preserve journal's original caller StartFact (D426), not
    /// the driving thread's current fact: MM may advance the final Commit on the
    /// caller's behalf, so a caller fact from the driving context would never match the
    /// Reserve projection. Both the selector and the HS Materialize replay are
    /// idempotent, so a retried Committed observation re-runs this range without a
    /// second caller-visible commitment.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize_committed_preserve_range<
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
        const RP: usize,
        const RA: usize,
        const FV: usize,
        V: Fn(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
        M: FnMut(CommittedAnonymousPage) -> Result<AnonymousResidentBackingReceipt, KernelStatus>,
    >(
        &self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        fault: &FaultDispatchAuthority<T, A, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        validate_active: V,
        operation_id: u64,
        mut materialize: M,
    ) -> Result<(), KernelStatus> {
        let Some((start_fact, base_gva, range)) =
            self.committed_anonymous_preserve_to_materialize(operation_id)?
        else {
            return Ok(());
        };
        // The journal's committed range is the only length source here; it has no fixed
        // caller cap. Its page count was already admitted by the MM provider's
        // resident-page limit (HS/MM Prepare), so any page count materializes.
        for page_index in range.base_page..range.base_page + range.page_count {
            let page_gva = base_gva
                .checked_add(
                    page_index
                        .checked_mul(crate::vm::PAGE_SIZE)
                        .ok_or(KernelStatus::InvalidDescriptor)?,
                )
                .ok_or(KernelStatus::InvalidDescriptor)?;
            let committed = self.committed_anonymous_page(
                lifecycle,
                resident,
                generation,
                start_fact,
                page_gva,
                |active| validate_active(active),
            )?;
            let receipt = materialize(committed)?;
            let resolved = resident.bind_anonymous_backing(receipt)?;
            // Binding consumes the short-lived projection. Re-observe the exact original
            // journal/page under this same gate before publishing its resident attachment/PTE.
            let committed = self.committed_anonymous_page(
                lifecycle,
                resident,
                generation,
                start_fact,
                page_gva,
                |active| validate_active(active),
            )?;
            lifecycle.install_committed_anonymous_page(fault, resident, &committed, resolved)?;
        }
        Ok(())
    }

    /// All three runtime producers share the imported HS operation high-water. A possibly
    /// absent earlier Prepare must settle before any new namespace tuple can be admitted.
    /// Exact replay is resolved before this gate; this projects original owners, not a journal.
    fn namespace_prepare_pending(&self) -> bool {
        self.cache_namespace_prepare_pending()
            || self.has_pending_ordinary_initial_stack()
            || self.anonymous_operations.iter().flatten()
                .any(|op| matches!(op.phase, AnonymousPhase::PreparePending { .. }))
    }

    pub(super) fn source_prepare_pending(&self) -> bool {
        self.anonymous_import
            .is_some_and(|binding| binding.pending_cache.and_then(CacheNamespacePending::source_id).is_some())
    }

    pub(super) fn cache_namespace_prepare_pending(&self) -> bool {
        self.anonymous_import.is_some_and(|binding|
            binding.pending_cache.is_some_and(CacheNamespacePending::is_preparing))
    }

    pub(super) fn anonymous_exit_complete(&self) -> bool {
        self.anonymous_operations.iter().all(Option::is_none)
    }

    /// One recovery step from the original journal after the selected D90/IPC/Device closure.
    /// A local seed Term selects only that frozen target while the original MM stays Active;
    /// whole-generation recovery retains the original Revoking gate and visits every record.
    pub(crate) fn progress_exited_anonymous<
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        fault: &mut FaultDispatchAuthority<T, A, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        selected_root: Option<TerminationFact>,
        mut exchange: impl FnMut(
            WorkspaceMemoryAction,
            MemoryOperationRequest,
        )
            -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
    ) -> Result<bool, KernelStatus> {
        let is_terminal = |op: &AnonymousOperation| op.exit_complete();
        if self.anonymous_exit_complete() {
            return Ok(false);
        }
        let control_binding = match (selected_root, self.slot) {
            (None, MemoryControlSlot::Revoking { binding, .. }) => binding,
            (Some(termination), MemoryControlSlot::Active { binding, start, .. }) => {
                if lifecycle.termination_fact(termination.process)? != termination
                    || lifecycle.start_fact(binding.mm_process)? != start
                    || lifecycle.process_lifecycle(binding.mm_process)?
                        != crate::lifecycle::ProcessLifecycle::Live
                {
                    return Err(KernelStatus::StalePermit);
                }
                binding
            }
            _ => return Err(KernelStatus::WrongState),
        };
        if control_binding.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        let is_selected = |op: &AnonymousOperation| {
            selected_root.is_none_or(|termination| {
                op.projection
                    .is_some_and(|projection| projection.start().process == termination.process)
            })
        };
        if !self.anonymous_operations.iter().flatten().any(is_selected) {
            return Ok(false);
        }
        if self
            .anonymous_operations
            .iter()
            .flatten()
            .filter(|op| is_selected(op))
            .all(is_terminal)
        {
            // The selected frozen owner's replay lifetime closes with its original HS ACK.
            // Unknown ACK retains the original journal and keeps the outer D90 gate closed.
            for op in self
                .anonymous_operations
                .iter()
                .flatten()
                .filter(|op| is_selected(op))
            {
                if let Some(projection) = op.projection {
                    if projection.generation() != generation {
                        return Err(KernelStatus::StalePermit);
                    }
                    lifecycle.preflight_exited_anonymous_target(projection)?;
                }
            }
            let index = self
                .anonymous_operations
                .iter()
                .position(|op| op.as_ref().is_some_and(is_selected))
                .unwrap();
            self.retire_anonymous_record(resident, generation, binding, index, &mut exchange)?;
            return Ok(true);
        }
        // Validate every selected target before selecting work. A live or torn owner cannot
        // hide behind an earlier terminal operation. Preserve always precedes Virtual release.
        let mut selected = None;
        for (index, op) in self.anonymous_operations.iter().enumerate() {
            let Some(op) = op.as_ref().filter(|op| is_selected(op) && !is_terminal(op)) else {
                continue;
            };
            let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
            if projection.generation() != generation {
                return Err(KernelStatus::StalePermit);
            }
            lifecycle.preflight_exited_anonymous_layout(fault, projection)?;
            // Resolve discard locks and closed ranges before releasing their original sources.
            if selected.is_none_or(|old: usize| {
                (self.anonymous_operations[old].unwrap().request.method as u8)
                    < op.request.method as u8
            }) {
                selected = Some(index);
            }
        }
        let index = selected.expect("nonterminal original operation was found");
        let mut op = self.anonymous_operations[index].unwrap();
        let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
        if !matches!(
            op.phase,
            AnonymousPhase::Committed | AnonymousPhase::ReleasePending
        ) {
            // Existing retry semantics recover possible Commit before closure; Prepare carries
            // cancellation intent until its exact Abort. Unknown never refunds local capacity.
            let request = MemoryControlAnonymousRequest {
                action: WorkspaceMemoryAction::Abort,
                ..op.request
            };
            let result = self.transact_anonymous(
                lifecycle,
                fault,
                resident,
                generation,
                request,
                op.workspace.ok_or(KernelStatus::StalePermit),
                &mut exchange,
            );
            if result.is_err() && self.anonymous_operations[index] == Some(op) {
                return result.map(|_| true);
            }
            return Ok(true);
        }
        let wire = op.workspace_request(binding, generation)?;
        match op.request.method {
            MemoryControlAnonymousMethod::Preserve => {
                if op.phase == AnonymousPhase::Committed {
                    lifecycle.close_exited_anonymous_preserve(
                        fault,
                        resident,
                        projection,
                        op.request,
                        wire.workspace,
                        op.discarded_pages,
                    )?;
                    op.upstream_acknowledged = false;
                    op.phase = AnonymousPhase::ReleasePending;
                    self.anonymous_operations[index] = Some(op);
                }
                lifecycle.preflight_closed_anonymous_preserve(
                    fault,
                    resident,
                    projection,
                    op.request,
                    op.discarded_pages,
                )?;
            }
            MemoryControlAnonymousMethod::Reserve => {
                if self.anonymous_operations.iter().flatten().any(|other| {
                    is_selected(other)
                        && other.request.method == MemoryControlAnonymousMethod::Preserve
                        && !is_terminal(other)
                        && (other.request.object == op.request.object
                            || other.request.mapping_id == op.request.mapping_id)
                }) {
                    return Err(KernelStatus::WouldBlock);
                }
                lifecycle
                    .preflight_exited_anonymous_virtual_release(fault, resident, projection)?;
                fault.commit_exited_anonymous_faults(projection.start(), projection.mapping());
                if op.phase == AnonymousPhase::Committed {
                    op.upstream_acknowledged = false;
                }
                op.phase = AnonymousPhase::ReleasePending;
                self.anonymous_operations[index] = Some(op);
            }
            MemoryControlAnonymousMethod::Decommit => {
                unreachable!("discard recovery precedes source release")
            }
        }
        if exchange(WorkspaceMemoryAction::Release, wire) != Ok(MemoryOperationState::Released) {
            return Err(KernelStatus::WouldBlock);
        }
        match op.request.method {
            MemoryControlAnonymousMethod::Preserve => {
                lifecycle.finish_exited_anonymous_preserve(resident, projection, op.request,
                    |identity, released| self.close_consumed_bulk_publication(identity, released, op.request.operation_id))
            }
            MemoryControlAnonymousMethod::Reserve => {
                lifecycle.finish_exited_anonymous_layout(fault, projection)
            }
            MemoryControlAnonymousMethod::Decommit => {
                unreachable!("discard never sends source Release")
            }
        }
        if op.request.method == MemoryControlAnonymousMethod::Preserve {
            op.discarded_pages = op.request.page_count;
        }
        op.phase = AnonymousPhase::Released;
        self.anonymous_operations[index] = Some(op);
        Ok(true)
    }

    /// Called only after the original import projection has been sealed and before the MM
    /// control handle leaves Minted. No runtime request can replace these facts.
    pub(crate) fn stage_anonymous_import(
        &mut self,
        object: ObjectRef,
        policy: BootMemoryImportPolicy,
        transfer_digest: [u8; 32],
        first_object_slot: u32,
        object_generation: u32,
        first_mapping_id: u64,
        first_security_scope: u64,
    ) -> Result<(), KernelStatus> {
        if !matches!(self.slot, MemoryControlSlot::Minted { object_generation, .. }
            if matches_object(object, object_generation))
        {
            return Err(KernelStatus::WrongState);
        }
        if !policy.is_well_formed()
            || transfer_digest == [0; 32]
            || object_generation == 0
            || first_mapping_id == 0
            || first_mapping_id >= 1 << 32
            || first_security_scope == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let binding = AnonymousImportBinding {
            machine_policy_epoch: policy.machine_policy_epoch,
            workspace_id: policy.system_workspace_id,
            workspace_generation: policy.workspace_generation,
            transfer_digest,
            next_object_slot: u64::from(first_object_slot),
            object_generation,
            next_mapping_id: first_mapping_id,
            next_security_scope: first_security_scope,
            last_operation_id: 0,
            pending_cache: None,
        };
        match self.anonymous_import {
            Some(old) if old != binding => Err(KernelStatus::StalePermit),
            _ => {
                self.anonymous_import = Some(binding);
                Ok(())
            }
        }
    }

    /// Reserve the original namespace and real MM table before the Source owner reaches HS.
    /// Private physical-owner fixture seam. It has no Native business journal and cannot
    /// dispatch the public factory; production birth uses the fully preflighted ACK fence.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reserve_source_producer<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        &mut self,
        active: ActiveMemoryControlFact,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        creation: crate::objects::SourceCreation,
        workspace: WorkspaceResourceIdentity,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<crate::objects::SourceId, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active
            || lifecycle.start_fact(active.start().process)? != active.start()
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_active(active)?;
        creation.validate()?;
        let expected = crate::capability::SourceProducerKey {
            boot_generation: active.generation().raw(),
            control: active.object(),
            control_epoch: active.control_epoch(),
            process: active.start().process,
            lifecycle_epoch: active.start().lifecycle_epoch.raw(),
            operation_id: creation.residency.operation_id,
        };
        if creation.producer != expected {
            return Err(KernelStatus::StalePermit);
        }
        // Exact replay uses the first owner's token; it neither consumes bounds nor reserves
        // another table slot. A drifted/closed original record cannot restart provisioning.
        if let Some(id) = objects.find_source_creation(creation)? {
            return Ok(id);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        let virtual_request = creation.virtual_reservation;
        if virtual_request.workspace != workspace
            || virtual_request.machine_policy_epoch != binding.machine_policy_epoch
            || virtual_request.logical_workspace_id != binding.workspace_id
            || virtual_request.logical_workspace_generation != binding.workspace_generation
            || virtual_request.operation_id <= binding.last_operation_id
            || virtual_request.operation_id.checked_add(1) != Some(creation.residency.operation_id)
            || u64::from(virtual_request.object.slot) < binding.next_object_slot
            || virtual_request.object.generation != binding.object_generation
            || virtual_request.mapping.id < binding.next_mapping_id
            || virtual_request.mapping.id >= 1 << 32
        {
            return Err(KernelStatus::StalePermit);
        }
        if self.namespace_prepare_pending()
        {
            return Err(KernelStatus::WouldBlock);
        }
        // Resolve the sole real Process table through its lifecycle/publication owner. A caller
        // cannot supply an isomorphic scratch table and route the original producer token to it.
        let table = lifecycle.live_handles(expected.process)?;
        let reservation = table.reserve_source_handle(expected)?;
        let id = match objects.begin_source(creation, reservation) {
            Ok(id) => id,
            Err((status, reservation)) => {
                table.cancel_source_handle_reservation(reservation);
                return Err(status);
            }
        };
        // These are the same imported consumed bounds used by anonymous admission. Capacity
        // and all validations precede this infallible metadata commit; no physical effect yet.
        let bounds = self.anonymous_import.as_mut().unwrap();
        bounds.last_operation_id = creation.residency.operation_id;
        bounds.next_object_slot = u64::from(virtual_request.object.slot) + 1;
        bounds.next_mapping_id = virtual_request.mapping.id + 1;
        bounds.pending_cache = Some(CacheNamespacePending::Preparing(id));
        Ok(id)
    }

    /// The production caller authenticates the live grant, execution and original Package
    /// Invocation under this same gate; an Active fact or caller-supplied key alone is no grant.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reserve_source_factory_producer<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        &mut self,
        active: ActiveMemoryControlFact,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        creation: crate::objects::SourceCreation,
        workspace: WorkspaceResourceIdentity,
        validate_active: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<crate::objects::SourceId, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active
            || lifecycle.start_fact(active.start().process)? != active.start()
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_active(active)?;
        creation.validate()?;
        let expected = crate::capability::SourceProducerKey {
            boot_generation: active.generation().raw(),
            control: active.object(),
            control_epoch: active.control_epoch(),
            process: active.start().process,
            lifecycle_epoch: active.start().lifecycle_epoch.raw(),
            operation_id: creation.residency.operation_id,
        };
        if creation.producer != expected {
            return Err(KernelStatus::StalePermit);
        }
        // Exact replay uses the first owner's token; it neither consumes bounds nor reserves
        // another table slot. A drifted/closed original record cannot restart provisioning.
        if let Some(id) = objects.find_source_creation(creation)? {
            return Ok(id);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        let virtual_request = creation.virtual_reservation;
        if virtual_request.workspace != workspace
            || virtual_request.machine_policy_epoch != binding.machine_policy_epoch
            || virtual_request.logical_workspace_id != binding.workspace_id
            || virtual_request.logical_workspace_generation != binding.workspace_generation
            || virtual_request.operation_id <= binding.last_operation_id
            || virtual_request.operation_id.checked_add(1) != Some(creation.residency.operation_id)
            || u64::from(virtual_request.object.slot) < binding.next_object_slot
            || virtual_request.object.generation != binding.object_generation
            || virtual_request.mapping.id < binding.next_mapping_id
            || virtual_request.mapping.id >= 1 << 32
        {
            return Err(KernelStatus::StalePermit);
        }
        if self.namespace_prepare_pending()
        {
            return Err(KernelStatus::WouldBlock);
        }
        // Resolve the sole real Process table through its lifecycle/publication owner. A caller
        // cannot supply an isomorphic scratch table and route the original producer token to it.
        let table = lifecycle.live_handles(expected.process)?;
        let prepared = objects.prepare_source_factory_birth(creation, table)?;
        objects.revalidate_source_factory_birth(table, &prepared)?;
        let id = objects.commit_source_factory_birth(table, prepared);
        // These are the same imported consumed bounds used by anonymous admission. Capacity
        // and all validations precede this infallible metadata commit; no physical effect yet.
        let bounds = self.anonymous_import.as_mut().unwrap();
        bounds.last_operation_id = creation.residency.operation_id;
        bounds.next_object_slot = u64::from(virtual_request.object.slot) + 1;
        bounds.next_mapping_id = virtual_request.mapping.id + 1;
        bounds.pending_cache = Some(CacheNamespacePending::Preparing(id));
        Ok(id)
    }

    /// Recovery resolves the original producer and namespace tuple, including Closed. None
    /// here is only a lookup result: it is never an Unallocated receipt or a fee refund.
    pub(crate) fn lookup_source_factory<const B: usize, const BYTES: usize, const D: usize, const DA: usize>(
        &self,
        active: ActiveMemoryControlFact,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        request: shared::memory_control_source::MemoryControlSourceRequest,
    ) -> Result<Option<crate::objects::SourceId>, KernelStatus> {
        request.validate()?;
        if self.active_fact(active.object(), active.start())? != active {
            return Err(KernelStatus::StalePermit);
        }
        let expected = crate::capability::SourceProducerKey {
            boot_generation: active.generation().raw(),
            control: active.object(),
            control_epoch: active.control_epoch(),
            process: active.start().process,
            lifecycle_epoch: active.start().lifecycle_epoch.raw(),
            operation_id: request.residency_operation,
        };
        let id = if request.source_identity != 0 {
            Some(crate::objects::SourceId::from_identity(request.source_identity)?)
        } else {
            objects.find_source_factory_producer(expected)?
        };
        let Some(id) = id else { return Ok(None); };
        let creation = objects.source_creation(id)?;
        if creation.producer != expected
            || creation.virtual_reservation.operation_id != request.virtual_operation
            || creation.residency.object != request.object
            || creation.residency.mapping.id != request.mapping_id
        {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_source_producer_admission(objects, id)?;
        Ok(Some(id))
    }

    /// A missing owner does not sign a negative result. Only this namespace's exact committed
    /// Cancel outcome does; it remains replayable through unrelated namespace admissions.
    pub(crate) fn source_no_owner_receipt<const B: usize, const BYTES: usize, const D: usize, const DA: usize>(
        &self,
        active: ActiveMemoryControlFact,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        request: shared::memory_control_source::MemoryControlSourceRequest,
    ) -> Result<bool, KernelStatus> {
        if self.lookup_source_factory(active, objects, request)?.is_some() {
            return Ok(false);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        Ok(binding.pending_cache.and_then(CacheNamespacePending::source_absence)
            == Some(SourceNoOwner::key(active, request)))
    }

    /// The actual dispatcher first authenticates the current MM grant/execution and its
    /// cancellation admission under the same mutation gate. Cancel consumes an absent tuple;
    /// Query never does. No Source, handle reservation, backing or fee owner is allocated.
    pub(crate) fn consume_source_absence<const B: usize, const BYTES: usize, const D: usize, const DA: usize>(
        &mut self,
        active: ActiveMemoryControlFact,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        request: shared::memory_control_source::MemoryControlSourceRequest,
        validate_admission: impl FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        request.validate()?;
        if request.action != shared::memory_control_source::MemoryControlSourceAction::Cancel
            || request.source_identity != 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        validate_admission(active)?;
        if self.source_no_owner_receipt(active, objects, request)? {
            return Ok(());
        }
        if self.lookup_source_factory(active, objects, request)?.is_some() {
            return Err(KernelStatus::WrongState);
        }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        if request.virtual_operation <= binding.last_operation_id
            || u64::from(request.object.slot) < binding.next_object_slot
            || request.object.generation != binding.object_generation
            || request.mapping_id < binding.next_mapping_id
        {
            return Err(KernelStatus::StalePermit);
        }
        if self.namespace_prepare_pending()
        {
            return Err(KernelStatus::WouldBlock);
        }
        let key = SourceNoOwner::key(active, request);
        objects.validate_source_factory_admission_order(key.producer)?;
        // All checks precede the original consumed-bounds commit. A subsequent admitted
        // positive or negative tuple can replace this tag; rejected requests preserve it.
        let bounds = self.anonymous_import.as_mut().unwrap();
        bounds.last_operation_id = request.residency_operation;
        bounds.next_object_slot = u64::from(request.object.slot) + 1;
        bounds.next_mapping_id = request.mapping_id + 1;
        bounds.pending_cache = Some(CacheNamespacePending::NoOwner(key));
        Ok(())
    }

    /// Called after every original Source drive, including unknown/NotSent/absence outcomes.
    /// Only the real custody state can remove the pointer; elapsed time or a reply cannot.
    pub(crate) fn settle_source_prepare_barrier<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &mut self,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        id: crate::objects::SourceId,
    ) -> Result<(), KernelStatus> {
        let binding = self
            .anonymous_import
            .as_mut()
            .ok_or(KernelStatus::WrongState)?;
        if binding.pending_cache == Some(CacheNamespacePending::Preparing(id))
            && !objects.source_prepare_may_be_absent(id)?
        {
            binding.pending_cache = None;
        }
        Ok(())
    }

    pub(crate) fn validate_source_producer_admission<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        id: crate::objects::SourceId,
    ) -> Result<(), KernelStatus> {
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        let creation = objects.source_creation(id)?;
        let request = creation.residency;
        if request.machine_policy_epoch != binding.machine_policy_epoch
            || request.logical_workspace_id != binding.workspace_id
            || request.logical_workspace_generation != binding.workspace_generation
            || request.operation_id > binding.last_operation_id
            || u64::from(request.object.slot) >= binding.next_object_slot
            || request.object.generation != binding.object_generation
            || request.mapping.id >= binding.next_mapping_id
            || (objects.source_prepare_may_be_absent(id)?
                && binding.pending_cache != Some(CacheNamespacePending::Preparing(id)))
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Construct HS requests from the sealed import and the authenticated Package content.
    /// Selectors do not replace policy/workspace/epoch facts from the original namespace.
    pub(crate) fn source_factory_creation(
        &self,
        active: ActiveMemoryControlFact,
        request: shared::memory_control_source::MemoryControlSourceRequest,
        keeper: crate::objects::PackageKeeper,
        workspace: WorkspaceResourceIdentity,
        content: shared::sealed_object::ContentBinding,
    ) -> Result<crate::objects::SourceCreation, KernelStatus> {
        request.validate()?;
        if request.action != shared::memory_control_source::MemoryControlSourceAction::Begin
        {
            return Err(KernelStatus::StalePermit);
        }
        self.source_cache_creation(active, request.virtual_operation, request.residency_operation,
            request.object, request.mapping_id, keeper, workspace, content)
    }

    /// Shared projection for an authenticated current-MM factory or peer-import composite.
    /// These numeric selectors describe its original namespace; no fake business Reply or
    /// Package caller is needed. Birth still goes through reserve_source_factory_producer.
    pub(crate) fn source_cache_creation(
        &self,
        active: ActiveMemoryControlFact,
        virtual_operation: u64,
        residency_operation: u64,
        object: shared::workspace_memory_gateway::MemoryObjectIdentity,
        mapping_id: u64,
        keeper: crate::objects::PackageKeeper,
        workspace: WorkspaceResourceIdentity,
        content: shared::sealed_object::ContentBinding,
    ) -> Result<crate::objects::SourceCreation, KernelStatus> {
        if self.active_fact(active.object(), active.start())? != active {
            return Err(KernelStatus::StalePermit);
        }
        if virtual_operation == 0 || virtual_operation.checked_add(1) != Some(residency_operation)
            || object.generation == 0 || mapping_id == 0 || mapping_id >= 1 << 32
        { return Err(KernelStatus::InvalidDescriptor); }
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        let virtual_reservation = MemoryOperationRequest {
            operation_id: virtual_operation,
            machine_policy_epoch: binding.machine_policy_epoch,
            boot_generation: active.generation().raw(),
            logical_workspace_id: binding.workspace_id,
            logical_workspace_generation: binding.workspace_generation,
            workspace, object,
            mapping: MappingIdentity { id: mapping_id, epoch: 1 },
            range: PageRange { base_page: 0, page_count: content.page_count() },
            method: MemoryMethod::VirtualReserve { guard_low_pages: 0, guard_high_pages: 0 },
        };
        let creation = crate::objects::SourceCreation {
            producer: crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(), control: active.object(),
                control_epoch: active.control_epoch(), process: active.start().process,
                lifecycle_epoch: active.start().lifecycle_epoch.raw(),
                operation_id: residency_operation,
            },
            keeper, content, virtual_reservation,
            residency: MemoryOperationRequest {
                operation_id: residency_operation,
                method: MemoryMethod::CacheResident {
                    execute: content.maximum_permissions & shared::sealed_object::PERMISSION_EXECUTE != 0,
                },
                ..virtual_reservation
            },
        };
        creation.validate()?;
        Ok(creation)
    }

    #[cfg(test)]
    pub(crate) fn source_creation_for_test(
        &self,
        active: ActiveMemoryControlFact,
        keeper: crate::objects::PackageKeeper,
        workspace: WorkspaceResourceIdentity,
        content: shared::sealed_object::ContentBinding,
    ) -> crate::objects::SourceCreation {
        let binding = self.anonymous_import.unwrap();
        let virtual_reservation = MemoryOperationRequest {
            operation_id: binding.last_operation_id + 1,
            machine_policy_epoch: binding.machine_policy_epoch,
            boot_generation: active.generation().raw(),
            logical_workspace_id: binding.workspace_id,
            logical_workspace_generation: binding.workspace_generation,
            workspace,
            object: MemoryObjectIdentity {
                slot: binding.next_object_slot as u32,
                generation: binding.object_generation,
            },
            mapping: MappingIdentity {
                id: binding.next_mapping_id,
                epoch: 1,
            },
            range: PageRange {
                base_page: 0,
                page_count: content.page_count(),
            },
            method: MemoryMethod::VirtualReserve {
                guard_low_pages: 0,
                guard_high_pages: 0,
            },
        };
        let residency = MemoryOperationRequest {
            operation_id: virtual_reservation.operation_id + 1,
            method: MemoryMethod::CacheResident { execute: false },
            ..virtual_reservation
        };
        crate::objects::SourceCreation {
            producer: crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(),
                control: active.object(),
                control_epoch: active.control_epoch(),
                process: active.start().process,
                lifecycle_epoch: active.start().lifecycle_epoch.raw(),
                operation_id: residency.operation_id,
            },
            keeper,
            content,
            virtual_reservation,
            residency,
        }
    }

    #[cfg(test)]
    pub(crate) fn pending_source_for_test(&self) -> Option<crate::objects::SourceId> {
        self.anonymous_import
            .and_then(|binding| binding.pending_cache.and_then(CacheNamespacePending::source_id))
    }

    /// Ready-MM death retains original Source ownership instead of interpreting an unknown
    /// operation as released. The caller supplies the actual canonical lifecycle table.
    pub(crate) fn prepare_source_mm_death<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const H: usize,
    >(
        &self,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        replay: bool,
        table: &crate::capability::HandleTable<H>,
    ) -> Result<Option<crate::objects::SourceD90Coverage>, KernelStatus> {
        self.prepare_d90_revocation(active, replay)?;
        objects.prepare_source_mm_death(active, table, |id| {
            self.validate_source_producer_admission(objects, id)
        })
    }

    pub(crate) fn validate_exited_source<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
    >(
        &self,
        objects: &crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        id: crate::objects::SourceId,
    ) -> Result<crate::objects::SourceCreation, KernelStatus> {
        self.prepare_d90_revocation(active, true)?;
        self.validate_source_producer_admission(objects, id)?;
        let creation = objects.source_creation(id)?;
        let key = creation.producer;
        if key.boot_generation != active.generation().raw()
            || key.control != active.object()
            || key.control_epoch != active.control_epoch()
            || key.process != active.start().process
            || key.lifecycle_epoch != active.start().lifecycle_epoch.raw()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(creation)
    }

    /// Only the original Revoking MM and its real D90 termination can consume this frozen
    /// table reservation. All physical/table checks precede the unique token take.
    pub(crate) fn cancel_exited_source_producer_reservation<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        active: ActiveMemoryControlFact,
        id: crate::objects::SourceId,
    ) -> Result<(), KernelStatus> {
        let creation = self.validate_exited_source(objects, active, id)?;
        let termination = lifecycle.termination_fact(creation.producer.process)?;
        if termination.lifecycle_epoch != active.start().lifecycle_epoch
            || termination.address_space != Some(active.start().address_space)
            || !matches!(termination.context.map(|context| context.subject),
                Some(ExecutionSubject::BootRoot { generation, .. }) if generation == active.generation())
        {
            return Err(KernelStatus::StalePermit);
        }
        let table = lifecycle.reclaim_table(creation.producer.process)?;
        objects.preflight_cancelled_source_reservation(id, table)?;
        if let Some(token) = objects.cancelled_source_reservation(id)? {
            table.cancel_source_handle_reservation(token);
        }
        let binding = self.anonymous_import.as_mut().unwrap();
        if binding.pending_cache == Some(CacheNamespacePending::Preparing(id)) {
            binding.pending_cache = None;
        }
        Ok(())
    }

    /// Mechanical cancellation uses the retained original MM incarnation, including after
    /// control withdrawal. It does not require the old creating Reply or deadline to stay live.
    pub(crate) fn cancel_source_producer_reservation<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        id: crate::objects::SourceId,
    ) -> Result<(), KernelStatus> {
        self.validate_source_producer_admission(objects, id)?;
        let original = objects.source_creation(id)?.producer;
        let table = lifecycle.live_handles(original.process)?;
        objects.preflight_cancelled_source_reservation(id, table)?;
        let binding = self.anonymous_import.as_mut().unwrap();
        if let Some(token) = objects.cancelled_source_reservation(id)? {
            table.cancel_source_handle_reservation(token);
        }
        // PhysicalClosed was proved before taking the token. Complete both original owners
        // here so a death coordinator can retire Source without leaving a stale Prepare gate.
        if binding.pending_cache == Some(CacheNamespacePending::Preparing(id)) {
            binding.pending_cache = None;
        }
        Ok(())
    }

    /// The caller already has a terminal result. ACK retires replay storage only; it never
    /// creates a Commit/Release result or changes resident, placement, or quota accounting.
    fn acknowledge_anonymous<const RP: usize, const RA: usize>(
        &mut self,
        resident: &ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        binding: AnonymousImportBinding,
        index: usize,
        exchange: &mut impl FnMut(
            WorkspaceMemoryAction,
            MemoryOperationRequest,
        )
            -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
    ) -> Result<MemoryControlAnonymousObservation, KernelStatus> {
        let op = self.anonymous_operations[index].ok_or(KernelStatus::StalePermit)?;
        let epoch = op.projection.map_or(0, |p| p.start().lifecycle_epoch.raw());
        match op.phase {
            AnonymousPhase::Committed
                if op.request.method != MemoryControlAnonymousMethod::Decommit =>
            {
                if let Some(projection) = op.projection {
                    self.preflight_anonymous_source_receipts(resident, generation, projection)?;
                } else {
                    return Err(KernelStatus::StalePermit);
                }
                self.anonymous_operations[index]
                    .as_mut()
                    .unwrap()
                    .upstream_acknowledged = true;
                return Ok(acknowledged_observation(op.request.operation_id, epoch));
            }
            AnonymousPhase::Committed | AnonymousPhase::Aborted(_) | AnonymousPhase::Released => {}
            _ => return Err(KernelStatus::WrongState),
        }

        // The MM may already have forgotten an acknowledged Preserve result. A completed
        // Decommit must drain those now-unreferenced source records before its own last ACK.
        // One source per attempt bounds recovery work, including when its ACK reply is lost.
        if op.request.method == MemoryControlAnonymousMethod::Decommit
            && op.phase == AnonymousPhase::Committed
        {
            if let Some(source) = self.anonymous_operations.iter().position(|entry| {
                entry.is_some_and(|source| {
                    source.request.method == MemoryControlAnonymousMethod::Preserve
                        && source.phase == AnonymousPhase::Released
                        && source.upstream_acknowledged
                        && source.projection == op.projection
                })
            }) {
                self.retire_anonymous_record(resident, generation, binding, source, exchange)?;
                return Err(KernelStatus::WouldBlock);
            }
        }
        self.retire_anonymous_record(resident, generation, binding, index, exchange)?;
        Ok(acknowledged_observation(op.request.operation_id, epoch))
    }

    fn retire_anonymous_record<const RP: usize, const RA: usize>(
        &mut self,
        resident: &ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        binding: AnonymousImportBinding,
        index: usize,
        exchange: &mut impl FnMut(
            WorkspaceMemoryAction,
            MemoryOperationRequest,
        )
            -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
    ) -> Result<(), KernelStatus> {
        let op = self.anonymous_operations[index].ok_or(KernelStatus::StalePermit)?;
        if !op.exit_complete() {
            return Err(KernelStatus::WrongState);
        }
        if let Some(projection) = op.projection {
            if op.request.method == MemoryControlAnonymousMethod::Preserve {
                if resident.anonymous_source_page_count(
                    generation,
                    projection.mapping().binding.object,
                    op.request.operation_id,
                    op.request.base_page,
                    op.request.page_count,
                )? != 0
                    || (op.phase == AnonymousPhase::Released
                        && op.discarded_pages != op.request.page_count)
                {
                    return Err(KernelStatus::StalePermit);
                }
            } else if op.request.method == MemoryControlAnonymousMethod::Reserve
                && op.phase == AnonymousPhase::Released
                && resident.has_anonymous_object(generation, projection.mapping().binding.object)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        if op.workspace.is_some()
            && exchange(
                WorkspaceMemoryAction::Acknowledge,
                op.workspace_request(binding, generation)?,
            ) != Ok(MemoryOperationState::Acknowledged)
        {
            return Err(KernelStatus::WouldBlock);
        }
        self.acknowledge_consumed_bulk_publications(generation, op);
        self.anonymous_operations[index] = None;
        Ok(())
    }

    pub(crate) fn anonymous_request_is_retained(&self, request: MemoryControlAnonymousRequest) -> bool {
        let canonical = MemoryControlAnonymousRequest { action: WorkspaceMemoryAction::Prepare, ..request };
        self.anonymous_operations.iter().flatten().any(|operation| operation.request == canonical)
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn dispatch_anonymous<
        O: ObjectAccess,
        V: FnOnce(ActiveMemoryControlFact) -> Result<(), KernelStatus>,
        E: FnMut(
            WorkspaceMemoryAction,
            MemoryOperationRequest,
        ) -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
        const CH: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        current_start: StartFact,
        caller_table: &HandleTable<CH>,
        objects: &O,
        fault: &mut FaultDispatchAuthority<T, A, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        request: CapInvokeRequest,
        now: Deadline,
        validate_active: V,
        workspace: Result<WorkspaceResourceIdentity, KernelStatus>,
        exchange: E,
    ) -> TrapResultWords {
        let result = (|| {
            validate_request_shape(request, now)?;
            if request.control.operation()
                != shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let (right, words_len) = operation_contract(request.control.operation())?;
            let capability =
                *caller_table.resolve(request.target, HandleType::MemoryControl, right)?;
            let revocation = self.current_revocation_for(capability.object)?;
            let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
            capability
                .grant
                .permits(right, deadline, 0, revocation)
                .map_err(map_grant_use_error)?;
            let active = self.active_fact(capability.object, current_start)?;
            validate_active(active)?;
            let words =
                read_descriptor_words(caller_table, objects, request.descriptor, words_len, now)?;
            let decoded = MemoryControlAnonymousRequest::decode(&words[..words_len])?;
            capability
                .grant
                .permits(right, deadline, decoded.page_count, revocation)
                .map_err(map_grant_use_error)?;
            self.transact_anonymous(
                lifecycle,
                fault,
                resident,
                active.generation,
                decoded,
                workspace,
                exchange,
            )?
            .to_result_words()
        })();
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn transact_anonymous<
        E: FnMut(
            WorkspaceMemoryAction,
            MemoryOperationRequest,
        ) -> Result<MemoryOperationState, WorkspaceMemoryExchangeFailure>,
        const P: usize,
        const T: usize,
        const L: usize,
        const H: usize,
        const A: usize,
        const U: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
        const VM: usize,
        const FV: usize,
        const RP: usize,
        const RA: usize,
    >(
        &mut self,
        lifecycle: &mut StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
        fault: &mut FaultDispatchAuthority<T, A, FV>,
        resident: &mut ResidentPageAuthority<RP, RA>,
        generation: BootGenerationId,
        request: MemoryControlAnonymousRequest,
        workspace: Result<WorkspaceResourceIdentity, KernelStatus>,
        mut exchange: E,
    ) -> Result<MemoryControlAnonymousObservation, KernelStatus> {
        request.validate()?;
        let binding = self.anonymous_import.ok_or(KernelStatus::WrongState)?;
        if request.import_digest != binding.transfer_digest {
            return Err(KernelStatus::StalePermit);
        }
        let canonical = MemoryControlAnonymousRequest {
            action: WorkspaceMemoryAction::Prepare,
            ..request
        };
        let index = if let Some(index) = self.anonymous_operations.iter().position(|entry| {
            entry.is_some_and(|op| op.request.operation_id == request.operation_id)
        }) {
            if self.anonymous_operations[index].unwrap().request != canonical {
                return Err(KernelStatus::StalePermit);
            }
            index
        } else {
            if request.action == WorkspaceMemoryAction::Acknowledge
                && request.operation_id <= binding.last_operation_id
            {
                // Only a forgotten-id barrier. No terminal result, target or refund is inferred.
                return Ok(acknowledged_observation(request.operation_id, 0));
            }
            if request.action != WorkspaceMemoryAction::Prepare {
                return Err(KernelStatus::StalePermit);
            }
            if request.operation_id <= binding.last_operation_id {
                return Err(KernelStatus::StalePermit);
            }
            // No later new Prepare may overtake a possibly absent earlier request at HS.
            if self.namespace_prepare_pending()
            {
                return Err(KernelStatus::WouldBlock);
            }
            if self
                .anonymous_operations
                .iter()
                .flatten()
                .any(|op| op.request.operation_id >= request.operation_id)
            {
                return Err(KernelStatus::StalePermit);
            }
            let index = self
                .anonymous_operations
                .iter()
                .position(Option::is_none)
                .ok_or(KernelStatus::ResourceExhausted)?;
            // Journal capacity precedes lifecycle placement and Preserve resident/VM reservations.
            let prepared = (|| {
                if request.method == MemoryControlAnonymousMethod::Reserve {
                    if u64::from(request.object.slot) < binding.next_object_slot
                        || request.object.generation != binding.object_generation
                        || u64::from(request.mapping_id) < binding.next_mapping_id
                        || self.anonymous_operations.iter().flatten().any(|op| {
                            op.request.method == MemoryControlAnonymousMethod::Reserve
                                && (op.request.object.slot >= request.object.slot
                                    || op.request.mapping_id >= request.mapping_id)
                        })
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                }
                let physical = workspace?;
                let start = lifecycle.start_fact(process_object(request.process)?)?;
                let valid_owner = match start.context.subject {
                    ExecutionSubject::BootRoot { generation: found, .. } => found == generation,
                    ExecutionSubject::System { .. } => {
                        let MemoryControlSlot::Active { object_generation, start: mm, .. } = self.slot
                            else { return Err(KernelStatus::WrongState); };
                        let object = ObjectRef::new(HandleType::MemoryControl, 0, object_generation)
                            .ok_or(KernelStatus::StalePermit)?;
                        let active = self.active_fact(object, mm)?;
                        self.preflight_ordinary_execution_owner(lifecycle, &start, active)?;
                        active.generation() == generation
                    }
                    _ => false,
                };
                if !valid_owner
                    || start.context.workspace.workspace.raw() != binding.workspace_id
                    || start.context.workspace.generation != binding.workspace_generation
                {
                    return Err(KernelStatus::StalePermit);
                }
                let projection = match request.method {
                    MemoryControlAnonymousMethod::Reserve => {
                        lifecycle.prepare_anonymous_layout(fault, start, request)?
                    }
                    MemoryControlAnonymousMethod::Preserve => {
                        let projection = lifecycle.committed_anonymous_layout(start, request)?;
                        if self.anonymous_range_locked(
                            projection,
                            PageRange {
                                base_page: request.base_page,
                                page_count: request.page_count,
                            },
                        ) {
                            return Err(KernelStatus::OperationDenied);
                        }
                        let view = fault.retained_anonymous_view(start, projection.mapping())?;
                        if view.state != crate::fault::MappingViewState::Reserved
                            || fault.published_view_observation(
                                start.address_space,
                                projection.mapping().id,
                            )? != view
                        {
                            return Err(KernelStatus::OperationDenied);
                        }
                        lifecycle.prepare_anonymous_preserve(resident, start, request)?
                    }
                    MemoryControlAnonymousMethod::Decommit => {
                        let projection = lifecycle.committed_anonymous_layout(start, request)?;
                        let range = PageRange {
                            base_page: request.base_page,
                            page_count: request.page_count,
                        };
                        if self.anonymous_range_locked(projection, range) {
                            return Err(KernelStatus::OperationDenied);
                        }
                        fault.preflight_live_anonymous_range(
                            start,
                            projection.mapping(),
                            range.base_page,
                            range.page_count,
                        )?;
                        self.preflight_anonymous_source_receipts(resident, generation, projection)?;
                        for page_index in range.base_page..range.base_page + range.page_count {
                            let (source, _, _) = self.anonymous_preserve_source(
                                resident, generation, projection, page_index,
                            )?;
                            if self.anonymous_operations[source].unwrap().workspace
                                != Some(physical)
                            {
                                return Err(KernelStatus::StalePermit);
                            }
                        }
                        projection
                    }
                };
                Ok((physical, projection))
            })();
            self.anonymous_operations[index] = Some(match prepared {
                Ok((workspace, projection)) => AnonymousOperation {
                    request: canonical,
                    discarded_pages: 0,
                    refunded_resident_pages: 0,
                    upstream_acknowledged: false,
                    projection: Some(projection),
                    workspace: Some(workspace),
                    phase: AnonymousPhase::PreparePending {
                        uncertain: false,
                        abort: None,
                    },
                },
                // Reserve's lifecycle/view preflight has no effects on error. In particular,
                // Entropy may not have armed the fault key yet. Leave this operation absent so
                // MM can retry the same Prepared request; no tombstone or high-water is spent.
                Err(KernelStatus::WouldBlock)
                    if request.method == MemoryControlAnonymousMethod::Reserve =>
                {
                    return Err(KernelStatus::WouldBlock);
                }
                Err(status) => AnonymousOperation {
                    request: canonical,
                    discarded_pages: 0,
                    refunded_resident_pages: 0,
                    upstream_acknowledged: false,
                    projection: None,
                    workspace: None,
                    phase: AnonymousPhase::Aborted(status),
                },
            });
            // Keep consumed bounds even after terminal records are acknowledged and removed.
            // A local terminal rejection also consumes its original request identity.
            let bounds = self.anonymous_import.as_mut().unwrap();
            bounds.last_operation_id = request.operation_id;
            if request.method == MemoryControlAnonymousMethod::Reserve {
                bounds.next_object_slot = bounds
                    .next_object_slot
                    .max(u64::from(request.object.slot) + 1);
                bounds.next_mapping_id = bounds
                    .next_mapping_id
                    .max(u64::from(request.mapping_id) + 1);
            }
            index
        };
        if request.action == WorkspaceMemoryAction::Acknowledge {
            return self.acknowledge_anonymous(resident, generation, binding, index, &mut exchange);
        }
        let mut op = self.anonymous_operations[index].unwrap();
        if request.action == WorkspaceMemoryAction::Release
            || (op.request.method == MemoryControlAnonymousMethod::Reserve
                && matches!(
                    op.phase,
                    AnonymousPhase::ReleasePending | AnonymousPhase::Released
                ))
        {
            if op.phase == AnonymousPhase::Released {
                return op.observation();
            }
            if !matches!(
                op.phase,
                AnonymousPhase::Committed | AnonymousPhase::ReleasePending
            ) {
                return Err(KernelStatus::WrongState);
            }
            let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
            if op.phase == AnonymousPhase::Committed {
                let prepare = (|| {
                    if self.anonymous_operations.iter().flatten().any(|other| {
                        other.projection == Some(projection)
                            && other.request.method != MemoryControlAnonymousMethod::Reserve
                            && !other.exit_complete()
                    }) {
                        return Err(KernelStatus::OperationDenied);
                    }
                    lifecycle.begin_live_anonymous_virtual_release(fault, resident, projection)
                })();
                if let Err(rejection) = prepare {
                    // This Release attempt definitively had no effects. The original Reserve
                    // remains committed. MM retains this failed client request separately and
                    // never mistakes it for an Abort of the original Virtual operation.
                    return Ok(MemoryControlAnonymousObservation {
                        operation_id: op.request.operation_id,
                        lifecycle_epoch: projection.start().lifecycle_epoch.raw(),
                        state: MemoryOperationState::Aborted,
                        refunded_resident_pages: 0,
                        rejection,
                    });
                }
                op.upstream_acknowledged = false;
                op.phase = AnonymousPhase::ReleasePending;
                self.anonymous_operations[index] = Some(op);
            }
            // Once closing has started, later errors cannot be converted into an Abort or a
            // local refund. D90 can take over this exact original ReleasePending operation.
            lifecycle
                .preflight_live_anonymous_virtual_release(fault, resident, projection)
                .map_err(|_| KernelStatus::WouldBlock)?;
            let wire = op.workspace_request(binding, generation)?;
            if exchange(WorkspaceMemoryAction::Release, wire) != Ok(MemoryOperationState::Released)
            {
                return Err(KernelStatus::WouldBlock);
            }
            lifecycle.finish_live_anonymous_virtual_release(fault, projection);
            op.phase = AnonymousPhase::Released;
            self.anonymous_operations[index] = Some(op);
            return op.observation();
        }
        match op.phase {
            AnonymousPhase::Committed | AnonymousPhase::Aborted(_) => return op.observation(),
            AnonymousPhase::ReleasePending | AnonymousPhase::Released => {
                return Err(KernelStatus::ProcessExiting)
            }
            AnonymousPhase::Prepared => match request.action {
                // ACK and Release were handled before ordinary transaction recovery.
                WorkspaceMemoryAction::Acknowledge => return Err(KernelStatus::WrongState),
                WorkspaceMemoryAction::Materialize
                | WorkspaceMemoryAction::Release
                | WorkspaceMemoryAction::Seal
                | WorkspaceMemoryAction::Write
                | WorkspaceMemoryAction::Read
                | WorkspaceMemoryAction::InitializePrivatePage
                | WorkspaceMemoryAction::AcknowledgePrivatePage => return Err(KernelStatus::InvalidDescriptor),
                WorkspaceMemoryAction::Observe | WorkspaceMemoryAction::Prepare => {
                    return op.observation()
                }
                WorkspaceMemoryAction::Abort => {
                    op.phase = AnonymousPhase::AbortPending(KernelStatus::OperationDenied)
                }
                WorkspaceMemoryAction::Commit => {
                    let target = op.projection.unwrap().start();
                    if lifecycle.start_fact(target.process) != Ok(target) {
                        op.phase = AnonymousPhase::AbortPending(KernelStatus::ProcessExiting);
                    } else if op.request.method == MemoryControlAnonymousMethod::Decommit {
                        let projection = op.projection.unwrap();
                        if lifecycle.anonymous_bulk_projection_live(projection) { return Err(KernelStatus::WouldBlock); }
                        let closed = self
                            .preflight_anonymous_source_receipts(resident, generation, projection)
                            .and_then(|()| {
                                lifecycle.close_live_anonymous_range(
                                    fault,
                                    resident,
                                    projection,
                                    PageRange {
                                        base_page: op.request.base_page,
                                        page_count: op.request.page_count,
                                    },
                                    op.workspace.ok_or(KernelStatus::StalePermit)?,
                                    |resident, page_index| {
                                        self.anonymous_preserve_source(
                                            resident, generation, projection, page_index,
                                        )
                                        .map(|(_, identity, _)| identity)
                                    },
                                )
                            });
                        match closed {
                            Ok(mapped) => {
                                op.refunded_resident_pages = mapped;
                                op.phase = AnonymousPhase::CommitPending;
                                // Local closure is irreversible even if a later preflight fails.
                                self.anonymous_operations[index] = Some(op);
                            }
                            Err(status) => op.phase = AnonymousPhase::AbortPending(status),
                        }
                    } else {
                        op.phase = AnonymousPhase::CommitPending;
                    }
                }
            },
            AnonymousPhase::PreparePending { uncertain, abort } => {
                if request.action == WorkspaceMemoryAction::Abort {
                    op.phase = AnonymousPhase::PreparePending {
                        uncertain,
                        abort: abort.or(Some(KernelStatus::OperationDenied)),
                    };
                }
            }
            // Once a commit may have been sent, later Abort must recover that same commit.
            AnonymousPhase::CommitPending | AnonymousPhase::AbortPending(_) => {}
        }
        let action = match op.phase {
            AnonymousPhase::PreparePending { .. } => WorkspaceMemoryAction::Prepare,
            AnonymousPhase::CommitPending => WorkspaceMemoryAction::Commit,
            AnonymousPhase::AbortPending(_) => WorkspaceMemoryAction::Abort,
            _ => unreachable!(),
        };
        let wire = op.workspace_request(binding, generation)?;

        if canonical.method == MemoryControlAnonymousMethod::Reserve {
            let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
            // Reserve/Abort/Commit retries retain the same original view. In particular D130
            // cannot enter between a definitive HS response and the local abort/commit tail.
            fault.retained_anonymous_view(projection.start(), projection.mapping())?;
        }
        if canonical.method == MemoryControlAnonymousMethod::Decommit {
            let projection = op.projection.ok_or(KernelStatus::StalePermit)?;
            fault.retained_anonymous_view(projection.start(), projection.mapping())?;
            if op.phase == AnonymousPhase::CommitPending {
                self.preflight_anonymous_source_receipts(resident, generation, projection)?;
                lifecycle.preflight_closed_anonymous_range(
                    resident,
                    projection,
                    wire.range,
                    |page_index| {
                        self.anonymous_preserve_source(resident, generation, projection, page_index)
                            .map(|(_, identity, _)| identity)
                    },
                )?;
            }
        }

        // Publish recovery intent before entering the gateway. An ambiguous reply keeps this
        // exact transaction and projection; there is no rediscovery through a reused target.
        let previous = op.phase;
        if let AnonymousPhase::PreparePending { abort, .. } = op.phase {
            op.phase = AnonymousPhase::PreparePending {
                uncertain: true,
                abort,
            };
        }
        self.anonymous_operations[index] = Some(op);
        let outcome = exchange(action, wire);
        match (previous, outcome) {
            (AnonymousPhase::PreparePending { abort, .. }, Ok(MemoryOperationState::Prepared)) => {
                op.phase = abort
                    .map(AnonymousPhase::AbortPending)
                    .unwrap_or(AnonymousPhase::Prepared);
            }
            (AnonymousPhase::CommitPending, Ok(MemoryOperationState::Committed)) => {
                if canonical.method == MemoryControlAnonymousMethod::Reserve {
                    lifecycle.commit_anonymous_layout(op.projection.unwrap());
                } else if canonical.method == MemoryControlAnonymousMethod::Decommit {
                    let projection = op.projection.unwrap();
                    for page_index in
                        wire.range.base_page..wire.range.base_page + wire.range.page_count
                    {
                        let (source, identity, _) = self
                            .anonymous_preserve_source(resident, generation, projection, page_index)
                            .expect("closed range retains each original committed source");
                        self.anonymous_operations[source].as_mut().unwrap().discarded_pages += 1;
                        let released = lifecycle.finish_consumed_anonymous_page(resident, projection, identity);
                        self.close_consumed_bulk_publication(identity, released, op.request.operation_id);
                    }
                    for source in self
                        .anonymous_operations
                        .iter_mut()
                        .flatten()
                        .filter(|source| {
                            source.request.method == MemoryControlAnonymousMethod::Preserve
                                && source.phase == AnonymousPhase::Committed
                                && source.projection == Some(projection)
                        })
                    {
                        if source.discarded_pages == source.request.page_count {
                            source.phase = AnonymousPhase::Released;
                        }
                    }
                }
                op.phase = AnonymousPhase::Committed;
            }
            (AnonymousPhase::AbortPending(reason), Ok(MemoryOperationState::Aborted)) => {
                if canonical.method == MemoryControlAnonymousMethod::Reserve {
                    lifecycle.abort_anonymous_layout(fault, op.projection.unwrap());
                } else if canonical.method == MemoryControlAnonymousMethod::Preserve {
                    lifecycle.abort_anonymous_preserve(resident, op.projection.unwrap(), canonical);
                }
                op.phase = AnonymousPhase::Aborted(reason);
            }
            (
                AnonymousPhase::PreparePending {
                    uncertain: false, ..
                },
                Err(WorkspaceMemoryExchangeFailure::NotSent(status)),
            ) => {
                if canonical.method == MemoryControlAnonymousMethod::Reserve {
                    lifecycle.abort_anonymous_layout(fault, op.projection.unwrap());
                } else if canonical.method == MemoryControlAnonymousMethod::Preserve {
                    lifecycle.abort_anonymous_preserve(resident, op.projection.unwrap(), canonical);
                }
                op.phase = AnonymousPhase::Aborted(status);
                op.workspace = None; // Prepare was proven not to have reached HS.
            }
            (
                AnonymousPhase::PreparePending { uncertain, .. },
                Err(WorkspaceMemoryExchangeFailure::Rejected(status)),
            ) if crate::boot_resident_gateway::prepare_rejection_proves_absence(
                uncertain, status,
            ) =>
            {
                // HS Prepare checks exact journal identity BEFORE capacity. ResourceExhausted
                // therefore proves absence even after Unknown. Generic Stale does not: the
                // gateway also uses it for a changed workspace binding. Persist the tombstone
                // here so an operation proven absent can never be prepared again locally.
                if canonical.method == MemoryControlAnonymousMethod::Reserve {
                    lifecycle.abort_anonymous_layout(fault, op.projection.unwrap());
                } else if canonical.method == MemoryControlAnonymousMethod::Preserve {
                    lifecycle.abort_anonymous_preserve(resident, op.projection.unwrap(), canonical);
                }
                op.phase = AnonymousPhase::Aborted(rejection_status(status));
                op.workspace = None; // Definitive HS rejection proves this id has no HS record.
            }
            _ => {
                // This includes NotSent on a later attempt, malformed/unexpected successful
                // states, and generic rejections after uncertainty. None authorizes a refund.
                return Err(KernelStatus::WouldBlock);
            }
        }
        self.anonymous_operations[index] = Some(op);
        op.observation()
    }
}

impl AnonymousOperation {
    fn exit_complete(self) -> bool {
        matches!(
            self.phase,
            AnonymousPhase::Aborted(_) | AnonymousPhase::Released
        ) || (self.request.method == MemoryControlAnonymousMethod::Decommit
            && self.phase == AnonymousPhase::Committed)
    }

    fn observation(self) -> Result<MemoryControlAnonymousObservation, KernelStatus> {
        let (state, rejection) = match self.phase {
            AnonymousPhase::Prepared => (MemoryOperationState::Prepared, KernelStatus::Success),
            AnonymousPhase::Committed => (MemoryOperationState::Committed, KernelStatus::Success),
            AnonymousPhase::Released => (MemoryOperationState::Released, KernelStatus::Success),
            AnonymousPhase::Aborted(status) => (MemoryOperationState::Aborted, status),
            _ => return Err(KernelStatus::WouldBlock),
        };
        Ok(MemoryControlAnonymousObservation {
            operation_id: self.request.operation_id,
            lifecycle_epoch: self
                .projection
                .map_or(0, |record| record.start().lifecycle_epoch.raw()),
            state,
            rejection,
            refunded_resident_pages: self.refunded_resident_pages,
        })
    }
}

fn acknowledged_observation(
    operation_id: u64,
    lifecycle_epoch: u64,
) -> MemoryControlAnonymousObservation {
    MemoryControlAnonymousObservation {
        operation_id,
        lifecycle_epoch,
        state: MemoryOperationState::Acknowledged,
        refunded_resident_pages: 0,
        rejection: KernelStatus::Success,
    }
}

fn rejection_status(status: WorkspaceMemoryStatus) -> KernelStatus {
    match status {
        WorkspaceMemoryStatus::ResourceExhausted => KernelStatus::ResourceExhausted,
        WorkspaceMemoryStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        WorkspaceMemoryStatus::Stale => KernelStatus::StalePermit,
        WorkspaceMemoryStatus::Conflict => KernelStatus::AlreadyCompleted,
        WorkspaceMemoryStatus::WrongState => KernelStatus::WrongState,
        _ => KernelStatus::ProviderDead,
    }
}

#[cfg(test)]
#[path = "memory_control_anonymous_tests.rs"]
pub(crate) mod tests;
