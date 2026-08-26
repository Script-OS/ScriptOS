//! Opaque production storage for the single-generation boot-only ownership graph.
//!
//! This is a physical crate-boundary wrapper, not a new authority. The materializer and handoff
//! retain their existing state machines; the kernel binary can invoke only narrow composites and
//! cannot obtain their journals or move-only tokens.

use core::mem::MaybeUninit;

use security::{Deadline, Rights};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, HandleType, InvokeMode, KernelStatus, RawHandle,
    TrapResultWords, BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
};

use crate::{
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationMaterialization,
    },
    boot_materializer::{
        validate_production_resident_budget, BootMaterializerError, BootRootMaterializer,
    },
    boot_memory_handoff::{BootMemoryHandoffAuthority, BootMemoryHandoffPhase},
    boot_private_handoff::BootInventoryBoundReceipt,
    boot_resident_gateway::ProductionBootResidentGateway,
    boot_start::observe_committed_boot_mm_ready,
    capability::{map_grant_use_error, HandleTable, ObjectAccess},
    fault::{ProductionResidentPageAuthority, ResidentCapabilityKey, ResidentPageAuthority},
    lifecycle::{BootGenerationId, ExecutionSubject, PermitIssuer, StartFact},
    memory_control::MemoryControlAuthority,
};

/// Final static storage for the one resident-page mechanism owner of this kernel incarnation.
///
/// `new` does not construct an authority. The first authenticated BootGeneration initializes the
/// arena in place through the same gate that publishes the boot materializer; legacy boot state
/// therefore cannot synthesize a usable resident owner.
pub struct ProductionResidentPageState {
    authority: MaybeUninit<ProductionResidentPageAuthority>,
    generation: Option<BootGenerationId>,
}

impl ProductionResidentPageState {
    pub const fn new() -> Self {
        Self {
            authority: MaybeUninit::uninit(),
            generation: None,
        }
    }

    pub const fn initialized_generation(&self) -> Option<BootGenerationId> {
        self.generation
    }

    fn initialize(&mut self, generation: BootGenerationId, key: ResidentCapabilityKey) {
        assert!(self.generation.is_none());
        ResidentPageAuthority::init_in_place(&mut self.authority, key);
        self.generation = Some(generation);
    }
}

impl Default for ProductionResidentPageState {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ProductionResidentPageState {
    fn drop(&mut self) {
        if self.generation.is_some() {
            // SAFETY: `generation` is published only after in-place authority initialization.
            unsafe { self.authority.assume_init_drop() };
        }
    }
}

/// Single in-place slot for the existing boot materializer and one-shot handoff authority.
///
/// `MaybeUninit` is required because the production materializer is too large to construct on a
/// boot stack and may exist only after a verified generation transaction. `initialized` is only a
/// storage publication marker; operational phases remain owned by the enclosed state machines.
pub struct ProductionBootGenerationState {
    materializer: MaybeUninit<BootRootMaterializer>,
    resident_gateway: MaybeUninit<ProductionBootResidentGateway>,
    initialized: bool,
    handoff: BootMemoryHandoffAuthority,
}

impl ProductionBootGenerationState {
    pub const fn new() -> Self {
        Self {
            materializer: MaybeUninit::uninit(),
            resident_gateway: MaybeUninit::uninit(),
            initialized: false,
            handoff: BootMemoryHandoffAuthority::new(),
        }
    }

    /// Initialize the sole materializer directly in its final runtime storage. Later boot
    /// orchestration must continue through narrow methods on this wrapper; it may not take the
    /// materializer out or create a second copy.
    pub(crate) fn initialize_materializer(
        &mut self,
        resident: &mut ProductionResidentPageState,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        inventory_bound: BootInventoryBoundReceipt,
    ) -> Result<(), KernelStatus> {
        if self.initialized || resident.initialized_generation().is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if self.handoff.phase() != BootMemoryHandoffPhase::Vacant {
            return Err(KernelStatus::StalePermit);
        }
        let generation = transaction.generation();
        let blueprint = transaction.blueprint();
        let source = transaction
            .source_lease()
            .map_err(|_| KernelStatus::StalePermit)?;
        let bound = inventory_bound.facts();
        if bound.boot_generation() != generation.raw()
            || bound.boot_attempt() != source.boot_attempt()
            || bound.physical_slot_generation() != source.physical_slot_generation()
            || bound.source_lease_epoch() != source.source_lease_epoch()
            || bound.bundle_digest() != source.bundle_digest()
            || inventory_bound.bundle_bytes() != source.bundle_bytes()
            || inventory_bound.generation_sequence() != blueprint.generation_sequence
            || inventory_bound.trust_policy_epoch() != blueprint.trust_policy_epoch
            || source.bundle_digest() != blueprint.bundle_digest
            || source.boot_attempt() != blueprint.boot_attempt
            || source.physical_slot_generation() != blueprint.physical_slot_generation
        {
            return Err(KernelStatus::StalePermit);
        }
        let semantic_pages = usize::try_from(blueprint.requirements.resident_pages())
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        validate_production_resident_budget(
            blueprint.root_count as usize,
            blueprint.requirements.memory_objects as usize,
            semantic_pages,
        )
        .map_err(materializer_status)?;
        let resident_key = ResidentCapabilityKey::from_boot_binding(
            generation,
            blueprint.bundle_digest,
            blueprint.kernel_binding_digest,
            source.boot_attempt(),
            source.physical_slot_generation(),
            source.source_lease_epoch(),
            source.bundle_bytes(),
            blueprint.trust_policy_epoch,
            blueprint.generation_sequence,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        // InventoryBound is the ledger linearization point for this already-authenticated
        // private handoff. It is recorded only after every local effect-free admission check and
        // before either resident/gateway/materializer authority storage is published.
        transaction
            .record_inventory_bound(inventory_bound)
            .map_err(|_| KernelStatus::OperationDenied)?;
        BootRootMaterializer::init_from_transaction(&mut self.materializer, transaction)
            .map_err(materializer_status)?;
        // Key derivation and every fallible materializer check complete before either publication
        // marker changes. Resident initialization itself writes only vacant kernel-private slots.
        resident.initialize(generation, resident_key);
        ProductionBootResidentGateway::init_in_place(&mut self.resident_gateway, inventory_bound)
            .expect("validated InventoryBound facts initialize the resident adapter infallibly");
        self.initialized = true;
        Ok(())
    }

    /// The only production-shaped `BootMemoryHandoff::ImportWindowDescribe` composite.
    /// Descriptor bytes and caller-supplied identity are deliberately absent from this ABI.
    pub fn dispatch_import_window_describe<const HANDLES: usize>(
        &self,
        active_generation: BootGenerationId,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        let result = self.dispatch_import_window_describe_inner(
            active_generation,
            current_start,
            table,
            request,
            now,
        );
        match result {
            Ok(words) => TrapResultWords {
                words: [KernelStatus::Success as u64, words[0], words[1], words[2]],
            },
            Err(status) => TrapResultWords {
                words: [status as u64, 0, 0, 0],
            },
        }
    }

    /// Lost-success branch for SYSTEM MM Ready. This never touches the retired materializer and
    /// cannot perform the first Ready transition; the production current-execution router must
    /// call it before selecting the still-unwired first-commit branch.
    pub fn observe_committed_mm_ready<const HANDLES: usize>(
        &self,
        ledger: &BootGenerationLedger,
        memory_control: &MemoryControlAuthority,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationHealth, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        observe_committed_boot_mm_ready(
            ledger,
            &self.handoff,
            memory_control,
            current_start,
            table,
            ready_contract_digest,
        )
    }

    fn dispatch_import_window_describe_inner<const HANDLES: usize>(
        &self,
        active_generation: BootGenerationId,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<[u64; 3], KernelStatus> {
        if request.control.operation() != BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline != AbsoluteDeadline::new(0, 0)
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match (current_start.context.subject, current_start.issuer) {
            (
                ExecutionSubject::BootRoot { generation, .. },
                PermitIssuer::BootServiceSet {
                    generation: issuer_generation,
                },
            ) if generation == active_generation && issuer_generation == active_generation => {}
            (ExecutionSubject::User(_), _) => return Err(KernelStatus::OperationDenied),
            _ => return Err(KernelStatus::StalePermit),
        }

        let capability =
            *table.resolve(request.target, HandleType::BootMemoryHandoff, Rights::NONE)?;
        capability
            .grant
            .permits(
                Rights::NONE,
                now,
                0,
                self.handoff.current_revocation(capability.object)?,
            )
            .map_err(map_grant_use_error)?;
        let materializer = self.materializer()?;
        let description = materializer
            .describe_mm_import_window(&self.handoff, current_start, capability.object)
            .map_err(materializer_status)?;
        if description.gva == 0
            || description.gva & (crate::vm::PAGE_SIZE - 1) != 0
            || description.exact_bytes == 0
            || description.schema_revision == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok([
            description.gva,
            description.exact_bytes,
            u64::from(description.schema_revision),
        ])
    }

    fn materializer(&self) -> Result<&BootRootMaterializer, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: `initialized` is published only after in-place initialization succeeds, and
        // this wrapper never moves or exposes the initialized materializer.
        Ok(unsafe { self.materializer.assume_init_ref() })
    }
}

impl Default for ProductionBootGenerationState {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ProductionBootGenerationState {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: the publication marker is set exactly once after successful initialization.
            // BootRootMaterializer's Drop assertion enforces transfer/teardown before a non-static
            // owner may be destroyed.
            unsafe { self.materializer.assume_init_drop() };
            // SAFETY: the same marker publishes the in-place gateway. It currently owns only
            // correlation storage, but dropping it here preserves that ownership boundary if the
            // transport later gains explicit teardown state.
            unsafe { self.resident_gateway.assume_init_drop() };
        }
    }
}

fn materializer_status(error: BootMaterializerError) -> KernelStatus {
    match error {
        BootMaterializerError::InvalidGeneration
        | BootMaterializerError::InvalidContext
        | BootMaterializerError::InvalidLayout
        | BootMaterializerError::DeadlineOverflow => KernelStatus::InvalidDescriptor,
        BootMaterializerError::WrongTransaction => KernelStatus::StalePermit,
        BootMaterializerError::WrongPhase => KernelStatus::WrongState,
        BootMaterializerError::WrongRoot => KernelStatus::OperationDenied,
        BootMaterializerError::CapacityExceeded | BootMaterializerError::NamespaceExhausted => {
            KernelStatus::ResourceExhausted
        }
        BootMaterializerError::ClockUnavailable => KernelStatus::ProviderDead,
        BootMaterializerError::AuthorityRejected(status) => status,
        BootMaterializerError::LedgerRejected(_) => KernelStatus::OperationDenied,
    }
}
