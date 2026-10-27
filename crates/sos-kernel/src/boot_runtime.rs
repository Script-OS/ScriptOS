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
    BootPrivateHandoffDigestVerifiedView, BootPrivateHandoffPage, HandoffOperation, HandoffOwner,
    HandoffStatus, BOOT_PRIVATE_HANDOFF_PAGE_BYTES,
};

use crate::{
    boot_generation::{
        prepare_verified_boot_generation_source_into, verify_authenticated_boot_bundle,
        BootGenerationVerificationError, BootRootPolicy,
    },
    boot_generation_ledger::{
        BootGenerationHealth, BootGenerationLedger, BootGenerationLedgerError,
        BootGenerationMaterialization, BootGenerationPhase, BootGenerationWaitCommit,
        BootResidentMaterializationReceipt,
    },
    boot_layout::{
        prepare_boot_root_layout, BootLayoutDomain, BootLayoutEntropyDecision,
        BootLayoutEntropyError, BootLayoutEntropySource, BootLayoutPolicy, BootRootLayoutError,
    },
    boot_machine_facets::BootMachineFacetAuthority,
    boot_materializer::{
        validate_blueprint_admission, validate_production_resident_budget,
        BootMaterializerCommitOutcome, BootMaterializerError, BootMaterializerRollbackReceipt,
        BootMaterializerStartError, BootMemoryImportGateway, BootMemoryImportPrepareOutcome,
        BootMonotonicError, BootMonotonicSource, BootPublishedRollbackOutcome, BootResidentGateway,
        BootRootMaterializer, PreparedBootMemoryImport, PreparedBootRegistryRetirement,
    },
    boot_memory_handoff::{BootMemoryHandoffAuthority, BootMemoryHandoffPhase, BootObjectRouter},
    boot_private_handoff::{
        bind_inventory_generation, freeze_inventory_generation, rollback_inventory_generation,
        BootInventoryBoundReceipt, BootPrivateBindExchange,
    },
    boot_resident_gateway::ProductionBootResidentGateway,
    boot_start::{
        commit_boot_pm_termination_in_place, observe_committed_boot_mm_ready,
        prepare_boot_pm_termination_into, start_post_mm_root,
        BootPmTerminationError, BootRootStartError, BootRootStartFailure, BootStartScratch,
        PreparedBootPmD90,
    },
    capability::{
        map_grant_use_error, HandleTable, ObjectAccess, ObjectRef, MAX_HANDLES_PER_PROCESS,
    },
    device::{DeviceAttachmentId, DeviceAuthority, DmaDeviceQuiesceReceipt},
    device_gateway::{
        DeviceGatewaySession, DeviceGatewayTransport, DeviceGenerationOwner,
        DeviceGenerationOwnerSlot, DmaControlPageAccess, ProductionDeviceGatewayTransport,
        ProductionDmaControlPage,
    },
    endpoint::{EndpointAuthority, EndpointRoute, PublicationPermitArena},
    fault::{
        FaultBudgetPolicy, FaultDispatchAuthority, FaultOrigin, PagerBinding, PagerEpoch,
        PreparedBootPagerActivation, ProductionResidentPageAuthority, ResidentCapabilityKey,
        ResidentPageAuthority,
    },
    invocation::InvocationArena,
    lifecycle::{
        AddressSpaceId, BootGenerationId, ExecutionSubject, PermitIssuer, ProcessHandleTableAccess,
        ProcessPublicationAccess, ResidentPageLifecycle, ResidentReleaseSite, StartCommitAuthority,
        StartFact, TerminationActor, TerminationCause, TerminationFact,
    },
    memory_control::{ActiveMemoryControlFact, MemoryControlAuthority, MemoryControlPhase},
    objects::ObjectAuthority,
    production_runtime::{
        ProductionFaultAuthority, ProductionLifeAuthority, ProductionObjects, PRODUCTION_DEVICES,
        PRODUCTION_DEVICE_ATTACHMENTS, PRODUCTION_ENDPOINTS, PRODUCTION_ENDPOINT_QUEUE_UNITS,
        PRODUCTION_PUBLICATION_PERMITS, PRODUCTION_THREAD_SLOTS, PRODUCTION_WAIT_REGISTRATIONS,
        PRODUCTION_WAIT_SOURCES,
    },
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

/// No resident mapping can exist while a freshly minted AddressSpace is still `Building`.
/// This adapter is used only to run the lifecycle's exact empty-building abort gate if layout
/// preparation fails before the materializer takes ownership of the space.
struct EmptyBuildingResidentLifecycle;

impl ResidentPageLifecycle for EmptyBuildingResidentLifecycle {
    fn preflight_release(&self, _site: ResidentReleaseSite) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn commit_release(&mut self, _site: ResidentReleaseSite) {}
}

/// Exact BootMonotonic view for one live materialization transaction.
///
/// `ClockEpoch` is derived from the transaction's InventoryBound receipt; callers cannot supply
/// it. On RISC-V, ticks come directly from the machine counter view granted to the formal VS. A
/// host build deliberately reports `Unavailable` rather than manufacturing production time.
struct ProductionBootMonotonicSource {
    clock_epoch: u32,
    frequency: u64,
}

impl ProductionBootMonotonicSource {
    fn from_materialization(
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<Self, KernelStatus> {
        let clock_epoch = transaction
            .boot_clock_epoch()
            .map_err(|_| KernelStatus::WrongState)?;
        let frequency = transaction.boot_clock_frequency().map_err(|_| KernelStatus::WrongState)?;
        if clock_epoch == 0 || frequency == 0 {
            return Err(KernelStatus::StalePermit);
        }
        Ok(Self { clock_epoch, frequency })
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
            let _ = (self.clock_epoch, self.frequency);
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
    #[cfg(feature = "c4-memory-import")]
    local_workspace_peer_call: Option<(shared::local_workspace_channel::RequestBinding,
        Result<ObjectRef, KernelStatus>, bool)>,
    #[cfg(feature = "c4-memory-import")]
    local_workspace_source_call: Option<(shared::local_workspace_channel::Request<'static>, ObjectRef, bool,
        Option<(ObjectRef, u64, shared::local_workspace_channel::BorrowCopy)>)>,
    #[cfg(feature = "c4-memory-import")]
    local_workspace_source_sequence: u64,
    /// The reference consumed by a successful Package peer Reply, plus the next TX offset.
    /// This is custody in the original single in-flight owner, never a foreign handle.
    #[cfg(feature = "c4-memory-import")]
    local_workspace_peer_source: Option<(crate::capability::Capability, u64)>,
    /// Non-owning selector for the actual current-MM cache bound to this retained request.
    #[cfg(feature = "c4-memory-import")]
    local_workspace_source_import: Option<(u64, crate::objects::SourceId)>,
    handoff: BootMemoryHandoffAuthority,
    machine_facets: BootMachineFacetAuthority,
}

impl ProductionBootGenerationState {
    #[cfg(feature = "c4-memory-import")]
    pub(crate) const fn local_workspace_source_call(
        &self,
    ) -> Option<(shared::local_workspace_channel::Request<'static>, ObjectRef, bool,
        Option<(ObjectRef, u64, shared::local_workspace_channel::BorrowCopy)>)> {
        self.local_workspace_source_call
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn next_local_workspace_source_sequence(&self) -> Result<u64, KernelStatus> {
        if self.local_workspace_source_call.is_some() {
            return Err(KernelStatus::WouldBlock);
        }
        self.local_workspace_source_sequence.checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn commit_local_workspace_one_shot_sequence(&mut self, sequence:u64) {
        assert!(self.local_workspace_source_call.is_none());
        assert_eq!(sequence,self.local_workspace_source_sequence+1);
        self.local_workspace_source_sequence=sequence;
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn remember_local_workspace_source_call(
        &mut self,
        request: shared::local_workspace_channel::Request<'static>,
        invocation: ObjectRef,
        copy: Option<(ObjectRef, u64, shared::local_workspace_channel::BorrowCopy)>,
    ) {
        assert!(self.local_workspace_source_call.is_none());
        assert_eq!(request.binding.sequence, self.local_workspace_source_sequence + 1);
        self.local_workspace_source_sequence = request.binding.sequence;
        self.local_workspace_source_call = Some((request, invocation, false, copy));
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn mark_local_workspace_source_terminal_committed(&mut self) {
        let (_, _, committed, _) = self.local_workspace_source_call.as_mut()
            .expect("source terminal retains its original request");
        assert!(!*committed);
        *committed = true;
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn take_acknowledged_local_workspace_source_call(&mut self) -> (ObjectRef, Option<ObjectRef>) {
        let (_, invocation, committed, copy) = self.local_workspace_source_call.take()
            .expect("acknowledged terminal retains source Invocation");
        assert!(committed);
        self.local_workspace_source_import = None;
        (invocation, copy.map(|(buffer, _, _)| buffer))
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) const fn local_workspace_source_import(&self) -> Option<(u64, crate::objects::SourceId)> {
        self.local_workspace_source_import
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn remember_local_workspace_source_import(
        &mut self, sequence: u64, id: crate::objects::SourceId,
    ) -> Result<(), KernelStatus> {
        if self.local_workspace_source_call.as_ref().is_none_or(|(request, _, committed, _)|
            request.binding.sequence != sequence || *committed)
            || self.local_workspace_source_import.is_some_and(|current| current != (sequence, id))
        { return Err(KernelStatus::StalePermit); }
        self.local_workspace_source_import = Some((sequence, id));
        Ok(())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn forget_closed_local_workspace_source_import(&mut self, sequence: u64, id: crate::objects::SourceId) {
        assert_eq!(self.local_workspace_source_import, Some((sequence, id)));
        self.local_workspace_source_import = None;
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) const fn local_workspace_peer_call(
        &self,
    ) -> Option<(shared::local_workspace_channel::RequestBinding,
        Result<ObjectRef, KernelStatus>, bool)> {
        self.local_workspace_peer_call
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn remember_local_workspace_peer_call(
        &mut self,
        binding: shared::local_workspace_channel::RequestBinding,
        admission: Result<ObjectRef, KernelStatus>,
    ) {
        assert!(self.local_workspace_peer_call.is_none());
        self.local_workspace_peer_call = Some((binding, admission, false));
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn mark_local_workspace_peer_terminal_submitted(&mut self) {
        let (_, _, submitted) = self.local_workspace_peer_call.as_mut()
            .expect("submitted terminal retains its original peer admission");
        assert!(!*submitted);
        *submitted = true;
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn take_completed_local_workspace_peer_call(&mut self) ->
        (Result<ObjectRef, KernelStatus>, Option<crate::capability::Capability>)
    {
        let (_, admission, submitted) = self.local_workspace_peer_call.take()
            .expect("completed protected channel retains its original peer admission");
        assert!(submitted);
        (admission, self.local_workspace_peer_source.take().map(|(capability, _)| capability))
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn remember_local_workspace_peer_source(&mut self, source: crate::capability::Capability) {
        assert!(self.local_workspace_peer_call.is_some());
        assert!(self.local_workspace_peer_source.is_none());
        self.local_workspace_peer_source = Some((source, 0));
    }

    /// A non-owning observation; only retirement of the original request releases the reference.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) const fn local_workspace_peer_source(&self) -> Option<(crate::capability::Capability, u64)> {
        self.local_workspace_peer_source
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn advance_local_workspace_peer_source(&mut self, bytes: usize) {
        let (_, offset) = self.local_workspace_peer_source.as_mut()
            .expect("only the retained Source can advance its submitted range");
        *offset = offset.checked_add(bytes as u64).expect("validated Source range");
    }

    /// Runtime workspace identity comes from the original authenticated semantic backing
    /// replies. It cannot be established by an MM descriptor or inferred from a logical id.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn workspace_memory_identity(
        &self,
        ledger: &BootGenerationLedger,
    ) -> Result<shared::device_gateway::WorkspaceResourceIdentity, KernelStatus> {
        let generation = ledger.active_runtime_generation()?;
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: initialized publishes this exact generation's adapter. The shared borrow
        // under the runtime gate cannot overlap boot mutation or mailbox exchange.
        unsafe { self.resident_gateway.assume_init_ref() }.workspace_memory_identity(generation)
    }

    /// Borrow the original mailbox adapter for an Active-generation promise transaction. The
    /// caller still owns the current MemoryControl/target checks and the exact operation journal;
    /// a wire state is never a lifecycle, mapping or writable-publication receipt.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_workspace_memory(
        &mut self,
        ledger: &BootGenerationLedger,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<
        shared::workspace_memory_gateway::MemoryOperationState,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if request.boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: initialized publishes the original adapter, borrowed under the caller's sole
        // runtime gate. No other resident cleanup or private mailbox exchange overlaps this call.
        unsafe { self.resident_gateway.assume_init_mut() }
            .exchange_workspace_memory(action, request)
    }

    /// Generation-exit recovery uses the same private mailbox after every started root has
    /// retained D90. The original Revoking MemoryControl journal supplies the operation.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_exited_workspace_memory(
        &mut self,
        ledger: &BootGenerationLedger,
        selected_root: Option<crate::lifecycle::TerminationFact>,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<
        shared::workspace_memory_gateway::MemoryOperationState,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        use shared::workspace_memory_gateway::WorkspaceMemoryAction;
        match selected_root {
            Some(termination) => {
                // Runtime's ordinary reclaim driver authenticates the retained creator and
                // exact Lifecycle termination before calling the same terminal-only mailbox.
                let selected = match termination.context.map(|context| context.subject) {
                    Some(crate::lifecycle::ExecutionSubject::BootRoot { .. }) => ledger
                        .reclaimable_root_terminations(false).map_err(NotSent)?
                        .any(|found| found == termination),
                    Some(crate::lifecycle::ExecutionSubject::System { .. }) =>
                        !ledger.root_membership(termination.process).map_err(NotSent)?,
                    _ => false,
                };
                if ledger.phase() != crate::boot_generation_ledger::BootGenerationPhase::Active || !selected
                {
                    return Err(NotSent(KernelStatus::StalePermit));
                }
            }
            None => {
                let _ = ledger.terminated_generation_roots().map_err(NotSent)?;
            }
        }
        let generation = ledger
            .generation()
            .ok_or(NotSent(KernelStatus::WrongState))?;
        if !self.initialized || action == WorkspaceMemoryAction::Materialize {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if request.boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: initialized retains this generation's sole adapter; the idle runtime gate
        // excludes every other mailbox exchange and backing mutation throughout recovery.
        unsafe { self.resident_gateway.assume_init_mut() }
            .exchange_workspace_memory(action, request)
    }

    /// Use the same adapter and exact current MMReady binding for runtime materialization.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_anonymous_page(
        &mut self,
        ledger: &BootGenerationLedger,
        committed: crate::memory_control::CommittedAnonymousPage,
    ) -> Result<
        crate::boot_resident_gateway::AnonymousResidentBackingReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger
            .validate_active_memory_control(committed.active())
            .map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if committed.request().boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: initialized publishes this adapter; the caller keeps the sole runtime gate
        // from the original live lifecycle/control projection through resident publication.
        unsafe { self.resident_gateway.assume_init_mut() }.materialize_anonymous_page(committed)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_ordinary_initial_stack_page(
        &mut self,
        ledger: &BootGenerationLedger,
        page: crate::memory_control::OrdinaryInitialStackPage,
    ) -> Result<crate::boot_resident_gateway::OrdinaryInitialStackBackingReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure>
    {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger.validate_active_memory_control(page.active()).map_err(NotSent)?;
        if !self.initialized { return Err(NotSent(KernelStatus::WrongState)); }
        if page.request().boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // The current creator composite retains its exact original tokens under this gate.
        unsafe { self.resident_gateway.assume_init_mut() }.materialize_ordinary_initial_stack_page(page)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn release_ordinary_initial_stack(
        &mut self,
        ledger: &BootGenerationLedger,
        release: crate::memory_control::initial_stack::OrdinaryInitialStackRelease,
    ) -> Result<crate::boot_resident_gateway::OrdinaryInitialStackReleaseReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure>
    {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        // Physical cleanup uses the retained detached witness, including after the creating
        // MM/issuer dies. It neither needs nor recreates creating-call admission authority.
        let generation = ledger.generation().ok_or(NotSent(KernelStatus::WrongState))?;
        if !self.initialized { return Err(NotSent(KernelStatus::WrongState)); }
        if release.preserve().boot_generation != generation.raw()
            || release.virtual_reservation().boot_generation != generation.raw()
        { return Err(NotSent(KernelStatus::StalePermit)); }
        unsafe { self.resident_gateway.assume_init_mut() }.release_ordinary_initial_stack(release)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_ordinary_initial_stack_cleanup(
        &mut self, ledger: &BootGenerationLedger,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        request: shared::workspace_memory_gateway::MemoryOperationRequest,
    ) -> Result<crate::boot_resident_gateway::OrdinaryInitialStackCleanupReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure>
    {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.generation().ok_or(NotSent(KernelStatus::WrongState))?;
        if !self.initialized { return Err(NotSent(KernelStatus::WrongState)); }
        if request.boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // The caller keeps the original never-published creator and runtime gate. Cleanup
        // retains its scope after issuer death; the adapter accepts no creation Commit.
        unsafe { self.resident_gateway.assume_init_mut() }
            .exchange_ordinary_initial_stack_cleanup(action, request)
    }

    /// The current source operation supplies this full request after reserving its exact local
    /// cache page. This facade validates the original Active MMReady and mailbox generation;
    /// no public source, content approval or mapping is produced by this mechanical exchange.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn materialize_cache_page(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        reserved: crate::fault::ReservedCachePage,
    ) -> Result<
        crate::boot_resident_gateway::CacheResidentBackingReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger
            .validate_active_memory_control(active)
            .map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if reserved.request().boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: the original initialized adapter remains exclusively borrowed by the caller's
        // runtime gate from the source operation/page preflight until local backing publication.
        unsafe { self.resident_gateway.assume_init_mut() }.materialize_cache_page(reserved)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn exchange_cache_operation(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        action: shared::workspace_memory_gateway::WorkspaceMemoryAction,
        reserved: crate::fault::ReservedCacheOperation,
    ) -> Result<
        crate::boot_resident_gateway::CacheResidentOperationReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger
            .validate_active_memory_control(active)
            .map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if reserved.request().boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: the original initialized mailbox is exclusively borrowed under the runtime gate.
        unsafe { self.resident_gateway.assume_init_mut() }
            .exchange_cache_operation(action, reserved)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn write_cache_page(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        write: crate::fault::PreparedCacheWritePage,
        bytes: &[u8],
    ) -> Result<
        crate::boot_resident_gateway::CachePageWriteReceipt,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger
            .validate_active_memory_control(active)
            .map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if write.reserved().request().boot_generation != generation.raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: the original runtime gate holds the initialized mailbox, source write intent
        // and immutable byte snapshot until the exact page-copy receipt has been consumed.
        unsafe { self.resident_gateway.assume_init_mut() }.write_cache_page(write, bytes)
    }

    /// Trusted generation recovery retains the original Revoking MM and the same initialized
    /// physical gateway. It may only close original Source custody after all roots reached D90.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_exited_source<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        control: &crate::memory_control::MemoryControlAuthority,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        id: crate::objects::SourceId,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let _ = ledger.terminated_generation_roots().map_err(NotSent)?;
        if ledger
            .retained_mm_memory_control_fact()
            .map_err(|_| NotSent(KernelStatus::StalePermit))?
            != active
            || ledger.generation() != Some(active.generation())
            || !self.initialized
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        control
            .validate_exited_source(objects, active, id)
            .map_err(NotSent)?;
        // SAFETY: the idle runtime gate retains this generation's sole initialized gateway.
        // Closing cannot publish, mint a reference or replace an unknown original operation.
        objects
            .drive_source_cache(
                id,
                crate::objects::SourceGatewayAction::Close,
                resident,
                unsafe { self.resident_gateway.assume_init_mut() },
            )
            .map(|result| {
                assert!(result.is_none());
            })
    }

    /// Read the current holder's sealed Source through the original initialized mailbox.
    /// The production composite authenticates the holder, backing and current AS first.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn read_source_cache(
        &mut self, ledger: &BootGenerationLedger,
        request: shared::workspace_memory_gateway::MemoryOperationRequest, page_index: u64,
        backing: shared::workspace_memory_gateway::WorkspaceResidentPage,
        range: core::ops::Range<usize>, consume: impl FnOnce(&[u8]) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        let generation = ledger.active_runtime_generation()?;
        if !self.initialized || request.boot_generation != generation.raw() {
            return Err(KernelStatus::StalePermit);
        }
        // SAFETY: this live generation initialized the original mailbox. The current holder
        // and exact Source/cache projection remain fixed by the enclosing runtime gate.
        unsafe { self.resident_gateway.assume_init_mut() }
            .read_cache_page(request, page_index, backing, range, consume)
    }

    /// Drive the already authenticated producer's original Source cache transaction.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn source_cache_action<
        const B: usize,
        const BYTES: usize,
        const D: usize,
        const DA: usize,
        const P: usize,
        const A: usize,
    >(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        control: &mut crate::memory_control::MemoryControlAuthority,
        objects: &mut crate::objects::ObjectAuthority<B, BYTES, D, DA>,
        resident: &mut crate::fault::ResidentPageAuthority<P, A>,
        id: crate::objects::SourceId,
        action: crate::objects::SourceGatewayAction<'_>,
    ) -> Result<
        Option<crate::objects::OwnedSourceReference>,
        crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure,
    > {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let generation = ledger.active_runtime_generation().map_err(NotSent)?;
        ledger
            .validate_active_memory_control(active)
            .map_err(NotSent)?;
        let creation = objects.source_creation(id).map_err(NotSent)?;
        control
            .validate_source_producer_admission(objects, id)
            .map_err(NotSent)?;
        if !self.initialized {
            return Err(NotSent(KernelStatus::WrongState));
        }
        if creation.residency.boot_generation != generation.raw()
            || control
                .active_fact(active.object(), active.start())
                .map_err(NotSent)?
                != active
            || creation.producer.control != active.object()
            || creation.producer.control_epoch != active.control_epoch()
            || creation.producer.process != active.start().process
            || creation.producer.lifecycle_epoch != active.start().lifecycle_epoch.raw()
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        // SAFETY: the caller holds the unique aggregate gate across the current control/source
        // check, original replay-intent mutation, stopped-workspace exchange and RP consumption.
        let result = objects.drive_source_cache(id, action, resident, unsafe {
            self.resident_gateway.assume_init_mut()
        });
        control
            .settle_source_prepare_barrier(objects, id)
            .map_err(|_| crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain)?;
        result
    }

    /// Borrow the generation's sole mailbox while the creating composite retains its
    /// current-MM/descriptor gate. This exposes no second adapter or replay storage.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn ordinary_creation_gateway(
        &mut self,
        ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
    ) -> Result<&mut ProductionBootResidentGateway, KernelStatus> {
        ledger.validate_active_memory_control(active)?;
        if !self.initialized || ledger.active_runtime_generation()? != active.generation() {
            return Err(KernelStatus::StalePermit);
        }
        Ok(unsafe { self.resident_gateway.assume_init_mut() })
    }

    /// Close an original retained creator's output. Cleanup keeps
    /// its old MM fact after revocation, and never needs a fresh creating grant.
    #[cfg(feature = "c4-memory-import")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn close_retained_ordinary_output<
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
        const P: usize, const A: usize,
    >(
        &mut self, ledger: &BootGenerationLedger,
        active: crate::memory_control::ActiveMemoryControlFact,
        control: &mut crate::memory_control::MemoryControlAuthority,
        objects: &mut crate::objects::ObjectAuthority<B,BYTES,D,DA>,
        resident: &mut crate::fault::ResidentPageAuthority<P,A>,
        key: u64, canonical_slot: usize, id: crate::objects::OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner,
        release_only: bool,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        if !self.initialized || ledger.generation() != Some(active.generation())
            || ledger.retained_mm_memory_control_fact().map_err(|_| NotSent(KernelStatus::StalePermit))? != active
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        let lease = control.retained_ordinary_creator_lease_mut(active, key).map_err(NotSent)?;
        if lease.ordinary_output(canonical_slot).map(|binding| binding.id) != Some(id)
            || owner.address_space() != lease.address_space()
        {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        let creation = objects.ordinary_output_creation(id).map_err(NotSent)?;
        if creation.owner != owner || creation.residency.boot_generation != active.generation().raw() {
            return Err(NotSent(KernelStatus::StalePermit));
        }
        objects.close_ordinary_output(id, owner).map_err(NotSent)?;
        // SAFETY: the runtime aggregate gate retains the sole initialized mailbox,
        // original lease/ID and generation across this mechanical cleanup exchange.
        let result = if release_only {
            objects.release_ordinary_output_cache(id, owner, resident,
                unsafe { self.resident_gateway.assume_init_mut() })
        } else {
            objects.drive_ordinary_output(id, owner, crate::objects::SealedCacheAction::Close,
                resident, unsafe { self.resident_gateway.assume_init_mut() })
        };
        control.settle_ordinary_output_prepare_barrier(objects, id).map_err(|_| Uncertain)?;
        result
    }

    /// AS-owned cleanup borrows the same original payload after a real Close or
    /// D130 trigger. It needs the generation mailbox, never a live MM grant.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_ordinary_output_owner<
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
        const P: usize, const A: usize,
    >(
        &mut self, ledger: &BootGenerationLedger,
        control: &mut MemoryControlAuthority,
        lease: &crate::lifecycle::OrdinaryCreatorLease,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        resident: &mut ResidentPageAuthority<P, A>,
        canonical_slot: usize, id: crate::objects::OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner, release_only: bool,
    ) -> Result<(), crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        let creation = objects.ordinary_output_creation(id).map_err(NotSent)?;
        if !self.initialized || !lease.is_address_space_owned() || !lease.is_closing()
            || lease.ordinary_output(canonical_slot).map(|binding| binding.id) != Some(id)
            || creation.owner != owner || owner.address_space() != lease.address_space()
            || ledger.generation().map(|generation| generation.raw()) != Some(creation.residency.boot_generation)
        { return Err(NotSent(KernelStatus::StalePermit)); }
        objects.close_ordinary_output(id, owner).map_err(NotSent)?;
        let result = if release_only {
            objects.release_ordinary_output_cache(id, owner, resident,
                unsafe { self.resident_gateway.assume_init_mut() })
        } else {
            objects.drive_ordinary_output(id, owner, crate::objects::SealedCacheAction::Close,
                resident, unsafe { self.resident_gateway.assume_init_mut() })
        };
        control.settle_ordinary_output_prepare_barrier(objects, id).map_err(|_| Uncertain)?;
        result
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn close_ordinary_output_owner_one<
        const B: usize, const BYTES: usize, const D: usize, const DA: usize,
        const P: usize, const A: usize,
    >(
        &mut self, ledger: &BootGenerationLedger, control: &mut MemoryControlAuthority,
        lease: &crate::lifecycle::OrdinaryCreatorLease,
        objects: &mut ObjectAuthority<B, BYTES, D, DA>,
        resident: &mut ResidentPageAuthority<P, A>,
        canonical_slot: usize, id: crate::objects::OrdinaryOutputId,
        owner: crate::lifecycle::OrdinaryInitialViewOwner, release_only: bool,
    ) -> Result<bool, crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure> {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent;
        let creation = objects.ordinary_output_creation(id).map_err(NotSent)?;
        if !self.initialized || !lease.is_address_space_owned() || !lease.is_closing()
            || lease.ordinary_output(canonical_slot).map(|binding| binding.id) != Some(id)
            || creation.owner != owner || owner.address_space() != lease.address_space()
            || ledger.generation().map(|generation| generation.raw()) != Some(creation.residency.boot_generation)
        { return Err(NotSent(KernelStatus::StalePermit)); }
        control.preflight_ordinary_output_prepare_barrier().map_err(NotSent)?;
        let changed = objects.close_ordinary_output_one(id, owner, resident,
            unsafe { self.resident_gateway.assume_init_mut() }, release_only)?;
        control.settle_ordinary_output_prepare_barrier(objects, id)
            .expect("same-gate owner and namespace were preflighted before the exchange");
        Ok(changed)
    }

    pub const fn new() -> Self {
        Self {
            materializer: MaybeUninit::uninit(),
            resident_gateway: MaybeUninit::uninit(),
            initialized: false,
            #[cfg(feature = "c4-memory-import")]
            local_workspace_peer_call: None,
            #[cfg(feature = "c4-memory-import")]
            local_workspace_source_call: None,
            #[cfg(feature = "c4-memory-import")]
            local_workspace_source_sequence: 0,
            #[cfg(feature = "c4-memory-import")]
            local_workspace_peer_source: None,
            #[cfg(feature = "c4-memory-import")]
            local_workspace_source_import: None,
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
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*ptr).local_workspace_peer_call).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*ptr).local_workspace_source_call).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*ptr).local_workspace_source_sequence).write(0);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*ptr).local_workspace_peer_source).write(None);
            #[cfg(feature = "c4-memory-import")]
            core::ptr::addr_of_mut!((*ptr).local_workspace_source_import).write(None);
            core::ptr::addr_of_mut!((*ptr).handoff).write(BootMemoryHandoffAuthority::new());
            BootMachineFacetAuthority::init_in_place(
                &mut *core::ptr::addr_of_mut!((*ptr).machine_facets)
                    .cast::<MaybeUninit<BootMachineFacetAuthority>>(),
            );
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
        #[cfg(feature = "c4-memory-import")]
        ProductionBootResidentGateway::channel_request(inventory_bound, &blueprint)?;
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
            .expect("bind admission fixed the exact InventoryBound transition");
        BootRootMaterializer::init_from_transaction(&mut self.materializer, transaction)
            .expect("begin admission fixed the materializer blueprint capacity");
        // Key derivation and every fallible materializer check complete before either publication
        // marker changes. Resident initialization itself writes only vacant kernel-private slots.
        resident.initialize(generation, resident_key);
        ProductionBootResidentGateway::init_in_place(
            &mut self.resident_gateway,
            inventory_bound,
            &blueprint,
        )
        .expect("validated InventoryBound facts initialize the resident adapter infallibly");
        self.initialized = true;
        Ok(())
    }

    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    pub(crate) fn resident_correlation_counts_for_test(&self) -> Result<(usize, usize), KernelStatus> {
        if !self.initialized { return Err(KernelStatus::WrongState); }
        Ok(unsafe { self.resident_gateway.assume_init_ref() }.correlation_counts_for_test())
    }

    /// Storage publication marker for the materializer/gateway pair. It is not authority.
    pub(crate) const fn is_published(&self) -> bool {
        self.initialized
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn local_workspace_instance(
        &self,
        generation: BootGenerationId,
    ) -> Result<Option<shared::local_workspace_channel::KernelInstance>, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_ref() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        Ok(gateway.local_workspace_instance())
    }

    /// Test-only address observation for routing the Host exchange seam. The returned integer is
    /// compared for equality only and is never dereferenced by the test hook.
    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    pub(crate) fn workspace_exchange_page_key_for_test(&self) -> Result<usize, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_ref() };
        Ok(gateway.workspace_work_page_key_for_test())
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn refresh_local_workspace_binding(
        &mut self,
        generation: BootGenerationId,
        exports: shared::local_workspace_channel::binding::EndpointAdvertisements,
        checkpoint: Option<shared::local_workspace_channel::binding::StartupCheckpoint>,
    ) -> Result<Option<shared::local_workspace_channel::binding::ChannelBinding>, KernelStatus>
    {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.refresh_local_workspace_binding(exports, checkpoint)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_local_workspace_request(
        &mut self,
        generation: BootGenerationId,
        bytes: &[u8],
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.submit_local_workspace_request(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_staged_local_workspace_request(
        &mut self,
        generation: BootGenerationId,
        prefix: &[u8],
        total: usize,
    ) -> Result<(), KernelStatus> {
        if !self.initialized { return Err(KernelStatus::WrongState); }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation { return Err(KernelStatus::StalePermit); }
        gateway.submit_staged_local_workspace_request(prefix, total)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_request<R, F>(
        &mut self,
        generation: BootGenerationId,
        inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(shared::local_workspace_channel::Request<'frame>) -> Result<R, KernelStatus>,
    {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.with_local_workspace_request(inspect)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn acknowledge_local_workspace_request(
        &mut self,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.acknowledge_local_workspace_request()
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_local_workspace_terminal(
        &mut self,
        generation: BootGenerationId,
        bytes: &[u8],
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.submit_local_workspace_terminal(bytes)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn submit_staged_local_workspace_terminal(
        &mut self,
        generation: BootGenerationId,
        prefix: &[u8],
        total: usize,
    ) -> Result<(), KernelStatus> {
        if !self.initialized { return Err(KernelStatus::WrongState); }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation { return Err(KernelStatus::StalePermit); }
        gateway.submit_staged_local_workspace_terminal(prefix, total)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_response<R, F>(
        &mut self, generation: BootGenerationId,
        request: &shared::local_workspace_channel::Request<'_>, inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where F: for<'frame> FnOnce(&'frame [u8]) -> Result<R, KernelStatus>,
    {
        if !self.initialized { return Err(KernelStatus::WrongState); }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation { return Err(KernelStatus::StalePermit); }
        gateway.with_local_workspace_response(request, inspect)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn with_local_workspace_terminal<R, F>(
        &mut self,
        generation: BootGenerationId,
        request: &shared::local_workspace_channel::Request<'_>,
        inspect: F,
    ) -> Result<Option<R>, KernelStatus>
    where
        F: for<'frame> FnOnce(shared::local_workspace_channel::terminal::Terminal<'frame>) -> Result<R, KernelStatus>,
    {
        self.with_local_workspace_response(generation, request, |frame| {
            let terminal = shared::local_workspace_channel::terminal::Terminal::decode(frame, request)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            inspect(terminal)
        })
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn acknowledge_local_workspace_terminal(
        &mut self,
        generation: BootGenerationId,
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        if gateway.generation != generation {
            return Err(KernelStatus::StalePermit);
        }
        gateway.acknowledge_local_workspace_terminal()
    }

    /// The runtime derives this request from the original detached resident journal while
    /// holding its mutation gate. Reuse the boot gateway's authenticated backing correlation.
    pub(crate) fn scrub_resident_backing(
        &mut self,
        request: crate::fault::ResidentScrubRequest,
    ) -> Result<crate::boot_materializer::BootResidentScrubOutcome, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        unsafe { self.resident_gateway.assume_init_mut() }.scrub_backing(request)
    }

    /// Bind a terminal MM transport step to the ledger, retained StartFact and both boot
    /// authorities. This never activates MemoryControl or consumes the Armed handoff.
    pub(crate) fn progress_pre_ready_mm_import_window<PUB>(
        &mut self,
        ledger: &BootGenerationLedger,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        memory_control: &MemoryControlAuthority,
        resident: &mut ProductionResidentPageAuthority,
        termination: TerminationFact,
    ) -> Result<bool, KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let armed = if termination.cause == TerminationCause::StartFailed {
            self.preflight_start_failed_mm_bindings(
                ledger,
                lifecycle,
                memory_control,
                termination,
            )?;
            None
        } else {
            if self.handoff.phase() == BootMemoryHandoffPhase::Committed {
                return Ok(false);
            }
            Some(
                self.preflight_pre_ready_mm_bindings(
                    ledger,
                    lifecycle,
                    memory_control,
                    termination,
                )?
                .0,
            )
        };
        let materializer = unsafe { self.materializer.assume_init_mut() };
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        materializer.progress_terminal_import_window(
            ledger,
            lifecycle,
            gateway,
            resident,
            armed,
            termination,
        )
    }

    fn preflight_start_failed_mm_bindings<PUB>(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &ProductionLifeAuthority<PUB>,
        memory_control: &MemoryControlAuthority,
        termination: TerminationFact,
    ) -> Result<(), KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if lifecycle.termination_fact(termination.process)? != termination {
            return Err(KernelStatus::StalePermit);
        }
        unsafe { self.materializer.assume_init_ref() }
            .preflight_mm_start_failed_context(ledger, termination)
            .map_err(materializer_status)?;
        // The original failed-root table abort already released these unpublished producers.
        // Their absence is checked only after the exact root/termination/rollback proof above.
        if !matches!(
            self.handoff.phase(),
            BootMemoryHandoffPhase::Vacant | BootMemoryHandoffPhase::Retired
        ) || !matches!(
            memory_control.phase(),
            MemoryControlPhase::Vacant | MemoryControlPhase::Retired
        ) {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    fn preflight_pre_ready_mm_bindings<PUB>(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &ProductionLifeAuthority<PUB>,
        memory_control: &MemoryControlAuthority,
        termination: TerminationFact,
    ) -> Result<
        (
            crate::boot_memory_handoff::BootMemoryHandoffArmedFact,
            ObjectRef,
        ),
        KernelStatus,
    >
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if lifecycle.termination_fact(termination.process)? != termination {
            return Err(KernelStatus::StalePermit);
        }
        let root = ledger
            .preflight_pre_ready_mm_loss_state(termination.process)
            .map_err(|_| KernelStatus::StalePermit)?
            .root();
        let start = lifecycle.boot_root_start_identity_from_ledger(root)?;
        let count = termination.attachment_count as usize;
        if count > termination.attachments.len() {
            return Err(KernelStatus::StalePermit);
        }
        let exact = |kind| {
            let mut objects = termination.attachments[..count]
                .iter()
                .flatten()
                .copied()
                .filter(|object| object.kind == kind);
            let object = objects.next().ok_or(KernelStatus::StalePermit)?;
            if objects.next().is_some() {
                return Err(KernelStatus::StalePermit);
            }
            Ok(object)
        };
        let armed = self
            .handoff
            .armed_fact(exact(HandleType::BootMemoryHandoff)?, start)?;
        if armed.initial_handle_table() != root.initial_handle_table()
            || armed.generation() != root.generation()
            || armed.mm_role() != root.role()
        {
            return Err(KernelStatus::StalePermit);
        }
        let control = exact(HandleType::MemoryControl)?;
        memory_control.preflight_pre_ready_d90(control, root.root_index(), armed)?;
        Ok((armed, control))
    }

    /// Fix the original namespace identity before any root in the final wave is released.
    pub(crate) fn prepare_terminal_registry_retirement<PUB>(
        &self,
        ledger: &BootGenerationLedger,
        lifecycle: &ProductionLifeAuthority<PUB>,
        memory_control: &MemoryControlAuthority,
    ) -> Result<Option<PreparedBootRegistryRetirement>, KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        if self.handoff.phase() == BootMemoryHandoffPhase::Committed {
            return Ok(None);
        }
        let count = ledger
            .known_root_mask()
            .map_err(|_| KernelStatus::StalePermit)?
            .count_ones() as usize;
        for index in 0..count {
            let root = ledger
                .root_materialization_receipt(index)
                .map_err(|_| KernelStatus::StalePermit)?;
            if !ledger.root_is_pm_or_mm(root.process())?.1 {
                continue;
            }
            let termination = ledger
                .root_termination_fact(root.process())
                .map_err(|_| KernelStatus::StalePermit)?
                .ok_or(KernelStatus::WrongState)?;
            if termination.cause == TerminationCause::StartFailed {
                self.preflight_start_failed_mm_bindings(
                    ledger,
                    lifecycle,
                    memory_control,
                    termination,
                )?;
                return unsafe { self.materializer.assume_init_ref() }
                    .prepare_start_failed_registry_retirement(ledger, termination)
                    .map(Some)
                    .map_err(materializer_status);
            }
            let (armed, control) = self.preflight_pre_ready_mm_bindings(
                ledger,
                lifecycle,
                memory_control,
                termination,
            )?;
            return unsafe { self.materializer.assume_init_ref() }
                .prepare_terminal_registry_retirement(ledger, armed, termination, control)
                .map(Some)
                .map_err(materializer_status);
        }
        Err(KernelStatus::StalePermit)
    }

    /// Called only after the same-gate root wave has committed every Completion and both acks.
    pub(crate) fn commit_terminal_registry_retirement(
        &mut self,
        prepared: PreparedBootRegistryRetirement,
    ) {
        assert!(self.initialized);
        unsafe { self.materializer.assume_init_mut() }
            .commit_terminal_registry_retirement(prepared, &mut ProductionBootMemoryImportGateway);
    }

    /// Gate-1 read-only materializer phase observer. The materializer remains the sole owner of
    /// the phase; callers receive no journal, receipt, or transition authority from this check.
    pub(crate) fn pm_started(&self) -> bool {
        self.initialized && unsafe { self.materializer.assume_init_ref() }.pm_started()
    }

    pub(crate) fn pm_current_runtime_open(&self) -> bool {
        self.initialized && unsafe { self.materializer.assume_init_ref() }.pm_current_runtime_open()
    }

    pub(crate) fn mm_started(&self) -> bool {
        self.initialized && unsafe { self.materializer.assume_init_ref() }.mm_started()
    }

    pub(crate) fn mm_start_failed(&self) -> bool {
        self.initialized && unsafe { self.materializer.assume_init_ref() }.mm_start_failed()
    }

    /// Gate-1's materializer-side counterpart to the ledger's exact PM StartFailed fact.
    pub(crate) fn pm_start_failed(&self) -> bool {
        self.initialized && unsafe { self.materializer.assume_init_ref() }.pm_start_failed()
    }

    /// The first production BootGeneration stage.  All source, semantic, static-capacity and
    /// materializer-admission checks finish before the ledger creates a generation transaction.
    /// The returned transaction must be retained by the caller until the separate bind stage
    /// succeeds; a failed bind therefore cannot lose the live source lease.
    ///
    /// Authenticity receipt and source lease are derived from the digest-verified SourcePresented
    /// snapshot; callers cannot supply an independent lease. BindGeneration is the sole HiveBase
    /// side effect. Capacity reservation, Frozen inventory and PM StartCommit remain later slices.
    #[cfg(test)]
    pub(crate) fn begin_production_generation<'source, 'ledger, P: BootRootPolicy>(
        &mut self,
        ledger: &'ledger mut BootGenerationLedger,
        source_bytes: &'source [u8],
        presented_snapshot: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        policy: &P,
    ) -> Result<BootGenerationMaterialization<'source, 'ledger>, KernelStatus> {
        let mut out = MaybeUninit::uninit();
        self.begin_production_generation_into(
            ledger,
            source_bytes,
            presented_snapshot,
            policy,
            &mut out,
        )?;
        Ok(unsafe { out.assume_init() })
    }

    // Admission scratch is dead before the live transaction can enter rollback. Keep its
    // frame separate from that later path under the fixed bootstrap stack budget.
    #[inline(never)]
    pub(crate) fn begin_production_generation_into<'source, 'ledger, P>(
        &mut self,
        ledger: &'ledger mut BootGenerationLedger,
        source_bytes: &'source [u8],
        presented_snapshot: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        policy: &P,
        out: &mut MaybeUninit<BootGenerationMaterialization<'source, 'ledger>>,
    ) -> Result<(), KernelStatus>
    where
        P: BootRootPolicy,
    {
        let result = (|| {
            let ledger = ledger;
            let presented = BootPrivateHandoffPage::parse_digest_verified(presented_snapshot)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            let page = presented.page();
            if !is_canonical_source_presented(page) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let authenticity =
                authenticity_from_presented(page).ok_or(KernelStatus::InvalidDescriptor)?;
            let source_lease =
                source_lease_from_presented(page).ok_or(KernelStatus::InvalidDescriptor)?;
            if source_bytes.len() as u64 != page.bundle_bytes() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let authenticated = verify_authenticated_boot_bundle(source_bytes, authenticity)
                .map_err(verification_status)?;
            // SAFETY: out is unpublished storage. Only its source field is initialized here;
            // begin_in_place publishes the transaction after every local admission check succeeds.
            let source_slot = unsafe { BootGenerationMaterialization::source_slot(out) };
            prepare_verified_boot_generation_source_into(
                authenticated,
                source_lease,
                policy,
                source_slot,
            )
            .map_err(verification_status)?;
            let source = unsafe { source_slot.assume_init_ref() };
            let blueprint = source.blueprint();
            validate_blueprint_admission::<
                { crate::boot_materializer::MAX_BOOT_MEMORY_OBJECTS },
                { crate::boot_materializer::MAX_BOOT_RESIDENT_PAGES },
            >(blueprint)
            .map_err(materializer_status)?;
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
            for root_index in 0..blueprint.root_count as usize {
                let root = source
                    .root(root_index)
                    .map_err(|_| KernelStatus::InvalidDescriptor)?;
                BootLayoutPolicy::new(
                    root.blueprint.layout_window_start,
                    root.blueprint.layout_window_end,
                    root.blueprint.max_stack_random_padding,
                )
                .ok_or(KernelStatus::InvalidDescriptor)?;
                let _ = mapped_import_window_bytes(&blueprint, root_index)?;
            }
            unsafe { ledger.begin_in_place(out) }.map_err(ledger_begin_status)
        })();
        if result.is_err() {
            // No live transaction was published. The partial authority-free proof can be
            // erased without constructing or dropping an enclosing transaction.
            BootGenerationMaterialization::clear_storage(out);
        }
        result
    }

    /// The second production BootGeneration stage.  HiveBase BindGeneration is attempted only
    /// after the transaction, resident owner and handoff slot have passed exact admission.  The
    /// transaction is borrowed mutably, so a provider error or malformed response returns while
    /// preserving the same generation/source for exact retry.
    // This stage's temporary handoff views must not extend the later rollback frame.
    #[inline(never)]
    pub(crate) fn bind_production_generation(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        presented_snapshot: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        exchange: &mut impl BootPrivateBindExchange,
    ) -> Result<(), KernelStatus> {
        let presented = BootPrivateHandoffPage::parse_digest_verified(presented_snapshot)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        if self.initialized || resident.initialized_generation().is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if self.handoff.phase() != BootMemoryHandoffPhase::Vacant {
            return Err(KernelStatus::StalePermit);
        }
        if !presented_matches_materialization(transaction, presented)? {
            return Err(KernelStatus::StalePermit);
        }
        preflight_resident_binding(transaction)?;
        let bound = bind_inventory_generation(presented, transaction.generation(), exchange)?;
        self.initialize_materializer(resident, transaction, bound)
            .expect("bind admission fixed all local publication transitions");
        #[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
        // SYSTEM may precede its peer. A failed observation carries no authority and will be
        // refreshed under the original idle gate; it cannot undo InventoryBound publication.
        let _ = self.refresh_local_workspace_binding(
            transaction.generation(),
            shared::local_workspace_channel::binding::NO_ADVERTISEMENTS,
            None,
        );
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn begin_production_generation_and_bind<'source, 'ledger, P, E>(
        &mut self,
        ledger: &'ledger mut BootGenerationLedger,
        resident: &mut ProductionResidentPageState,
        source_bytes: &'source [u8],
        presented_snapshot: &[u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
        policy: &P,
        exchange: &mut E,
    ) -> Result<BootGenerationMaterialization<'source, 'ledger>, KernelStatus>
    where
        P: BootRootPolicy,
        E: BootPrivateBindExchange,
    {
        let mut transaction =
            self.begin_production_generation(ledger, source_bytes, presented_snapshot, policy)?;
        self.bind_production_generation(&mut transaction, resident, presented_snapshot, exchange)?;
        Ok(transaction)
    }

    /// Drive the published materializer from InventoryBound through resident-set commit using
    /// only the generation-owned resident exchange, exact InventoryBound clock epoch and explicit
    /// pre-Entropy-service degraded layout mode.
    ///
    /// Frozen inventory is a later HiveBase terminal on the same ledger and is not performed here.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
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
        const INVOCATIONS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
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
        invocations: &mut InvocationArena<INVOCATIONS>,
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
            fault,
            lifecycle,
            pages,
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
                invocations,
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
                invocations,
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
        const INVOCATIONS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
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
        invocations: &mut InvocationArena<INVOCATIONS>,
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
            fault,
            lifecycle,
            pages,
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
                invocations,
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
                invocations,
            )
            .map_err(materializer_status)?;
        materializer
            .commit_resident_receipts(transaction)
            .map_err(materializer_status)
    }

    /// Positive Host bootstrap: semantic receipts come from the actual internal adapter.
    /// Import-window transport stays finite input; a shared scrub is always rejected.
    #[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_residents_with_internal_semantic_sources<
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
        const INVOCATIONS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
        resident: &mut ProductionResidentPageState,
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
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
        invocations: &mut InvocationArena<INVOCATIONS>,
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
        let mut gateway = PositiveBootstrapGateway {
            semantic: unsafe { self.resident_gateway.assume_init_mut() }, import: gateway,
        };
        reserve_and_materialize_roots(
            materializer,
            transaction,
            fault,
            lifecycle,
            pages,
            entropy,
            clock,
            &mut gateway,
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
                invocations,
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
                invocations,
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
    #[inline(never)]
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
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
        resident: &mut ProductionResidentPageState,
        now: Deadline,
    ) -> Result<StartFact, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let resident = resident.authority_mut()?;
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
                fault,
                resident,
                now,
            )
            .map_err(materializer_status)
    }

    /// Production PM D90 projection. The PM-specific handoff and machine-facet authorities stay
    /// private to this wrapper; the caller supplies only the disjoint outer production facets.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn terminate_production_pm<PUB, const INVOCATIONS: usize>(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        endpoints: &mut EndpointAuthority<
            '_,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_ENDPOINT_QUEUE_UNITS,
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_WAIT_SOURCES,
            PRODUCTION_WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut ProductionObjects,
        fault: &mut ProductionFaultAuthority,
        resident: &mut ProductionResidentPageState,
        process: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<
        BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS>,
        BootPmTerminationError,
    >
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        let mut prepared = MaybeUninit::uninit();
        unsafe {
            self.prepare_production_pm_termination_into(
                ledger, lifecycle, endpoints, publication_permits, invocations, memory_control,
                objects.devices_mut(), fault, resident, process, exit, cause, actor, status,
                None, prepared.as_mut_ptr(),
            )?;
            Ok(self.commit_production_pm_termination_in_place(
                ledger, lifecycle, endpoints, publication_permits, invocations, memory_control,
                objects, fault, resident, prepared.as_mut_ptr(),
            ))
        }
    }

    /// Effect-free production PM D90 projection. The output remains caller-owned so the formal
    /// source stack can prepare the complete transaction before transferring control to idle.
    ///
    /// # Safety
    /// `output` must satisfy [`prepare_boot_pm_termination_into`]'s storage contract. The caller
    /// must retain the production mutation gate through the matching in-place commit.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_production_pm_termination_into<PUB, const INVOCATIONS: usize>(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        endpoints: &mut EndpointAuthority<
            '_,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_ENDPOINT_QUEUE_UNITS,
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_WAIT_SOURCES,
            PRODUCTION_WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        devices: &mut DeviceAuthority<PRODUCTION_DEVICES, PRODUCTION_DEVICE_ATTACHMENTS>,
        fault: &mut ProductionFaultAuthority,
        resident: &mut ProductionResidentPageState,
        process: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        ready_failure_digest: Option<[u8; 32]>,
        output: *mut PreparedBootPmD90<
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_PUBLICATION_PERMITS,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_THREAD_SLOTS,
        >,
    ) -> Result<(), BootPmTerminationError>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if !self.initialized {
            return Err(BootPmTerminationError::AuthorityRejected(
                KernelStatus::WrongState,
            ));
        }
        if ready_failure_digest.is_some() {
            let materializer = unsafe { self.materializer.assume_init_ref() };
            materializer
                .preflight_pm_ready_failure()
                .map_err(|_| BootPmTerminationError::AuthorityRejected(KernelStatus::WrongState))?;
        }
        let pages = resident
            .authority_mut()
            .map_err(BootPmTerminationError::AuthorityRejected)?;
        unsafe {
            prepare_boot_pm_termination_into(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                invocations,
                memory_control,
                &mut self.machine_facets,
                devices,
                fault,
                pages,
                process,
                exit,
                cause,
                actor,
                status,
                ready_failure_digest,
                output,
            )
        }
    }

    /// Infallible production PM D90 continuation. A successful prepare under the unchanged
    /// production mutation gate proves every authority projection used here remains available.
    ///
    /// # Safety
    /// `prepared` must satisfy [`commit_boot_pm_termination_in_place`]'s contract and come from
    /// this wrapper's successful prepare without an intervening authority mutation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn commit_production_pm_termination_in_place<PUB, const INVOCATIONS: usize, O: ObjectAccess>(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        endpoints: &mut EndpointAuthority<
            '_,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_ENDPOINT_QUEUE_UNITS,
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_WAIT_SOURCES,
            PRODUCTION_WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut O,
        fault: &mut ProductionFaultAuthority,
        resident: &mut ProductionResidentPageState,
        prepared: *mut PreparedBootPmD90<
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_PUBLICATION_PERMITS,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_THREAD_SLOTS,
        >,
    ) -> BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        assert!(
            self.initialized,
            "successful PM D90 prepare retained the production boot authority"
        );
        let pages = resident
            .authority_mut()
            .expect("successful PM D90 prepare retained the resident authority");
        let committed = unsafe {
            commit_boot_pm_termination_in_place(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                invocations,
                memory_control,
                &mut self.machine_facets,
                objects,
                fault,
                pages,
                prepared,
            )
        };
        if committed.value().cause == TerminationCause::InitializationFailed {
            // The paired prepare admitted this exact ReadyFailed phase before the D90 mutation.
            let materializer = unsafe { self.materializer.assume_init_mut() };
            materializer.commit_pm_ready_failure();
        }
        committed
    }

    /// Production PM ReadyFailed projection. `fail_pm_ready` owns the materializer transition to
    /// `PmReadyFailurePending`; this wrapper never exposes its journal to the trap caller.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn terminate_production_pm_ready_failed<PUB, const INVOCATIONS: usize>(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &mut ProductionLifeAuthority<PUB>,
        endpoints: &mut EndpointAuthority<
            '_,
            PRODUCTION_ENDPOINTS,
            PRODUCTION_ENDPOINT_QUEUE_UNITS,
            PRODUCTION_THREAD_SLOTS,
            PRODUCTION_WAIT_SOURCES,
            PRODUCTION_WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PRODUCTION_PUBLICATION_PERMITS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut ProductionObjects,
        fault: &mut ProductionFaultAuthority,
        resident: &mut ProductionResidentPageState,
        process: ObjectRef,
        exit: crate::lifecycle::ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<
        BootGenerationWaitCommit<TerminationFact, PRODUCTION_THREAD_SLOTS>,
        BootMaterializerError,
    >
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if !self.initialized { return Err(BootMaterializerError::WrongPhase); }
        unsafe { self.materializer.assume_init_ref() }.preflight_pm_ready_failure()?;
        let mut prepared = MaybeUninit::uninit();
        unsafe {
            self.prepare_production_pm_termination_into(
                ledger, lifecycle, endpoints, publication_permits, invocations, memory_control,
                objects.devices_mut(), fault, resident, process, exit,
                TerminationCause::InitializationFailed, TerminationActor::ProcessSelf,
                u64::from(status), Some(failure_digest), prepared.as_mut_ptr(),
            ).map_err(|error| match error {
                BootPmTerminationError::LedgerRejected(error) => BootMaterializerError::LedgerRejected(error),
                BootPmTerminationError::AuthorityRejected(status) => BootMaterializerError::AuthorityRejected(status),
            })?;
            Ok(self.commit_production_pm_termination_in_place(
                ledger, lifecycle, endpoints, publication_permits, invocations, memory_control,
                objects, fault, resident, prepared.as_mut_ptr(),
            ))
        }
    }

    /// Production MM pre-Ready diagnostic projection. The handoff object and caller token are
    /// derived from the exact current lifecycle StartFact; only stage/status/digest cross the ABI.
    pub fn record_production_mm_initialization_failure<PUB>(
        &mut self,
        ledger: &mut BootGenerationLedger,
        lifecycle: &ProductionLifeAuthority<PUB>,
        process: ObjectRef,
        stage: shared::kernel_abi::MmInitializationFailureStage,
        status: KernelStatus,
        failure_digest: [u8; 32],
    ) -> Result<(), KernelStatus>
    where
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS>,
    {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let (is_pm, is_mm) = ledger.root_is_pm_or_mm(process)?;
        if is_pm || !is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        let caller = lifecycle.preflight_boot_root_ready(process)?;
        let presented_handoff =
            unique_typed_object(lifecycle.handles(process)?, HandleType::BootMemoryHandoff)?;
        let clock_epoch = ledger
            .boot_clock_epoch()
            .map_err(|_| KernelStatus::WrongState)?;
        if clock_epoch == 0 {
            return Err(KernelStatus::StalePermit);
        }
        let frequency = ledger.boot_clock_frequency().map_err(|_| KernelStatus::WrongState)?;
        let mut clock = ProductionBootMonotonicSource { clock_epoch, frequency };
        let materializer = unsafe { self.materializer.assume_init_mut() };
        materializer
            .record_mm_initialization_failure(
                ledger,
                &self.handoff,
                &mut clock,
                caller,
                presented_handoff,
                stage,
                status,
                failure_digest,
            )
            .map_err(materializer_status)
            .map(|_| ())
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
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
        resident: &mut ProductionResidentPageState,
        permit: crate::capability::ObjectRef,
        now: Deadline,
        scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
    ) -> Result<
        BootGenerationWaitCommit<StartFact, WAIT_THREADS>,
        BootMaterializerStartError<WAIT_THREADS>,
    > {
        if !self.initialized {
            return Err(BootMaterializerError::WrongPhase.into());
        }
        // SAFETY: `initialized` is published only after in-place materializer initialization.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        let resident = resident
            .authority_mut()
            .map_err(BootMaterializerError::AuthorityRejected)?;
        materializer.start_mm(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
            devices,
            fault,
            resident,
            permit,
            now,
            scratch,
        )
    }

    /// Armed MM 上 production-shaped first Ready / MemoryControl 激活联合提交.
    ///
    /// The resident gateway is the in-place peer of the materializer.  Production must not accept
    /// a caller-selected gateway: doing so would create a second apparent owner for the resident
    /// backing transition.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_mm_ready_outcome<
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
        process: ObjectRef,
        ready_contract_digest: [u8; 32],
        output: &mut MaybeUninit<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>>,
    ) -> Result<BootMaterializerCommitOutcome, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        if ready_contract_digest == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (is_pm, is_mm) = ledger.root_is_pm_or_mm(process)?;
        if is_pm || !is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        let prepared = lifecycle.preflight_boot_root_ready(process)?;
        let presented_handoff =
            unique_typed_object(lifecycle.handles(process)?, HandleType::BootMemoryHandoff)?;
        let pages = resident.authority_mut()?;
        let mut import_gateway = ProductionBootMemoryImportGateway;
        // SAFETY: `initialized` publishes these exact disjoint fields together.  No authority is
        // moved or copied; the joint gate borrows the sole materializer and resident adapter.
        let materializer = unsafe { self.materializer.assume_init_mut() };
        let resident_gateway = unsafe { self.resident_gateway.assume_init_mut() };
        let outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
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
                output,
            )
            .map_err(materializer_status)?;
        Ok(outcome)
    }

    /// Test-only fault-injection seam.  It is deliberately private to this module's tests so the
    /// production call graph above cannot be supplied a generic resident-gateway authority.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_production_mm_ready_with_gateway_outcome<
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
        output: &mut MaybeUninit<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>>,
    ) -> Result<BootMaterializerCommitOutcome, KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        if ready_contract_digest == [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let (is_pm, is_mm) = ledger.root_is_pm_or_mm(process)?;
        if is_pm || !is_mm {
            return Err(KernelStatus::OperationDenied);
        }
        let prepared = lifecycle.preflight_boot_root_ready(process)?;
        let presented_handoff =
            unique_typed_object(lifecycle.handles(process)?, HandleType::BootMemoryHandoff)?;
        let pages = resident.authority_mut()?;
        let mut import_gateway = ProductionBootMemoryImportGateway;
        let materializer = unsafe { self.materializer.assume_init_mut() };
        let outcome = materializer
            .commit_boot_memory_handoff_and_mm_ready_outcome(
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
                output,
            )
            .map_err(materializer_status)?;
        Ok(outcome)
    }

    /// First MM Ready accepts exactly the sealed five-handle live set.  Snapshot generations are
    /// deliberately not compared: a closed temporary control Buffer may have advanced an empty
    /// slot.  Live attachments, however, may not contain a sixth object, a duplicate, a foreign
    /// object, or unpublished staging.
    pub(crate) fn preflight_formal_c3_current_mm_canonical_handles<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &self,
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
        process: ObjectRef,
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let table = lifecycle.handles(process)?;
        if table.has_unpublished_staging() {
            return Err(KernelStatus::OperationDenied);
        }
        let materializer = unsafe { self.materializer.assume_init_ref() };
        let root = shared::system_boot::C3_MM_ROOT_INDEX as usize;
        let expected = [
            materializer.initial_handle_object(root, 0),
            materializer.initial_handle_object(root, 1),
            materializer.initial_handle_object(root, 2),
            materializer.initial_handle_object(root, 3),
            materializer.initial_handle_object(root, 4),
        ];
        let expected = expected.map(|object| object.ok_or(KernelStatus::StalePermit));
        let [process_self, handoff, control, clock, endpoint] = expected;
        let expected = [process_self?, handoff?, control?, clock?, endpoint?];
        let selectors = [
            (
                shared::system_boot::mm_process_self_handle(),
                HandleType::Process,
                shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
            ),
            (
                shared::system_boot::mm_boot_memory_handoff_handle(),
                HandleType::BootMemoryHandoff,
                0,
            ),
            (
                shared::system_boot::mm_memory_control_handle(),
                HandleType::MemoryControl,
                shared::kernel_abi::MEMORY_CONTROL_KNOWN_RIGHTS,
            ),
            (
                shared::system_boot::mm_boot_clock_handle(),
                HandleType::Clock,
                shared::kernel_abi::CLOCK_RIGHT_READ_NOW,
            ),
            (
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                shared::system_boot::MM_SYSTEM_MEMORY_PROVIDER_RIGHTS,
            ),
        ];
        for ((raw, kind, required), expected) in selectors.into_iter().zip(expected) {
            let capability = table.resolve(raw, kind, Rights::from_bits(required))?;
            if capability.object != expected
                || capability.grant.bounds.rights != Rights::from_bits(required)
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        if expected[0] != process {
            return Err(KernelStatus::StalePermit);
        }
        let mut attachments = [None; HANDLES];
        if table.snapshot_attachments(&mut attachments) != expected.len() {
            return Err(KernelStatus::OperationDenied);
        }
        for expected in expected {
            if attachments
                .iter()
                .flatten()
                .filter(|found| **found == expected)
                .count()
                != 1
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    /// MM Ready 之后 production-shaped post-MM StartCommit.
    ///
    /// Admission is the PM-owned StartPermit and ledger DAG; the retired materializer is not an
    /// identity authority. A boot Device is activated Live with the Process. On first success the
    /// ledger-issued operation namespace and the already-used gateway session move into
    /// `device_owner`; a later post-MM Device StartCommit reuses that owner. This is not driver
    /// Ready and does not open Device trap, MMIO, DMA, or interrupt delivery.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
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
        const INVOCATIONS: usize,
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
        invocations: &mut InvocationArena<INVOCATIONS>,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
        resident: &mut ProductionResidentPageState,
        device_owner: &mut DeviceGenerationOwnerSlot<T, P>,
        coordinator: ObjectRef,
        permit: ObjectRef,
        now: Deadline,
        scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
    ) -> Result<BootGenerationWaitCommit<StartFact, WAIT_THREADS>, BootRootStartFailure<WAIT_THREADS>>
    {
        if !self.initialized {
            return Err(BootRootStartError::AuthorityRejected(KernelStatus::WrongState).into());
        }
        let first_start = device_owner.is_armed();
        let (operations, gateway) = device_owner
            .operation_session()
            .map_err(BootRootStartError::AuthorityRejected)?;
        let resident = resident
            .authority_mut()
            .map_err(BootRootStartError::AuthorityRejected)?;
        let (started, device_started) = start_post_mm_root(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            invocations,
            &mut self.machine_facets,
            devices,
            fault,
            resident,
            operations,
            gateway,
            coordinator,
            permit,
            now,
            scratch,
        )?;
        if first_start && device_started {
            device_owner
                .commit_started()
                .expect("successful first Device StartCommit consumes the armed owner");
        }
        Ok(started)
    }

    /// Abandon one prepared post-MM root through its original typed rollback owners.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(crate) fn abandon_production_post_mm_root<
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
        const INVOCATIONS: usize,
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
        invocations: &mut InvocationArena<INVOCATIONS>,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
        >,
        resident: &mut ProductionResidentPageState,
        coordinator: ObjectRef,
        permit: ObjectRef,
        scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
    ) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootRootStartError> {
        let pm_mm = (1u16 << shared::system_boot::C3_PM_ROOT_INDEX)
            | (1u16 << shared::system_boot::C3_MM_ROOT_INDEX);
        let health = ledger
            .health()
            .ok_or(BootRootStartError::AuthorityRejected(
                KernelStatus::WrongState,
            ))?;
        if !self.initialized
            || !self.mm_started()
            || self.handoff.phase() != BootMemoryHandoffPhase::Committed
            || ledger.phase() != crate::boot_generation_ledger::BootGenerationPhase::Active
            || health.started_mask & pm_mm != pm_mm
            || health.ready_mask & pm_mm != pm_mm
        {
            return Err(BootRootStartError::AuthorityRejected(
                KernelStatus::WrongState,
            ));
        }
        let resident = resident
            .authority_mut()
            .map_err(BootRootStartError::AuthorityRejected)?;
        crate::boot_start::abandon_post_mm_root(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            invocations,
            &mut self.machine_facets,
            devices,
            fault,
            resident,
            coordinator,
            permit,
            scratch,
        )
    }

    /// Production-owned pre-Frozen materialization rollback. The transaction remains live across
    /// every provider retry, retaining the exact source borrow and exclusive ledger generation.
    /// Early capacity/materialization journals abort directly; published root views use the
    /// bounded typed D130 path. A successfully committed resident set is SourceReleasePending and
    /// must retry freeze instead of entering rollback.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn progress_failed_production_materialization<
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
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const PUBLICATION_PERMITS: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
        const INVOCATIONS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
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
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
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
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if !self.initialized {
            return Err(BootMaterializerError::WrongPhase);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        let materializer = unsafe { self.materializer.assume_init_mut() };
        if materializer.requires_prepublication_abort() {
            if transaction.phase() != BootGenerationPhase::InventoryBound {
                return Err(BootMaterializerError::LedgerRejected(
                    BootGenerationLedgerError::WrongPhase,
                ));
            }
            let receipt = materializer.abort_prepublication(lifecycle, fault, gateway, resident)?;
            return Ok(BootPublishedRollbackOutcome::Retired(receipt));
        }
        if !matches!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
                | BootGenerationPhase::RootViewsRollbackPending
        ) {
            return Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase,
            ));
        }
        materializer.normalize_failed_materialization_initial_handles(
            transaction,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
            objects.devices_mut(),
            invocations,
        )?;
        let waits = endpoints.wait_core_mut();
        transaction.rollback_published_pages_step(
            materializer,
            lifecycle,
            fault,
            gateway,
            objects,
            waits,
            resident,
        )
    }

    /// Host-only fault-injection seam. It preserves the production state/transaction selection
    /// and substitutes only the resident transport used by the preceding test commit.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn progress_failed_production_materialization_with_gateway<
        G: BootResidentGateway,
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
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const PUBLICATION_PERMITS: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
        const INVOCATIONS: usize,
    >(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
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
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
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
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        gateway: &mut G,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if !self.initialized {
            return Err(BootMaterializerError::WrongPhase);
        }
        let materializer = unsafe { self.materializer.assume_init_mut() };
        if materializer.requires_prepublication_abort() {
            if transaction.phase() != BootGenerationPhase::InventoryBound {
                return Err(BootMaterializerError::LedgerRejected(
                    BootGenerationLedgerError::WrongPhase,
                ));
            }
            let receipt = materializer.abort_prepublication(lifecycle, fault, gateway, resident)?;
            return Ok(BootPublishedRollbackOutcome::Retired(receipt));
        }
        if !matches!(
            transaction.phase(),
            BootGenerationPhase::RootViewsUnpublished
                | BootGenerationPhase::RootViewsRollbackPending
        ) {
            return Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase,
            ));
        }
        materializer.normalize_failed_materialization_initial_handles(
            transaction,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
            objects.devices_mut(),
            invocations,
        )?;
        let waits = endpoints.wait_core_mut();
        transaction.rollback_published_pages_step(
            materializer,
            lifecycle,
            fault,
            gateway,
            objects,
            waits,
            resident,
        )
    }

    /// Production-owned post-Frozen whole-generation unpublished rollback composite.
    ///
    /// The caller cannot supply a materializer journal or a detached rollback receipt. Both the
    /// live resident gateway and the exact rollback identity are re-derived from this boot owner
    /// under the runtime's single mutation gate.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn progress_production_unpublished_rollback<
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
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const PUBLICATION_PERMITS: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
        const INVOCATIONS: usize,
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
        fault: &mut FaultDispatchAuthority<
            THREADS,
            ADDRESS_SPACES,
            { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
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
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if !self.initialized {
            return Err(BootMaterializerError::WrongPhase);
        }
        let gateway = unsafe { self.resident_gateway.assume_init_mut() };
        let materializer = unsafe { self.materializer.assume_init_mut() };
        if ledger.phase() != BootGenerationPhase::Unhealthy {
            return Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase,
            ));
        }
        let normalized_pm = materializer.normalize_pm_start_failed_children(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
            objects.devices_mut(),
            invocations,
        )?;
        if !normalized_pm {
            materializer.normalize_unpublished_initial_handle_state(
                ledger,
                lifecycle,
                endpoints,
                publication_permits,
                &mut self.handoff,
                memory_control,
                &mut self.machine_facets,
                objects.devices_mut(),
                invocations,
            )?;
        }
        let waits = endpoints.wait_core_mut();
        materializer.rollback_published_pages_step(
            Some(ledger),
            lifecycle,
            fault,
            gateway,
            objects,
            waits,
            resident,
            1,
        )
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

    /// Read-only retained authority for the generation-owned MM D90 composite.
    pub(crate) fn handoff_authority(&self) -> &BootMemoryHandoffAuthority {
        &self.handoff
    }

    pub(crate) fn machine_facets(&self) -> &BootMachineFacetAuthority {
        &self.machine_facets
    }

    pub(crate) fn machine_facets_mut(&mut self) -> &mut BootMachineFacetAuthority {
        &mut self.machine_facets
    }

    /// Construct the short-lived published-runtime boot router.  Runtime final release has no
    /// generation Device facet: `BootObjectRouter` deliberately falls back to the supplied
    /// production objects authority for Device.
    pub(crate) fn published_final_release_router<'a, O>(
        &'a mut self,
        objects: &'a mut O,
        memory_control: &'a mut MemoryControlAuthority,
    ) -> BootObjectRouter<'a, O> {
        BootObjectRouter::new_runtime_with_memory_control(
            objects,
            &mut self.handoff,
            memory_control,
            &mut self.machine_facets,
        )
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

    /// Narrow lost-success admission for the formal SYSTEM MM route.  The materializer is
    /// intentionally Retired here, so this validates the live canonical table and the two
    /// remaining authority facts directly rather than attempting to reconstruct an initial
    /// snapshot. Runtime Reply/Buffer handles and vacant-slot generations may have changed;
    /// the canonical selectors must still resolve exactly once with their original rights.
    /// Unrelated runtime staging, including MM's cap-free Source reservation, does not alter
    /// these committed identities; its publication and abort stay with the original owner.
    pub(crate) fn preflight_formal_c3_committed_mm_canonical_handles<const HANDLES: usize>(
        &self,
        memory_control: &MemoryControlAuthority,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
    ) -> Result<(), KernelStatus> {
        if !self.initialized {
            return Err(KernelStatus::WrongState);
        }
        let selectors = [
            (
                shared::system_boot::mm_process_self_handle(),
                HandleType::Process,
                shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
            ),
            (
                shared::system_boot::mm_boot_memory_handoff_handle(),
                HandleType::BootMemoryHandoff,
                0,
            ),
            (
                shared::system_boot::mm_memory_control_handle(),
                HandleType::MemoryControl,
                shared::kernel_abi::MEMORY_CONTROL_KNOWN_RIGHTS,
            ),
            (
                shared::system_boot::mm_boot_clock_handle(),
                HandleType::Clock,
                shared::kernel_abi::CLOCK_RIGHT_READ_NOW,
            ),
            (
                shared::system_boot::mm_system_memory_endpoint_handle(),
                HandleType::Endpoint,
                shared::system_boot::MM_SYSTEM_MEMORY_PROVIDER_RIGHTS,
            ),
        ];
        let mut objects = [None; 5];
        for (index, (raw, kind, rights)) in selectors.into_iter().enumerate() {
            let capability = table
                .resolve(raw, kind, Rights::from_bits(rights))
                .map_err(|status| match status {
                    KernelStatus::InvalidHandle
                    | KernelStatus::StaleHandle
                    | KernelStatus::WrongHandleType
                    | KernelStatus::OperationDenied => KernelStatus::OperationDenied,
                    status => status,
                })?;
            if capability.grant.bounds.rights != Rights::from_bits(rights) {
                return Err(KernelStatus::OperationDenied);
            }
            objects[index] = Some(capability.object);
        }
        let [process_self, handoff, control, clock, endpoint] = objects;
        let objects = [
            process_self.ok_or(KernelStatus::StalePermit)?,
            handoff.ok_or(KernelStatus::StalePermit)?,
            control.ok_or(KernelStatus::StalePermit)?,
            clock.ok_or(KernelStatus::StalePermit)?,
            endpoint.ok_or(KernelStatus::StalePermit)?,
        ];
        if objects[0] != current_start.process {
            return Err(KernelStatus::StalePermit);
        }
        self.handoff.committed_fact(objects[1])?;
        memory_control.active_fact(objects[2], current_start)?;
        let mut attachments = [None; HANDLES];
        table.snapshot_attachments(&mut attachments);
        for object in objects {
            if attachments
                .iter()
                .flatten()
                .filter(|found| **found == object)
                .count()
                != 1
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    /// Full narrow committed-MM validation for a post-MM PM trap.  The materializer has already
    /// retired, so the exact live table selects the committed type-32 fact and Active type-20
    /// fact; the ledger performs the final digest/receipt equality check.
    pub(crate) fn validate_formal_c3_committed_mm_current<const HANDLES: usize>(
        &self,
        ledger: &BootGenerationLedger,
        memory_control: &MemoryControlAuthority,
        current_start: StartFact,
        table: &HandleTable<HANDLES>,
    ) -> Result<(), KernelStatus> {
        self.preflight_formal_c3_committed_mm_canonical_handles(
            memory_control,
            current_start,
            table,
        )?;
        let handoff = table
            .resolve(
                shared::system_boot::mm_boot_memory_handoff_handle(),
                HandleType::BootMemoryHandoff,
                Rights::NONE,
            )?
            .object;
        let digest = self
            .handoff
            .committed_fact(handoff)?
            .ready_contract_digest();
        self.observe_committed_mm_ready(ledger, memory_control, current_start, table, digest)
            .map(|_| ())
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
// Terminal SBH1 exchange pages must be released before any later bootstrap rollback call.
#[inline(never)]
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

/// Construct the one PM StartCommit time from the exact post-Frozen generation.
///
/// This is deliberately not a caller input.  `RootsMaterialized` proves that the same
/// InventoryBound receipt which supplied the boot clock epoch has received the exact
/// HiveBase source-release acknowledgement.  RV64 reads the granted time counter directly;
/// host builds do not fabricate a production deadline.
pub(crate) fn production_pm_start_deadline(
    ledger: &BootGenerationLedger,
) -> Result<Deadline, KernelStatus> {
    if ledger.phase() != BootGenerationPhase::RootsMaterialized {
        return Err(KernelStatus::WrongState);
    }
    let clock_epoch = ledger.boot_clock_epoch().map_err(ledger_begin_status)?;
    if clock_epoch == 0 {
        return Err(KernelStatus::StalePermit);
    }
    let frequency = ledger.boot_clock_frequency().map_err(|_| KernelStatus::WrongState)?;
    let mut clock = ProductionBootMonotonicSource { clock_epoch, frequency };
    clock.snapshot().map_err(|_| KernelStatus::ProviderDead)
}

/// Close one exact retired pre-Frozen generation. Provider loss or malformed correlation leaves
/// the ledger at InventoryBound and returns the same materializer receipt for exact retry.
// Keep the terminal exchange's page scratch out of the enclosing materialization frame.
#[inline(never)]
pub(crate) fn close_production_inventory_rollback(
    ledger: &mut BootGenerationLedger,
    rollback: BootMaterializerRollbackReceipt,
    exchange: &mut impl BootPrivateBindExchange,
) -> Result<(), (KernelStatus, BootMaterializerRollbackReceipt)> {
    let generation_rollback = match ledger.bind_retired_materializer_rollback(rollback) {
        Ok(receipt) => receipt,
        Err(error) => return Err((ledger_begin_status(error), rollback)),
    };
    let bound = match ledger.inventory_bound_receipt() {
        Some(bound) => bound,
        None => return Err((KernelStatus::WrongState, rollback)),
    };
    let failed = match rollback_inventory_generation(bound, generation_rollback, exchange) {
        Ok(failed) => failed,
        Err(status) => return Err((status, rollback)),
    };
    match ledger.acknowledge_inventory_failed(generation_rollback, failed) {
        Ok(()) => Ok(()),
        Err(error) => Err((ledger_begin_status(error), rollback)),
    }
}

/// Temporary joint proof; no new pager registry or persistent Ready owner. In particular the
/// Endpoint publication epoch is retained independently of the first generation-local PagerEpoch.
#[must_use = "commit pager activation in the joint mapping tail or discard the entire plan"]
pub(crate) struct PreparedReadyBootPagerActivation {
    authority: ReadyBootPagerBinding,
    fault: PreparedBootPagerActivation,
}

/// One temporary observation of the existing Ready/control/Endpoint authorities. Shared by first
/// activation and anonymous publication; no persistent pager policy or duplicate authorization.
#[derive(PartialEq, Eq)]
pub(crate) struct ReadyBootPagerBinding {
    active: ActiveMemoryControlFact,
    target: StartFact,
    control_capability: crate::capability::Capability,
    endpoint_capability: crate::capability::Capability,
    route: EndpointRoute,
    binding: PagerBinding,
}

impl ReadyBootPagerBinding {
    pub(crate) fn binding(&self) -> PagerBinding {
        self.binding
    }
}

/// Authenticate the original MM Ready, current full lifecycle facts and published provider.
/// No Native selector, ordinary invocation or MemoryControlEpoch can choose the fault route.
pub(crate) fn authorize_ready_boot_pager_binding<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    target: StartFact,
    now: Deadline,
) -> Result<ReadyBootPagerBinding, KernelStatus> {
    let active = ledger.active_mm_pager_owner(target)?;
    if lifecycle.start_fact(target.process)? != target {
        return Err(KernelStatus::StalePermit);
    }
    let provider = authorize_ready_mm_pager_binding(
        ledger, lifecycle, control, endpoints, active, target.address_space, now)?;
    Ok(ReadyBootPagerBinding { active: provider.active, target,
        control_capability: provider.control_capability,
        endpoint_capability: provider.endpoint_capability,
        route: provider.route, binding: provider.binding })
}

/// Temporary shared authentication of the existing MM provider; no new pager registry.
struct ReadyMmPagerBinding {
    active: ActiveMemoryControlFact,
    control_capability: crate::capability::Capability,
    endpoint_capability: crate::capability::Capability,
    route: EndpointRoute,
    binding: PagerBinding,
}

fn authorize_ready_mm_pager_binding<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    active: ActiveMemoryControlFact,
    address_space: crate::lifecycle::AddressSpaceId,
    now: Deadline,
) -> Result<ReadyMmPagerBinding, KernelStatus> {
    use shared::kernel_abi::{ENDPOINT_RIGHT_RECEIVE, ENDPOINT_RIGHT_WAIT_RECEIVE};
    use shared::memory_service::{
        MM_SYSTEM_MEMORY_INTERFACE_ID, MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        MM_SYSTEM_MEMORY_OPERATION_SET_ID,
    };
    if ledger.active_ready_mm_pager_owner()? != active {
        return Err(KernelStatus::StalePermit);
    }
    let mm_start = active.start();
    if lifecycle.start_fact(mm_start.process)? != mm_start
        || control.active_fact(active.object(), mm_start)? != active
    {
        return Err(KernelStatus::StalePermit);
    }
    let table = lifecycle.process_handle_table(mm_start.process)?;
    let (_, control_capability) = table
        .unique_occupied_handle_for_object(active.object())?
        .ok_or(KernelStatus::OperationDenied)?;
    // This is a kernel Ready observation, not a MemoryControl operation. No operation right or
    // caller-supplied budget is consumed, but the original owned observation must still be live.
    if control_capability.is_borrowed() {
        return Err(KernelStatus::OperationDenied);
    }
    control_capability
        .grant
        .permits(
            Rights::from_bits(0),
            now,
            0,
            control.current_revocation(active.object())?,
        )
        .map_err(map_grant_use_error)?;
    let receive = Rights::from_bits(ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE);
    let handle = shared::system_boot::mm_system_memory_endpoint_handle();
    let endpoint_capability = *table.resolve(handle, HandleType::Endpoint, receive)?;
    if endpoint_capability.is_borrowed()
        || table.unique_occupied_handle_for_object(endpoint_capability.object)?
            != Some((handle, endpoint_capability))
    {
        return Err(KernelStatus::OperationDenied);
    }
    endpoint_capability
        .grant
        .permits(
            receive,
            now,
            0,
            endpoints.current_revocation(endpoint_capability.object)?,
        )
        .map_err(map_grant_use_error)?;
    let route = endpoints.route(endpoint_capability.object)?;
    if route.provider != mm_start.process
        || route.publication.package_instance_id != [mm_start.context.package_instance.raw(), 0]
        || route.publication.workspace_id != [mm_start.context.workspace.workspace.raw(), 0]
        || route.publication.interface_id != MM_SYSTEM_MEMORY_INTERFACE_ID
        || route.publication.interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
        || route.publication.operation_set_id != MM_SYSTEM_MEMORY_OPERATION_SET_ID
    {
        return Err(KernelStatus::StalePermit);
    }
    // Published Endpoint already owns the BootServiceSet policy seal. Faults use a kernel-only
    // receive source in that Endpoint; no ordinary Invocation policy grants a fault-origin right.
    let binding = PagerBinding {
        address_space,
        endpoint: endpoint_capability.object,
        pager: mm_start.process,
        epoch: PagerEpoch::new(1).ok_or(KernelStatus::InvalidDescriptor)?,
        budget: FaultBudgetPolicy {
            per_thread: 1,
            // Original globally reserved Thread slots bound all AS backlogs together. This is
            // a ceiling, not a promise of T additional records per AS or ordinary FIFO capacity.
            per_address_space: u32::try_from(T).map_err(|_| KernelStatus::ResourceExhausted)?,
        },
    };
    Ok(ReadyMmPagerBinding {
        active,
        control_capability,
        endpoint_capability,
        route,
        binding,
    })
}

#[cfg(feature = "c4-memory-import")]
pub(crate) fn authorize_ready_ordinary_pager_binding<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    active: ActiveMemoryControlFact,
    key: u64,
    now: Deadline,
) -> Result<PagerBinding, KernelStatus> {
    let (_, _, _, address_space) = control.rechecked_retained_ordinary_creator_inputs(
        lifecycle, active, key, now)?;
    if address_space == active.start().address_space {
        return Err(KernelStatus::OperationDenied);
    }
    Ok(authorize_ready_mm_pager_binding(ledger, lifecycle, control, endpoints,
        active, address_space, now)?.binding)
}

pub(crate) fn preflight_ready_boot_pager_activation<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
    const FV: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    fault: &FaultDispatchAuthority<T, A, FV>,
    target: StartFact,
    now: Deadline,
) -> Result<PreparedReadyBootPagerActivation, KernelStatus> {
    let authority =
        authorize_ready_boot_pager_binding(ledger, lifecycle, control, endpoints, target, now)?;
    let fault = fault.preflight_boot_pager_activation(
        authority.binding,
        target.process,
        target.lifecycle_epoch,
        FaultOrigin {
            subject: target.context.subject,
            workspace: target.context.workspace.workspace,
            package_instance: target.context.package_instance,
        },
    )?;
    Ok(PreparedReadyBootPagerActivation { authority, fault })
}

/// Finish a successful original HS Reserve before the formal caller can observe live success.
/// The runtime gate covers every authority read and both mechanical commits; no user payload
/// selects the pager. Frozen owners only retain the commitment and never publish new views.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn publish_ready_anonymous_layout<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
    const FV: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    fault: &mut FaultDispatchAuthority<T, A, FV>,
    reservation: crate::lifecycle::AnonymousVirtualLayoutReservation,
    now: Deadline,
) -> Result<(), KernelStatus> {
    if !lifecycle.preflight_anonymous_layout_publication(fault, reservation)? {
        return Ok(());
    }
    let target = reservation.start();
    let authority =
        authorize_ready_boot_pager_binding(ledger, lifecycle, control, endpoints, target, now)?;
    match fault.preflight_anonymous_view_publication(
        target,
        reservation.mapping(),
        authority.binding,
    ) {
        Ok(prepared) => {
            fault.commit_anonymous_view_publication(prepared);
            Ok(())
        }
        Err(KernelStatus::AlreadyCompleted) => Ok(()),
        Err(status) => Err(status),
    }
}

/// Re-read every original authority before the first effect. A stale plan is rejected without
/// changing the route, Wired prefix, FaultWait, Endpoint queue or MM control. The caller must
/// finish the remaining mapping/VM preflights before this tail and keep the same runtime gate
/// through their infallible commits; no public operation exposes a standalone activation.
pub(crate) fn commit_ready_boot_pager_activation<
    const P: usize,
    const T: usize,
    const L: usize,
    const H: usize,
    const A: usize,
    const U: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    const VM: usize,
    const E: usize,
    const Q: usize,
    const WT: usize,
    const WS: usize,
    const WR: usize,
    const FV: usize,
>(
    ledger: &BootGenerationLedger,
    lifecycle: &StartCommitAuthority<P, T, L, H, A, U, PUB, VM>,
    control: &MemoryControlAuthority,
    endpoints: &EndpointAuthority<'_, E, Q, WT, WS, WR>,
    fault: &mut FaultDispatchAuthority<T, A, FV>,
    prepared: PreparedReadyBootPagerActivation,
    now: Deadline,
) -> Result<(), KernelStatus> {
    let current = preflight_ready_boot_pager_activation(
        ledger,
        lifecycle,
        control,
        endpoints,
        fault,
        prepared.authority.target,
        now,
    )?;
    if current.authority != prepared.authority || current.fault != prepared.fault {
        return Err(KernelStatus::StalePermit);
    }
    fault.validate_prepared_boot_pager_activation(&prepared.fault)?;
    fault.commit_boot_pager_activation(prepared.fault);
    Ok(())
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
    boot: &mut ProductionBootGenerationState,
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
    _resident: &mut ProductionResidentPageState,
    memory_control: &mut MemoryControlAuthority,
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
        return match boot.handoff_phase() {
            BootMemoryHandoffPhase::Committed => boot
                .observe_committed_mm_ready(
                    ledger,
                    memory_control,
                    fact,
                    table,
                    ready_contract_digest,
                )
                .map(|_| WakeBatch::new()),
            // The generic production dispatcher cannot prove the exact Waiting PM identity.
            // Formal C3 reaches the dedicated wrapper only after its scheduler/WaitCore token is
            // complete; every other Armed caller fails before the import-window closing effect.
            BootMemoryHandoffPhase::Armed => Err(KernelStatus::OperationDenied),
            _ => Err(KernelStatus::WrongState),
        };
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
    const FAULT_VIEWS: usize,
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
    fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, FAULT_VIEWS>,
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
        fault,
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
#[cfg(test)]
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
/// driver Ready. The lifecycle path first saves the exact fn25 grant, then releases its Stop journal for unmap.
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
/// Live MMIO/DMA attachments remain owned through BeginRevoke and hardware quiesce; the saved fn25
/// fact subsequently permits their unmap composites. This does not Ready the driver or open Device trap/PLIC.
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
    owner.begin_device_lifecycle_revoke(
        devices,
        waits,
        device,
        driver,
        exit,
        |_| Ok(()),
        |(), _, _| {},
    )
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
/// plan; it does not copy a registry into MM's address space. `retire_import` likewise consumes
/// the exact token after the terminal owner gate has authorized abandoning the staged candidate.
struct ProductionBootMemoryImportGateway;

impl BootMemoryImportGateway for ProductionBootMemoryImportGateway {
    fn prepare_import(
        &mut self,
        request: crate::boot_materializer::BootMemoryImportCommitRequest,
    ) -> Result<BootMemoryImportPrepareOutcome, KernelStatus> {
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
        Ok(BootMemoryImportPrepareOutcome::Complete(
            PreparedBootMemoryImport::from_trusted_gateway(request),
        ))
    }

    fn commit_import(&mut self, prepared: PreparedBootMemoryImport) {
        core::mem::drop(prepared);
    }

    fn retire_import(&mut self, prepared: PreparedBootMemoryImport) {
        // The terminal owner gate has already authorized this exact token; the production
        // adapter has no private staging ledger to update, so consuming it is the retirement.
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
#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
struct PositiveBootstrapGateway<'a, G> {
    semantic: &'a mut ProductionBootResidentGateway,
    import: &'a mut G,
}

#[cfg(all(test, not(target_arch = "riscv64"), feature = "c4-memory-import"))]
impl<G: BootResidentGateway> BootResidentGateway for PositiveBootstrapGateway<'_, G> {
    fn acquire_backing(&mut self, request: crate::boot_materializer::BootBackingRequest)
        -> Result<crate::fault::BootResidentBackingReceipt, KernelStatus> {
        self.semantic.acquire_backing(request)
    }
    fn abort_acquired_backing(&mut self, receipt: crate::fault::BootResidentBackingReceipt)
        -> Result<(), (KernelStatus, crate::fault::BootResidentBackingReceipt)> {
        self.semantic.abort_acquired_backing(receipt)
    }
    fn initialize_content(&mut self, request: crate::boot_materializer::BootContentRequest<'_>)
        -> Result<crate::fault::ResidentContentReceipt, KernelStatus> {
        self.semantic.initialize_content(request)
    }
    fn scrub_backing(&mut self, _request: crate::fault::ResidentScrubRequest)
        -> Result<crate::boot_materializer::BootResidentScrubOutcome, KernelStatus> {
        Err(KernelStatus::WrongState)
    }
    fn acquire_import_window_backing(&mut self, request: crate::boot_import_window::BootImportWindowPageRequest)
        -> Result<crate::fault::BootTransportBackingReceipt, KernelStatus> {
        self.import.acquire_import_window_backing(request)
    }
    fn abort_acquired_import_window_backing(&mut self, receipt: crate::fault::BootTransportBackingReceipt)
        -> Result<(), (KernelStatus, crate::fault::BootTransportBackingReceipt)> {
        self.import.abort_acquired_import_window_backing(receipt)
    }
    fn initialize_import_window_content(&mut self, request: crate::boot_materializer::BootImportWindowWriteRequest<'_>)
        -> Result<crate::fault::BootTransportContentReceipt, KernelStatus> {
        self.import.initialize_import_window_content(request)
    }
    fn seal_import_window(&mut self, request: crate::boot_import_window::BootImportWindowSealRequest)
        -> Result<crate::boot_import_window::BootImportWindowSealReceipt, KernelStatus> {
        self.import.seal_import_window(request)
    }
}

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
    transaction: &mut BootGenerationMaterialization<'_, '_>,
    fault: &mut FaultDispatchAuthority<
        THREADS,
        ADDRESS_SPACES,
        { crate::lifecycle::MAX_LAYOUT_MAPPINGS },
    >,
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
    entropy: &mut E,
    clock: &mut C,
    gateway: &mut G,
) -> Result<(), KernelStatus> {
    reserve_boot_root_layouts(materializer, transaction, lifecycle, resident, entropy)?;
    materializer
        .complete_object_registry()
        .map_err(materializer_status)?;
    materializer
        .prepare_mapping_records(lifecycle)
        .map_err(materializer_status)?;
    materializer
        .prepare_initial_view_tokens(fault)
        .map_err(materializer_status)?;
    while !materializer
        .materialize_next_backing(transaction, gateway, resident)
        .map_err(materializer_status)?
    {}
    while !materializer
        .prepare_next_page_install(transaction, lifecycle, fault, gateway, resident)
        .map_err(materializer_status)?
    {}
    materializer
        .publish_prepared_pages(transaction, lifecycle, fault, resident)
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

// Keep layout reservation scratch out of the later publication/seal call chain. The
// existing transaction and materializer journals retain every owned resource on error.
#[inline(never)]
fn reserve_boot_root_layouts<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize,
    E: BootLayoutEntropySource,
    const RESIDENTS: usize,
    const ATTACHMENTS: usize,
>(
    materializer: &mut BootRootMaterializer,
    transaction: &mut BootGenerationMaterialization<'_, '_>,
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
    entropy: &mut E,
) -> Result<(), KernelStatus> {
    let blueprint = transaction.blueprint();
    let root_count = blueprint.root_count as usize;
    if root_count == 0 || root_count > MAX_BOOT_ROOTS {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut spaces = [None; MAX_BOOT_ROOTS];
    let mut layouts = [None; MAX_BOOT_ROOTS];
    let mut empty_building_resident = EmptyBuildingResidentLifecycle;
    for root_index in 0..root_count {
        let root = transaction
            .root(root_index)
            .map_err(|_| KernelStatus::StalePermit)?;
        // All source-derived static checks are performed before minting an AddressSpace.  The
        // remaining layout call is deterministic over this exact fresh space identity; if its
        // entropy/plan check rejects, the still-empty Building slot is synchronously reclaimed.
        let layout_policy = BootLayoutPolicy::new(
            root.blueprint.layout_window_start,
            root.blueprint.layout_window_end,
            root.blueprint.max_stack_random_padding,
        )
        .ok_or(KernelStatus::InvalidDescriptor)?;
        let import_window_bytes = mapped_import_window_bytes(&blueprint, root_index)?;
        let space = lifecycle
            .address_space_begin()
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        let address_space = match AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
        {
            Some(address_space) => address_space,
            None => {
                lifecycle
                    .abort_building_address_space(space, &mut empty_building_resident)
                    .expect("fresh malformed AddressSpace must have an exact empty abort path");
                return Err(KernelStatus::InvalidDescriptor);
            }
        };
        let layout = match prepare_boot_root_layout(
            transaction.generation(),
            blueprint.bundle_digest,
            address_space,
            1,
            layout_policy,
            import_window_bytes,
            root,
            entropy,
        ) {
            Ok(layout) => layout,
            Err(error) => {
                lifecycle
                    .abort_building_address_space(space, &mut empty_building_resident)
                    .expect("fresh Building AddressSpace must have an exact empty abort path");
                return Err(layout_status(error));
            }
        };
        let reserve_result =
            materializer.reserve_root_lifecycle_capacity(transaction, root_index, space, lifecycle);
        if let Err(error) = reserve_result {
            if !materializer.owns_address_space(space) {
                lifecycle
                    .abort_building_address_space(space, &mut empty_building_resident)
                    .expect(
                        "unowned fresh Building AddressSpace must have an exact empty abort path",
                    );
            }
            return Err(materializer_status(error));
        }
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

/// Verify that a digest-checked handoff page is specifically the immutable first source reply.
/// Digest verification alone deliberately accepts every canonical handoff operation; this
/// predicate keeps a later Bind/terminal page from ever becoming a source aperture authority.
pub(crate) fn is_canonical_source_presented(
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
) -> bool {
    page.owner() == HandoffOwner::HiveBase
        && page.operation() == HandoffOperation::SourcePresented
        && page.status() == HandoffStatus::Success
        && page.sequence() == 1
        && page.message_digest() != [0; 32]
}

fn authenticity_from_presented(
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
) -> Option<BootBundleAuthenticityReceipt> {
    if let Some(identity) = page.m1_local_source() {
        return BootBundleAuthenticityReceipt::from_m1_local(
            identity,
            page.trust_policy_epoch(),
            page.generation_sequence(),
        );
    }
    BootBundleAuthenticityReceipt::new(
        page.boot_attempt(),
        page.physical_slot_generation(),
        page.trust_policy_epoch(),
        page.generation_sequence(),
        page.bundle_bytes(),
        page.bundle_digest(),
    )
}

// The blueprint copy is needed only for effect-free admission. End its frame before
// entering the SBH1 request/response codec; no preflight state survives the exchange.
#[inline(never)]
fn preflight_resident_binding(
    transaction: &BootGenerationMaterialization<'_, '_>,
) -> Result<(), KernelStatus> {
    let blueprint = transaction.blueprint();
    let source = transaction
        .source_lease()
        .map_err(|_| KernelStatus::StalePermit)?;
    ResidentCapabilityKey::from_boot_binding(
        transaction.generation(),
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
    Ok(())
}

fn presented_matches_materialization(
    transaction: &BootGenerationMaterialization<'_, '_>,
    presented: BootPrivateHandoffDigestVerifiedView<'_>,
) -> Result<bool, KernelStatus> {
    let page = presented.page();
    let source = transaction
        .source_lease()
        .map_err(|_| KernelStatus::StalePermit)?;
    let blueprint = transaction.blueprint();
    Ok(page.m1_local_source() == source.m1_local_source()
        && page.boot_attempt() == source.boot_attempt()
        && page.physical_slot_generation() == source.physical_slot_generation()
        && page.source_lease_epoch() == source.source_lease_epoch()
        && page.bundle_bytes() == source.bundle_bytes()
        && page.bundle_digest() == source.bundle_digest()
        && page.generation_sequence() == blueprint.generation_sequence
        && page.trust_policy_epoch() == blueprint.trust_policy_epoch
        && page.bundle_digest() == blueprint.bundle_digest
        && page.boot_attempt() == blueprint.boot_attempt
        && page.physical_slot_generation() == blueprint.physical_slot_generation)
}

fn source_lease_from_presented(
    page: shared::boot_private_handoff::BootPrivateHandoffPage,
) -> Option<BootBundleSourceLeaseReceipt> {
    if let Some(identity) = page.m1_local_source() {
        return Some(BootBundleSourceLeaseReceipt::from_m1_local(identity));
    }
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
        | BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch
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

pub(crate) fn materializer_status(error: BootMaterializerError) -> KernelStatus {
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

    #[cfg(all(not(target_arch = "riscv64"), feature = "c4-memory-import"))]
    #[test]
    fn positive_bootstrap_rejects_shared_scrub_without_import_fallback() {
        let mut semantic = crate::boot_resident_gateway::ProductionBootResidentGateway::for_test(
            crate::boot_resident_gateway::ProductionBootResidentExchangeTransport,
            BootGenerationId::new(1).unwrap(), 9);
        let mut import = crate::boot_generation::tests::FixtureBootResidentGateway::new();
        let mut gateway = PositiveBootstrapGateway { semantic: &mut semantic, import: &mut import };
        let request = crate::fault::ResidentScrubRequest::new(crate::vm::ResidentPageId::new(0, 1).unwrap(), 1).unwrap();
        assert_eq!(gateway.scrub_backing(request).err(), Some(KernelStatus::WrongState));
        assert_eq!(semantic.correlation_counts_for_test(), (0, 0));
    }

    fn m1_identity(
        system: bool,
        workspace_id: u64,
        source_digest_byte: u8,
        local_offset: u64,
        local_digest_byte: u8,
    ) -> shared::boot_bundle::M1LocalSourceIdentity {
        shared::boot_bundle::M1LocalSourceIdentity::new(
            7,
            9,
            11,
            [source_digest_byte; 32],
            system,
            workspace_id,
            local_offset,
            4096,
            [local_digest_byte; 32],
        )
        .unwrap()
    }

    fn source_presented_bytes(
        identity: Option<shared::boot_bundle::M1LocalSourceIdentity>,
    ) -> [u8; BOOT_PRIVATE_HANDOFF_PAGE_BYTES] {
        use shared::boot_private_handoff::BootPrivateHandoffParts;

        let (boot_attempt, slot_generation, source_epoch, bundle_bytes, bundle_digest) =
            match identity {
                Some(identity) => (
                    identity.boot_attempt(),
                    identity.physical_slot_generation(),
                    identity.source_lease_epoch(),
                    identity.local_bytes(),
                    identity.local_digest(),
                ),
                None => (7, 9, 11, 4096, [0x41; 32]),
            };
        let rounded = bundle_bytes.checked_add(4095).unwrap() & !4095;
        BootPrivateHandoffPage::new(BootPrivateHandoffParts {
            owner: HandoffOwner::HiveBase,
            operation: HandoffOperation::SourcePresented,
            status: HandoffStatus::Success,
            sequence: 1,
            correlation_digest: [0; 32],
            boot_attempt,
            physical_slot_generation: slot_generation,
            source_lease_epoch: source_epoch,
            bundle_bytes,
            generation_sequence: 13,
            trust_policy_epoch: 17,
            source_window_id: source_epoch,
            source_window_bytes: rounded,
            boot_generation: 0,
            resource_operation_floor: 19,
            inventory_transition_sequence: 23,
            timebase_frequency: 1_000_003,
            bundle_digest,
            machine_policy_digest: [0x51; 32],
            block_resource_digest: [0x52; 32],
            inventory_digest: [0x53; 32],
            binding_digest: [0; 32],
            operation_digest: [0; 32],
            receipt_digest: [0; 32],
            failure_reason: 0,
            root_set_digest: [0; 32],
            m1_local_source: identity,
        })
        .unwrap()
        .encode()
        .unwrap()
    }

    fn presented_page(
        identity: Option<shared::boot_bundle::M1LocalSourceIdentity>,
    ) -> BootPrivateHandoffPage {
        let bytes = source_presented_bytes(identity);
        let verified = BootPrivateHandoffPage::parse_digest_verified(&bytes).unwrap();
        let page = verified.page();
        assert!(is_canonical_source_presented(page));
        page
    }

    #[test]
    fn source_presented_join_preserves_system_and_normal_m1_identity() {
        for identity in [
            m1_identity(true, 31, 0x61, 4096, 0x71),
            m1_identity(false, 37, 0x62, 8192, 0x72),
        ] {
            let page = presented_page(Some(identity));
            let authenticity = authenticity_from_presented(page).unwrap();
            let source = source_lease_from_presented(page).unwrap();

            assert_eq!(authenticity.boot_attempt(), identity.boot_attempt());
            assert_eq!(
                authenticity.physical_slot_generation(),
                identity.physical_slot_generation()
            );
            assert_eq!(authenticity.trust_policy_epoch(), page.trust_policy_epoch());
            assert_eq!(
                authenticity.generation_sequence(),
                page.generation_sequence()
            );
            assert_eq!(authenticity.bundle_bytes(), identity.local_bytes());
            assert_eq!(authenticity.bundle_digest(), identity.local_digest());
            assert_eq!(authenticity.m1_local_source(), Some(identity));
            assert_eq!(source.boot_attempt(), identity.boot_attempt());
            assert_eq!(
                source.physical_slot_generation(),
                identity.physical_slot_generation()
            );
            assert_eq!(source.source_lease_epoch(), identity.source_lease_epoch());
            assert_eq!(source.bundle_bytes(), identity.local_bytes());
            assert_eq!(source.bundle_digest(), identity.local_digest());
            assert_eq!(source.m1_local_source(), Some(identity));
            assert_eq!(
                crate::boot_generation::validate_source_lease(authenticity, source),
                Ok(())
            );
        }
    }

    #[test]
    fn source_presented_join_rejects_each_local_identity_drift_in_both_directions() {
        let workspace_pair = (
            m1_identity(true, 31, 0x61, 4096, 0x71),
            m1_identity(true, 32, 0x61, 4096, 0x71),
        );
        let outer_digest_pair = (
            m1_identity(true, 31, 0x61, 4096, 0x71),
            m1_identity(true, 31, 0x63, 4096, 0x71),
        );
        let vm_kind_pair = (
            m1_identity(true, 31, 0x61, 4096, 0x71),
            m1_identity(false, 31, 0x61, 8192, 0x71),
        );
        let local_offset_pair = (
            m1_identity(false, 37, 0x62, 8192, 0x72),
            m1_identity(false, 37, 0x62, 12288, 0x72),
        );
        let pairs = [
            workspace_pair,
            outer_digest_pair,
            vm_kind_pair,
            local_offset_pair,
        ];

        for (identity_a, identity_b) in pairs {
            let page_a = presented_page(Some(identity_a));
            let page_b = presented_page(Some(identity_b));
            let authenticity_a = authenticity_from_presented(page_a).unwrap();
            let lease_b = source_lease_from_presented(page_b).unwrap();
            assert_eq!(
                crate::boot_generation::validate_source_lease(authenticity_a, lease_b),
                Err(BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch)
            );

            let authenticity_b = authenticity_from_presented(page_b).unwrap();
            let lease_a = source_lease_from_presented(page_a).unwrap();
            assert_eq!(
                crate::boot_generation::validate_source_lease(authenticity_b, lease_a),
                Err(BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch)
            );
        }
    }

    #[test]
    fn source_presented_join_keeps_single_source_absence_and_rejects_some_none_downgrade() {
        let page_none = presented_page(None);
        let authenticity_none = authenticity_from_presented(page_none).unwrap();
        let lease_none = source_lease_from_presented(page_none).unwrap();
        assert_eq!(authenticity_none.m1_local_source(), None);
        assert_eq!(lease_none.m1_local_source(), None);
        assert_eq!(
            authenticity_none.trust_policy_epoch(),
            page_none.trust_policy_epoch()
        );
        assert_eq!(
            authenticity_none.generation_sequence(),
            page_none.generation_sequence()
        );
        assert_eq!(
            crate::boot_generation::validate_source_lease(authenticity_none, lease_none),
            Ok(())
        );

        let identity = m1_identity(true, 31, 0x61, 4096, 0x71);
        let page_some = presented_page(Some(identity));
        let authenticity_some = authenticity_from_presented(page_some).unwrap();
        let lease_some = source_lease_from_presented(page_some).unwrap();
        let legacy_lease = BootBundleSourceLeaseReceipt::new(
            identity.boot_attempt(),
            identity.physical_slot_generation(),
            identity.source_lease_epoch(),
            identity.local_bytes(),
            identity.local_digest(),
        )
        .unwrap();
        assert_eq!(
            crate::boot_generation::validate_source_lease(authenticity_some, legacy_lease),
            Err(BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch)
        );
        let legacy_authenticity = BootBundleAuthenticityReceipt::new(
            identity.boot_attempt(),
            identity.physical_slot_generation(),
            page_some.trust_policy_epoch(),
            page_some.generation_sequence(),
            identity.local_bytes(),
            identity.local_digest(),
        )
        .unwrap();
        assert_eq!(
            crate::boot_generation::validate_source_lease(legacy_authenticity, lease_some),
            Err(BootGenerationVerificationError::SourceLeaseLocalIdentityMismatch)
        );
    }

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
        let mut source = ProductionBootMonotonicSource { clock_epoch: 1, frequency: 1_000_003 };
        assert_eq!(source.snapshot(), Err(BootMonotonicError::Unavailable));
    }
}
