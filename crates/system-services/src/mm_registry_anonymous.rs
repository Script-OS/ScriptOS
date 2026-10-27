//! Anonymous admission in the original MM layout registry. These records own only child
//! accounting and placement; they never manufacture a workspace promise or a resident page.

use super::*;
use shared::{
    fault_ipc::{FaultAccess, MemoryFaultKind, ReceivedFaultEnvelope},
    kernel_abi::{KernelStatus, MemoryControlAddressSpaceIdentity, MemoryControlProcessIdentity},
    memory_control_anonymous::{
        MemoryControlAnonymousMethod, MemoryControlAnonymousObservation,
        MemoryControlAnonymousRequest,
    },
    memory_security::MemorySecurityClass,
    memory_service::{
        MmAnonymousPageRange, MmAnonymousReservationSpec, MmSystemMemoryProviderStatus,
        MmSystemMemoryReply, MmSystemMemoryRequest,
    },
    workspace_memory_gateway::{MemoryOperationState, WorkspaceMemoryAction},
};

// Metadata capacity, not an additional quota. Terminal records remain replayable until the
// caller's explicit higher request and the corresponding kernel acknowledgement retire them.
pub(super) const MM_ANONYMOUS_OPERATION_CAPACITY: usize = 128;
const ANONYMOUS_GUARD_BYTES: u64 = layout_core::PAGE_SIZE;

/// The object half of an anonymous runtime layout. MM allocates ordinary object/mapping ids
/// from the imported high-water marks; device reservation ids and physical lease epochs are
/// separate domains. Permissions are always owner-private RW/NX.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmAnonymousMemoryObject {
    object: BootMemoryImportIdentity,
    mapping_id: u64,
    security_scope: Option<u64>,
    security_class: MemorySecurityClass,
}

impl MmAnonymousMemoryObject {
    pub const fn object(self) -> BootMemoryImportIdentity {
        self.object
    }
    pub const fn mapping_id(self) -> u64 {
        self.mapping_id
    }
    pub const fn security_scope(self) -> Option<u64> {
        self.security_scope
    }
    pub const fn security_class(self) -> MemorySecurityClass {
        self.security_class
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmAnonymousOperationState {
    Prepared,
    Committed,
    Aborted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MmAnonymousReleaseState {
    Pending(MmSystemMemoryRequest),
    Released(MmSystemMemoryRequest),
    Aborted {
        request: MmSystemMemoryRequest,
        rejection: MmSystemMemoryProviderStatus,
    },
}

/// An observation of MM-owned state, not a receipt authorizing kernel/HS work. Prepared keeps
/// its full charge across lost replies. The target lifecycle is recorded only from a successful
/// current MemoryControl result; Receive supplies process generation, not lifecycle epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmAnonymousOperation {
    operation: MmLayoutOperationId,
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequest,
    reservation: VirtualLayoutReservationId,
    object: MmAnonymousMemoryObject,
    address_space: BootMemoryImportIdentity,
    mapping_epoch: u32,
    gva: u64,
    length: u64,
    import_digest: [u8; 32],
    state: MmAnonymousOperationState,
    lifecycle_epoch: Option<u64>,
    rejection: Option<MmSystemMemoryProviderStatus>,
    refunded_resident_pages: u32,
    // A higher authenticated client request explicitly retires only the old terminal replay
    // promise. Prepared operations and the committed Virtual fact remain live.
    retire_requested: bool,
    release: Option<MmAnonymousReleaseState>,
}

impl MmAnonymousOperation {
    pub const fn operation(self) -> MmLayoutOperationId {
        self.operation
    }
    pub const fn requester(self) -> MmSystemMemoryRequester {
        self.requester
    }
    pub const fn request(self) -> MmSystemMemoryRequest {
        self.request
    }
    pub const fn reservation(self) -> VirtualLayoutReservationId {
        self.reservation
    }
    pub const fn object(self) -> MmAnonymousMemoryObject {
        self.object
    }
    pub const fn address_space(self) -> BootMemoryImportIdentity {
        self.address_space
    }
    pub const fn mapping_epoch(self) -> u32 {
        self.mapping_epoch
    }
    pub const fn gva(self) -> u64 {
        self.gva
    }
    pub const fn length(self) -> u64 {
        self.length
    }
    pub const fn import_digest(self) -> [u8; 32] {
        self.import_digest
    }
    pub const fn state(self) -> MmAnonymousOperationState {
        self.state
    }
    pub const fn lifecycle_epoch(self) -> Option<u64> {
        self.lifecycle_epoch
    }

    pub const fn rejection(self) -> Option<MmSystemMemoryProviderStatus> {
        self.rejection
    }

    pub const fn refunded_resident_pages(self) -> u32 {
        self.refunded_resident_pages
    }

    pub const fn retire_requested(self) -> bool {
        self.retire_requested
    }

    fn same_request(self, other: Self) -> bool {
        Self {
            state: other.state,
            lifecycle_epoch: other.lifecycle_epoch,
            rejection: other.rejection,
            refunded_resident_pages: other.refunded_resident_pages,
            retire_requested: other.retire_requested,
            release: other.release,
            ..self
        } == other
    }

    pub(super) fn release_request(self) -> Option<MmSystemMemoryRequest> {
        self.release.map(|release| match release {
            MmAnonymousReleaseState::Pending(request)
            | MmAnonymousReleaseState::Released(request)
            | MmAnonymousReleaseState::Aborted { request, .. } => request,
        })
    }

    fn release_pending(self) -> bool {
        matches!(self.release, Some(MmAnonymousReleaseState::Pending(_)))
    }

    fn retirement_pending(self) -> bool {
        self.retire_requested
            && !self.release_pending()
            && !(self.state == MmAnonymousOperationState::Committed
                && matches!(self.request, MmSystemMemoryRequest::ReserveAnonymous { .. })
                && self.release.is_none())
    }
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize>
    MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    /// Actual child usage, including prepared charges, initialized from verified boot records.
    /// There is deliberately no MM workspace usage counter or locally issued parent receipt.
    pub fn memory_usage(&self, root_index: usize) -> Option<MemoryPageLimits> {
        self.layout(root_index).map(|layout| layout.memory_usage)
    }

    fn runtime_memory_limits(&self, layout_index: usize) -> Result<MemoryPageLimits, MmRuntimeLayoutError> {
        let layout = self.layout(layout_index).ok_or(MmRuntimeLayoutError::WrongPhase)?;
        match layout.root_index {
            Some(root_index) => self.root(root_index as usize)
                .map(|root| root.memory_limits)
                .ok_or(MmRuntimeLayoutError::WrongPhase),
            None => Ok(layout.memory_limits),
        }
    }

    fn boot_resident_baseline(&self, root_index: usize) -> u64 {
        if let Some(layout) = self.layouts[root_index].as_ref().filter(|layout| layout.root_index.is_none()) {
            return layout.initial_memory_usage.resident_pages;
        }
        self.pages
            .iter()
            .take(
                self.header
                    .expect("active MM retains its imported header")
                    .resident_page_count as usize,
            )
            .flatten()
            .filter(|page| page.root_index as usize == root_index)
            .count() as u64
    }

    fn boot_preserve_baseline(&self, root_index: usize) -> Result<u64, MmRuntimeLayoutError> {
        if let Some(layout) = self.layouts[root_index].as_ref().filter(|layout| layout.root_index.is_none()) {
            return Ok(layout.initial_memory_usage.preserve_pages);
        }
        let header = self.header.ok_or(MmRuntimeLayoutError::StaleRequest)?;
        let mut pages = 0u64;
        for object in self
            .objects
            .iter()
            .take(header.object_count as usize)
            .flatten()
            .filter(|object| object.root_index as usize == root_index && object.kind <= 1)
        {
            let committed = if object.population == 0 {
                object.size
            } else {
                object.committed_size
            };
            pages = pages
                .checked_add(committed / layout_core::PAGE_SIZE)
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        }
        Ok(pages)
    }

    /// Resolve the original committed Virtual for a delivered fault. Current per-page source
    /// ownership remains solely in kernel/HS; MM authenticates the root and layout for child
    /// accounting. The kernel view epoch is independent of MM's layout generation.
    pub fn anonymous_fault_target(
        &self,
        fault: ReceivedFaultEnvelope,
    ) -> Option<MmAnonymousOperation> {
        if self.phase != MmBootRegistryPhase::Active
            || fault.kind != MemoryFaultKind::NotPresent
            || !matches!(fault.access, FaultAccess::Read | FaultAccess::Write)
        {
            return None;
        }
        self.anonymous_operations
            .iter()
            .flatten()
            .copied()
            .find(|operation| {
                if operation.state != MmAnonymousOperationState::Committed
                    || matches!(
                        operation.release,
                        Some(
                            MmAnonymousReleaseState::Pending(_)
                                | MmAnonymousReleaseState::Released(_)
                        )
                    )
                    || !fault_owner_matches(operation.requester, fault.origin)
                    || !fault_owner_matches(operation.requester, fault.charge_owner)
                    || fault.process.slot != operation.requester.process.slot
                    || fault.process.generation != operation.requester.process.generation
                    || fault.address_space.slot != operation.address_space.slot
                    || fault.address_space.generation != operation.address_space.generation
                    || operation.lifecycle_epoch != Some(fault.lifecycle_epoch)
                    || fault.mapping_id != operation.object.mapping_id
                {
                    return false;
                }
                let MmSystemMemoryRequest::ReserveAnonymous { .. } = operation.request else {
                    return false;
                };
                let Some(end) = operation.gva.checked_add(operation.length) else {
                    return false;
                };
                fault.page_gva >= operation.gva
                    && fault.page_gva < end
                    && (fault.page_gva - operation.gva) % layout_core::PAGE_SIZE == 0
            })
    }

    /// A pending discard retains this requester's source/PTE mutation until its original
    /// receipt is recovered. Fault handling progresses that journal before trying an install.
    pub fn anonymous_fault_accounting_pending(&self, operation: MmAnonymousOperation) -> bool {
        self.anonymous_operations.iter().flatten().any(|pending| {
            pending.requester == operation.requester
                && pending.state == MmAnonymousOperationState::Prepared
                && matches!(
                    pending.request,
                    MmSystemMemoryRequest::DecommitAnonymous { .. }
                )
        })
    }

    /// Admit a kernel-authenticated fault install for an already committed anonymous reservation.
    /// Fault Installed is an installation result, not a second MM resident charge. A successful
    /// explicit Preserve charges its complete range at terminal commit; a pending operation may
    /// also leave a partial prefix which an authenticated fault can install before that terminal.
    /// A prepared Decommit holds the shared page mutation lane until its receipt is resolved.
    pub fn anonymous_fault_install_ready(&self, operation: MmAnonymousOperation) -> bool {
        self.find_anonymous_operation(operation)
            .is_ok_and(|(_, current)| {
                current.state == MmAnonymousOperationState::Committed
                    && matches!(current.request, MmSystemMemoryRequest::ReserveAnonymous { .. })
                    // A prepared Decommit may still own this range's source/PTE mutation lane.
                    // Let reply_fault progress that journal before trying an authenticated install.
                    && !self.anonymous_fault_accounting_pending(current)
            })
    }

    /// Validate the exact Reserve identity for one kernel-confirmed Installed outcome. The
    /// complete range is charged only by successful Preserve terminal closure, so this is a no-op
    /// even when a partial prefix was installed while that Commit remained unknown.
    pub fn validate_anonymous_fault_install(
        &self,
        operation: MmAnonymousOperation,
    ) -> Result<(), MmRuntimeLayoutError> {
        let (_, current) = self.find_anonymous_operation(operation)?;
        // Abandoning a client reply does not change the retained Virtual or an Installed fact.
        // All physical/release state must still match the snapshot used for that fault attempt.
        if current
            != (MmAnonymousOperation {
                retire_requested: current.retire_requested,
                ..operation
            })
            || current.state != MmAnonymousOperationState::Committed
            || !matches!(
                current.request,
                MmSystemMemoryRequest::ReserveAnonymous { .. }
            )
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        // The original Preserve owns this page, including an installed prefix while its result
        // is unknown. Its full-range terminal accounts the page; this outcome adds no charge.
        Ok(())
    }

    // Device/bulk and anonymous placements share the child's virtual ceiling. A bulk provider
    // alias retains the owner's charge identity, as does the kernel's provider MappingRecord.
    pub(super) fn preflight_runtime_virtual_charge(
        &self,
        root_index: usize,
        length: u64,
    ) -> Result<MemoryPageLimits, MmRuntimeLayoutError> {
        let mut usage = self.layouts[root_index].as_ref().unwrap().memory_usage;
        usage.virtual_pages = usage
            .virtual_pages
            .checked_add(length / layout_core::PAGE_SIZE + 2)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        if !usage.fits_within(self.runtime_memory_limits(root_index)?) {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        Ok(usage)
    }

    /// Admit an authenticated reserve/commit into the original layout owner. All fallible
    /// preflight precedes publication. This does not make the returned range usable: the service
    /// must complete the current kernel/HS transaction before reporting success to the caller.
    pub fn prepare_anonymous_admission(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequest,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        if !matches!(
            request,
            MmSystemMemoryRequest::ReserveAnonymous { .. }
                | MmSystemMemoryRequest::CommitAnonymous { .. }
                | MmSystemMemoryRequest::DecommitAnonymous { .. }
        ) {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        let (root_index, requester) = self.resolve_requester(caller)?;
        if let Some(previous) = self.anonymous_operations.iter().flatten().find(|previous| {
            previous.requester == requester && previous.request.request_id() == request.request_id()
        }) {
            if previous.retire_requested || previous.release.is_some() {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            return if previous.request == request {
                Ok(*previous)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        self.require_no_conflicting_pinned_dma(root_index, requester, request.request_id())?;
        let layout = self.layouts[root_index].as_ref().unwrap();
        if request.request_id().raw() <= layout.request_high_water {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        self.require_no_pending_anonymous(requester)?;
        // The authenticated higher request is the explicit abandonment marker for older
        // terminal replay records. Prepared remains replayable; the live Virtual fact stays retained.
        self.mark_anonymous_terminal_retirements(requester, request.request_id().raw());
        if self.runtime_layouts.iter().any(|slot| {
            matches!(slot,
            MmRuntimeLayoutSlot::Projecting(record) | MmRuntimeLayoutSlot::ReleasePending(record)
                if record.requester == requester)
        }) {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let journal_slot = self
            .anonymous_operations
            .iter()
            .position(Option::is_none)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        if self.next_layout_operation == 0 {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let operation = MmLayoutOperationId(self.next_layout_operation);
        let record = match request {
            MmSystemMemoryRequest::ReserveAnonymous {
                request: request_id,
                spec,
            } => self.prepare_anonymous_reservation(
                root_index, requester, request_id, spec, operation,
            )?,
            MmSystemMemoryRequest::CommitAnonymous {
                reservation, range, ..
            } => {
                let record = self.anonymous_layout(requester, reservation)?;
                if range
                    .base_page()
                    .checked_add(range.page_count())
                    .is_none_or(|end| end > record.region.size() / layout_core::PAGE_SIZE)
                {
                    return Err(MmRuntimeLayoutError::InvalidRequest);
                }
                let layout = self.layouts[root_index].as_ref().unwrap();
                let mut usage = layout.memory_usage;
                // The immutable imported Preserve/Resident prefixes are counted once. The
                // remainder of the current child Preserve usage is the sole runtime demand;
                // historical Commit ranges are deliberately not a second bitmap or ledger.
                let boot_resident = self.boot_resident_baseline(root_index);
                let boot_preserve = self.boot_preserve_baseline(root_index)?;
                let runtime_preserve = usage
                    .preserve_pages
                    .checked_sub(boot_preserve)
                    .ok_or(MmRuntimeLayoutError::StaleRequest)?;
                let mut resident_demand = boot_resident
                    .checked_add(runtime_preserve)
                    .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
                resident_demand = resident_demand
                    .checked_add(range.page_count())
                    .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
                if resident_demand > self.runtime_memory_limits(root_index)?.resident_pages {
                    return Err(MmRuntimeLayoutError::CapacityExceeded);
                }
                usage.preserve_pages = usage
                    .preserve_pages
                    .checked_add(range.page_count())
                    .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
                if !usage.fits_within(self.runtime_memory_limits(root_index)?) {
                    return Err(MmRuntimeLayoutError::CapacityExceeded);
                }
                self.layouts[root_index].as_mut().unwrap().memory_usage = usage;
                record
            }
            MmSystemMemoryRequest::DecommitAnonymous {
                reservation, range, ..
            } => {
                let record = self.anonymous_layout(requester, reservation)?;
                if range
                    .base_page()
                    .checked_add(range.page_count())
                    .is_none_or(|end| end > record.region.size() / layout_core::PAGE_SIZE)
                {
                    return Err(MmRuntimeLayoutError::InvalidRequest);
                }
                // Decommit owns no MM charge at Prepare. The kernel/HS exact source ownership
                // check decides whether these pages can actually be detached.
                record
            }
            _ => unreachable!(),
        };
        // Reservation placement is the final fallible step. Everything below only publishes
        // preflighted values into existing bounded storage.
        let MmRuntimeLayoutPurpose::Anonymous(object) = record.purpose else {
            unreachable!()
        };
        let fact = MmAnonymousOperation {
            operation,
            requester,
            request,
            reservation: record.id,
            object,
            address_space: record.address_space,
            mapping_epoch: record.layout_generation,
            gva: record.region.start(),
            length: record.region.size(),
            import_digest: self.header.unwrap().transfer_digest,
            state: MmAnonymousOperationState::Prepared,
            lifecycle_epoch: self.layouts[root_index].as_ref().unwrap().lifecycle_epoch,
            rejection: None,
            refunded_resident_pages: 0,
            retire_requested: false,
            release: None,
        };
        let layout = self.layouts[root_index].as_mut().unwrap();
        layout.requester = Some(requester);
        layout.request_high_water = request.request_id().raw();
        layout.retryable_abort = None;
        self.next_layout_operation = self.next_layout_operation.checked_add(1).unwrap_or(0);
        self.anonymous_operations[journal_slot] = Some(fact);
        self.retire_source_factory_terminals(requester, request.request_id(), None);
        Ok(fact)
    }

    fn mark_anonymous_terminal_retirements(
        &mut self,
        requester: MmSystemMemoryRequester,
        request_id: u64,
    ) {
        for operation in self.anonymous_operations.iter_mut().flatten() {
            if operation.requester == requester
                && operation
                    .release_request()
                    .unwrap_or(operation.request)
                    .request_id()
                    .raw()
                    < request_id
                && operation.state != MmAnonymousOperationState::Prepared
                && !operation.release_pending()
            {
                operation.retire_requested = true;
            }
        }
    }

    /// Start or replay an empty whole-reservation Release. The kernel operation id remains the
    /// original Reserve id; this record only adds the caller's newer request id and local release
    /// phase, so no second kernel transaction can be created for the same reservation.
    pub fn handle_anonymous_release(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequest,
        mut exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<MmSystemMemoryReply, runtime_native::trap::KernelCallError> {
        let request_id = request.request_id();
        let MmSystemMemoryRequest::ReleaseAnonymous { reservation, .. } = request else {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::InvalidRequest,
            ));
        };
        let (caller_root, requester) = self
            .resolve_requester(caller)
            .map_err(|_| runtime_native::trap::KernelCallError::NonCanonicalSuccess)?;
        if let Err(error) =
            self.require_no_conflicting_pinned_dma(caller_root, requester, request_id)
        {
            return Ok(MmSystemMemoryReply::Failed(
                crate::mm_runtime_layout_failure_status(error),
            ));
        }
        if request_id.raw()
            > self.layouts[caller_root]
                .as_ref()
                .unwrap()
                .request_high_water
        {
            self.mark_anonymous_terminal_retirements(requester, request_id.raw());
        }
        let Some(mut operation) =
            self.anonymous_operations
                .iter()
                .flatten()
                .copied()
                .find(|operation| {
                    operation.requester == requester
                        && matches!(
                            operation.request,
                            MmSystemMemoryRequest::ReserveAnonymous { .. }
                        )
                        && operation.reservation == reservation
                })
        else {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::StaleRequest,
            ));
        };
        let operation_index = self
            .anonymous_operations
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry == operation))
            .ok_or(runtime_native::trap::KernelCallError::NonCanonicalSuccess)?;
        let replace_aborted_release = if let Some(previous) = operation.release_request() {
            if previous == request {
                if operation.retire_requested {
                    return Ok(MmSystemMemoryReply::Failed(
                        MmSystemMemoryProviderStatus::StaleRequest,
                    ));
                }
                return self.progress_anonymous_operation(operation, &mut exchange);
            }
            if !matches!(
                operation.release,
                Some(MmAnonymousReleaseState::Aborted { .. })
            ) || request_id.raw() <= previous.request_id().raw()
            {
                return Ok(MmSystemMemoryReply::Failed(
                    MmSystemMemoryProviderStatus::StaleRequest,
                ));
            }
            true
        } else {
            false
        };
        let root_index = self
            .anonymous_operation_root(operation)
            .map_err(|_| runtime_native::trap::KernelCallError::NonCanonicalSuccess)?;
        let layout = self.layouts[root_index].as_ref().unwrap();
        if request_id.raw() <= layout.request_high_water {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::StaleRequest,
            ));
        }
        if operation.state != MmAnonymousOperationState::Committed {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::WrongPhase,
            ));
        }
        if self.anonymous_operations.iter().flatten().any(|other| {
            other.requester == requester && other.state == MmAnonymousOperationState::Prepared
        }) {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending,
            ));
        }
        self.mark_anonymous_terminal_retirements(requester, request_id.raw());
        // Keep the caller's kernel transaction stream ordered while an older terminal
        // acknowledgement is still unresolved. The original committed Reserve is deliberately
        // excluded: this Release is the transaction that will retire that live Virtual fact.
        if self.anonymous_operations.iter().flatten().any(|other| {
            other.requester == requester
                && other.operation != operation.operation
                && other.retirement_pending()
        }) {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending,
            ));
        }
        if replace_aborted_release {
            // A higher request explicitly abandons the rejected Release replay record. Keep the
            // wrapper until ordering checks complete, so the old Reserve cannot replay while this
            // newer Release is waiting behind another terminal acknowledgement.
            operation = MmAnonymousOperation {
                release: None,
                retire_requested: true,
                ..operation
            };
        }
        // Keep replacement local until the complete original placement passes preflight.
        let slot = operation.reservation.slot() as usize;
        let record = match self
            .runtime_layouts
            .get(slot)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
        {
            Some(MmRuntimeLayoutSlot::Reserved(record))
                if record.id == operation.reservation && operation.release.is_none() =>
            {
                record
            }
            Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == operation.reservation && operation.release_pending() =>
            {
                record
            }
            _ => {
                return Ok(MmSystemMemoryReply::Failed(
                    MmSystemMemoryProviderStatus::StaleRequest,
                ))
            }
        };
        if !operation_matches_layout(operation, record) {
            return Err(runtime_native::trap::KernelCallError::NonCanonicalSuccess);
        }
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::ReleasePending(record);
        let pending = MmAnonymousOperation {
            release: Some(MmAnonymousReleaseState::Pending(request)),
            retire_requested: false,
            ..operation
        };
        self.layouts[root_index]
            .as_mut()
            .unwrap()
            .request_high_water = request_id.raw();
        self.anonymous_operations[operation_index] = Some(pending);
        self.retire_source_factory_terminals(requester, request_id, None);
        self.progress_anonymous_operation(pending, &mut exchange)
    }

    fn commit_anonymous_release(
        &mut self,
        operation: MmAnonymousOperation,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        let release = operation
            .release_request()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let slot = operation.reservation.slot() as usize;
        let record = match self
            .runtime_layouts
            .get(slot)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
        {
            Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == operation.reservation && operation.release_pending() =>
            {
                record
            }
            _ => return Err(MmRuntimeLayoutError::WrongPhase),
        };
        if !operation_matches_layout(operation, record) {
            return Err(MmRuntimeLayoutError::StaleReservation);
        }
        let root_index = self.anonymous_operation_root(operation)?;
        let virtual_pages = self.layouts[root_index]
            .as_ref()
            .unwrap()
            .memory_usage
            .virtual_pages
            .checked_sub(record.region.size() / layout_core::PAGE_SIZE + 2)
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        let index = self
            .anonymous_operations
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry == operation))
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        self.release_runtime_region(record);
        self.layouts[root_index]
            .as_mut()
            .unwrap()
            .memory_usage
            .virtual_pages = virtual_pages;
        self.runtime_layouts[slot] = if record.id.generation() == u32::MAX {
            MmRuntimeLayoutSlot::Retired
        } else {
            MmRuntimeLayoutSlot::Vacant {
                next_generation: record.id.generation() + 1,
            }
        };
        let committed = MmAnonymousOperation {
            release: Some(MmAnonymousReleaseState::Released(release)),
            ..operation
        };
        self.anonymous_operations[index] = Some(committed);
        Ok(committed)
    }

    fn abort_anonymous_release(
        &mut self,
        operation: MmAnonymousOperation,
        rejection: MmSystemMemoryProviderStatus,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        let release = operation
            .release_request()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let slot = operation.reservation.slot() as usize;
        let record = match self
            .runtime_layouts
            .get(slot)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
        {
            Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == operation.reservation && operation.release_pending() =>
            {
                record
            }
            _ => return Err(MmRuntimeLayoutError::WrongPhase),
        };
        let index = self
            .anonymous_operations
            .iter()
            .position(|entry| entry.is_some_and(|entry| entry == operation))
            .ok_or(MmRuntimeLayoutError::StaleRequest)?;
        if !operation_matches_layout(operation, record) {
            return Err(MmRuntimeLayoutError::StaleReservation);
        }
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(record);
        let aborted = MmAnonymousOperation {
            release: Some(MmAnonymousReleaseState::Aborted {
                request: release,
                rejection,
            }),
            ..operation
        };
        self.anonymous_operations[index] = Some(aborted);
        Ok(aborted)
    }

    fn prepare_anonymous_reservation(
        &mut self,
        root_index: usize,
        requester: MmSystemMemoryRequester,
        request: MmSystemMemoryRequestId,
        spec: MmAnonymousReservationSpec,
        operation: MmLayoutOperationId,
    ) -> Result<MmRuntimeLayoutReservation, MmRuntimeLayoutError> {
        let header = self.header.unwrap();
        let layout = self.layouts[root_index].as_ref().ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let imported_root = layout.root_index.and_then(|index| self.roots.get(index as usize).copied().flatten());
        let address_space = layout.address_space;
        let layout_generation = layout.layout_generation;
        let memory_limits = self.runtime_memory_limits(root_index)?;
        let next_slot = self
            .next_memory_object_slot
            .checked_add(1)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        // lifecycle::MappingId reserves the upper u64 domain for device/bulk layout ids.
        if self.next_mapping_id == 0 || self.next_mapping_id >= (1u64 << 32) {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let (slot, next_generation) = self.source_factory_available_slot(requester, request)?;
        let security_class = if let Some(root) = imported_root {
            self.objects.iter().take(header.object_count as usize).flatten()
                .find(|object| object.root_index == root.root_index && object.kind <= 1
                    && object.security_class == MemorySecurityClass::SystemSecret)
                .map_or(MemorySecurityClass::Ordinary, |_| MemorySecurityClass::SystemSecret)
        } else {
            #[cfg(feature = "package-verification")]
            { layout.ordinary_memory_profile.ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?.anonymous_security_class }
            #[cfg(not(feature = "package-verification"))]
            { return Err(MmRuntimeLayoutError::UnauthorizedCaller); }
        };
        let object = MmAnonymousMemoryObject {
            object: BootMemoryImportIdentity {
                slot: self.next_memory_object_slot,
                generation: header.object_generation_high_water,
            },
            mapping_id: self.next_mapping_id,
            security_scope: imported_root.map(|root| root.security_scope),
            security_class,
        };
        let layout = self.layouts[root_index].as_mut().unwrap();
        let mut usage = layout.memory_usage;
        usage.virtual_pages = usage
            .virtual_pages
            .checked_add(u64::from(spec.page_count()) + 2)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        if !usage.fits_within(memory_limits) {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        let (mut rng, entropy_binding_digest) =
            anonymous_layout_rng(header, requester, request, spec, object, address_space, layout_generation);
        let region = layout
            .regions
            .place(
                RegionKind::PrivateData,
                spec.length(),
                1u64 << spec.alignment_log2(),
                ANONYMOUS_GUARD_BYTES,
                ANONYMOUS_GUARD_BYTES,
                layout.window_start,
                layout.window_end,
                &mut rng,
            )
            .map_err(runtime_layout_error)?;
        let record = MmRuntimeLayoutReservation {
            id: VirtualLayoutReservationId::new(slot as u32, next_generation).unwrap(),
            operation,
            requester,
            request,
            previous_request_high_water: layout.request_high_water,
            boot_generation: header.generation,
            request_address_space: layout.address_space,
            address_space: layout.address_space,
            layout_generation: layout.layout_generation,
            region,
            purpose: MmRuntimeLayoutPurpose::Anonymous(object),
            entropy_quality: 0,
            entropy_binding_digest,
        };
        layout.memory_usage = usage;
        self.next_memory_object_slot = next_slot;
        self.next_mapping_id += 1;
        self.retire_source_factory_terminals(requester, request, None);
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Projecting(record);
        Ok(record)
    }

    /// MM-local half of an already verified terminal kernel/HS commit. This is not an input
    /// accepted from a SystemMemory caller. The service must authenticate the exact current
    /// MemoryControl result and its target lifecycle before calling this method. No HS capacity
    /// claim, PTE publication or lifecycle observation is performed by this local transition.
    pub fn commit_anonymous_admission_after_kernel_commit(
        &mut self,
        operation: MmAnonymousOperation,
        lifecycle_epoch: u64,
        refunded_resident_pages: u32,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        let (index, current) = self.find_anonymous_operation(operation)?;
        if lifecycle_epoch == 0 || current.state == MmAnonymousOperationState::Aborted {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let root_index = self.anonymous_operation_root(current)?;
        let layout = self.layouts[root_index].as_ref().unwrap();
        if layout
            .lifecycle_epoch
            .is_some_and(|epoch| epoch != lifecycle_epoch)
            || current
                .lifecycle_epoch
                .is_some_and(|epoch| epoch != lifecycle_epoch)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        if current.state == MmAnonymousOperationState::Committed {
            return if current.refunded_resident_pages == refunded_resident_pages {
                Ok(current)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        // Placement must be revalidated before the first accounting effect.
        let slot = current.reservation.slot() as usize;
        let record = self.anonymous_pending_layout(current)?;
        match current.request {
            MmSystemMemoryRequest::CommitAnonymous { range, .. } => {
                if refunded_resident_pages != 0 {
                    return Err(MmRuntimeLayoutError::InvalidRequest);
                }
                let mut usage = layout.memory_usage;
                usage.resident_pages = usage
                    .resident_pages
                    .checked_add(range.page_count())
                    .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
                if !usage.fits_within(self.runtime_memory_limits(root_index)?) {
                    return Err(MmRuntimeLayoutError::CapacityExceeded);
                }
                self.layouts[root_index].as_mut().unwrap().memory_usage = usage;
            }
            MmSystemMemoryRequest::DecommitAnonymous { range, .. } => {
                if u64::from(refunded_resident_pages) > range.page_count() {
                    return Err(MmRuntimeLayoutError::InvalidRequest);
                }
                let boot_preserve = self.boot_preserve_baseline(root_index)?;
                let mut usage = layout.memory_usage;
                usage.preserve_pages = usage
                    .preserve_pages
                    .checked_sub(range.page_count())
                    .ok_or(MmRuntimeLayoutError::StaleRequest)?;
                if usage.preserve_pages < boot_preserve {
                    return Err(MmRuntimeLayoutError::StaleRequest);
                }
                usage.resident_pages = usage
                    .resident_pages
                    .checked_sub(u64::from(refunded_resident_pages))
                    .ok_or(MmRuntimeLayoutError::StaleRequest)?;
                if usage.resident_pages < self.boot_resident_baseline(root_index) {
                    return Err(MmRuntimeLayoutError::StaleRequest);
                }
                self.layouts[root_index].as_mut().unwrap().memory_usage = usage;
            }
            MmSystemMemoryRequest::ReserveAnonymous { .. } => {
                if refunded_resident_pages != 0 {
                    return Err(MmRuntimeLayoutError::InvalidRequest);
                }
            }
            _ => unreachable!(),
        }

        let committed = MmAnonymousOperation {
            state: MmAnonymousOperationState::Committed,
            lifecycle_epoch: Some(lifecycle_epoch),
            refunded_resident_pages,
            ..current
        };
        self.layouts[root_index].as_mut().unwrap().lifecycle_epoch = Some(lifecycle_epoch);
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(record);
        self.anonymous_operations[index] = Some(committed);
        Ok(committed)
    }

    /// Refund only the original prepared child charge after exact terminal kernel/HS abort.
    /// Timeout, transport failure and unknown outcome must keep the record untouched. Tombstones
    /// and both identity high-water marks survive; a caller retries an aborted request as aborted.
    pub fn abort_anonymous_admission_after_kernel_abort(
        &mut self,
        operation: MmAnonymousOperation,
        rejection: MmSystemMemoryProviderStatus,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        if matches!(
            rejection,
            MmSystemMemoryProviderStatus::Success | MmSystemMemoryProviderStatus::Pending
        ) {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        let (index, current) = self.find_anonymous_operation(operation)?;
        if current.state == MmAnonymousOperationState::Committed {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        if current.state == MmAnonymousOperationState::Aborted {
            return if current.rejection == Some(rejection) {
                Ok(current)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        let root_index = self.anonymous_operation_root(current)?;
        let slot = current.reservation.slot() as usize;
        let record = self.anonymous_pending_layout(current)?;
        match current.request {
            MmSystemMemoryRequest::ReserveAnonymous { spec, .. } => {
                self.release_runtime_region(record);
                self.layouts[root_index]
                    .as_mut()
                    .unwrap()
                    .memory_usage
                    .virtual_pages -= u64::from(spec.page_count()) + 2;
                self.runtime_layouts[slot] = match record.id.generation().checked_add(1) {
                    Some(next_generation) => MmRuntimeLayoutSlot::Vacant { next_generation },
                    None => MmRuntimeLayoutSlot::Retired,
                };
            }
            MmSystemMemoryRequest::CommitAnonymous { range, .. } => {
                self.layouts[root_index]
                    .as_mut()
                    .unwrap()
                    .memory_usage
                    .preserve_pages -= range.page_count();
            }
            MmSystemMemoryRequest::DecommitAnonymous { .. } => {}
            _ => unreachable!(),
        }
        let aborted = MmAnonymousOperation {
            state: MmAnonymousOperationState::Aborted,
            rejection: Some(rejection),
            ..current
        };
        self.anonymous_operations[index] = Some(aborted);
        Ok(aborted)
    }

    pub(super) fn require_no_pending_anonymous(
        &self,
        requester: MmSystemMemoryRequester,
    ) -> Result<(), MmRuntimeLayoutError> {
        if self.anonymous_operations.iter().flatten().any(|operation| {
            operation.requester == requester
                && operation.state == MmAnonymousOperationState::Prepared
        }) || self.runtime_layouts.iter().any(|slot| {
            matches!(slot,
            MmRuntimeLayoutSlot::Source(record) if (record.source_identity().is_none()
                && !record.settled()) || record.awaits_terminal_ack())
        }) {
            Err(MmRuntimeLayoutError::WrongPhase)
        } else {
            Ok(())
        }
    }

    fn anonymous_layout(
        &self,
        requester: MmSystemMemoryRequester,
        reservation: VirtualLayoutReservationId,
    ) -> Result<MmRuntimeLayoutReservation, MmRuntimeLayoutError> {
        match self.runtime_layouts.get(reservation.slot() as usize) {
            Some(MmRuntimeLayoutSlot::Reserved(record))
                if record.id == reservation
                    && record.requester == requester
                    && matches!(record.purpose, MmRuntimeLayoutPurpose::Anonymous(_)) =>
            {
                Ok(*record)
            }
            _ => Err(MmRuntimeLayoutError::StaleReservation),
        }
    }

    fn find_anonymous_operation(
        &self,
        operation: MmAnonymousOperation,
    ) -> Result<(usize, MmAnonymousOperation), MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        self.anonymous_operations
            .iter()
            .enumerate()
            .find_map(|(index, current)| {
                current
                    .filter(|current| current.same_request(operation))
                    .map(|current| (index, current))
            })
            .ok_or(MmRuntimeLayoutError::StaleRequest)
    }

    #[cfg(feature = "package-verification")]
    pub(super) fn committed_anonymous_bulk_source(
        &self,
        requester: MmSystemMemoryRequester,
    ) -> Result<MmAnonymousBulkSource, MmRuntimeLayoutError> {
        let mut found = None;
        for operation in self.anonymous_operations.iter().flatten().copied() {
            let MmSystemMemoryRequest::CommitAnonymous { range, .. } = operation.request else {
                continue;
            };
            if operation.state != MmAnonymousOperationState::Committed
                || operation.rejection.is_some()
                || operation.release.is_some()
                || operation.retire_requested
                || operation.requester != requester
                || operation.object.security_class != MemorySecurityClass::SystemSecret
                || operation.length != layout_core::PAGE_SIZE
                || range.base_page() != 0
                || range.page_count() != 1
            {
                continue;
            }
            if !self.anonymous_operations.iter().flatten().any(|reserve| {
                reserve.requester == requester
                    && reserve.reservation == operation.reservation
                    && reserve.object == operation.object
                    && reserve.address_space == operation.address_space
                    && reserve.mapping_epoch == operation.mapping_epoch
                    && reserve.gva == operation.gva
                    && reserve.length == operation.length
                    && reserve.lifecycle_epoch == operation.lifecycle_epoch
                    && reserve.state == MmAnonymousOperationState::Committed
                    && reserve.rejection.is_none()
                    && reserve.release.is_none()
                    && matches!(reserve.request, MmSystemMemoryRequest::ReserveAnonymous { .. })
            }) {
                continue;
            }
            let source = MmAnonymousBulkSource {
                requester: operation.requester,
                reservation: operation.reservation,
                operation: operation.operation,
                object: operation.object,
                address_space: operation.address_space,
                mapping_epoch: operation.mapping_epoch,
                gva: operation.gva,
                length: operation.length,
            };
            if found.replace(source).is_some() {
                return Err(MmRuntimeLayoutError::WrongPhase);
            }
        }
        found.ok_or(MmRuntimeLayoutError::InvalidRequest)
    }

    fn anonymous_pending_layout(
        &self,
        current: MmAnonymousOperation,
    ) -> Result<MmRuntimeLayoutReservation, MmRuntimeLayoutError> {
        let record = match self.runtime_layouts[current.reservation.slot() as usize] {
            MmRuntimeLayoutSlot::Projecting(record)
                if matches!(
                    current.request,
                    MmSystemMemoryRequest::ReserveAnonymous { .. }
                ) =>
            {
                record
            }
            MmRuntimeLayoutSlot::Reserved(record)
                if matches!(
                    current.request,
                    MmSystemMemoryRequest::CommitAnonymous { .. }
                        | MmSystemMemoryRequest::DecommitAnonymous { .. }
                ) =>
            {
                record
            }
            _ => return Err(MmRuntimeLayoutError::WrongPhase),
        };
        if !operation_matches_layout(current, record) {
            return Err(MmRuntimeLayoutError::StaleReservation);
        }
        Ok(record)
    }

    fn anonymous_operation_root(
        &self,
        operation: MmAnonymousOperation,
    ) -> Result<usize, MmRuntimeLayoutError> {
        self.layouts
            .iter()
            .position(|layout| {
                layout.as_ref().is_some_and(|layout| {
                    layout.requester == Some(operation.requester)
                        && layout.address_space == operation.address_space
                        && layout.layout_generation == operation.mapping_epoch
                })
            })
            .ok_or(MmRuntimeLayoutError::StaleRequest)
    }
}

fn operation_matches_layout(
    operation: MmAnonymousOperation,
    record: MmRuntimeLayoutReservation,
) -> bool {
    record.id == operation.reservation
        && record.requester == operation.requester
        && record.address_space == operation.address_space
        && record.request_address_space == operation.address_space
        && record.layout_generation == operation.mapping_epoch
        && record.region.start() == operation.gva
        && record.region.size() == operation.length
        && record.purpose == MmRuntimeLayoutPurpose::Anonymous(operation.object)
}

fn fault_owner_matches(
    requester: MmSystemMemoryRequester,
    owner: shared::fault_ipc::FaultOwner,
) -> bool {
    let subject_matches = if requester.assembly_revision == 0 {
        owner.subject_kind == shared::kernel_abi::ReceivedSubjectKind::BootRoot
            && owner.subject_id == requester.root_role
            && owner.subject_generation == requester.boot_generation
    } else {
        owner.subject_kind == shared::kernel_abi::ReceivedSubjectKind::System
            && owner.subject_id == requester.package_instance
            && owner.subject_generation == requester.assembly_revision
    };
    subject_matches && owner.workspace == requester.workspace && owner.package_instance == requester.package_instance
}

fn anonymous_layout_rng(
    header: BootMemoryImportStreamHeader,
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequestId,
    spec: MmAnonymousReservationSpec,
    object: MmAnonymousMemoryObject,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
) -> (layout_core::LayoutRng, [u8; 32]) {
    // Placement quality remains DegradedNoEntropy. This digest separates exact authorization
    // domains for reproducibility; it makes no claim of secret or unpredictable ASLR entropy.
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS/MMAnonymousLayoutDegraded/v1\0");
    hasher.update(&header.transfer_digest);
    hasher.update(&header.generation.to_le_bytes());
    hasher.update(&requester.process.slot.to_le_bytes());
    hasher.update(&requester.process.generation.to_le_bytes());
    hasher.update(&requester.workspace.to_le_bytes());
    hasher.update(&requester.workspace_generation.to_le_bytes());
    hasher.update(&requester.root_role.to_le_bytes());
    hasher.update(&requester.package_instance.to_le_bytes());
    hasher.update(&request.raw().to_le_bytes());
    hasher.update(&spec.to_word().to_le_bytes());
    hasher.update(&object.object.slot.to_le_bytes());
    hasher.update(&object.object.generation.to_le_bytes());
    hasher.update(&object.mapping_id.to_le_bytes());
    match object.security_scope {
        Some(scope) => { hasher.update(&[1]); hasher.update(&scope.to_le_bytes()); }
        None => { hasher.update(&[0]); }
    }
    hasher.update(&[object.security_class.raw()]);
    hasher.update(&address_space.slot.to_le_bytes());
    hasher.update(&address_space.generation.to_le_bytes());
    hasher.update(&layout_generation.to_le_bytes());
    let digest = *hasher.finalize().as_bytes();
    let seed = u64::from_le_bytes(digest[..8].try_into().unwrap());
    (LayoutGenerator::deterministic(seed).rng(), digest)
}

#[cfg(test)]
#[path = "mm_registry_anonymous_tests.rs"]
mod tests;

impl MmAnonymousOperation {
    fn kernel_request(
        self,
        action: WorkspaceMemoryAction,
    ) -> Result<MemoryControlAnonymousRequest, runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        let (method, base_page, page_count) = match self.request {
            MmSystemMemoryRequest::ReserveAnonymous { .. } => (
                MemoryControlAnonymousMethod::Reserve,
                0,
                self.length / layout_core::PAGE_SIZE,
            ),
            MmSystemMemoryRequest::CommitAnonymous { range, .. } => (
                MemoryControlAnonymousMethod::Preserve,
                range.base_page(),
                range.page_count(),
            ),
            MmSystemMemoryRequest::DecommitAnonymous { range, .. } => (
                MemoryControlAnonymousMethod::Decommit,
                range.base_page(),
                range.page_count(),
            ),
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        };
        let process = self.requester.process();
        let request = MemoryControlAnonymousRequest {
            operation_id: self.operation.raw(),
            process: MemoryControlProcessIdentity::new(process.slot, process.generation)
                .ok_or(KernelCallError::NonCanonicalSuccess)?,
            address_space: MemoryControlAddressSpaceIdentity::new(
                self.address_space.slot,
                self.address_space.generation,
            )
            .ok_or(KernelCallError::NonCanonicalSuccess)?,
            reservation: self.reservation,
            object: self.object.object,
            mapping_id: self
                .object
                .mapping_id
                .try_into()
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?,
            mapping_epoch: self.mapping_epoch,
            action,
            method,
            gva: self.gva,
            length: self.length,
            base_page,
            page_count,
            import_digest: self.import_digest,
        };
        request
            .validate()
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        Ok(request)
    }

    fn terminal_reply(self) -> Result<MmSystemMemoryReply, runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        if let Some(release) = self.release {
            return match release {
                MmAnonymousReleaseState::Released(request) => {
                    let MmSystemMemoryRequest::ReleaseAnonymous { reservation, .. } = request
                    else {
                        return Err(KernelCallError::NonCanonicalSuccess);
                    };
                    Ok(MmSystemMemoryReply::Released { reservation })
                }
                MmAnonymousReleaseState::Aborted { rejection, .. } => {
                    Ok(MmSystemMemoryReply::Failed(rejection))
                }
                MmAnonymousReleaseState::Pending(_) => Err(KernelCallError::NonCanonicalSuccess),
            };
        }
        match self.state {
            MmAnonymousOperationState::Committed if self.rejection.is_none() => {
                match self.request {
                    MmSystemMemoryRequest::ReserveAnonymous { .. } => {
                        Ok(MmSystemMemoryReply::Reserved {
                            reservation: self.reservation,
                            gva: self.gva,
                        })
                    }
                    MmSystemMemoryRequest::CommitAnonymous { .. } => {
                        Ok(MmSystemMemoryReply::Committed {
                            reservation: self.reservation,
                        })
                    }
                    MmSystemMemoryRequest::DecommitAnonymous { .. } => {
                        Ok(MmSystemMemoryReply::Decommitted {
                            reservation: self.reservation,
                        })
                    }
                    _ => Err(KernelCallError::NonCanonicalSuccess),
                }
            }
            MmAnonymousOperationState::Aborted => self
                .rejection
                .filter(|status| {
                    !matches!(
                        status,
                        MmSystemMemoryProviderStatus::Success
                            | MmSystemMemoryProviderStatus::Pending
                    )
                })
                .map(MmSystemMemoryReply::Failed)
                .ok_or(KernelCallError::NonCanonicalSuccess),
            _ => Err(KernelCallError::NonCanonicalSuccess),
        }
    }
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize>
    MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    /// Called only after the provider has authorized the exact Receive envelope and operation
    /// subset. The callback uses the current MM capability and immutable descriptor Buffer; raw
    /// success words are decoded here once, before any local charge can become terminal.
    pub fn handle_anonymous_admission(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequest,
        exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<MmSystemMemoryReply, runtime_native::trap::KernelCallError> {
        let operation = match self.prepare_anonymous_admission(caller, request) {
            Ok(operation) => operation,
            Err(error) => {
                return Ok(MmSystemMemoryReply::Failed(
                    crate::mm_runtime_layout_failure_status(error),
                ))
            }
        };
        self.progress_anonymous_operation(operation, exchange)
    }

    /// One bounded recovery step from the existing journal, including when the original caller
    /// never retries. No queue, worker, receipt or second operation id is created. The service
    /// supplies a fresh finite attempt deadline under its own exact MemoryControl grant.
    pub fn progress_pending_anonymous(
        &mut self,
        exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<(), runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        if self.phase != MmBootRegistryPhase::Active {
            return Err(KernelCallError::Kernel(KernelStatus::WrongState));
        }
        let retirement = self
            .anonymous_operations
            .iter()
            .flatten()
            .filter(|op| op.retirement_pending())
            .min_by_key(|op| op.operation.raw())
            .copied();
        if let Some(operation) = retirement {
            self.progress_anonymous_retirement(operation, exchange)?;
            return Ok(());
        }
        let operation = self
            .anonymous_operations
            .iter()
            .flatten()
            .filter(|op| op.state == MmAnonymousOperationState::Prepared || op.release_pending())
            .min_by_key(|op| op.operation.raw())
            .copied();
        if let Some(operation) = operation {
            self.progress_anonymous_operation(operation, exchange)?;
        }
        Ok(())
    }

    fn progress_anonymous_retirement(
        &mut self,
        operation: MmAnonymousOperation,
        mut exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<(), runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        let (index, current) = self
            .find_anonymous_operation(operation)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        if !current.retire_requested {
            return Ok(());
        }
        // A committed Virtual is the live fault/layout fact. A release terminal can retire only
        // after the original kernel operation has acknowledged the exact Release.
        if current.release_pending()
            || (current.state == MmAnonymousOperationState::Committed
                && matches!(
                    current.request,
                    MmSystemMemoryRequest::ReserveAnonymous { .. }
                )
                && current.release.is_none())
        {
            return Ok(());
        }
        if matches!(
            current.release,
            Some(MmAnonymousReleaseState::Aborted { .. })
        ) {
            // The rejected Release never created a kernel journal entry. Remove only its local
            // replay record, retaining the original committed Reserve and all its quota.
            self.anonymous_operations[index] = Some(MmAnonymousOperation {
                release: None,
                // Its original Reserve reply was already abandoned; the live Virtual fact
                // remains retained by the retirement predicate and cannot regain replay rights.
                retire_requested: true,
                ..current
            });
            return Ok(());
        }
        let raw = match exchange(current.kernel_request(WorkspaceMemoryAction::Acknowledge)?) {
            Ok(raw) => raw,
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch
                | KernelStatus::Cancelled
                | KernelStatus::AuditUnavailable
                | KernelStatus::ReentrantCall
                | KernelStatus::HandleTableFull
                | KernelStatus::ResourceExhausted,
            )) => return Ok(()),
            Err(error) => return Err(error),
        };
        let observation = MemoryControlAnonymousObservation::from_result_words(raw.words)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        if observation.operation_id != current.operation.raw() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        if observation.state != MemoryOperationState::Acknowledged {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        if observation.lifecycle_epoch != 0
            && current
                .lifecycle_epoch
                .is_some_and(|epoch| epoch != observation.lifecycle_epoch)
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        if observation.refunded_resident_pages != 0
            || observation.rejection != KernelStatus::Success
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        #[cfg(feature = "package-verification")]
        if let MmSystemMemoryRequest::DecommitAnonymous { range, .. } = current.request {
            if range.base_page() == 0 && range.page_count() == 1 {
                self.settle_anonymous_bulk_after_ack(current)
                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            }
        }
        self.anonymous_operations[index] = None;
        Ok(())
    }

    fn progress_anonymous_operation(
        &mut self,
        mut operation: MmAnonymousOperation,
        mut exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<MmSystemMemoryReply, runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        let (_, current) = self
            .find_anonymous_operation(operation)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        operation = current;
        if operation.release_pending() {
            return self.progress_anonymous_release(operation, exchange);
        }
        if operation.release.is_some() {
            return operation.terminal_reply();
        }
        if operation.state != MmAnonymousOperationState::Prepared {
            return operation.terminal_reply();
        }
        if self.anonymous_operations.iter().flatten().any(|previous| {
            previous.retirement_pending() && previous.operation.raw() < operation.operation.raw()
        }) {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending,
            ));
        }
        // A lower operation may still be absent from the kernel (e.g. snapshot creation
        // failed). Later callers must not advance the kernel/HS high-water past it. Retain
        // their own admitted records and let the original wait loop drain them in order.
        if self.anonymous_operations.iter().flatten().any(|previous| {
            previous.state == MmAnonymousOperationState::Prepared
                && previous.operation.raw() < operation.operation.raw()
        }) {
            return Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending,
            ));
        }
        // Prepare also recovers an unknown Commit in the original kernel journal. MM need not
        // mirror its transport phase; all request fields other than action remain immutable.
        for action in [
            WorkspaceMemoryAction::Prepare,
            WorkspaceMemoryAction::Commit,
        ] {
            let raw = match exchange(operation.kernel_request(action)?) {
                Ok(raw) => raw,
                Err(KernelCallError::Kernel(
                    KernelStatus::WouldBlock
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch
                    | KernelStatus::Cancelled
                    | KernelStatus::AuditUnavailable
                    | KernelStatus::ReentrantCall
                    | KernelStatus::HandleTableFull
                    | KernelStatus::ResourceExhausted,
                )) => {
                    return Ok(MmSystemMemoryReply::Failed(
                        MmSystemMemoryProviderStatus::Pending,
                    ))
                }
                Err(error) => return Err(error),
            };
            let observation = MemoryControlAnonymousObservation::from_result_words(raw.words)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            if observation.operation_id != operation.operation.raw()
                || (observation.lifecycle_epoch != 0
                    && operation
                        .lifecycle_epoch
                        .is_some_and(|epoch| epoch != observation.lifecycle_epoch))
            {
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            match observation.state {
                MemoryOperationState::Prepared => {
                    if action != WorkspaceMemoryAction::Prepare {
                        return Err(KernelCallError::NonCanonicalSuccess);
                    }
                    operation = self
                        .record_anonymous_kernel_prepared(operation, observation.lifecycle_epoch)
                        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                }
                MemoryOperationState::Committed => {
                    if !matches!(
                        operation.request,
                        MmSystemMemoryRequest::DecommitAnonymous { .. }
                    ) && observation.refunded_resident_pages != 0
                    {
                        return Err(KernelCallError::NonCanonicalSuccess);
                    }
                    return self
                        .commit_anonymous_admission_after_kernel_commit(
                            operation,
                            observation.lifecycle_epoch,
                            observation.refunded_resident_pages,
                        )
                        .map_err(|_| KernelCallError::NonCanonicalSuccess)?
                        .terminal_reply();
                }
                MemoryOperationState::Aborted => {
                    // Only this correlated terminal observation can refund a prepared child
                    // charge. A bare CapacityExceeded/timeout from any call cannot do so.
                    let rejection = anonymous_rejection_status(observation.rejection);
                    return self
                        .abort_anonymous_admission_after_kernel_abort(operation, rejection)
                        .map_err(|_| KernelCallError::NonCanonicalSuccess)?
                        .terminal_reply();
                }
                MemoryOperationState::Released | MemoryOperationState::Sealed => {
                    return Err(KernelCallError::NonCanonicalSuccess)
                }
                MemoryOperationState::Acknowledged => {
                    return Err(KernelCallError::NonCanonicalSuccess)
                }
            }
        }
        unreachable!("the Commit attempt either returns a terminal observation or a failure")
    }

    fn progress_anonymous_release(
        &mut self,
        operation: MmAnonymousOperation,
        mut exchange: impl FnMut(
            MemoryControlAnonymousRequest,
        ) -> Result<
            runtime_native::trap::KernelCallSuccess,
            runtime_native::trap::KernelCallError,
        >,
    ) -> Result<MmSystemMemoryReply, runtime_native::trap::KernelCallError> {
        use runtime_native::trap::KernelCallError;
        let raw = match exchange(operation.kernel_request(WorkspaceMemoryAction::Release)?) {
            Ok(raw) => raw,
            Err(KernelCallError::Kernel(
                KernelStatus::WouldBlock
                | KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch
                | KernelStatus::Cancelled
                | KernelStatus::AuditUnavailable
                | KernelStatus::ReentrantCall
                | KernelStatus::HandleTableFull
                | KernelStatus::ResourceExhausted,
            )) => {
                return Ok(MmSystemMemoryReply::Failed(
                    MmSystemMemoryProviderStatus::Pending,
                ))
            }
            Err(error) => return Err(error),
        };
        let observation = MemoryControlAnonymousObservation::from_result_words(raw.words)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        if observation.operation_id != operation.operation.raw()
            || operation
                .lifecycle_epoch
                .is_some_and(|epoch| epoch != observation.lifecycle_epoch)
            || observation.refunded_resident_pages != 0
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        match observation.state {
            MemoryOperationState::Released if observation.rejection == KernelStatus::Success => {
                self.commit_anonymous_release(operation)
                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?
                    .terminal_reply()
            }
            MemoryOperationState::Aborted if observation.rejection != KernelStatus::Success => {
                let aborted = self
                    .abort_anonymous_release(
                        operation,
                        anonymous_rejection_status(observation.rejection),
                    )
                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                aborted.terminal_reply()
            }
            _ => Err(KernelCallError::NonCanonicalSuccess),
        }
    }

    /// Finish the MM-side fallible commit preflight before the kernel/HS commit attempt. The
    /// sole MM service thread retains these facts across a lost reply and cannot change the
    /// registry during the callback. Exact terminal replay still revalidates the original tuple.
    fn record_anonymous_kernel_prepared(
        &mut self,
        operation: MmAnonymousOperation,
        lifecycle_epoch: u64,
    ) -> Result<MmAnonymousOperation, MmRuntimeLayoutError> {
        let (index, current) = self.find_anonymous_operation(operation)?;
        if current.state != MmAnonymousOperationState::Prepared || lifecycle_epoch == 0 {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let root_index = self.anonymous_operation_root(current)?;
        let layout = self.layouts[root_index].as_ref().unwrap();
        if layout
            .lifecycle_epoch
            .is_some_and(|epoch| epoch != lifecycle_epoch)
            || current
                .lifecycle_epoch
                .is_some_and(|epoch| epoch != lifecycle_epoch)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        self.anonymous_pending_layout(current)?;
        let prepared = MmAnonymousOperation {
            lifecycle_epoch: Some(lifecycle_epoch),
            ..current
        };
        self.layouts[root_index].as_mut().unwrap().lifecycle_epoch = Some(lifecycle_epoch);
        self.anonymous_operations[index] = Some(prepared);
        Ok(prepared)
    }
}

fn anonymous_rejection_status(status: KernelStatus) -> MmSystemMemoryProviderStatus {
    match status {
        KernelStatus::ResourceExhausted | KernelStatus::HandleTableFull => {
            MmSystemMemoryProviderStatus::CapacityExceeded
        }
        KernelStatus::OperationDenied => MmSystemMemoryProviderStatus::NotAuthorized,
        KernelStatus::StaleHandle | KernelStatus::StalePermit => {
            MmSystemMemoryProviderStatus::StaleRequest
        }
        KernelStatus::InvalidDescriptor => MmSystemMemoryProviderStatus::InvalidRequest,
        _ => MmSystemMemoryProviderStatus::Unavailable,
    }
}
