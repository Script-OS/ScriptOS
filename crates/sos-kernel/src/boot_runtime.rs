//! Opaque production storage for the single-generation boot-only ownership graph.
//!
//! This is a physical crate-boundary wrapper, not a new authority. The materializer and handoff
//! retain their existing state machines; the kernel binary can invoke only narrow composites and
//! cannot obtain their journals or move-only tokens.

use core::mem::MaybeUninit;

#[cfg(test)]
extern crate std;

use security::{Deadline, Rights};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, HandleType, InvokeMode, KernelStatus, RawHandle,
    TrapResultWords, VirtualLayoutReservationId,
    BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE,
};

use shared::boot_bundle::{
    BootBundleAuthenticityReceipt, BootBundleSourceLeaseReceipt, MAX_BOOT_ROOTS,
};
use shared::boot_memory_import::expected_stream_words;
use shared::boot_private_handoff::{
    BootPrivateHandoffDigestVerifiedView, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
};

use crate::{
    boot_generation::{
        prepare_boot_generation_materialization, verify_authenticated_boot_bundle,
        verify_boot_root_plans, BootGenerationVerificationError, BootRootPolicy,
    },
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationLedgerError,
        BootGenerationMaterialization, BootGenerationWaitCommit,
        BootResidentMaterializationReceipt,
    },
    boot_layout::{
        prepare_boot_root_layout, BootLayoutDomain, BootLayoutEntropyDecision,
        BootLayoutEntropyError, BootLayoutEntropySource, BootLayoutPolicy, BootRootLayoutError,
    },
    boot_machine_facets::BootMachineFacetAuthority,
    boot_materializer::{
        validate_production_resident_budget, BootMaterializerError, BootMaterializerStartError,
        BootMemoryImportGateway, BootMonotonicError, BootMonotonicSource, BootResidentGateway,
        BootRootMaterializer, PreparedBootMemoryImport,
    },
    boot_memory_handoff::{BootMemoryHandoffAuthority, BootMemoryHandoffPhase},
    boot_private_handoff::{
        bind_inventory_generation, freeze_inventory_generation, BootInventoryBoundReceipt,
        BootPrivateBindExchange,
    },
    boot_resident_gateway::ProductionBootResidentGateway,
    boot_start::{
        observe_committed_boot_mm_ready, start_post_mm_root, BootRootStartError,
        BootRootStartFailure,
    },
    capability::{map_grant_use_error, HandleTable, ObjectAccess, ObjectRef},
    device::{DeviceAttachmentId, DeviceAuthority, DmaDeviceQuiesceReceipt},
    device_gateway::{
        DeviceGatewaySession, DeviceGatewayTransport, DeviceGenerationOwner,
        DeviceGenerationOwnerSlot, DmaControlPageAccess, ProductionDeviceGatewayTransport,
        ProductionDmaControlPage,
    },
    endpoint::{EndpointAuthority, PublicationPermitArena},
    fault::{ProductionResidentPageAuthority, ResidentCapabilityKey, ResidentPageAuthority},
    lifecycle::{
        AddressSpaceId, BootGenerationId, ExecutionSubject, PermitIssuer, ProcessHandleTableAccess,
        ProcessPublicationAccess, StartCommitAuthority, StartFact,
    },
    memory_control::MemoryControlAuthority,
    objects::ObjectAuthority,
    wait::{WaitCore, WakeBatch},
};

/// Production bootstrap layout policy when no SYSTEM entropy provider exists yet.
///
/// This is an explicit machine state, not a fallback after an approved source failed. The layout
/// core still domain-separates every generation/root/AddressSpace placement; it records entropy
/// quality zero until a later boot revision can present an approved source before SYSTEM roots
/// are materialized.
#[derive(Clone, Copy, Debug, Default)]
struct ProductionDegradedBootEntropy;

impl BootLayoutEntropySource for ProductionDegradedBootEntropy {
    fn decide(
        &mut self,
        _domain: BootLayoutDomain,
    ) -> Result<BootLayoutEntropyDecision, BootLayoutEntropyError> {
        Ok(BootLayoutEntropyDecision::DegradedNoEntropy)
    }
}

/// Exact BootMonotonic view for one live materialization transaction.
///
/// `ClockEpoch` is derived from the transaction's InventoryBound receipt; callers cannot supply
/// it. On RISC-V, ticks come directly from the machine counter view granted to the formal VS. A
/// host build deliberately reports `Unavailable` rather than manufacturing production time.
struct ProductionBootMonotonicSource {
    clock_epoch: u32,
}

impl ProductionBootMonotonicSource {
    fn from_materialization(
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<Self, KernelStatus> {
        let clock_epoch = transaction
            .boot_clock_epoch()
            .map_err(|_| KernelStatus::WrongState)?;
        if clock_epoch == 0 {
            return Err(KernelStatus::StalePermit);
        }
        Ok(Self { clock_epoch })
    }
}

impl BootMonotonicSource for ProductionBootMonotonicSource {
    fn snapshot(&mut self) -> Result<Deadline, BootMonotonicError> {
        #[cfg(target_arch = "riscv64")]
        {
            let ticks: usize;
            // SAFETY: InventoryBound proves the current formal workspace/generation and HiveBase
            // grants hcounteren.TM to this VS. `rdtime` reads no caller-selected memory or device.
            unsafe {
                core::arch::asm!(
                    "rdtime {ticks}",
                    ticks = out(reg) ticks,
                    options(nomem, nostack, preserves_flags)
                );
            }
            Ok(Deadline::new(ticks as u64, self.clock_epoch))
        }
        #[cfg(not(target_arch = "riscv64"))]
        {
            let _ = self.clock_epoch;
            Err(BootMonotonicError::Unavailable)
        }
    }
}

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

    /// Initialize the wrapper directly in final storage without constructing the resident arena
    /// sized `MaybeUninit` field in the caller's stack frame.
    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let ptr = out.as_mut_ptr();
        // SAFETY: both fields are written exactly once and the resident authority intentionally
        // remains uninitialized until the first authenticated BootGeneration.
        unsafe {
            core::ptr::addr_of_mut!((*ptr).authority).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*ptr).generation).write(None);
        }
    }

    #[cfg(test)]
    pub(crate) fn heap_new() -> std::boxed::Box<Self> {
        let mut boxed = std::boxed::Box::<Self>::new_uninit();
        Self::init_in_place(&mut boxed);
        // SAFETY: `init_in_place` initialized both wrapper fields.
        unsafe { boxed.assume_init() }
    }

    pub const fn initialized_generation(&self) -> Option<BootGenerationId> {
        self.generation
    }

    fn initialize(&mut self, generation: BootGenerationId, key: ResidentCapabilityKey) {
        assert!(self.generation.is_none());
        ResidentPageAuthority::init_in_place(&mut self.authority, key);
        self.generation = Some(generation);
    }

    pub(crate) fn authority_mut(
        &mut self,
    ) -> Result<&mut ProductionResidentPageAuthority, KernelStatus> {
        if self.generation.is_none() {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: `generation` is published only after in-place authority initialization.
        Ok(unsafe { self.authority.assume_init_mut() })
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
    machine_facets: BootMachineFacetAuthority,
}

impl ProductionBootGenerationState {
    pub const fn new() -> Self {
        Self {
            materializer: MaybeUninit::uninit(),
            resident_gateway: MaybeUninit::uninit(),
            initialized: false,
            handoff: BootMemoryHandoffAuthority::new(),
            machine_facets: BootMachineFacetAuthority::new(),
        }
    }

    /// Initialize the boot wrapper directly in final storage. The materializer and resident
    /// gateway remain intentionally uninitialized until InventoryBound; no full-wrapper temporary
    /// may be created on the boot stack.
    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let ptr = out.as_mut_ptr();
        // SAFETY: every wrapper field is written exactly once. The two large authority fields stay
        // uninitialized and are published later by `initialize_materializer`.
        unsafe {
            core::ptr::addr_of_mut!((*ptr).materializer).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*ptr).resident_gateway).write(MaybeUninit::uninit());
            core::ptr::addr_of_mut!((*ptr).initialized).write(false);
            core::ptr::addr_of_mut!((*ptr).handoff).write(BootMemoryHandoffAuthority::new());
            core::ptr::addr_of_mut!((*ptr).machine_facets).write(BootMachineFacetAuthority::new());
        }
    }

    #[cfg(test)]
    pub(crate) fn heap_new() -> std::boxed::Box<Self> {
        let mut boxed = std::boxed::Box::<Self>::new_uninit();
        Self::init_in_place(&mut boxed);
        // SAFETY: `init_in_place` initialized every wrapper field while preserving the intended
        // uninitialized inner authority storage.
        unsafe { boxed.assume_init() }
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
            blueprint
                .bulk_buffer_window_count_total()
                .ok_or(KernelStatus::ResourceExhausted)?,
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

    /// Storage publication marker for the materializer/gateway pair. It is not authority.
    pub(crate) const fn is_published(&self) -> bool {
        self.initialized
    }

    /// The only production-shaped BootGeneration begin/bind/materializer-init composite.
    ///
    /// Authenticity receipt and source lease are derived from the digest-verified SourcePresented
    /// snapshot; callers cannot supply an independent lease. BindGeneration is the sole HiveBase
    /// side effect. The live materialization transaction is returned so later resident copy still
    /// borrows the exact source bytes. Capacity reservation, Frozen inventory and PM StartCommit
    /// remain later slices.
    pub(crate) fn begin_production_generation<'source, 'ledger, P, E>(
        &mut self,
        ledger: &'ledger mut BootGenerationLedger,
        resident: &mut ProductionResidentPageState,
        source_bytes: &'source [u8],
        presented: BootPrivateHandoffDigestVerifiedView<'_>,
        policy: &P,
        exchange: &mut E,
    ) -> Result<BootGenerationMaterialization<'source, 'ledger>, KernelStatus>
    where
        P: BootRootPolicy,
        E: BootPrivateBindExchange,
    {
        let presented_bytes: [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] =
            presented
                .bytes()
                .try_into()
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let page = presented.page();
        let authenticity =
            authenticity_from_presented(page).ok_or(KernelStatus::InvalidDescriptor)?;
        let source_lease =
            source_lease_from_presented(page).ok_or(KernelStatus::InvalidDescriptor)?;
        if source_bytes.len() as u64 != page.bundle_bytes() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let authenticated = verify_authenticated_boot_bundle(source_bytes, authenticity)
            .map_err(verification_status)?;
        let semantic =
            verify_boot_root_plans(authenticated, policy).map_err(verification_status)?;
        let source = prepare_boot_generation_materialization(semantic, source_lease)
            .map_err(verification_status)?;
        let mut transaction = match ledger.begin(source) {
            Ok(transaction) => transaction,
            Err((error, _)) => return Err(ledger_begin_status(error)),
        };
        let presented_view =
            shared::boot_private_handoff::BootPrivateHandoffPage::parse_digest_verified(
                &presented_bytes,
            )
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let bound = bind_inventory_generation(presented_view, transaction.generation(), exchange)?;
        self.initialize_materializer(resident, &mut transaction, bound)?;
        Ok(transaction)
    }

    /// Drive the published materializer from InventoryBound through resident-set commit using
    /// only the generation-owned resident exchange, exact InventoryBound clock epoch and explicit
    /// pre-Entropy-service degraded layout mode.
    ///
    /// Frozen inventory is a later HiveBase terminal on the same ledger and is not performed here.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_residents<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const PUBLICATION_PERMITS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        memory_control: &mut MemoryControlAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        layout_policy: BootLayoutPolicy,
    ) -> Result<BootResidentMaterializationReceipt, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let mut entropy = ProductionDegradedBootEntropy;
        let mut clock = ProductionBootMonotonicSource::from_materialization(transaction)?;
        let pages = resident.authority_mut()?;
        // SAFETY: `initialized` publishes the materializer and resident gateway together only
        // after both have been initialized in their final fields.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        reserve_and_materialize_roots(
            materializer,
            transaction,
            lifecycle,
            pages,
            layout_policy,
            &mut entropy,
            &mut clock,
            gateway,
        )?;
        materializer
            .prepare_initial_handle_producers(
                transaction,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                devices,
            )
            .map_err(materializer_status)?;
        materializer
            .stage_prepared_initial_handles(
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                devices,
            )
            .map_err(materializer_status)?;
        materializer
            .commit_resident_receipts(transaction)
            .map_err(materializer_status)
    }

    /// Host-only mechanism seam for fault injection. Production callers must use
    /// [`Self::commit_production_residents`] and cannot replace the resident exchange, entropy
    /// decision or BootMonotonic source.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_residents_with_sources<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        G: BootResidentGateway,
        E: BootLayoutEntropySource,
        C: BootMonotonicSource,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const PUBLICATION_PERMITS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        memory_control: &mut MemoryControlAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        layout_policy: BootLayoutPolicy,
        entropy: &mut E,
        clock: &mut C,
        gateway: &mut G,
    ) -> Result<BootResidentMaterializationReceipt, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let pages = resident.authority_mut()?;
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        reserve_and_materialize_roots(
            materializer,
            transaction,
            lifecycle,
            pages,
            layout_policy,
            entropy,
            clock,
            gateway,
        )?;
        materializer
            .prepare_initial_handle_producers(
                transaction,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                devices,
            )
            .map_err(materializer_status)?;
        materializer
            .stage_prepared_initial_handles(
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                devices,
            )
            .map_err(materializer_status)?;
        materializer
            .commit_resident_receipts(transaction)
            .map_err(materializer_status)
    }

    /// RootsMaterialized 后 production-shaped PM-first StartCommit.
    ///
    /// Endpoints and root-bound machine facets become live with PM. MemoryControl and the
    /// BootMemoryHandoff stay Prepared until `publish_production_boot_root_ready` then
    /// `start_production_mm`. The caller supplies a trusted BootMonotonic snapshot; this method
    /// does not read a timer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_production_pm<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const PUBLICATION_PERMITS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        memory_control: &mut MemoryControlAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        now: Deadline,
    ) -> Result<StartFact, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        materializer
            .start_pm(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                devices,
                now,
            )
            .map_err(materializer_status)
    }

    /// PM Ready 之后 production-shaped SYSTEM MM StartCommit.
    ///
    /// Ledger DAG admission is retryable (`DependencyNotReady`) until ordinary PM Ready. After
    /// admission, later authority rejection is terminal. Success Arms the BootMemoryHandoff and
    /// leaves MemoryControl Prepared until `commit_production_mm_ready`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_production_mm<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const PUBLICATION_PERMITS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        memory_control: &mut MemoryControlAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        now: Deadline,
    ) -> Result<
        BootGenerationWaitCommit<StartFact, WAIT_THREADS>,
        BootMaterializerStartError<WAIT_THREADS>,
    > {
        if !self.initialized {
            return Err(BootMaterializerError::WrongPhase.into());
        }
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        materializer.start_mm(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
            devices,
            now,
        )
    }

    /// Armed MM 上 production-shaped first Ready / MemoryControl 激活联合提交.
    ///
    /// The live MM table selects the unique BootMemoryHandoff object; identity still comes from
    /// the lifecycle StartFact. The kernel-private import adapter commits ownership facts and does
    /// not write MM's private registry. HiveBase scrub stays on the caller-supplied resident
    /// gateway so host tests can inject a fixture without claiming production backing. Lost-success
    /// observation remains `observe_committed_mm_ready`; this method is the first-commit path.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_mm_ready<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        R: BootResidentGateway,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        resident: &mut ProductionResidentPageState,
        memory_control: &mut MemoryControlAuthority,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident_gateway: &mut R,
        process: ObjectRef,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        if ready_contract_digest == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let prepared = lifecycle.preflight_boot_root_ready(process)?;
        let presented_handoff =
            unique_typed_object(lifecycle.handles(process)?, HandleType::BootMemoryHandoff)?;
        let pages = resident.authority_mut()?;
        let mut import_gateway = ProductionBootMemoryImportGateway;
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        materializer
            .commit_boot_memory_handoff_and_mm_ready(
                ledger,
                &mut self.handoff,
                memory_control,
                &mut import_gateway,
                prepared,
                lifecycle,
                resident_gateway,
                pages,
                waits,
                presented_handoff,
                ready_contract_digest,
            )
            .map_err(materializer_status)
    }

    /// MM Ready 之后 production-shaped post-MM StartCommit.
    ///
    /// Admission is the PM-owned StartPermit and ledger DAG; the retired materializer is not an
    /// identity authority. A boot Device is activated Live with the Process. On first success the
    /// ledger-issued operation namespace and the already-used gateway session move into
    /// `device_owner`; a later post-MM Device StartCommit reuses that owner. This is not driver
    /// Ready and does not open Device trap, MMIO, DMA, or interrupt delivery.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_production_post_mm_root<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const PUBLICATION_PERMITS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        T: DeviceGatewayTransport,
        P: DmaControlPageAccess,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut StartCommitAuthority<
            PROCESSES,
            THREADS,
            PERMITS,
            HANDLES,
            ADDRESS_SPACES,
            AUTHORITIES,
            PUB,
            VM_POOL,
        >,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        device_owner: &mut DeviceGenerationOwnerSlot<T, P>,
        coordinator: ObjectRef,
        permit: ObjectRef,
        now: Deadline,
    ) -> Result<BootGenerationWaitCommit<StartFact, WAIT_THREADS>, BootRootStartFailure<WAIT_THREADS>>
    {
        if !self.initialized {
            return Err(BootRootStartError::AuthorityRejected(KernelStatus::WrongState).into());
        }
        let first_start = device_owner.is_armed();
        let (operations, gateway) = device_owner
            .operation_session()
            .map_err(BootRootStartError::AuthorityRejected)?;
        let (started, device_started) = start_post_mm_root(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            &mut self.machine_facets,
            devices,
            operations,
            gateway,
            coordinator,
            permit,
            now,
        )?;
        if first_start && device_started {
            device_owner
                .commit_started()
                .expect("successful first Device StartCommit consumes the armed owner");
        }
        Ok(started)
    }

    pub(crate) fn initial_handle_object(
        &self,
        root_index: usize,
        handle_index: usize,
    ) -> Option<crate::capability::ObjectRef> {
        if !self.initialized {
            return None;
        }
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        unsafe { self.materializer.assume_init_ref() }
            .initial_handle_object(root_index, handle_index)
    }

    pub(crate) fn handoff_phase(&self) -> BootMemoryHandoffPhase {
        self.handoff.phase()
    }

    pub(crate) fn machine_facets(&self) -> &BootMachineFacetAuthority {
        &self.machine_facets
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

/// Production-shaped Bound → Frozen client for the exact SourceReleasePending receipt.
pub(crate) fn freeze_production_inventory(
    ledger: &mut BootGenerationLedger,
    exchange: &mut impl BootPrivateBindExchange,
) -> Result<(), KernelStatus> {
    let bound = ledger
        .inventory_bound_receipt()
        .ok_or(KernelStatus::WrongState)?;
    let resident = ledger
        .pending_source_release()
        .ok_or(KernelStatus::WrongState)?;
    let frozen = freeze_inventory_generation(
        bound,
        resident.materialized_operation_digest(),
        resident.root_set_digest(),
        exchange,
    )?;
    ledger
        .acknowledge_inventory_frozen(frozen)
        .map_err(ledger_begin_status)
}

/// Production-shaped ordinary BootRoot Ready joint gate. SYSTEM MM is excluded by the ledger: its Ready bit
/// belongs to the later memory-handoff ownership transfer.
pub(crate) fn publish_production_boot_root_ready<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    ledger: &mut BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    process: ObjectRef,
    ready_contract_digest: [u8; 32],
) -> Result<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>, KernelStatus> {
    let prepared = lifecycle.preflight_boot_root_ready(process)?;
    ledger
        .record_root_ready_from_lifecycle_with_wait(prepared, ready_contract_digest, waits)
        .map_err(ledger_begin_status)
}

/// The single production BootRoot Ready composite used by the kernel binary.
///
/// The caller supplies the sealed current StartFact and its exact HandleTable projection after
/// active-runtime validation. This library-side composite owns the ledger classification so MM's
/// lost-success observation and ordinary Ready publication cannot become two competing routes.
#[doc(hidden)]
pub fn dispatch_production_boot_root_ready<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    boot: &ProductionBootGenerationState,
    ledger: &mut BootGenerationLedger,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &MemoryControlAuthority,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    fact: StartFact,
    table: &HandleTable<HANDLES>,
    process: ObjectRef,
    ready_contract_digest: [u8; 32],
) -> Result<WakeBatch<WAIT_THREADS>, KernelStatus> {
    // Re-read the lifecycle-owned Live fact while holding the same immutable authority borrow
    // used by the ordinary gate.  The caller's fact is an observation, not an authority input.
    if lifecycle.start_fact(process)? != fact {
        return Err(KernelStatus::StalePermit);
    }

    if ledger.active_runtime_root_is_mm(process)? {
        boot.observe_committed_mm_ready(ledger, memory_control, fact, table, ready_contract_digest)
            .map_err(|status| match status {
                // First MM Ready still requires the resident/HiveBase/MM-adapter closure. Keep that
                // path fail-closed until its composite is connected; only a committed observation is
                // allowed through this branch.
                KernelStatus::WrongState => KernelStatus::UnsupportedOperation,
                status => status,
            })?;
        return Ok(WakeBatch::new());
    }

    let commit = publish_production_boot_root_ready(
        ledger,
        lifecycle,
        waits,
        process,
        ready_contract_digest,
    )?;
    let (_, wakes) = commit.into_parts();
    Ok(wakes)
}

/// Production-shaped MM-side kernel half of SystemMemory Reserve after MemoryControl is Active.
///
/// The driver reaches this mutation only through MM's DeviceLayout Endpoint; this function does
/// not accept a driver-held MemoryControl handle and does not map MMIO or Ready the driver.
pub(crate) fn project_production_mm_device_layout<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    memory_control: &MemoryControlAuthority,
    mm_process: ObjectRef,
    target_address_space: AddressSpaceId,
    reservation: VirtualLayoutReservationId,
    gva: u64,
    length: u64,
    writable: bool,
) -> Result<(), KernelStatus> {
    let mm_fact = lifecycle.start_fact(mm_process)?;
    let control = unique_typed_object(lifecycle.handles(mm_process)?, HandleType::MemoryControl)?;
    let active = memory_control.active_fact(control, mm_fact)?;
    ledger.validate_active_memory_control(active)?;
    if target_address_space == mm_fact.address_space {
        return Err(KernelStatus::OperationDenied);
    }
    lifecycle.project_device_layout_reservation(
        target_address_space,
        reservation,
        gva,
        length,
        writable,
    )
}

/// Arm the one production Device owner from the exact Frozen BootGeneration.
///
/// Slot/page preflight happens before the ledger's one-shot operation namespace is issued. Once
/// issuance succeeds, installing all three move-only values into the vacant slot is infallible
/// under the runtime's unique mutation gate. This does not start a root, open a trap route or mark
/// the driver Ready.
pub(crate) fn arm_production_device_generation(
    ledger: &mut BootGenerationLedger,
    slot: &mut DeviceGenerationOwnerSlot<
        ProductionDeviceGatewayTransport,
        ProductionDmaControlPage,
    >,
) -> Result<(), KernelStatus> {
    if !slot.is_vacant() {
        return Err(KernelStatus::AlreadyCompleted);
    }
    let generation = ledger.generation().ok_or(KernelStatus::WrongState)?;
    let dma_control = ProductionDmaControlPage::for_generation(generation);
    debug_assert_eq!(dma_control.generation(), generation);
    let operations = ledger
        .issue_device_gateway_operations()
        .map_err(ledger_begin_status)?;
    slot.arm(
        generation,
        operations,
        DeviceGatewaySession::new(ProductionDeviceGatewayTransport),
        dma_control,
    )
    .expect("vacant Device owner slot remains vacant under the unique runtime gate");
    Ok(())
}

/// Production-shaped Device v1 MapMmio/UnmapMmio after a layout reservation is projected.
///
/// The caller supplies the unique generation owner that already holds the StartCommit gateway
/// session. This does not open Device trap, DMA, interrupt delivery, or driver Ready.
#[allow(clippy::too_many_arguments)]
pub(crate) fn map_production_device_mmio<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const CALLER_HANDLES: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    driver: ObjectRef,
    table: &HandleTable<CALLER_HANDLES>,
    request: CapInvokeRequest,
    now: Deadline,
) -> TrapResultWords {
    owner.dispatch_mmio(lifecycle, driver, table, objects, request, now)
}

/// Production-shaped Device v1 BindDma after SYSTEM MM has published a live pin and an
/// MM-backed Buffer. This does not open Device trap, interrupt delivery, or driver Ready.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bind_production_device_dma<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const CALLER_HANDLES: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    driver: ObjectRef,
    table: &HandleTable<CALLER_HANDLES>,
    request: CapInvokeRequest,
    now: Deadline,
) -> TrapResultWords {
    owner.dispatch_mmio(lifecycle, driver, table, objects, request, now)
}

/// Production-shaped HS claim poll into the Device WaitSource already armed at Live publication.
/// This is not a Native trap, PLIC backend, or driver Ready.
pub(crate) fn publish_production_device_interrupt<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &mut crate::device::DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
) -> Result<Option<crate::device::DeviceInterruptDelivery<WAIT_THREADS>>, KernelStatus> {
    crate::device_gateway::publish_device_interrupt(owner, devices, waits)
}

/// Production-shaped Device v1 AcknowledgeInterrupt after a claim has been published into
/// the unique WaitSource. This does not open Device trap, PLIC, or driver Ready.
#[allow(clippy::too_many_arguments)]
pub(crate) fn acknowledge_production_device_interrupt<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const PROCESSES: usize,
    const THREADS: usize,
    const START_PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const CALLER_HANDLES: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    lifecycle: &StartCommitAuthority<
        PROCESSES,
        THREADS,
        START_PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    driver: ObjectRef,
    table: &HandleTable<CALLER_HANDLES>,
    request: CapInvokeRequest,
) -> TrapResultWords {
    owner.dispatch_acknowledge_interrupt(lifecycle, driver, table, objects, waits, request)
}

/// Production-shaped lifecycle-owned DMA unmap after Native BindDma. This is not VU UnbindDma, Device trap, or
/// driver Ready. BeginRevoke occupies the Stop journal, so this must run while the owner is Idle.
pub(crate) fn unmap_production_device_dma<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const BUFFERS: usize,
    const BUFFER_BYTES: usize,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    objects: &mut ObjectAuthority<BUFFERS, BUFFER_BYTES, DEVICES, DEVICE_ATTACHMENTS>,
    attachment: DeviceAttachmentId,
    quiesce: DmaDeviceQuiesceReceipt,
) -> Result<(), KernelStatus> {
    let (pins, devices) = objects.dma_bind_parts_mut();
    owner.unmap_dma(pins, devices, attachment, quiesce)
}

/// Production-shaped Device lifecycle stop/reset prefix: Terminal WaitSource, then private BeginRevoke.
/// Live MMIO/DMA attachments still belong to their unmap composites and must be empty before
/// BeginRevoke occupies the Stop journal. This does not Ready the driver or open Device trap/PLIC.
pub(crate) fn begin_production_device_lifecycle_revoke<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &mut crate::device::DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    device: ObjectRef,
    driver: ObjectRef,
    exit: crate::lifecycle::ExitOperationId,
) -> Result<
    (
        crate::device::DeviceRevokeRequest,
        crate::wait::WakeBatch<WAIT_THREADS>,
    ),
    KernelStatus,
> {
    owner.begin_device_lifecycle_revoke(devices, waits, device, driver, exit)
}

/// Production-shaped Device function 24 stop/release. Queue/device quiesce and route detach happen in
/// HiveBase; the kernel then destroys the WaitSource and publishes Device Revoked.
pub(crate) fn finish_production_device_lifecycle_revoke<
    T: DeviceGatewayTransport,
    P: DmaControlPageAccess,
    const DEVICES: usize,
    const DEVICE_ATTACHMENTS: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
>(
    owner: &mut DeviceGenerationOwner<T, P>,
    devices: &mut crate::device::DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    device: ObjectRef,
    driver: ObjectRef,
    exit: crate::lifecycle::ExitOperationId,
) -> Result<(), KernelStatus> {
    owner.finish_device_lifecycle_revoke(devices, waits, device, driver, exit)
}

/// Kernel-private SYSTEM MM import adapter. `commit_import` consumes the move-only ownership
/// plan; it does not copy a registry into MM's address space.
struct ProductionBootMemoryImportGateway;

impl BootMemoryImportGateway for ProductionBootMemoryImportGateway {
    fn prepare_import(
        &mut self,
        request: crate::boot_materializer::BootMemoryImportCommitRequest,
    ) -> Result<PreparedBootMemoryImport, KernelStatus> {
        let fact = request.fact();
        if fact.generation().raw() == 0
            || fact.transfer_digest() == [0; 32]
            || fact.import_operation_digest() == [0; 32]
            || fact.ready_contract_digest() == [0; 32]
            || request.root_count() == 0
            || request.object_count() == 0
            || request.resident_page_count() == 0
            || request.bulk_buffer_window_count() > request.object_count()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(PreparedBootMemoryImport::from_trusted_gateway(request))
    }

    fn commit_import(&mut self, prepared: PreparedBootMemoryImport) {
        core::mem::drop(prepared);
    }
}

fn unique_typed_object<const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    kind: HandleType,
) -> Result<ObjectRef, KernelStatus> {
    let mut attachments = [None; HANDLES];
    let count = table.snapshot_attachments(&mut attachments);
    debug_assert!(count <= attachments.len());
    let mut found = None;
    for object in attachments[..count].iter().flatten().copied() {
        if object.kind != kind {
            continue;
        }
        match found {
            Some(existing) if existing != object => return Err(KernelStatus::OperationDenied),
            Some(_) => {}
            None => found = Some(object),
        }
    }
    found.ok_or(KernelStatus::OperationDenied)
}

#[allow(clippy::too_many_arguments)]
fn reserve_and_materialize_roots<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    G: BootResidentGateway,
    E: BootLayoutEntropySource,
    C: BootMonotonicSource,
    const RESIDENTS: usize,
    const ATTACHMENTS: usize,
>(
    materializer: &mut BootRootMaterializer,
    transaction: &BootGenerationMaterialization<'_, '_>,
    lifecycle: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >,
    resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    layout_policy: BootLayoutPolicy,
    entropy: &mut E,
    clock: &mut C,
    gateway: &mut G,
) -> Result<(), KernelStatus> {
    let blueprint = transaction.blueprint();
    let root_count = blueprint.root_count as usize;
    if root_count == 0 || root_count > MAX_BOOT_ROOTS {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut spaces = [None; MAX_BOOT_ROOTS];
    let mut layouts = [None; MAX_BOOT_ROOTS];
    for root_index in 0..root_count {
        let space = lifecycle
            .address_space_begin()
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let root = transaction
            .root(root_index)
            .map_err(|_| KernelStatus::StalePermit)?;
        let import_window_bytes = mapped_import_window_bytes(&blueprint, root_index)?;
        let layout = prepare_boot_root_layout(
            transaction.generation(),
            blueprint.bundle_digest,
            address_space,
            1,
            layout_policy,
            import_window_bytes,
            root,
            entropy,
        )
        .map_err(layout_status)?;
        materializer
            .reserve_root_lifecycle_capacity(transaction, root_index, space, lifecycle)
            .map_err(materializer_status)?;
        spaces[root_index] = Some(space);
        layouts[root_index] = Some(layout);
    }
    for root_index in 0..root_count {
        let space = spaces[root_index].ok_or(KernelStatus::WrongState)?;
        let layout = layouts[root_index].ok_or(KernelStatus::WrongState)?;
        materializer
            .reserve_root_capacity(transaction, root_index, &layout, space, lifecycle, resident)
            .map_err(materializer_status)?;
    }
    for root_index in 0..root_count {
        let layout = layouts[root_index].ok_or(KernelStatus::WrongState)?;
        let prepared = materializer
            .prepare_root(transaction, root_index, &layout)
            .map_err(materializer_status)?;
        materializer
            .commit_root(prepared)
            .map_err(materializer_status)?;
    }
    materializer
        .complete_object_registry()
        .map_err(materializer_status)?;
    materializer
        .prepare_mapping_records(lifecycle)
        .map_err(materializer_status)?;
    while !materializer
        .materialize_next_backing(transaction, gateway, resident)
        .map_err(materializer_status)?
    {}
    while !materializer
        .prepare_next_page_install(transaction, lifecycle, gateway, resident)
        .map_err(materializer_status)?
    {}
    materializer
        .publish_prepared_pages(lifecycle, resident)
        .map_err(materializer_status)?;
    while !materializer
        .materialize_next_import_window(transaction, lifecycle, gateway, resident)
        .map_err(materializer_status)?
    {}
    materializer
        .seal_published_layouts(lifecycle)
        .map_err(materializer_status)?;
    materializer
        .seal_root_launch_drafts(transaction, clock, lifecycle)
        .map_err(materializer_status)?;
    Ok(())
}

fn mapped_import_window_bytes(
    blueprint: &crate::boot_generation::BootGenerationBlueprint,
    root_index: usize,
) -> Result<Option<u64>, KernelStatus> {
    if root_index as u32 != blueprint.mm_root_index {
        return Ok(None);
    }
    let words = expected_stream_words(
        blueprint.root_count as usize,
        blueprint.requirements.memory_objects as usize,
        blueprint.requirements.resident_pages() as usize,
        blueprint
            .bulk_buffer_window_count_total()
            .ok_or(KernelStatus::ResourceExhausted)?,
    )
    .ok_or(KernelStatus::ResourceExhausted)?;
    let exact_bytes = (words as u64)
        .checked_mul(core::mem::size_of::<u64>() as u64)
        .ok_or(KernelStatus::ResourceExhausted)?;
    let page = crate::vm::PAGE_SIZE;
    Ok(Some((exact_bytes + page - 1) & !(page - 1)))
}

fn layout_status(error: BootRootLayoutError) -> KernelStatus {
    match error {
        BootRootLayoutError::Entropy(_) => KernelStatus::ProviderDead,
        BootRootLayoutError::WrongRootSource => KernelStatus::StalePermit,
        BootRootLayoutError::InvalidGeneration
        | BootRootLayoutError::RootPlan(_)
        | BootRootLayoutError::InvalidEntropyEvidence
        | BootRootLayoutError::Layout(_)
        | BootRootLayoutError::ArithmeticOverflow
        | BootRootLayoutError::InvalidFinalPlacement => KernelStatus::InvalidDescriptor,
    }
}

fn authenticity_from_presented(
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
) -> Option<BootBundleAuthenticityReceipt> {
    BootBundleAuthenticityReceipt::new(
        page.boot_attempt(),
        page.physical_slot_generation(),
        page.trust_policy_epoch(),
        page.generation_sequence(),
        page.bundle_bytes(),
        page.bundle_digest(),
    )
}

fn source_lease_from_presented(
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
) -> Option<BootBundleSourceLeaseReceipt> {
    BootBundleSourceLeaseReceipt::new(
        page.boot_attempt(),
        page.physical_slot_generation(),
        page.source_lease_epoch(),
        page.bundle_bytes(),
        page.bundle_digest(),
    )
}

fn verification_status(error: BootGenerationVerificationError) -> KernelStatus {
    match error {
        BootGenerationVerificationError::Structure(_)
        | BootGenerationVerificationError::KernelPlan(_)
        | BootGenerationVerificationError::RootPlan { .. } => KernelStatus::InvalidDescriptor,
        BootGenerationVerificationError::ReceiptLengthMismatch
        | BootGenerationVerificationError::ReceiptSequenceMismatch
        | BootGenerationVerificationError::ReceiptDigestMismatch
        | BootGenerationVerificationError::SourceLeaseAttemptMismatch
        | BootGenerationVerificationError::SourceLeaseSlotMismatch
        | BootGenerationVerificationError::SourceLeaseLengthMismatch
        | BootGenerationVerificationError::SourceLeaseDigestMismatch
        | BootGenerationVerificationError::ObjectDigestMismatch { .. }
        | BootGenerationVerificationError::KernelImageObjectMismatch
        | BootGenerationVerificationError::RootImageObjectMismatch { .. } => {
            KernelStatus::StalePermit
        }
        BootGenerationVerificationError::BlueprintCapacityExceeded => {
            KernelStatus::ResourceExhausted
        }
        _ => KernelStatus::OperationDenied,
    }
}

fn ledger_begin_status(error: BootGenerationLedgerError) -> KernelStatus {
    match error {
        BootGenerationLedgerError::Busy => KernelStatus::AlreadyCompleted,
        BootGenerationLedgerError::WrongPhase => KernelStatus::WrongState,
        BootGenerationLedgerError::StaleSourceLease
        | BootGenerationLedgerError::WrongSourceLease
        | BootGenerationLedgerError::InvalidInventoryBinding => KernelStatus::StalePermit,
        BootGenerationLedgerError::GenerationIdExhausted => KernelStatus::ResourceExhausted,
        _ => KernelStatus::OperationDenied,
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

#[cfg(test)]
mod production_source_tests {
    use super::*;

    #[test]
    fn production_boot_entropy_is_explicitly_degraded() {
        let mut source = ProductionDegradedBootEntropy;
        let decision = source
            .decide(BootLayoutDomain {
                bundle_digest: [0x11; 32],
                generation: BootGenerationId::new(1).unwrap(),
                root_index: 0,
                role: crate::lifecycle::RootRoleId::new(1).unwrap(),
                root_image_plan_digest: [0x22; 32],
                address_space: AddressSpaceId::new(0, 1).unwrap(),
                layout_generation: 1,
            })
            .unwrap();
        assert!(matches!(
            decision,
            BootLayoutEntropyDecision::DegradedNoEntropy
        ));
    }

    #[cfg(not(target_arch = "riscv64"))]
    #[test]
    fn production_boot_clock_never_synthesizes_host_time() {
        let mut source = ProductionBootMonotonicSource { clock_epoch: 1 };
        assert_eq!(source.snapshot(), Err(BootMonotonicError::Unavailable));
    }
}
