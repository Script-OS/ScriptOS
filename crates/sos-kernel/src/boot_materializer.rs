//! Kernel-private owner and linear-token journal of the single-generation
//! `BootRootMaterializer`.
//!
//! It first stores the exact lifecycle mapping-slot, resident-slot and VM leaf reservations for
//! every authenticated BootServiceSet root, then mints their MemoryObject/MappingId/SecurityScope
//! namespace. The journal is storage rather than authority: every slot is still owned by its
//! originating authority and can only be committed or returned by consuming the exact move-only
//! token. This module can now seal the complete published root set and bind every root to its
//! unpublished lifecycle draft. It also owns the canonical typed InitialHandle producer journal:
//! lifecycle observations, one shared Endpoint per resource key, publication permits and the
//! generation-local MM handoff and root-bound machine facet views are preflighted for the whole
//! generation before any BootStaged table mutation, with exact reverse rollback. It is also the
//! only producer of capacity/root resident receipts: the bridge revalidates the complete live
//! journal before atomically moving the D114 ledger to SourceReleasePending. Ready facts remain a
//! later phase of this same journal rather than a parallel boot mapper or lifecycle path.

use crate::boot_memory_handoff::hash_subject;
use crate::capability::hash_object_ref;
use shared::wire::digest_is_zero;
#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "boot_materializer_audit_tests.rs"]
mod audit_rollback_tests;

#[cfg(test)]
use crate::boot_start::terminate_boot_pm_ready_failed_from_materializer;
#[cfg(feature = "c4-memory-import")]
use shared::{boot_memory_import::BootMemoryImportPolicy, resource_policy::MemoryPageLimits};

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_memory_import::{
        expected_stream_words, BootMemoryImportBulkWindowRecord, BootMemoryImportIdentity,
        BootMemoryImportTransferHasher, BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
        BOOT_MEMORY_IMPORT_HEADER_WORDS, BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
        BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS,
        BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_STREAM_MAGIC,
        BOOT_MEMORY_IMPORT_STREAM_REVISION,
    },
    boot_root::{
        BootHandleSourceKind, InitialHandleIntent, RootImageMappingKind,
        MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS, NO_MAPPING_INDEX, ROOT_PAGE_BYTES,
    },
    kernel_abi::{AbsoluteDeadline, HandleType, KernelStatus, MmInitializationFailureStage},
    memory_security::MemorySecurityClass,
    system_boot::{
        AUDIT_SPOOL_PAGES, AUDIT_SPOOL_RECORD_BYTES, AUDIT_SPOOL_RECORD_CAPACITY,
        C3_AUDIT_ROOT_INDEX, MM_BOOT_IMPORT_MAX_BYTES,
    },
};

use security::{Deadline, GrantBounds, GrantCeiling, Rights};

use crate::{
    boot_generation::{
        BootDevicePolicyProfile, BootEndpointPolicyProfile, BootGenerationBlueprint,
        BootMachineFacetPolicyProfile, BootRootMaterializationSource,
    },
    boot_generation_ledger::{
        boot_root_input_digest, BootCapacityReservationReceipt, BootGenerationHealth,
        BootGenerationLedger, BootGenerationLedgerError, BootGenerationMaterialization,
        BootGenerationPhase, BootGenerationRollbackReceipt, BootGenerationWaitCommit,
        BootMmInitializationDiagnostic, BootResidentMaterializationReceipt,
        BootRootMaterializationReceipt, BootRootStartPlan, PreparedBootPmStart,
        PreparedBootRootStart,
    },
    boot_import_window::{
        BootImportWindowAuthority, BootImportWindowContentBinding, BootImportWindowPageRequest,
        BootImportWindowPhase, BootImportWindowSealReceipt, BootImportWindowSealRequest,
        BootImportWindowSeed,
    },
    boot_layout::{BootMappingPlacement, BootRootLayoutPlan},
    boot_machine_facets::{BootMachineFacetAuthority, BootMachineFacetBinding},
    boot_memory_handoff::{
        BootMemoryHandoffAuthority, BootObjectRouter, PreparedBootMemoryHandoffCommit,
    },
    boot_start::{
        BootPmTerminationError, BootStartScratch,
        PreparedBootRootPublication,
    },
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef, PreparedBootInitialHandle},
    device::{BootDeviceReservationSpec, DeviceAuthority},
    endpoint::{
        EndpointAuthority, EndpointPublication, PublicationPermitArena, PublicationPermitId,
    },
    fault::{
        BootResidentBackingReceipt, BootResidentClaims, BootResidentContentPolicy,
        BootResidentPageFact, BootResidentPageIdentity, BootTransportBackingReceipt,
        BootTransportContentReceipt, FaultDispatchAuthority, FaultOrigin, InitialViewToken,
        KernelMappingView, MappingViewState, MaterializingResidentPage, PreparedResidentInstall,
        PreparedResidentRelease, PreparedResidentSlot, PreparedUnpublishedFaultRollback,
        ResidentContentReceipt, ResidentPageAuthority, ResidentPageSource, ResidentScrubRequest,
        ScrubbedResidentReceipt, UnpublishedFaultRollbackFact,
    },
    invocation::InvocationArena,
    invocation_policy::InvocationPolicySetKey,
    lifecycle::{
        AddressSpaceId, AddressSpacePhase, AssemblyRevision, BootGenerationId, BootRootLaunchDraft,
        BootRootLaunchSpec, BootStartPublicationEffects, BoundExecutionContext, ChargeOwner,
        ExecutionSubject, ExitOperationId, InitialLayoutSeal, InitialPagerMode, LaunchOperationId,
        MappingId, MappingObjectBinding, MappingObjectKind, MappingPopulation, MappingRecord,
        MemoryObjectId, PackageInstanceId, PageShareMode, PermitIssuer, PreparedBootLaunchCapacity,
        PreparedBootLayoutRollback, PreparedBootRootHandleAbort, PreparedBootRootLaunchPlan,
        PreparedBootRootReady, PreparedBootStartFailure, PreparedBootUnpublishedDetach,
        PreparedInitialLayoutSeal, PreparedInitialMapping, PreparedInitialMappingRemoval,
        PreparedMappingSlot, PreparedUnpublishedRollbackFinalRelease, ProcessHandleTableAccess,
        ProcessPublicationAccess, RootRoleId, SecurityScopeId, StartCommitAuthority, StartFact,
        TerminationCause, TerminationFact, WorkspaceGeneration, WorkspaceId, MAX_LAYOUT_MAPPINGS,
    },
    memory_control::{
        MemoryControlAuthority, MemoryControlBulkProfileBinding, MemoryControlDmaProfileBinding,
        PreparedMemoryControlActivation,
    },
    vm,
    wait::{ThreadKey, WaitCore, WakeBatch},
};

/// Fill a fixed-capacity field directly in its final owner storage.
///
/// Repeated array expressions in the materializer initializer otherwise materialize a second
/// aggregate on the caller's stack before `ptr::write` copies it into the journal.  The caller
/// guarantees that `destination` points at an uninitialized array and that no observer can reach
/// it until the loop completes.
#[inline(never)]
unsafe fn write_repeated<T: Copy, const N: usize>(destination: *mut [T; N], value: T) {
    let elements = destination.cast::<T>();
    for index in 0..N {
        // SAFETY: `destination` identifies the uninitialized array and each index is written once.
        unsafe { elements.add(index).write(value) };
    }
}

#[inline(never)]
unsafe fn write_none<T, const N: usize>(destination: *mut [Option<T>; N]) {
    let elements = destination.cast::<Option<T>>();
    for index in 0..N {
        // SAFETY: the destination is the uninitialized field and each element is written once.
        unsafe { elements.add(index).write(None) };
    }
}

#[inline(never)]
unsafe fn write_uninit<T, const N: usize>(destination: *mut [MaybeUninit<T>; N]) {
    let elements = destination.cast::<MaybeUninit<T>>();
    for index in 0..N {
        // SAFETY: the destination is the uninitialized field and each element is written once.
        unsafe { elements.add(index).write(MaybeUninit::uninit()) };
    }
}

const OBJECT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootObjectSet v3\0";
#[cfg(not(feature = "c4-memory-import"))]
const OBJECT_REGISTRY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRegistry v3\0";
#[cfg(feature = "c4-memory-import")]
const OBJECT_REGISTRY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRegistry v4\0";
const CAPACITY_RECEIPT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootCapacityJournal v4\0";
const ROOT_MATERIALIZATION_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootMaterialization v4\0";
const MATERIALIZER_ROLLBACK_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMaterializerRollback v3\0";
pub(crate) const MAX_BOOT_MEMORY_OBJECTS: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS;
pub(crate) const MAX_BOOT_RESIDENT_PAGES: usize =
    shared::boot_private_handoff::BOOT_PRIVATE_RESIDENT_PAGE_SLOTS;
pub(crate) const MAX_BOOT_INITIAL_HANDLES: usize = MAX_BOOT_ROOTS * MAX_INITIAL_HANDLE_ENTRIES;
pub(crate) const MAX_BOOT_IMPORT_WINDOW_PAGES: usize =
    (MM_BOOT_IMPORT_MAX_BYTES + vm::PAGE_SIZE as usize - 1) / vm::PAGE_SIZE as usize;

struct PreparedBootStartFailureOutcome {
    detach: crate::lifecycle::PreparedBootUnpublishedDetach,
    fault_rollback: PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
    endpoint_aborts: [Option<(PublicationPermitId, u32)>; MAX_INITIAL_HANDLE_ENTRIES],
    endpoint_abort_count: usize,
}

const _: () = assert!(!core::mem::needs_drop::<PreparedBootStartFailureOutcome>());

/// Whole-generation ledger-owned rollback witness.  It is retained only between the complete
/// effect-free admission and the per-root infallible detach/lease rollback sequence.
#[must_use = "ledger-owned unpublished rollback must commit every prepared root"]
struct PreparedLedgerOwnedRootRollback {
    root: crate::boot_generation_ledger::BootRootStartPlan,
    detach: PreparedBootUnpublishedDetach,
    fault_rollback: PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
}

/// Final D90 closure admission for one ledger-owned unpublished rollback root. The exact
/// BootRoot plan is cached beside the lifecycle token so the post-scrub commit tail consumes
/// only preflighted data and performs no recoverable ledger lookup.
#[must_use = "ledger-owned unpublished rollback final release must commit every prepared root"]
struct PreparedLedgerOwnedRootFinalRelease {
    root: crate::boot_generation_ledger::BootRootStartPlan,
    final_release: PreparedUnpublishedRollbackFinalRelease<MAX_LAYOUT_MAPPINGS>,
}

/// Draft-specific unpublished rollback witness.  The draft remains in the materializer journal;
/// this short-lived array carries only the exact detach/abort tokens until the same gate commits
/// them.  It is never stored in the generation ledger or reconstructed from a receipt.
struct PreparedDraftOwnedRootRollback {
    root_index: usize,
    detach: PreparedBootUnpublishedDetach,
    fault_rollback: PreparedUnpublishedFaultRollback<MAX_LAYOUT_MAPPINGS>,
    table_abort: PreparedBootRootHandleAbort,
    start_failure: PreparedBootStartFailure,
}

/// Prove that the production resident arena can hold both the semantic boot pages and the
/// temporary MM import transport at the same time. The stream schema intentionally permits more
/// semantic records than every M1 generation can physically materialize; admission therefore
/// uses the exact counts instead of treating either compile-time array ceiling as extra capacity.
pub(crate) fn validate_production_resident_budget(
    root_count: usize,
    object_count: usize,
    semantic_pages: usize,
    bulk_buffer_window_count: usize,
) -> Result<usize, BootMaterializerError> {
    let stream_words = expected_stream_words(
        root_count,
        object_count,
        semantic_pages,
        bulk_buffer_window_count,
    )
    .ok_or(BootMaterializerError::CapacityExceeded)?;
    let stream_bytes = stream_words
        .checked_mul(core::mem::size_of::<u64>())
        .ok_or(BootMaterializerError::CapacityExceeded)?;
    let transport_pages = stream_bytes
        .checked_add(vm::PAGE_SIZE as usize - 1)
        .map(|bytes| bytes / vm::PAGE_SIZE as usize)
        .filter(|pages| *pages != 0 && *pages <= MAX_BOOT_IMPORT_WINDOW_PAGES)
        .ok_or(BootMaterializerError::CapacityExceeded)?;
    let live_pages = semantic_pages
        .checked_add(transport_pages)
        .ok_or(BootMaterializerError::CapacityExceeded)?;
    if live_pages > crate::fault::PRODUCTION_RESIDENT_PAGES
        || live_pages > vm::PRODUCTION_VM_LEAF_ATTACHMENTS
    {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    Ok(transport_pages)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMaterializerError {
    InvalidGeneration,
    WrongTransaction,
    CapacityExceeded,
    WrongPhase,
    WrongRoot,
    InvalidContext,
    InvalidLayout,
    NamespaceExhausted,
    ClockUnavailable,
    DeadlineOverflow,
    AuthorityRejected(KernelStatus),
    LedgerRejected(BootGenerationLedgerError),
}

#[must_use = "terminal boot-start failure wakes must be delivered before returning to PM"]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BootMaterializerStartError<const THREADS: usize> {
    error: BootMaterializerError,
    wakes: WakeBatch<THREADS>,
}

impl<const THREADS: usize> BootMaterializerStartError<THREADS> {
    fn new(error: BootMaterializerError, wakes: WakeBatch<THREADS>) -> Self {
        Self { error, wakes }
    }

    pub(crate) const fn error(&self) -> BootMaterializerError {
        self.error
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        &self.wakes
    }
}

impl<const THREADS: usize> From<BootMaterializerError> for BootMaterializerStartError<THREADS> {
    fn from(error: BootMaterializerError) -> Self {
        Self::new(error, WakeBatch::new())
    }
}

/// Boot root deadline 只能从这个受信 gateway 取得一次 generation-local snapshot。
/// bundle、PM 或 materializer caller 均不能传入 absolute deadline。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMonotonicError {
    Unavailable,
}

pub(crate) trait BootMonotonicSource {
    fn snapshot(&mut self) -> Result<Deadline, BootMonotonicError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootBackingRequest {
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    workspace: WorkspaceId,
}

impl BootBackingRequest {
    pub(crate) const fn identity(self) -> BootResidentPageIdentity {
        self.identity
    }

    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn workspace(self) -> WorkspaceId {
        self.workspace
    }
}

pub(crate) struct BootContentRequest<'a> {
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    object: MemoryObjectId,
    object_page_index: u64,
    policy: BootResidentContentPolicy,
    source_bytes: &'a [u8],
}

impl<'a> BootContentRequest<'a> {
    pub(crate) const fn identity(&self) -> BootResidentPageIdentity {
        self.identity
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(&self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn object(&self) -> MemoryObjectId {
        self.object
    }

    pub(crate) const fn object_page_index(&self) -> u64 {
        self.object_page_index
    }

    pub(crate) const fn policy(&self) -> BootResidentContentPolicy {
        self.policy
    }

    pub(crate) const fn source_bytes(&self) -> &'a [u8] {
        self.source_bytes
    }
}

/// Trusted HiveBase/content gateway boundary. Implementations own fresh-backing allocation,
/// the restricted write window, exact copy/zero/digest/seal work and scrub/revoke. The
/// materializer derives every request; callers cannot submit a `ResidentPageSource` choice.
pub(crate) trait BootResidentGateway {
    fn acquire_backing(
        &mut self,
        request: BootBackingRequest,
    ) -> Result<BootResidentBackingReceipt, KernelStatus>;

    fn abort_acquired_backing(
        &mut self,
        receipt: BootResidentBackingReceipt,
    ) -> Result<(), (KernelStatus, BootResidentBackingReceipt)>;

    fn initialize_content(
        &mut self,
        request: BootContentRequest<'_>,
    ) -> Result<ResidentContentReceipt, KernelStatus>;

    /// Close a journaled backing after materializer ownership transfer. The gateway
    /// chooses AbortAcquire before content initialization and Scrub after it.
    fn scrub_backing(
        &mut self,
        request: ResidentScrubRequest,
    ) -> Result<BootResidentScrubOutcome, KernelStatus>;

    fn acquire_import_window_backing(
        &mut self,
        request: BootImportWindowPageRequest,
    ) -> Result<BootTransportBackingReceipt, KernelStatus>;

    fn abort_acquired_import_window_backing(
        &mut self,
        receipt: BootTransportBackingReceipt,
    ) -> Result<(), (KernelStatus, BootTransportBackingReceipt)>;

    fn initialize_import_window_content(
        &mut self,
        request: BootImportWindowWriteRequest<'_>,
    ) -> Result<BootTransportContentReceipt, KernelStatus>;

    fn seal_import_window(
        &mut self,
        request: BootImportWindowSealRequest,
    ) -> Result<BootImportWindowSealReceipt, KernelStatus>;
}

/// Trusted writer 的只读、逐字节 canonical source。tail bytes 永远读作零；gateway
/// 不取得 snapshot journal、任意 user pointer 或物理地址选择权。
pub(crate) struct BootImportWindowWriteRequest<'a> {
    binding: BootImportWindowContentBinding,
    substrate: &'a BootMemorySubstrateStream<'a>,
}

impl BootImportWindowWriteRequest<'_> {
    pub(crate) const fn binding(&self) -> BootImportWindowContentBinding {
        self.binding
    }

    // The content binding starts at page_index * PAGE_SIZE. Encode each intersecting
    // record once and preserve the final transport page's zero tail.
    pub(crate) fn copy_into(&self, output: &mut [u8; vm::PAGE_SIZE as usize]) -> Result<(), KernelStatus> {
        output.fill(0);
        let length = self.binding.source_bytes() as usize;
        let mut index = usize::try_from(self.binding.byte_offset() / 8)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let mut offset = 0;
        let mut words = [0; BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        while offset < length {
            let count = self.substrate.stream_words(index, &mut words)
                .map_err(|_| KernelStatus::InvalidDescriptor)?;
            for word in &words[..count] {
                let copied = (length - offset).min(8);
                output[offset..offset + copied].copy_from_slice(&word.to_le_bytes()[..copied]);
                offset += copied;
                index += 1;
                if offset == length { break; }
            }
        }
        Ok(())
    }

    // Original byte encoder retained only as the Host differential oracle.
    #[cfg(test)]
    pub(crate) fn byte(&self, page_offset: usize) -> Result<u8, KernelStatus> {
        if page_offset >= vm::PAGE_SIZE as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if page_offset >= self.binding.source_bytes() as usize {
            return Ok(0);
        }
        let stream_offset = usize::try_from(self.binding.byte_offset())
            .ok()
            .and_then(|offset| offset.checked_add(page_offset))
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let word = self
            .substrate
            .stream_word(stream_offset / core::mem::size_of::<u64>())
            .map_err(|_| KernelStatus::InvalidDescriptor)?;
        Ok(word.to_le_bytes()[stream_offset % core::mem::size_of::<u64>()])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMemoryObjectSource {
    RootImageSlice {
        root_image_digest: [u8; 32],
        source_offset: u64,
        source_bytes: u64,
    },
    ZeroFill,
}

/// Object identity and immutable policy facts allocated before backing pages exist.
///
/// `Reserved` is intentional: this record does not claim that image bytes were copied, a page was
/// zeroed, or immutable content was sealed. The resident composite advances those facts later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryObjectRecord {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    mapping_index: u32,
    object: MemoryObjectId,
    mapping: MappingId,
    mapping_generation: u32,
    security_scope: SecurityScopeId,
    security_class: MemorySecurityClass,
    workspace: WorkspaceId,
    charge_owner: ChargeOwner,
    kind: MappingObjectKind,
    share: PageShareMode,
    page_count: u64,
    base: u64,
    size: u64,
    read: bool,
    write: bool,
    execute: bool,
    alignment: u64,
    guard_low_size: u64,
    guard_high_size: u64,
    source: BootMemoryObjectSource,
}

impl BootMemoryObjectRecord {
    pub(crate) const fn object(self) -> MemoryObjectId {
        self.object
    }

    pub(crate) const fn mapping(self) -> MappingId {
        self.mapping
    }

    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn mapping_index(self) -> u32 {
        self.mapping_index
    }

    pub(crate) const fn kind(self) -> MappingObjectKind {
        self.kind
    }

    pub(crate) const fn share(self) -> PageShareMode {
        self.share
    }

    pub(crate) const fn source(self) -> BootMemoryObjectSource {
        self.source
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedBootMemoryObject {
    mapping_index: u32,
    kind: MappingObjectKind,
    share: PageShareMode,
    security_class: MemorySecurityClass,
    page_count: u64,
    base: u64,
    size: u64,
    read: bool,
    write: bool,
    execute: bool,
    alignment: u64,
    guard_low_size: u64,
    guard_high_size: u64,
    source: BootMemoryObjectSource,
}

/// Effect-free per-root object plan. It contains no locally minted object/scope/mapping identity.
pub(crate) struct PreparedBootRootObjects {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    root_index: u32,
    role: RootRoleId,
    layout_generation: u32,
    context: BoundExecutionContext,
    mapping_count: u32,
    objects: [Option<PreparedBootMemoryObject>; MAX_ROOT_IMAGE_MAPPINGS],
    digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootRootObjectReceipt {
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    security_scope: SecurityScopeId,
    first_object_slot: u32,
    object_count: u32,
    object_set_digest: [u8; 32],
}

impl BootRootObjectReceipt {
    pub(crate) const fn security_scope(self) -> SecurityScopeId {
        self.security_scope
    }

    pub(crate) const fn first_object_slot(self) -> u32 {
        self.first_object_slot
    }

    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootObjectRegistryReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    object_count: u32,
    root_count: u32,
    next_object_slot: u32,
    object_slot_generation_high_water: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
    registry_digest: [u8; 32],
}

impl BootObjectRegistryReceipt {
    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }

    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
    }

    pub(crate) const fn root_count(self) -> u32 {
        self.root_count
    }

    pub(crate) const fn next_object_slot(self) -> u32 {
        self.next_object_slot
    }

    pub(crate) const fn object_slot_generation_high_water(self) -> u32 {
        self.object_slot_generation_high_water
    }

    pub(crate) const fn next_mapping_id(self) -> u64 {
        self.next_mapping_id
    }

    pub(crate) const fn next_security_scope_id(self) -> u64 {
        self.next_security_scope_id
    }

    pub(crate) const fn registry_digest(self) -> [u8; 32] {
        self.registry_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMaterializerRollbackReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    m1_local_source: Option<shared::boot_bundle::M1LocalSourceIdentity>,
    released_objects: u32,
    released_mappings: u32,
    released_pages: u64,
    released_root_launches: u32,
    released_address_spaces: u32,
    rollback_digest: [u8; 32],
}

impl BootMaterializerRollbackReceipt {
    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn released_objects(self) -> u32 {
        self.released_objects
    }

    pub(crate) const fn released_mappings(self) -> u32 {
        self.released_mappings
    }

    pub(crate) const fn released_pages(self) -> u64 {
        self.released_pages
    }

    pub(crate) const fn released_root_launches(self) -> u32 {
        self.released_root_launches
    }

    pub(crate) const fn released_address_spaces(self) -> u32 {
        self.released_address_spaces
    }

    pub(crate) const fn rollback_digest(self) -> [u8; 32] {
        self.rollback_digest
    }

    /// Bridge an already-retired materializer journal into the only ledger rollback receipt.
    /// This consumes the cleanup receipt so callers cannot detach an arbitrary digest from the
    /// exact release counts that produced it.
    pub(crate) fn into_generation_rollback(self) -> Option<BootGenerationRollbackReceipt> {
        BootGenerationRollbackReceipt::from_materializer_cleanup(
            self.generation,
            self.bundle_digest,
            self.source_lease_epoch,
            self.m1_local_source,
            self.released_objects,
            self.released_mappings,
            self.released_pages,
            self.released_root_launches,
            self.released_address_spaces,
            self.rollback_digest,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPublishedRollbackOutcome {
    /// One exact scrub unit committed. Production must yield and re-enter through the same
    /// aggregate; no final closure fact has been published yet.
    Progressed,
    /// Every materializer-owned lifecycle and memory resource is retired; only this variant may
    /// be bridged into a generation rollback receipt.
    Retired(BootMaterializerRollbackReceipt),
}

impl BootPublishedRollbackOutcome {
    #[cfg(test)]
    pub(crate) const fn retired_receipt(self) -> Option<BootMaterializerRollbackReceipt> {
        match self {
            Self::Progressed => None,
            Self::Retired(receipt) => Some(receipt),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMaterializerPhase {
    LifecycleCapacityOpen,
    CapacityOpen,
    CapacityFailed,
    ObjectRegistryOpen,
    ObjectsComplete,
    MappingsPrepared,
    BackingMaterializing,
    BackingsComplete,
    InstallPreparing,
    InstallPrepared,
    PagesPublished,
    ImportWindowSealed,
    LayoutsSealed,
    LaunchDraftsPrepared,
    InitialHandleProducersPrepared,
    InitialHandlesStaged,
    PmStarted,
    PmReadyFailurePending,
    PmStartFailed,
    MmStarted,
    MmStartFailed,
    LaunchDraftsFailed,
    /// Ledger-owned unpublished roots have been detached and their linear view leases rolled
    /// back; only exact D90 scrub/finalization remains.  This phase is resumable after a provider
    /// scrub failure and cannot reopen the import window or rebuild a lease.
    UnpublishedRollbackPending,
    PublishedRollbackPrepared,
    PublishedRollbackDetached,
    MaterializationFailed,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootImportBuildCursor {
    Inactive,
    NeedPage,
    NeedBacking(BootImportWindowPageRequest),
    NeedVmResume(BootImportWindowPageRequest),
    NeedContent {
        page: BootImportWindowPageRequest,
        binding: BootImportWindowContentBinding,
    },
    NeedSeal,
    Complete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootEndpointJournal {
    resource_key: u64,
    provider_root_index: u32,
    provider_handle_index: u32,
    interface_id: [u64; 2],
    interface_revision: u32,
    queue_capacity: u32,
    endpoint: ObjectRef,
    publication_permit: PublicationPermitId,
    provider_reference_in_handle: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMappingJournalPhase {
    Empty,
    CapacityReserved,
    RecordPrepared,
    Live,
    RemovalPrepared,
    Removed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootPageJournalPhase {
    Empty,
    CapacityReserved,
    BackingAcquired,
    Materializing,
    VmBoundMaterializing,
    LiveVmPrepared,
    InstallPrepared,
    Published,
    PublishedRollbackPrepared,
    Detached,
    ScrubReadyDetached,
    ScrubReadyMaterializing,
    ScrubReadyVmBoundMaterializing,
    ScrubReadyLiveVmPrepared,
    ScrubReadyInstallPrepared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootPageLocation {
    object_slot: u32,
    root_index: u32,
    mapping_index: u32,
    page_index: u32,
    gva: u64,
}

/// SYSTEM MM 私有 staging 所见的 one-root immutable import fact。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryImportRoot {
    #[cfg(feature = "c4-memory-import")]
    pub(crate) memory_limits: MemoryPageLimits,
    pub(crate) root_index: u32,
    pub(crate) role: RootRoleId,
    pub(crate) address_space: AddressSpaceId,
    pub(crate) layout_generation: u32,
    pub(crate) layout_window_start: u64,
    pub(crate) layout_window_end: u64,
    pub(crate) placement_digest: [u8; 32],
    pub(crate) security_scope: SecurityScopeId,
    pub(crate) first_object_slot: u32,
    pub(crate) object_count: u32,
    pub(crate) object_set_digest: [u8; 32],
}

/// SYSTEM MM 私有 staging 所见的 one-object immutable import fact。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryImportObject {
    pub(crate) record: BootMemoryObjectRecord,
    pub(crate) mapping: MappingRecord,
    pub(crate) address_space: AddressSpaceId,
}

/// SYSTEM MM 私有 staging 所见的 one-page resident/accounting fact。它不携带裸
/// backing authority；`BootResidentPageFact` 中的 GPA 只能作为已验证历史事实读取。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryImportPage {
    pub(crate) root_index: u32,
    pub(crate) mapping_index: u32,
    pub(crate) page_index: u32,
    pub(crate) gva: u64,
    pub(crate) fact: BootResidentPageFact,
    pub(crate) content_policy: BootResidentContentPolicy,
}

/// Pre-seal canonical substrate 的短期 encoder view。它只在 materializer 写入 exact
/// transport page 时借用既有 authority facts；不进入 MM ABI，也不能越过本次写调用存活。
pub(crate) struct BootMemorySubstrateStream<'a> {
    #[cfg(feature = "c4-memory-import")]
    memory_policy: BootMemoryImportPolicy,
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    registry: BootObjectRegistryReceipt,
    transfer_digest: [u8; 32],
    roots: &'a [Option<BootMemoryImportRoot>],
    objects: &'a [Option<BootMemoryObjectRecord>],
    mapping_records: &'a [Option<MappingRecord>],
    mapping_address_spaces: &'a [Option<AddressSpaceId>],
    page_locations: &'a [Option<BootPageLocation>],
    live_page_facts: &'a [Option<BootResidentPageFact>],
    content_policies: &'a [Option<BootResidentContentPolicy>],
    bulk_windows: &'a [Option<BootMemoryImportBulkWindowRecord>],
}

impl BootMemorySubstrateStream<'_> {
    pub(crate) const fn root_count(&self) -> usize {
        self.roots.len()
    }

    pub(crate) const fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub(crate) const fn resident_page_count(&self) -> usize {
        self.live_page_facts.len()
    }

    pub(crate) const fn bulk_buffer_window_count(&self) -> usize {
        self.bulk_windows.len()
    }

    pub(crate) fn root(&self, index: usize) -> Option<BootMemoryImportRoot> {
        self.roots.get(index).copied().flatten()
    }

    pub(crate) fn object(&self, index: usize) -> Option<BootMemoryImportObject> {
        Some(BootMemoryImportObject {
            record: self.objects.get(index).copied().flatten()?,
            mapping: self.mapping_records.get(index).copied().flatten()?,
            address_space: self.mapping_address_spaces.get(index).copied().flatten()?,
        })
    }

    pub(crate) fn page(&self, index: usize) -> Option<BootMemoryImportPage> {
        let location = self.page_locations.get(index).copied().flatten()?;
        Some(BootMemoryImportPage {
            root_index: location.root_index,
            mapping_index: location.mapping_index,
            page_index: location.page_index,
            gva: location.gva,
            fact: self.live_page_facts.get(index).copied().flatten()?,
            content_policy: self.content_policies.get(index).copied().flatten()?,
        })
    }

    pub(crate) fn bulk_window(&self, index: usize) -> Option<BootMemoryImportBulkWindowRecord> {
        self.bulk_windows.get(index).copied().flatten()
    }

    fn stream_word_count(&self) -> Result<usize, BootMaterializerError> {
        expected_stream_words(
            self.root_count(),
            self.object_count(),
            self.resident_page_count(),
            self.bulk_buffer_window_count(),
        )
        .ok_or(BootMaterializerError::CapacityExceeded)
    }

    fn stream_words(&self, index: usize, output: &mut [u64]) -> Result<usize, BootMaterializerError> {
        let logical_words = self.stream_word_count()?;
        if index >= logical_words {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        if index < BOOT_MEMORY_IMPORT_HEADER_WORDS {
            let mut header = [0u64; BOOT_MEMORY_IMPORT_HEADER_WORDS];
            encode_boot_memory_import_header(self, logical_words, &mut header)?;
            let count = output.len().min(header.len() - index);
            output[..count].copy_from_slice(&header[index..index + count]);
            return Ok(count);
        }

        let root_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        let roots_words = self
            .root_count()
            .checked_mul(root_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let relative = index - BOOT_MEMORY_IMPORT_HEADER_WORDS;
        if relative < roots_words {
            let ordinal = relative / root_record_words;
            let field = relative % root_record_words;
            return encode_stream_record_words(
                1,
                ordinal,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
                field,
                output,
                |payload| encode_boot_memory_import_root(self.root(ordinal), payload),
            );
        }

        let object_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        let objects_words = self
            .object_count()
            .checked_mul(object_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let relative = relative - roots_words;
        if relative < objects_words {
            let ordinal = relative / object_record_words;
            let field = relative % object_record_words;
            return encode_stream_record_words(
                2,
                ordinal,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
                field,
                output,
                |payload| encode_boot_memory_import_object(self.object(ordinal), payload),
            );
        }

        let page_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        let relative = relative - objects_words;
        let pages_words = self
            .resident_page_count()
            .checked_mul(page_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        if relative < pages_words {
            let ordinal = relative / page_record_words;
            let field = relative % page_record_words;
            return encode_stream_record_words(
                3,
                ordinal,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
                field,
                output,
                |payload| encode_boot_memory_import_page(self.page(ordinal), payload),
            );
        }

        let relative = relative - pages_words;
        let bulk_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS;
        let ordinal = relative / bulk_record_words;
        let field = relative % bulk_record_words;
        encode_stream_record_words(
            4,
            ordinal,
            BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
            field,
            output,
            |payload| encode_boot_memory_import_bulk_window(self.bulk_window(ordinal), payload),
        )
    }

    #[cfg(test)]
    fn stream_word(&self, index: usize) -> Result<u64, BootMaterializerError> {
        let logical_words = self.stream_word_count()?;
        if index >= logical_words {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        if index < BOOT_MEMORY_IMPORT_HEADER_WORDS {
            let mut header = [0u64; BOOT_MEMORY_IMPORT_HEADER_WORDS];
            encode_boot_memory_import_header(self, logical_words, &mut header)?;
            return Ok(header[index]);
        }

        let root_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        let roots_words = self
            .root_count()
            .checked_mul(root_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let relative = index - BOOT_MEMORY_IMPORT_HEADER_WORDS;
        if relative < roots_words {
            let ordinal = relative / root_record_words;
            let field = relative % root_record_words;
            return encode_stream_record_word(
                1,
                ordinal,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
                field,
                |payload| encode_boot_memory_import_root(self.root(ordinal), payload),
            );
        }

        let object_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        let objects_words = self
            .object_count()
            .checked_mul(object_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let relative = relative - roots_words;
        if relative < objects_words {
            let ordinal = relative / object_record_words;
            let field = relative % object_record_words;
            return encode_stream_record_word(
                2,
                ordinal,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
                field,
                |payload| encode_boot_memory_import_object(self.object(ordinal), payload),
            );
        }

        let page_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        let relative = relative - objects_words;
        let pages_words = self
            .resident_page_count()
            .checked_mul(page_record_words)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        if relative < pages_words {
            let ordinal = relative / page_record_words;
            let field = relative % page_record_words;
            return encode_stream_record_word(
                3,
                ordinal,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
                field,
                |payload| encode_boot_memory_import_page(self.page(ordinal), payload),
            );
        }

        let relative = relative - pages_words;
        let bulk_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS;
        let ordinal = relative / bulk_record_words;
        let field = relative % bulk_record_words;
        encode_stream_record_word(
            4,
            ordinal,
            BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
            field,
            |payload| encode_boot_memory_import_bulk_window(self.bulk_window(ordinal), payload),
        )
    }

    fn canonical_transfer_digest(&self) -> Result<[u8; 32], BootMaterializerError> {
        let mut hasher = BootMemoryImportTransferHasher::new();
        let mut index = 0;
        let length = self.stream_word_count()?;
        let mut words = [0; BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        while index < length {
            let count = self.stream_words(index, &mut words)?;
            for word in &words[..count] {
                hasher.update_word(index, *word);
                index += 1;
            }
        }
        Ok(hasher.finalize())
    }
}

/// SYSTEM MM private import adapter 的 late-bound commit request。stream 已从 sealed window
/// 读取；这里不再次借出 materializer snapshot，只绑定 current Armed handoff 与 exact counts。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootMemoryImportCommitRequest {
    fact: crate::boot_memory_handoff::BootMemoryHandoffCommitFact,
    root_count: u32,
    object_count: u32,
    resident_page_count: u32,
    bulk_buffer_window_count: u32,
}

impl BootMemoryImportCommitRequest {
    pub(crate) const fn fact(self) -> crate::boot_memory_handoff::BootMemoryHandoffCommitFact {
        self.fact
    }

    pub(crate) const fn root_count(self) -> u32 {
        self.root_count
    }

    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
    }

    pub(crate) const fn resident_page_count(self) -> u32 {
        self.resident_page_count
    }

    pub(crate) const fn bulk_buffer_window_count(self) -> u32 {
        self.bulk_buffer_window_count
    }
}

/// Trusted SYSTEM MM adapter 完成 private candidate staging 后交回 kernel 的一次性计划。
///
/// 该 token 固定 exact late-bound request，允许 Ready composite 在永久关闭 import window
/// 与 HiveBase scrub 的可重试阶段跨调用保存它。它不进入 ABI、不授予任何对象访问权，也不能
/// 由 MM payload 构造；最终只能回到同一个 trusted gateway 做不可失败的 publish。
#[must_use = "a prepared MM import must be committed or retired with its boot generation"]
#[derive(Debug)]
pub(crate) struct PreparedBootMemoryImport {
    request: BootMemoryImportCommitRequest,
}

#[derive(Debug)]
pub(crate) struct BootMemoryImportPrepareRetry {
    request: BootMemoryImportCommitRequest,
    status: KernelStatus,
}

#[derive(Debug)]
pub(crate) enum BootMemoryImportPrepareOutcome {
    Complete(PreparedBootMemoryImport),
    Retry(BootMemoryImportPrepareRetry),
}

impl PreparedBootMemoryImport {
    pub(crate) const fn from_trusted_gateway(request: BootMemoryImportCommitRequest) -> Self {
        Self { request }
    }

    pub(crate) const fn request(&self) -> BootMemoryImportCommitRequest {
        self.request
    }
}

impl BootMemoryImportPrepareOutcome {
    pub(crate) fn unavailable_before_staging(request: BootMemoryImportCommitRequest) -> Self {
        Self::Retry(BootMemoryImportPrepareRetry {
            request,
            status: KernelStatus::ResourceExhausted,
        })
    }
}

/// SYSTEM MM private import adapter。`PreparedImport` 必须 move-only；prepare Err 必须已经
/// 撤销任何私有 staging，prepare Ok 后 commit 必须不可失败。
pub(crate) trait BootMemoryImportGateway {
    fn prepare_import(
        &mut self,
        request: BootMemoryImportCommitRequest,
    ) -> Result<BootMemoryImportPrepareOutcome, KernelStatus>;

    fn commit_import(&mut self, prepared: PreparedBootMemoryImport);

    /// Consume the exact unpublished candidate after its generation's terminal owner gate.
    /// No registry publication or recoverable operation is permitted in this tail.
    fn retire_import(&mut self, prepared: PreparedBootMemoryImport);
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BootResidentScrubOutcome {
    Complete(ScrubbedResidentReceipt),
    Retry(BootResidentScrubRetry),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct BootResidentScrubRetry {
    request: ResidentScrubRequest,
    status: KernelStatus,
}

impl BootResidentScrubRetry {
    pub(crate) const fn from_uncertain_transport(request: ResidentScrubRequest) -> Self {
        Self {
            request,
            status: KernelStatus::WouldBlock,
        }
    }

    pub(crate) const fn request(&self) -> ResidentScrubRequest {
        self.request
    }

    pub(crate) const fn status(&self) -> KernelStatus {
        self.status
    }
}

impl BootResidentScrubOutcome {
    #[cfg(test)]
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        match self {
            Self::Complete(receipt) => receipt.page(),
            Self::Retry(_) => panic!("retry has no scrub receipt"),
        }
    }

    #[cfg(test)]
    pub(crate) const fn backing_operation(&self) -> u64 {
        match self {
            Self::Complete(receipt) => receipt.backing_operation(),
            Self::Retry(_) => panic!("retry has no scrub receipt"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootMaterializerRetryStage {
    ImportPrepare,
    ResidentScrub,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BootMaterializerCommitOutcome {
    Committed,
    Retry {
        stage: BootMaterializerRetryStage,
        status: KernelStatus,
    },
}

struct PreparedMmReadyClosedPlans {
    handoff: PreparedBootMemoryHandoffCommit,
    memory_control: PreparedMemoryControlActivation,
}

struct PreparedMmReadyAdmission {
    handoff: PreparedBootMemoryHandoffCommit,
    memory_control: PreparedMemoryControlActivation,
    request: BootMemoryImportCommitRequest,
    start: StartFact,
    presented_handoff: ObjectRef,
}

// Admission plans have no release-on-drop effects. Their initialized fields are borrowed
// in place and moved only on Closed; early rejection/retry simply discards the observations.
const _: () = assert!(!core::mem::needs_drop::<PreparedMmReadyAdmission>());

enum MmReadyPrecloseOutcome {
    Closed,
    Retry(BootMaterializerCommitOutcome),
}

fn require_scrub_complete(
    outcome: BootResidentScrubOutcome,
) -> Result<ScrubbedResidentReceipt, BootMaterializerError> {
    // Non-Ready rollback paths deliberately collapse a retry into the current operation's
    // failure. Only the MM Ready composite projects this typed outcome into a caller retry.
    match outcome {
        BootResidentScrubOutcome::Complete(receipt) => Ok(receipt),
        BootResidentScrubOutcome::Retry(retry) => {
            Err(BootMaterializerError::AuthorityRejected(retry.status()))
        }
    }
}

/// Short-lived owner admission for the same gate that finalizes every root. The original
/// Armed/Prepared bindings may be consumed by MM's HandleTable close only while this plan is
/// retained; the materializer registry is then retired, without manufacturing an import fact.
/// A failed MM retains only its original termination binding and grants no producer close admission.
#[must_use = "terminal registry retirement must follow the jointly prepared root final wave"]
pub(crate) struct PreparedBootRegistryRetirement {
    registry: BootObjectRegistryReceipt,
    started_mm: Option<(
        crate::boot_memory_handoff::BootMemoryHandoffArmedFact,
        ObjectRef,
    )>,
    termination: TerminationFact,
    mm_root_index: u32,
    prepared_import: Option<BootMemoryImportCommitRequest>,
}

impl PreparedBootRegistryRetirement {
    pub(crate) const fn started_mm(
        &self,
    ) -> Option<(
        crate::boot_memory_handoff::BootMemoryHandoffArmedFact,
        ObjectRef,
    )> {
        self.started_mm
    }
    pub(crate) const fn termination(&self) -> TerminationFact {
        self.termination
    }
    pub(crate) const fn mm_root_index(&self) -> u32 {
        self.mm_root_index
    }
}

/// Single-generation owner of the pre-handoff MemoryObject namespace.
///
/// Root commits are canonical (`root_index` order, then `mapping_index` order), so local identity
/// allocation is deterministic without deriving an identity from either index. Its final
/// successful operation transfers the complete verified registry through the typed MM handoff and
/// retires every materializer-owned shadow fact; the originating lifecycle, VM and resident
/// authorities continue to own the mechanism truth.
#[must_use = "a boot materializer must be transferred or explicitly rolled back"]
pub(crate) struct BootRootMaterializer<
    const OBJECTS: usize = MAX_BOOT_MEMORY_OBJECTS,
    const PAGES: usize = MAX_BOOT_RESIDENT_PAGES,
    const IMPORT_PAGES: usize = MAX_BOOT_IMPORT_WINDOW_PAGES,
> {
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
    source_boot_attempt: u64,
    source_timebase_frequency: u64,
    source_physical_slot_generation: u64,
    source_m1_local_identity: Option<shared::boot_bundle::M1LocalSourceIdentity>,
    source_lease_epoch: u64,
    phase: BootMaterializerPhase,
    root_launch_capacity: [MaybeUninit<PreparedBootLaunchCapacity>; MAX_BOOT_ROOTS],
    root_launch_drafts: [MaybeUninit<BootRootLaunchDraft>; MAX_BOOT_ROOTS],
    /// Locally minted package identity is meaningful only together with this exact
    /// `(BootRoot subject, SYSTEM workspace)` and never comes from a disk integer.
    root_contexts: [Option<BoundExecutionContext>; MAX_BOOT_ROOTS],
    root_address_spaces: [Option<AddressSpaceId>; MAX_BOOT_ROOTS],
    owned_address_space_count: usize,
    reserved_launch_count: usize,
    drafted_launch_count: usize,
    mapping_phases: [BootMappingJournalPhase; OBJECTS],
    mapping_tokens: [MaybeUninit<PreparedMappingSlot>; OBJECTS],
    prepared_mapping_tokens: [MaybeUninit<PreparedInitialMapping>; OBJECTS],
    mapping_removal_tokens: [MaybeUninit<PreparedInitialMappingRemoval>; OBJECTS],
    mapping_address_spaces: [Option<AddressSpaceId>; OBJECTS],
    mapping_records: [Option<MappingRecord>; OBJECTS],
    initial_view_tokens: [MaybeUninit<InitialViewToken<MAX_LAYOUT_MAPPINGS>>; MAX_BOOT_ROOTS],
    initial_view_token_count: usize,
    page_phases: [BootPageJournalPhase; PAGES],
    page_locations: [Option<BootPageLocation>; PAGES],
    resident_tokens: [MaybeUninit<PreparedResidentSlot>; PAGES],
    acquired_backing_tokens: [MaybeUninit<BootResidentBackingReceipt>; PAGES],
    leaf_tokens: [MaybeUninit<vm::PreparedLeafReservation>; PAGES],
    materializing_tokens: [MaybeUninit<MaterializingResidentPage>; PAGES],
    prepared_page_maps: [MaybeUninit<vm::PreparedPageMap>; PAGES],
    prepared_page_unmaps: [MaybeUninit<vm::PreparedPageUnmap>; PAGES],
    resident_install_tokens: [MaybeUninit<PreparedResidentInstall>; PAGES],
    resident_release_tokens: [MaybeUninit<PreparedResidentRelease>; PAGES],
    prepared_scrub_tokens: [MaybeUninit<ScrubbedResidentReceipt>; PAGES],
    resident_claims: [Option<BootResidentClaims>; PAGES],
    content_policies: [Option<BootResidentContentPolicy>; PAGES],
    live_page_facts: [Option<BootResidentPageFact>; PAGES],
    reserved_mapping_count: usize,
    reserved_page_count: usize,
    next_capacity_root_index: u32,
    next_backing_page: usize,
    next_content_page: usize,
    rollback_released_objects: u32,
    rollback_released_mappings: u32,
    rollback_released_pages: u64,
    rollback_released_root_launches: u32,
    rollback_released_address_spaces: u32,
    rollback_digest_state: [u8; 32],
    root_layout_digests: [Option<[u8; 32]>; MAX_BOOT_ROOTS],
    root_layout_generations: [Option<u32>; MAX_BOOT_ROOTS],
    root_layout_windows: [Option<(u64, u64)>; MAX_BOOT_ROOTS],
    root_initial_sp_offsets: [Option<u64>; MAX_BOOT_ROOTS],
    root_entropy_quality: [Option<u32>; MAX_BOOT_ROOTS],
    root_import_windows: [Option<(u64, u64)>; MAX_BOOT_ROOTS],
    import_window: BootImportWindowAuthority<IMPORT_PAGES>,
    import_window_projection: Option<crate::lifecycle::BootImportWindowProjection>,
    import_build_cursor: BootImportBuildCursor,
    rejected_import_backing: Option<BootTransportBackingReceipt>,
    prepared_mm_import: Option<PreparedBootMemoryImport>,
    root_layout_seals: [Option<InitialLayoutSeal>; MAX_BOOT_ROOTS],
    root_seal_digests: [Option<[u8; 32]>; MAX_BOOT_ROOTS],
    root_fault_rollbacks:
        [Option<UnpublishedFaultRollbackFact<MAX_LAYOUT_MAPPINGS>>; MAX_BOOT_ROOTS],
    root_initial_handle_deadlines: [[Option<Deadline>; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    initial_handles: [Option<PreparedBootInitialHandle>; MAX_BOOT_INITIAL_HANDLES],
    initial_handle_objects: [Option<ObjectRef>; MAX_BOOT_INITIAL_HANDLES],
    root_initial_handle_snapshots: [Option<HandleTableSnapshotId>; MAX_BOOT_ROOTS],
    prepared_initial_handle_count: usize,
    endpoint_journal: [Option<BootEndpointJournal>; MAX_BOOT_INITIAL_HANDLES],
    endpoint_count: usize,
    object_registry_receipt: Option<BootObjectRegistryReceipt>,
    objects: [Option<BootMemoryObjectRecord>; OBJECTS],
    bulk_windows: [Option<BootMemoryImportBulkWindowRecord>; OBJECTS],
    bulk_window_count: usize,
    root_scopes: [Option<SecurityScopeId>; MAX_BOOT_ROOTS],
    root_receipts: [Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    next_root_index: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
    next_package_instance_id: u64,
}

impl<const OBJECTS: usize, const PAGES: usize, const IMPORT_PAGES: usize> Drop
    for BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>
{
    fn drop(&mut self) {
        debug_assert_eq!(
            self.phase,
            BootMaterializerPhase::Retired,
            "dropping a live boot materializer would strand authority reservations"
        );
    }
}

impl<const OBJECTS: usize, const PAGES: usize, const IMPORT_PAGES: usize>
    BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>
{
    /// Gate-1 observer only. StartFact truth remains in lifecycle and the ledger; this phase
    /// check proves the materializer did not stop before PM StartCommit.
    pub(crate) fn pm_started(&self) -> bool {
        self.phase == BootMaterializerPhase::PmStarted
    }

    /// The formal scheduler may still be executing PM after MM StartCommit and before the next
    /// child-permit wait blocks.  This observer does not claim MM Ready or handoff consumption.
    pub(crate) fn pm_current_runtime_open(&self) -> bool {
        matches!(
            self.phase,
            BootMaterializerPhase::PmStarted | BootMaterializerPhase::MmStarted
        )
    }

    pub(crate) fn mm_started(&self) -> bool {
        self.phase == BootMaterializerPhase::MmStarted
    }

    /// Read-only observer for the exact terminal MM StartCommit cleanup state.  It carries no
    /// authority by itself; the ledger and lifecycle termination facts must be checked with it.
    pub(crate) fn mm_start_failed(&self) -> bool {
        self.phase == BootMaterializerPhase::MmStartFailed
    }

    /// Gate-1's sole recoverable post-Frozen StartCommit failure reaches this exact local phase.
    /// The phase is only an observer: lifecycle and ledger facts remain the authoritative proof.
    pub(crate) fn pm_start_failed(&self) -> bool {
        self.phase == BootMaterializerPhase::PmStartFailed
    }

    /// Whether rollback still owns only the pre-publication capacity/materialization journal.
    /// Once initial views or pages are published, callers must use the typed D130 path instead.
    pub(crate) const fn requires_prepublication_abort(&self) -> bool {
        matches!(
            self.phase,
            BootMaterializerPhase::LifecycleCapacityOpen
                | BootMaterializerPhase::CapacityOpen
                | BootMaterializerPhase::CapacityFailed
                | BootMaterializerPhase::ObjectRegistryOpen
                | BootMaterializerPhase::ObjectsComplete
                | BootMaterializerPhase::MappingsPrepared
                | BootMaterializerPhase::BackingMaterializing
                | BootMaterializerPhase::BackingsComplete
                | BootMaterializerPhase::InstallPreparing
                | BootMaterializerPhase::InstallPrepared
                | BootMaterializerPhase::MaterializationFailed
        )
    }

    /// Initialize directly into caller-owned storage to avoid a large boot-stack return value.
    pub(crate) fn init_from_transaction(
        out: &mut MaybeUninit<Self>,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        let generation = transaction.generation();
        let blueprint = transaction.blueprint();
        let source_lease = transaction
            .source_lease()
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        let source_lease_epoch = source_lease.source_lease_epoch();
        let source_timebase_frequency = transaction.boot_clock_frequency()
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        validate_blueprint_capacity::<OBJECTS, PAGES>(generation, blueprint)?;
        let rollback_digest_state = rollback_digest_seed(
            generation,
            blueprint.bundle_digest,
            source_lease.m1_local_source(),
        );

        let this = out.as_mut_ptr();
        // SAFETY: every field is written exactly once and no reference to `Self` is formed until
        // all writes complete. Validation above is effect-free, so the error path leaves `out`
        // uninitialized rather than partially live.
        unsafe {
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).blueprint).write(blueprint);
            core::ptr::addr_of_mut!((*this).source_boot_attempt).write(source_lease.boot_attempt());
            core::ptr::addr_of_mut!((*this).source_timebase_frequency).write(source_timebase_frequency);
            core::ptr::addr_of_mut!((*this).source_physical_slot_generation)
                .write(source_lease.physical_slot_generation());
            core::ptr::addr_of_mut!((*this).source_lease_epoch).write(source_lease_epoch);
            core::ptr::addr_of_mut!((*this).source_m1_local_identity)
                .write(source_lease.m1_local_source());
            core::ptr::addr_of_mut!((*this).phase)
                .write(BootMaterializerPhase::LifecycleCapacityOpen);
            write_uninit(core::ptr::addr_of_mut!((*this).root_launch_capacity));
            write_uninit(core::ptr::addr_of_mut!((*this).root_launch_drafts));
            write_repeated(core::ptr::addr_of_mut!((*this).root_contexts), None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_address_spaces), None);
            core::ptr::addr_of_mut!((*this).owned_address_space_count).write(0);
            core::ptr::addr_of_mut!((*this).reserved_launch_count).write(0);
            core::ptr::addr_of_mut!((*this).drafted_launch_count).write(0);
            write_repeated(
                core::ptr::addr_of_mut!((*this).mapping_phases),
                BootMappingJournalPhase::Empty,
            );
            write_uninit(core::ptr::addr_of_mut!((*this).mapping_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).prepared_mapping_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).mapping_removal_tokens));
            write_repeated(
                core::ptr::addr_of_mut!((*this).mapping_address_spaces),
                None,
            );
            write_repeated(core::ptr::addr_of_mut!((*this).mapping_records), None);
            write_uninit(core::ptr::addr_of_mut!((*this).initial_view_tokens));
            core::ptr::addr_of_mut!((*this).initial_view_token_count).write(0);
            write_repeated(
                core::ptr::addr_of_mut!((*this).page_phases),
                BootPageJournalPhase::Empty,
            );
            write_repeated(core::ptr::addr_of_mut!((*this).page_locations), None);
            write_uninit(core::ptr::addr_of_mut!((*this).resident_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).acquired_backing_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).leaf_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).materializing_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).prepared_page_maps));
            write_uninit(core::ptr::addr_of_mut!((*this).prepared_page_unmaps));
            write_uninit(core::ptr::addr_of_mut!((*this).resident_install_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).resident_release_tokens));
            write_uninit(core::ptr::addr_of_mut!((*this).prepared_scrub_tokens));
            write_repeated(core::ptr::addr_of_mut!((*this).resident_claims), None);
            write_repeated(core::ptr::addr_of_mut!((*this).content_policies), None);
            write_repeated(core::ptr::addr_of_mut!((*this).live_page_facts), None);
            core::ptr::addr_of_mut!((*this).reserved_mapping_count).write(0);
            core::ptr::addr_of_mut!((*this).reserved_page_count).write(0);
            core::ptr::addr_of_mut!((*this).next_capacity_root_index).write(0);
            core::ptr::addr_of_mut!((*this).next_backing_page).write(0);
            core::ptr::addr_of_mut!((*this).next_content_page).write(0);
            core::ptr::addr_of_mut!((*this).rollback_released_objects).write(0);
            core::ptr::addr_of_mut!((*this).rollback_released_mappings).write(0);
            core::ptr::addr_of_mut!((*this).rollback_released_pages).write(0);
            core::ptr::addr_of_mut!((*this).rollback_released_root_launches).write(0);
            core::ptr::addr_of_mut!((*this).rollback_released_address_spaces).write(0);
            core::ptr::addr_of_mut!((*this).rollback_digest_state).write(rollback_digest_state);
            write_repeated(core::ptr::addr_of_mut!((*this).root_layout_digests), None);
            write_repeated(
                core::ptr::addr_of_mut!((*this).root_layout_generations),
                None,
            );
            write_repeated(core::ptr::addr_of_mut!((*this).root_layout_windows), None);
            write_repeated(
                core::ptr::addr_of_mut!((*this).root_initial_sp_offsets),
                None,
            );
            write_repeated(core::ptr::addr_of_mut!((*this).root_entropy_quality), None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_import_windows), None);
            BootImportWindowAuthority::init_in_place(
                &mut *core::ptr::addr_of_mut!((*this).import_window)
                    .cast::<MaybeUninit<BootImportWindowAuthority<IMPORT_PAGES>>>(),
            );
            core::ptr::addr_of_mut!((*this).import_window_projection).write(None);
            core::ptr::addr_of_mut!((*this).import_build_cursor)
                .write(BootImportBuildCursor::Inactive);
            core::ptr::addr_of_mut!((*this).rejected_import_backing).write(None);
            core::ptr::addr_of_mut!((*this).prepared_mm_import).write(None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_layout_seals), None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_seal_digests), None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_fault_rollbacks), None);
            write_repeated(
                core::ptr::addr_of_mut!((*this).root_initial_handle_deadlines),
                [None; MAX_INITIAL_HANDLE_ENTRIES],
            );
            write_none(core::ptr::addr_of_mut!((*this).initial_handles));
            write_repeated(
                core::ptr::addr_of_mut!((*this).initial_handle_objects),
                None,
            );
            write_repeated(
                core::ptr::addr_of_mut!((*this).root_initial_handle_snapshots),
                None,
            );
            core::ptr::addr_of_mut!((*this).prepared_initial_handle_count).write(0);
            write_repeated(core::ptr::addr_of_mut!((*this).endpoint_journal), None);
            core::ptr::addr_of_mut!((*this).endpoint_count).write(0);
            core::ptr::addr_of_mut!((*this).object_registry_receipt).write(None);
            write_repeated(core::ptr::addr_of_mut!((*this).objects), None);
            write_repeated(core::ptr::addr_of_mut!((*this).bulk_windows), None);
            core::ptr::addr_of_mut!((*this).bulk_window_count).write(0);
            write_repeated(core::ptr::addr_of_mut!((*this).root_scopes), None);
            write_repeated(core::ptr::addr_of_mut!((*this).root_receipts), None);
            core::ptr::addr_of_mut!((*this).object_count).write(0);
            core::ptr::addr_of_mut!((*this).next_root_index).write(0);
            core::ptr::addr_of_mut!((*this).next_mapping_id).write(1);
            core::ptr::addr_of_mut!((*this).next_security_scope_id).write(1);
            core::ptr::addr_of_mut!((*this).next_package_instance_id).write(1);
        }
        Ok(())
    }

    /// 在任何 mapping/resident/page 预留前，按 canonical root 顺序占住 exact
    /// Process/Thread/StartPermit/LaunchAuthority、InitialHandleTable 与 production
    /// publication 容量。AddressSpace 由 materializer 接管，失败后也必须随整代回滚。
    pub(crate) fn owns_address_space(&self, space: ObjectRef) -> bool {
        let Some(address_space) = AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
        else {
            return false;
        };
        self.root_address_spaces[..self.owned_address_space_count].contains(&Some(address_space))
    }

    pub(crate) fn reserve_root_lifecycle_capacity<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        space: ObjectRef,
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
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::LifecycleCapacityOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;
        if root_index != self.owned_address_space_count
            || root_index >= self.blueprint.root_count as usize
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let root = transaction
            .root(root_index)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        let expected = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if root.blueprint != expected
            || root.blueprint.root_index != root_index as u32
            || root.blueprint.role.raw() != root.root_role_id
            || root.initial_handles.header().entry_count != root.blueprint.initial_handle_count
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
            .ok_or(BootMaterializerError::InvalidLayout)?;
        if self.root_address_spaces[..self.owned_address_space_count].contains(&Some(address_space))
            || lifecycle
                .address_space_phase(space)
                .map_err(BootMaterializerError::AuthorityRejected)?
                != AddressSpacePhase::Building
        {
            return Err(BootMaterializerError::InvalidLayout);
        }
        let workspace = WorkspaceId::new(root.execution_context.system_workspace_id)
            .ok_or(BootMaterializerError::InvalidContext)?;
        let package_instance = PackageInstanceId::new(self.next_package_instance_id)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        let next_package_instance_id = self
            .next_package_instance_id
            .checked_add(1)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;

        if root_index == 0 {
            let required = self.blueprint.requirements.launch_authority_slots()
                .ok_or(BootMaterializerError::AuthorityRejected(KernelStatus::ResourceExhausted))?;
            lifecycle.preflight_boot_launch_authority_capacity(required)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        let mut issuer_profile = None;
        for handle_index in 0..root.blueprint.initial_handle_count as usize {
            let approval = transaction.initial_handle_approval(root_index, handle_index)
                .map_err(|_| BootMaterializerError::WrongTransaction)?;
            if let Some(profile) = approval.system_issuer_profile() {
                if issuer_profile.replace(profile).is_some() {
                    return Err(BootMaterializerError::WrongRoot);
                }
            }
        }

        // 从这一行起，materializer 已接管 exact Building AS；即使后续 authority
        // reserve 失败，也不把 AS 所有权退回给调用方，而是只允许整代 abort。
        self.root_address_spaces[root_index] = Some(address_space);
        self.owned_address_space_count += 1;
        let prepared = match lifecycle.reserve_boot_root_launch_capacity(
            space,
            self.generation,
            root.blueprint.role,
            root.blueprint.initial_handle_count,
        ) {
            Ok(prepared) => prepared,
            Err(status) => {
                self.phase = BootMaterializerPhase::CapacityFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        debug_assert_eq!(prepared.address_space(), address_space);
        let context = BoundExecutionContext {
            subject: ExecutionSubject::BootRoot {
                generation: self.generation,
                role: root.blueprint.role,
            },
            workspace: WorkspaceGeneration {
                workspace,
                generation: root.execution_context.workspace_generation,
            },
            package_instance,
            process: prepared.process(),
        };
        self.next_package_instance_id = next_package_instance_id;
        self.root_contexts[root_index] = Some(context);
        self.root_launch_capacity[root_index].write(prepared);
        self.reserved_launch_count += 1;
        if let Some(profile) = issuer_profile {
            // The journal owns the root token before this additional reservation can fail.
            let prepared = unsafe { self.root_launch_capacity[root_index].assume_init_mut() };
            if let Err(status) = lifecycle.reserve_boot_system_launch_issuer_capacity(
                prepared, profile.child_ceiling,
            ) {
                self.phase = BootMaterializerPhase::CapacityFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        }
        if self.reserved_launch_count == self.blueprint.root_count as usize {
            debug_assert_eq!(self.owned_address_space_count, self.reserved_launch_count);
            self.phase = BootMaterializerPhase::CapacityOpen;
        }
        Ok(())
    }

    /// Reserve one root's exact lifecycle/resident/VM capacity in canonical order. Every
    /// successful token is moved directly into this materializer's fixed-capacity journal; no
    /// aggregate free-count receipt is created. An authority failure terminally closes the
    /// prepare path, leaving all earlier tokens owned by the journal for whole-generation abort.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reserve_root_capacity<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        layout: &BootRootLayoutPlan,
        space: ObjectRef,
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
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::CapacityOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        if self.require_transaction(transaction).is_err()
            || root_index as u32 != self.next_capacity_root_index
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let root = transaction
            .root(root_index)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        let expected = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let expected_space = crate::lifecycle::AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
            .ok_or(BootMaterializerError::InvalidLayout)?;
        if root.blueprint != expected
            || root.blueprint.root_index != root_index as u32
            || root.image_plan.header().mapping_count != root.blueprint.mapping_count
            || layout.generation() != self.generation
            || layout.root_index() != root.blueprint.root_index
            || layout.role() != root.blueprint.role
            || layout.address_space() != expected_space
            || layout.layout_generation() == 0
            || self.root_address_spaces[root_index] != Some(expected_space)
            || self.reserved_launch_count != self.blueprint.root_count as usize
        {
            return Err(BootMaterializerError::InvalidLayout);
        }
        let expected_import_window = if root_index as u32 == self.blueprint.mm_root_index {
            let (_, mapped_bytes) = self.import_stream_sizes()?;
            let (gva, bytes) = layout
                .import_window()
                .ok_or(BootMaterializerError::InvalidLayout)?;
            if bytes != mapped_bytes || vm::validate_page_range(gva, bytes).is_err() {
                return Err(BootMaterializerError::InvalidLayout);
            }
            Some((gva, bytes))
        } else {
            if layout.import_window().is_some() {
                return Err(BootMaterializerError::InvalidLayout);
            }
            None
        };

        let root_mapping_count = root.blueprint.mapping_count as usize;
        let root_page_count = usize::try_from(root.blueprint.resident_pages())
            .map_err(|_| BootMaterializerError::CapacityExceeded)?;
        let final_mapping_count = self
            .reserved_mapping_count
            .checked_add(root_mapping_count)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let final_page_count = self
            .reserved_page_count
            .checked_add(root_page_count)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        if final_mapping_count > OBJECTS
            || final_mapping_count > self.blueprint.requirements.mapping_records as usize
            || final_page_count > PAGES
            || final_page_count > self.blueprint.requirements.resident_pages() as usize
        {
            return Err(BootMaterializerError::CapacityExceeded);
        }

        // Freeze every fallible layout/range conversion before the first authority mutation.
        // The second loop consumes only this checked local projection and real reservation calls.
        let mut placements = [None; MAX_ROOT_IMAGE_MAPPINGS];
        let mut verified_pages = 0usize;
        for mapping_index in 0..root_mapping_count {
            let placed = layout
                .mapping(mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            let signed = root
                .image_plan
                .mapping(mapping_index)
                .map_err(|_| BootMaterializerError::WrongRoot)?;
            if placed.mapping_index() != mapping_index as u32 || placed.mapping() != signed {
                return Err(BootMaterializerError::InvalidLayout);
            }
            vm::validate_page_range(placed.base(), signed.memory_bytes)
                .map_err(|_| BootMaterializerError::InvalidLayout)?;
            let pages = usize::try_from(signed.memory_bytes / ROOT_PAGE_BYTES)
                .map_err(|_| BootMaterializerError::CapacityExceeded)?;
            verified_pages = verified_pages
                .checked_add(pages)
                .ok_or(BootMaterializerError::CapacityExceeded)?;
            placements[mapping_index] = Some(placed);
        }
        if verified_pages != root_page_count {
            return Err(BootMaterializerError::InvalidLayout);
        }

        for mapping_index in 0..root_mapping_count {
            let placed: BootMappingPlacement =
                placements[mapping_index].expect("preflight fixed canonical placement prefix");
            let signed = placed.mapping();

            let mapping_slot = match lifecycle.reserve_initial_mapping_slot(space, mapping_index) {
                Ok(token) => token,
                Err(status) => {
                    self.phase = BootMaterializerPhase::CapacityFailed;
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            };
            debug_assert_eq!(mapping_slot.address_space(), layout.address_space());
            let mapping_journal = self.reserved_mapping_count;
            self.mapping_tokens[mapping_journal].write(mapping_slot);
            self.mapping_phases[mapping_journal] = BootMappingJournalPhase::CapacityReserved;
            self.reserved_mapping_count += 1;

            let page_count = (signed.memory_bytes / ROOT_PAGE_BYTES) as usize;
            let perms = vm::PagePerms {
                read: signed.permissions.read(),
                write: signed.permissions.write(),
                execute: signed.permissions.execute(),
            };
            for page_index in 0..page_count {
                let identity = BootResidentPageIdentity::new(
                    self.generation,
                    self.source_lease_epoch,
                    root_index as u32,
                    mapping_index as u32,
                    page_index as u32,
                )
                .expect("preflight bounded every page ordinal and fixed non-zero provenance");
                let resident_slot = match resident.reserve_boot_page(identity) {
                    Ok(token) => token,
                    Err(status) => {
                        self.phase = BootMaterializerPhase::CapacityFailed;
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                let gva = placed.base() + page_index as u64 * ROOT_PAGE_BYTES;
                // SAFETY: mapping_journal was initialized above and its phase remains Reserved
                // until whole-generation commit or reverse abort consumes the token.
                let mapping_token =
                    unsafe { self.mapping_tokens[mapping_journal].assume_init_ref() };
                let leaf = match lifecycle.reserve_initial_mapping_leaf(
                    mapping_token,
                    gva,
                    resident_slot.page(),
                    perms,
                ) {
                    Ok(token) => token,
                    Err(status) => {
                        resident.abort_reserved_boot_page(resident_slot);
                        self.phase = BootMaterializerPhase::CapacityFailed;
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                let page_journal = self.reserved_page_count;
                self.resident_tokens[page_journal].write(resident_slot);
                self.leaf_tokens[page_journal].write(leaf);
                self.page_locations[page_journal] = Some(BootPageLocation {
                    object_slot: u32::try_from(mapping_journal)
                        .expect("boot mapping profile is bounded by the signed u32 ceiling"),
                    root_index: root_index as u32,
                    mapping_index: mapping_index as u32,
                    page_index: page_index as u32,
                    gva,
                });
                self.page_phases[page_journal] = BootPageJournalPhase::CapacityReserved;
                self.reserved_page_count += 1;
            }
        }

        debug_assert_eq!(self.reserved_mapping_count, final_mapping_count);
        debug_assert_eq!(self.reserved_page_count, final_page_count);
        self.root_layout_digests[root_index] = Some(layout.placement_digest());
        self.root_layout_generations[root_index] = Some(layout.layout_generation());
        self.root_layout_windows[root_index] =
            Some((layout.layout_window_start(), layout.layout_window_end()));
        self.root_initial_sp_offsets[root_index] = Some(layout.initial_sp_offset());
        self.root_entropy_quality[root_index] = Some(layout.entropy_quality());
        self.root_import_windows[root_index] = expected_import_window;
        self.next_capacity_root_index += 1;
        if self.next_capacity_root_index == self.blueprint.root_count {
            debug_assert_eq!(
                self.reserved_mapping_count,
                self.blueprint.requirements.mapping_records as usize
            );
            debug_assert_eq!(
                self.reserved_page_count,
                self.blueprint.requirements.resident_pages() as usize
            );
            self.phase = BootMaterializerPhase::ObjectRegistryOpen;
        }
        Ok(())
    }

    /// Validate one exact root/source/layout/context without allocating an identity or changing
    /// registry state. Exact cross-domain capacity and the same placement digest must already be
    /// fixed in this materializer's journal.
    pub(crate) fn prepare_root(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        layout: &BootRootLayoutPlan,
    ) -> Result<PreparedBootRootObjects, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::ObjectRegistryOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        if transaction.generation() != self.generation || transaction.blueprint() != self.blueprint
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let root = transaction
            .root(root_index)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        if root.blueprint
            != self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?
            || root.blueprint.root_index != root_index as u32
            || root.blueprint.role.raw() != root.root_role_id
            || root.image_plan.header().mapping_count != root.blueprint.mapping_count
            || root.execution_context.root_role_id != root.root_role_id
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        if layout.generation() != self.generation
            || layout.root_index() != root.blueprint.root_index
            || layout.role() != root.blueprint.role
            || layout.layout_generation() == 0
            || self.root_layout_digests[root_index] != Some(layout.placement_digest())
        {
            return Err(BootMaterializerError::InvalidLayout);
        }
        let context =
            self.root_contexts[root_index].ok_or(BootMaterializerError::InvalidContext)?;
        validate_context(self.generation, root, context)?;

        let mut objects = [None; MAX_ROOT_IMAGE_MAPPINGS];
        for mapping_index in 0..root.blueprint.mapping_count as usize {
            let signed = root
                .image_plan
                .mapping(mapping_index)
                .map_err(|_| BootMaterializerError::WrongRoot)?;
            let placed = layout
                .mapping(mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            if placed.mapping_index() != mapping_index as u32 || placed.mapping() != signed {
                return Err(BootMaterializerError::InvalidLayout);
            }
            let source = match signed.kind {
                RootImageMappingKind::SealedImage | RootImageMappingKind::PrivateImage => {
                    let end = signed
                        .source_offset
                        .checked_add(signed.source_bytes)
                        .ok_or(BootMaterializerError::InvalidLayout)?;
                    if end > root.image_bytes.len() as u64 || signed.source_bytes == 0 {
                        return Err(BootMaterializerError::InvalidLayout);
                    }
                    BootMemoryObjectSource::RootImageSlice {
                        root_image_digest: root.blueprint.root_image_bytes_digest,
                        source_offset: signed.source_offset,
                        source_bytes: signed.source_bytes,
                    }
                }
                RootImageMappingKind::ZeroedPrivate | RootImageMappingKind::Stack => {
                    BootMemoryObjectSource::ZeroFill
                }
            };
            let (kind, share) = object_policy(signed.kind);
            objects[mapping_index] = Some(PreparedBootMemoryObject {
                mapping_index: mapping_index as u32,
                kind,
                share,
                security_class: signed.security_class,
                page_count: signed.memory_bytes / ROOT_PAGE_BYTES,
                base: placed.base(),
                size: signed.memory_bytes,
                read: signed.permissions.read(),
                write: signed.permissions.write(),
                execute: signed.permissions.execute(),
                alignment: signed.alignment,
                guard_low_size: signed.guard_low_bytes,
                guard_high_size: signed.guard_high_bytes,
                source,
            });
        }
        let digest = prepared_object_set_digest(
            self.generation,
            self.blueprint.bundle_digest,
            root.blueprint.root_index,
            root.blueprint.role,
            layout.layout_generation(),
            context,
            &objects,
        );
        Ok(PreparedBootRootObjects {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            root_index: root.blueprint.root_index,
            role: root.blueprint.role,
            layout_generation: layout.layout_generation(),
            context,
            mapping_count: root.blueprint.mapping_count,
            objects,
            digest,
        })
    }

    /// Commit the object-domain part after the outer materializer has committed all other exact
    /// capacity reservations. No fallible allocation or validation remains after preflight.
    pub(crate) fn commit_root(
        &mut self,
        prepared: PreparedBootRootObjects,
    ) -> Result<BootRootObjectReceipt, BootMaterializerError> {
        self.preflight_root_commit(&prepared)?;

        let first_object_slot = self.object_count as u32;
        let security_scope = SecurityScopeId::new(self.next_security_scope_id)
            .expect("preflight fixed non-zero security-scope namespace");
        let charge_owner = ChargeOwner {
            subject: prepared.context.subject,
            workspace: prepared.context.workspace.workspace,
            package_instance: prepared.context.package_instance,
        };
        for local in 0..prepared.mapping_count as usize {
            let object_plan =
                prepared.objects[local].expect("preflight fixed a complete canonical object plan");
            let slot = self.object_count;
            let object = MemoryObjectId::new(slot as u32, 1)
                .expect("preflight bounded slot and fixed non-zero generation");
            let mapping = MappingId::new(self.next_mapping_id)
                .expect("preflight fixed non-zero mapping namespace");
            self.objects[slot] = Some(BootMemoryObjectRecord {
                generation: prepared.generation,
                root_index: prepared.root_index,
                role: prepared.role,
                mapping_index: object_plan.mapping_index,
                object,
                mapping,
                mapping_generation: prepared.layout_generation,
                security_scope,
                security_class: object_plan.security_class,
                workspace: prepared.context.workspace.workspace,
                charge_owner,
                kind: object_plan.kind,
                share: object_plan.share,
                page_count: object_plan.page_count,
                base: object_plan.base,
                size: object_plan.size,
                read: object_plan.read,
                write: object_plan.write,
                execute: object_plan.execute,
                alignment: object_plan.alignment,
                guard_low_size: object_plan.guard_low_size,
                guard_high_size: object_plan.guard_high_size,
                source: object_plan.source,
            });
            self.object_count += 1;
            self.next_mapping_id += 1;
        }
        self.root_scopes[prepared.root_index as usize] = Some(security_scope);
        let receipt = BootRootObjectReceipt {
            generation: prepared.generation,
            root_index: prepared.root_index,
            role: prepared.role,
            security_scope,
            first_object_slot,
            object_count: prepared.mapping_count,
            object_set_digest: prepared.digest,
        };
        self.root_receipts[prepared.root_index as usize] = Some(receipt);
        self.next_root_index += 1;
        self.next_security_scope_id += 1;
        if self.next_root_index == self.blueprint.root_count {
            debug_assert_eq!(
                self.object_count,
                self.blueprint.requirements.memory_objects as usize
            );
            self.phase = BootMaterializerPhase::ObjectsComplete;
        }
        Ok(receipt)
    }

    pub(crate) fn complete_object_registry(
        &mut self,
    ) -> Result<BootObjectRegistryReceipt, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::ObjectsComplete
            || self.object_count != self.blueprint.requirements.memory_objects as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let registry_digest = object_registry_digest(
            self.generation,
            &self.blueprint,
            &self.objects,
            &self.root_receipts,
            self.object_count,
            self.next_mapping_id,
            self.next_security_scope_id,
        );
        let receipt = BootObjectRegistryReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            object_count: self.object_count as u32,
            root_count: self.blueprint.root_count,
            next_object_slot: self.object_count as u32,
            object_slot_generation_high_water: 1,
            next_mapping_id: self.next_mapping_id,
            next_security_scope_id: self.next_security_scope_id,
            registry_digest,
        };
        self.object_registry_receipt = Some(receipt);
        Ok(receipt)
    }

    /// Bind the completed object registry to the already-reserved canonical lifecycle slots.
    /// Every record is built and checked against its same-AS planned predecessors before the
    /// first slot changes state; the commit loop is therefore allocation-free and infallible.
    pub(crate) fn prepare_mapping_records<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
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
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::ObjectsComplete
            || self.object_count != self.reserved_mapping_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }

        let mut records = [None; OBJECTS];
        for index in 0..self.object_count {
            if self.mapping_phases[index] != BootMappingJournalPhase::CapacityReserved {
                self.phase = BootMaterializerPhase::CapacityFailed;
                return Err(BootMaterializerError::WrongPhase);
            }
            let object = self.objects[index].ok_or(BootMaterializerError::WrongPhase)?;
            records[index] = Some(mapping_record_from_object(object));
        }
        for index in 0..self.object_count {
            let record = records[index].expect("canonical object prefix produced every record");
            // SAFETY: CapacityReserved proves this exact token slot initialized and no commit has
            // started during the effect-free batch preflight.
            let token = unsafe { self.mapping_tokens[index].assume_init_ref() };
            let address_space = token.address_space();
            let planned = records[..index]
                .iter()
                .enumerate()
                .filter_map(|(prior, record)| {
                    // SAFETY: every prior mapping is still CapacityReserved in this preflight
                    // loop, so its token remains initialized and immovable.
                    let prior_token = unsafe { self.mapping_tokens[prior].assume_init_ref() };
                    (prior_token.address_space() == address_space)
                        .then_some(record.as_ref())
                        .flatten()
                });
            if let Err(status) =
                lifecycle.preflight_initial_mapping_record_with_planned(token, record, planned)
            {
                self.phase = BootMaterializerPhase::CapacityFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        }

        for index in 0..self.object_count {
            let record = records[index].expect("preflight fixed a complete record prefix");
            // SAFETY: full-batch preflight left every CapacityReserved token initialized; this
            // loop consumes each one exactly once and changes its phase immediately afterwards.
            let token = unsafe { self.mapping_tokens[index].assume_init_read() };
            let prepared = lifecycle.commit_initial_mapping_record(token, record);
            self.mapping_address_spaces[index] = Some(prepared.address_space());
            self.prepared_mapping_tokens[index].write(prepared);
            self.mapping_records[index] = Some(record);
            self.mapping_phases[index] = BootMappingJournalPhase::RecordPrepared;
        }
        self.phase = BootMaterializerPhase::MappingsPrepared;
        Ok(())
    }

    /// Project every canonical MappingRecord into the one kernel-owned initial view set for its
    /// root.  The resulting token is the only source from which initial resident installation may
    /// obtain a non-zero mapping epoch; no layout generation is carried across this boundary.
    pub(crate) fn prepare_initial_view_tokens<const THREADS: usize, const ADDRESS_SPACES: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::MappingsPrepared
            || self.initial_view_token_count != 0
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let root_count = self.blueprint.root_count as usize;
        // Purely inspect the complete canonical projection before touching the fault authority.
        // This keeps a partially prepared prefix from depending on scattered recovery branches.
        for root_index in 0..root_count {
            let address_space = self.root_address_space(root_index as u32)?;
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let mut count = 0usize;
            let mut previous_mapping = None;
            for index in 0..self.reserved_mapping_count {
                if self.mapping_address_spaces[index] != Some(address_space) {
                    continue;
                }
                if self.mapping_phases[index] != BootMappingJournalPhase::RecordPrepared {
                    return Err(BootMaterializerError::WrongPhase);
                }
                let record =
                    self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?;
                if previous_mapping.is_some_and(|previous| previous >= record.id.raw()) {
                    return Err(BootMaterializerError::InvalidLayout);
                }
                previous_mapping = Some(record.id.raw());
                count += 1;
            }
            if count == 0 || count > MAX_LAYOUT_MAPPINGS || root.role.raw() == 0 {
                return Err(if count > MAX_LAYOUT_MAPPINGS {
                    BootMaterializerError::CapacityExceeded
                } else {
                    BootMaterializerError::InvalidLayout
                });
            }
        }
        let mut prepared_count = 0usize;
        for root_index in 0..root_count {
            let address_space = self
                .root_address_space(root_index as u32)
                .expect("initial view preflight fixed every root address space");
            let mut views =
                [const { MaybeUninit::<KernelMappingView>::uninit() }; MAX_LAYOUT_MAPPINGS];
            let mut count = 0usize;
            for index in 0..self.reserved_mapping_count {
                if self.mapping_address_spaces[index] != Some(address_space) {
                    continue;
                }
                let record = self.mapping_records[index]
                    .expect("initial view preflight fixed every mapping record");
                views[count].write(KernelMappingView::from_initial_record(
                    record,
                    MappingViewState::Active,
                ));
                count += 1;
            }
            let root = self
                .blueprint
                .root(root_index)
                .expect("initial view preflight fixed every root");
            let mode = InitialPagerMode::BootWired {
                generation: self.generation,
                role: root.role,
            };
            // SAFETY: the canonical prefix was written exactly once above and `count` bounds it.
            let views = unsafe {
                core::slice::from_raw_parts(views.as_ptr().cast::<KernelMappingView>(), count)
            };
            let token = match fault.prepare_initial_views(address_space, mode, views) {
                Ok(token) => token,
                Err(status) => {
                    self.abort_staged_initial_view_tokens(fault, prepared_count);
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            };
            self.initial_view_tokens[prepared_count].write(token);
            prepared_count += 1;
            self.initial_view_token_count = prepared_count;
        }
        Ok(())
    }

    fn abort_staged_initial_view_tokens<const THREADS: usize, const ADDRESS_SPACES: usize>(
        &mut self,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        count: usize,
    ) {
        for token in self.initial_view_tokens[..count].iter_mut().rev() {
            // SAFETY: only the canonical prefix has been initialized.
            let token = unsafe { token.assume_init_read() };
            fault.abort_initial_views(token);
        }
        self.initial_view_token_count = 0;
    }

    /// Acquire and bind one canonical backing page. The gateway receipt is journaled before page
    /// authority validation, so even an adversarial guest-physical alias or stale receipt still has
    /// an exact unbound-backing abort path instead of being dropped as an unowned external effect.
    pub(crate) fn materialize_next_backing<
        G: BootResidentGateway,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<bool, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::MappingsPrepared | BootMaterializerPhase::BackingMaterializing
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;
        let index = self.next_backing_page;
        if index >= self.reserved_page_count
            || self.page_phases[index] != BootPageJournalPhase::CapacityReserved
        {
            self.phase = BootMaterializerPhase::MaterializationFailed;
            return Err(BootMaterializerError::WrongPhase);
        }
        let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
        let identity = self.page_identity(location)?;
        let object = self.object_for_location(location)?;
        let (claims, policy) = page_claims_and_policy(object, location.page_index)?;
        // SAFETY: CapacityReserved proves the exact resident token remains initialized.
        let resident_token = unsafe { self.resident_tokens[index].assume_init_ref() };
        let receipt = match gateway.acquire_backing(BootBackingRequest {
            identity,
            page: resident_token.page(),
            workspace: object.workspace,
        }) {
            Ok(receipt) => receipt,
            Err(status) => {
                self.phase = BootMaterializerPhase::MaterializationFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        self.acquired_backing_tokens[index].write(receipt);
        self.page_phases[index] = BootPageJournalPhase::BackingAcquired;
        // SAFETY: phase was set only after the gateway receipt was moved into this slot.
        let receipt = unsafe { self.acquired_backing_tokens[index].assume_init_ref() };
        if let Err(status) =
            resident.preflight_reserved_boot_backing(resident_token, receipt, claims, policy)
        {
            self.phase = BootMaterializerPhase::MaterializationFailed;
            return Err(BootMaterializerError::AuthorityRejected(status));
        }

        // SAFETY: successful preflight leaves both exact tokens initialized and exclusively owned
        // by this journal. The two reads consume them once into the infallible authority commit.
        let reserved = unsafe { self.resident_tokens[index].assume_init_read() };
        let receipt = unsafe { self.acquired_backing_tokens[index].assume_init_read() };
        let materializing =
            resident.commit_reserved_boot_backing(reserved, receipt, claims, policy);
        self.materializing_tokens[index].write(materializing);
        self.resident_claims[index] = Some(claims);
        self.content_policies[index] = Some(policy);
        self.page_phases[index] = BootPageJournalPhase::Materializing;
        self.next_backing_page += 1;
        let complete = self.next_backing_page == self.reserved_page_count;
        self.phase = if complete {
            BootMaterializerPhase::BackingsComplete
        } else {
            BootMaterializerPhase::BackingMaterializing
        };
        Ok(complete)
    }

    /// Consume trusted content evidence and prepare one resident attachment + PTE plan. The VM
    /// leaf is bound before content becomes Live; MappingRecord page progress advances only after
    /// both move-only install tokens are safely journaled.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_next_page_install<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<bool, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::BackingsComplete | BootMaterializerPhase::InstallPreparing
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;
        let index = self.next_content_page;
        if index >= self.reserved_page_count
            || self.page_phases[index] != BootPageJournalPhase::Materializing
        {
            self.phase = BootMaterializerPhase::MaterializationFailed;
            return Err(BootMaterializerError::WrongPhase);
        }
        let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
        let object_slot = self.object_slot_for_location(location)?;
        let record = self.mapping_records[object_slot].ok_or(BootMaterializerError::WrongPhase)?;
        let root_index = location.root_index as usize;
        if root_index >= self.initial_view_token_count {
            return Err(BootMaterializerError::WrongPhase);
        }
        let token = self
            .initial_view_tokens
            .get(root_index)
            .expect("view token count bounds the root index");
        // SAFETY: root view tokens are initialized as one canonical prefix before page prepare.
        let token = unsafe { token.assume_init_ref() };
        let view = fault
            .initial_view(token, record.id)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let claims = self.resident_claims[index].ok_or(BootMaterializerError::WrongPhase)?;
        let policy = self.content_policies[index].ok_or(BootMaterializerError::WrongPhase)?;
        let identity = self.page_identity(location)?;
        // SAFETY: RecordPrepared and Materializing phases keep both tokens initialized.
        let mapping = unsafe { self.prepared_mapping_tokens[object_slot].assume_init_ref() };
        if let Err(status) = lifecycle.preflight_initial_mapping_page(mapping, location.gva) {
            self.phase = BootMaterializerPhase::MaterializationFailed;
            return Err(BootMaterializerError::AuthorityRejected(status));
        }
        let materializing = unsafe { self.materializing_tokens[index].assume_init_ref() };
        // SAFETY: Materializing retains the original leaf reservation until this exact take.
        let leaf = unsafe { self.leaf_tokens[index].assume_init_read() };
        let prepared_map = match lifecycle.bind_initial_mapping_leaf(leaf, materializing.resolved())
        {
            Ok(prepared) => prepared,
            Err((status, leaf)) => {
                self.leaf_tokens[index].write(leaf);
                self.phase = BootMaterializerPhase::MaterializationFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        self.prepared_page_maps[index].write(prepared_map);
        self.page_phases[index] = BootPageJournalPhase::VmBoundMaterializing;

        let root = transaction
            .root(location.root_index as usize)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        let source_bytes = content_source_bytes(root.image_bytes, policy)?;
        let content = match gateway.initialize_content(BootContentRequest {
            identity,
            page: materializing.page(),
            backing_operation: materializing.backing_operation(),
            object: claims.object,
            object_page_index: claims.object_page_index,
            policy,
            source_bytes,
        }) {
            Ok(receipt) => receipt,
            Err(status) => {
                self.phase = BootMaterializerPhase::MaterializationFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        let prepared_content = match resident.prepare_boot_content(materializing, content) {
            Ok(prepared) => prepared,
            Err(status) => {
                self.phase = BootMaterializerPhase::MaterializationFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        // SAFETY: prepare_boot_content only borrows the token and marks its exact resident slot;
        // the token remains initialized until this immediate infallible commit consumes it.
        let materializing = unsafe { self.materializing_tokens[index].assume_init_read() };
        let fact = resident.commit_boot_content(materializing, prepared_content);
        self.live_page_facts[index] = Some(fact);
        self.page_phases[index] = BootPageJournalPhase::LiveVmPrepared;

        let resident_install = match resident.prepare_initial_install(
            fact.page(),
            mapping.address_space(),
            record,
            view,
            location.gva,
        ) {
            Ok(prepared) => prepared,
            Err(status) => {
                self.phase = BootMaterializerPhase::MaterializationFailed;
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        };
        self.resident_install_tokens[index].write(resident_install);
        lifecycle.commit_initial_mapping_page_prepared(mapping, location.gva);
        self.page_phases[index] = BootPageJournalPhase::InstallPrepared;
        self.next_content_page += 1;
        let complete = self.next_content_page == self.reserved_page_count;
        self.phase = if complete {
            BootMaterializerPhase::InstallPrepared
        } else {
            BootMaterializerPhase::InstallPreparing
        };
        Ok(complete)
    }

    /// Publish the complete prepared page set without another allocation or authority lookup.
    /// Every fallible capacity/content/install decision is already represented by an exact token
    /// in this journal. The commit order is canonical and fixed: resident attachment, VM owner
    /// ledger with PTE V last, mapping page progress, then the live MappingRecord.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_prepared_pages<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::InstallPrepared
            || self.reserved_mapping_count != self.object_count
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }

        // Effect-free journal closure. Commit below uses only the already-resolved object_slot
        // carried by each page location; it does not search the object registry or prepare a new
        // authority operation.
        let mut pages_per_mapping = [0u32; OBJECTS];
        for index in 0..self.reserved_page_count {
            if self.page_phases[index] != BootPageJournalPhase::InstallPrepared {
                return Err(BootMaterializerError::WrongPhase);
            }
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            let object_slot = self.object_slot_for_location(location)?;
            if location.page_index != pages_per_mapping[object_slot] {
                return Err(BootMaterializerError::InvalidLayout);
            }
            let fact = self.live_page_facts[index].ok_or(BootMaterializerError::WrongPhase)?;
            // SAFETY: InstallPrepared owns the exact resident install token.
            let install = unsafe { self.resident_install_tokens[index].assume_init_ref() };
            if install.resolved() != fact.page() {
                return Err(BootMaterializerError::WrongPhase);
            }
            pages_per_mapping[object_slot] += 1;
        }
        for (index, found_pages) in pages_per_mapping
            .iter()
            .copied()
            .enumerate()
            .take(self.reserved_mapping_count)
        {
            if self.mapping_phases[index] != BootMappingJournalPhase::RecordPrepared
                || self.mapping_records[index].is_none()
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            // SAFETY: RecordPrepared owns the exact PreparedInitialMapping.
            let mapping = unsafe { self.prepared_mapping_tokens[index].assume_init_ref() };
            if found_pages == 0
                || mapping.page_count() != found_pages
                || self.mapping_address_spaces[index] != Some(mapping.address_space())
                || self.mapping_records[index] != Some(mapping.record())
            {
                return Err(BootMaterializerError::InvalidLayout);
            }
        }

        if self.initial_view_token_count != self.blueprint.root_count as usize
            || transaction.generation() != self.generation
            || transaction.blueprint_ref() != &self.blueprint
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        // All page/content/PTE reservations are complete. Adopt every staged token into the
        // generation ledger before the first attachment/PTE publication; the materializer keeps
        // no lease field after this point. A rejected effect-free adoption returns every token.
        let mut tokens = [const { None }; MAX_BOOT_ROOTS];
        for index in 0..self.initial_view_token_count {
            // SAFETY: the preceding preflight fixed the initialized canonical token prefix.
            tokens[index] = Some(unsafe { self.initial_view_tokens[index].assume_init_read() });
        }
        let identities = core::array::from_fn(|index| {
            tokens[index].as_ref().map(|token| {
                crate::boot_generation_ledger::RootViewLeaseAdoptionIdentity {
                    address_space: token.address_space(),
                    pager_mode: token.pager_mode(),
                    digest: token.digest(),
                    count: token.count(),
                }
            })
        });
        let adoption = match transaction.preflight_root_view_lease_adoption(identities) {
            Ok(adoption) => adoption,
            Err(error) => {
                for (index, token) in tokens.into_iter().enumerate() {
                    if let Some(token) = token {
                        self.initial_view_tokens[index].write(token);
                    }
                }
                return Err(BootMaterializerError::LedgerRejected(error));
            }
        };
        for token in tokens.iter().flatten() {
            if let Err(status) = fault.preflight_commit_initial_views(token) {
                for (index, token) in tokens.into_iter().enumerate() {
                    if let Some(token) = token {
                        self.initial_view_tokens[index].write(token);
                    }
                }
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        }
        let mut leases = [const { None }; MAX_BOOT_ROOTS];
        for (index, token) in tokens.iter_mut().enumerate() {
            if let Some(token) = token.take() {
                leases[index] = Some(fault.commit_initial_views(token));
            }
        }
        transaction.commit_root_view_lease_adoption(adoption, leases);
        self.initial_view_token_count = 0;

        for index in 0..self.reserved_page_count {
            let location = self.page_locations[index]
                .expect("publication preflight fixed every page location");
            let object_slot = location.object_slot as usize;
            let fact = self.live_page_facts[index]
                .expect("publication preflight fixed every live page fact");
            // SAFETY: the preflight above proved both exact InstallPrepared tokens initialized;
            // each phase changes immediately after this canonical, single-consume commit.
            let install = unsafe { self.resident_install_tokens[index].assume_init_read() };
            let resolved = resident.commit_fault_install(install);
            assert_eq!(resolved, fact.page());
            let page_map = unsafe { self.prepared_page_maps[index].assume_init_read() };
            lifecycle.commit_initial_prepared_page_map(page_map);
            let mapping = unsafe { self.prepared_mapping_tokens[object_slot].assume_init_ref() };
            lifecycle.commit_initial_mapping_page_live(mapping, location.gva);
            self.page_phases[index] = BootPageJournalPhase::Published;

            if location.page_index + 1 == mapping.page_count() {
                // SAFETY: this is the canonical last page of the mapping and the preflight proved
                // its complete page count. No later page can refer to the consumed token.
                let mapping =
                    unsafe { self.prepared_mapping_tokens[object_slot].assume_init_read() };
                lifecycle.finish_initial_mapping(mapping);
                self.mapping_phases[object_slot] = BootMappingJournalPhase::Live;
            }
        }
        assert!(self.mapping_phases[..self.reserved_mapping_count]
            .iter()
            .all(|phase| *phase == BootMappingJournalPhase::Live));
        self.phase = BootMaterializerPhase::PagesPublished;
        Ok(())
    }

    /// Encode and publish one bounded slice of the pre-seal SYSTEM MM substrate window. The
    /// cursor is kernel-owned: a gateway or VM failure retains the exact next operation for
    /// equal-identity retry and never re-reserves an earlier resident page.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn materialize_next_import_window<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<bool, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::PagesPublished {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;
        if self.import_build_cursor == BootImportBuildCursor::Inactive {
            self.capture_bulk_window_profiles(transaction)?;
        }
        let (roots, registry, transfer_digest) = self.preflight_import_substrate()?;
        let root_count = self.blueprint.root_count as usize;
        let substrate = BootMemorySubstrateStream {
            #[cfg(feature = "c4-memory-import")]
            memory_policy: self.blueprint.memory_policy,
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            registry,
            transfer_digest,
            roots: &roots[..root_count],
            objects: &self.objects[..self.object_count],
            mapping_records: &self.mapping_records[..self.reserved_mapping_count],
            mapping_address_spaces: &self.mapping_address_spaces[..self.reserved_mapping_count],
            page_locations: &self.page_locations[..self.reserved_page_count],
            live_page_facts: &self.live_page_facts[..self.reserved_page_count],
            content_policies: &self.content_policies[..self.reserved_page_count],
            bulk_windows: &self.bulk_windows[..self.bulk_window_count],
        };

        if self.import_build_cursor == BootImportBuildCursor::Inactive {
            let mm_index = self.blueprint.mm_root_index as usize;
            let mm_root = self
                .blueprint
                .root(mm_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let address_space = self.root_address_space(mm_index as u32)?;
            let (gva, mapped_bytes) =
                self.root_import_windows[mm_index].ok_or(BootMaterializerError::InvalidLayout)?;
            let (exact_bytes, expected_mapped_bytes) = self.import_stream_sizes()?;
            if mapped_bytes != expected_mapped_bytes
                || substrate.stream_word_count()? * core::mem::size_of::<u64>()
                    != exact_bytes as usize
            {
                return Err(BootMaterializerError::InvalidLayout);
            }
            let seed = BootImportWindowSeed::new(
                self.generation,
                self.blueprint.bundle_digest,
                self.source_lease_epoch,
                mm_root.role,
                address_space,
                gva,
                exact_bytes,
                BOOT_MEMORY_IMPORT_STREAM_REVISION,
                transfer_digest,
            )
            .ok_or(BootMaterializerError::InvalidLayout)?;
            self.import_window
                .begin(seed)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            self.import_build_cursor = BootImportBuildCursor::NeedPage;
        }
        loop {
            match self.import_build_cursor {
                BootImportBuildCursor::Inactive | BootImportBuildCursor::Complete => {
                    return Err(BootMaterializerError::WrongPhase);
                }
                BootImportBuildCursor::NeedPage => {
                    let mm_index = self.blueprint.mm_root_index as usize;
                    let address_space = self.root_address_space(mm_index as u32)?;
                    let space = ObjectRef::new(
                        HandleType::AddressSpace,
                        address_space.slot,
                        address_space.generation,
                    )
                    .ok_or(BootMaterializerError::InvalidLayout)?;
                    let page = self
                        .import_window
                        .reserve_next_page(space, lifecycle, resident)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    self.import_build_cursor = BootImportBuildCursor::NeedBacking(page);
                }
                BootImportBuildCursor::NeedBacking(page) => {
                    if let Some(rejected) = self.rejected_import_backing.take() {
                        if let Err((status, returned)) =
                            gateway.abort_acquired_import_window_backing(rejected)
                        {
                            self.rejected_import_backing = Some(returned);
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    }
                    let backing = gateway
                        .acquire_import_window_backing(page)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    match self.import_window.bind_reserved_page_backing(
                        page.identity().page_index() as usize,
                        backing,
                        lifecycle,
                        resident,
                    ) {
                        Ok(binding) => {
                            self.import_build_cursor =
                                BootImportBuildCursor::NeedContent { page, binding };
                        }
                        Err((status, rejected)) => {
                            if let Some(rejected) = rejected {
                                match gateway.abort_acquired_import_window_backing(rejected) {
                                    Ok(()) => {
                                        self.import_build_cursor =
                                            BootImportBuildCursor::NeedBacking(page);
                                    }
                                    Err((abort_status, returned)) => {
                                        self.rejected_import_backing = Some(returned);
                                        return Err(BootMaterializerError::AuthorityRejected(
                                            abort_status,
                                        ));
                                    }
                                }
                            } else {
                                self.import_build_cursor =
                                    BootImportBuildCursor::NeedVmResume(page);
                            }
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    }
                }
                BootImportBuildCursor::NeedVmResume(page) => {
                    let binding = self
                        .import_window
                        .resume_page_vm_binding(page.identity().page_index() as usize, lifecycle)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    self.import_build_cursor = BootImportBuildCursor::NeedContent { page, binding };
                }
                BootImportBuildCursor::NeedContent { page, binding } => {
                    let content = gateway
                        .initialize_import_window_content(BootImportWindowWriteRequest {
                            binding,
                            substrate: &substrate,
                        })
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let complete = self
                        .import_window
                        .publish_bound_page(
                            page.identity().page_index() as usize,
                            content,
                            lifecycle,
                            resident,
                        )
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    self.import_build_cursor = if complete {
                        BootImportBuildCursor::NeedSeal
                    } else {
                        BootImportBuildCursor::NeedPage
                    };
                    if !complete {
                        return Ok(false);
                    }
                }
                BootImportBuildCursor::NeedSeal => {
                    let request = self
                        .import_window
                        .seal_request()
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let receipt = gateway
                        .seal_import_window(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let projection = self
                        .import_window
                        .seal(receipt)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    if projection.transfer_digest() != transfer_digest {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                    self.import_window_projection = Some(projection);
                    self.import_build_cursor = BootImportBuildCursor::Complete;
                    self.phase = BootMaterializerPhase::ImportWindowSealed;
                    return Ok(true);
                }
            }
        }
    }

    /// Seal every published BootWired AddressSpace as one generation-wide batch. All exact
    /// MappingRecord/PTE facts and every lifecycle seal are prepared before the first
    /// `Building -> InitialLayoutSealed` mutation; the commit half is allocation-free and
    /// infallible under the same lifecycle mutation gate.
    pub(crate) fn seal_published_layouts<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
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
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::ImportWindowSealed
            || self.next_capacity_root_index != self.blueprint.root_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        for index in 0..self.reserved_mapping_count {
            if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                return Err(BootMaterializerError::WrongPhase);
            }
            let object = self.objects[index].ok_or(BootMaterializerError::WrongPhase)?;
            let address_space =
                self.mapping_address_spaces[index].ok_or(BootMaterializerError::WrongPhase)?;
            let record = self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?;
            lifecycle
                .preflight_live_initial_mapping(
                    address_space,
                    object.mapping_index as usize,
                    record,
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }

        let mut prepared =
            [const { MaybeUninit::<PreparedInitialLayoutSeal>::uninit() }; MAX_BOOT_ROOTS];
        let mut prepared_count = 0usize;
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let startup = self
                .record(root_index as u32, root.startup_mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            let address_space = self.root_address_space(root_index as u32)?;
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                address_space.slot,
                address_space.generation,
            )
            .ok_or(BootMaterializerError::InvalidLayout)?;
            let seal = InitialLayoutSeal {
                generation: self.generation.raw(),
                launch_operation: LaunchOperationId::new(self.generation.raw())
                    .expect("BootGenerationId is non-zero"),
                assembly_revision: AssemblyRevision::new(self.blueprint.generation_sequence)
                    .expect("verified boot generation sequence is non-zero"),
                mapping_set_digest: [0; 32],
                pager: InitialPagerMode::BootWired {
                    generation: self.generation,
                    role: root.role,
                },
                startup_abi_revision: root.startup_abi_revision,
                startup_mapping: Some(startup.mapping),
                startup_data_offset: root.startup_data_offset,
                startup_data_bytes: root.startup_data_bytes,
                env_mapping: None,
                boot_import_window: if root_index == self.blueprint.mm_root_index as usize {
                    Some(
                        self.import_window_projection
                            .ok_or(BootMaterializerError::WrongPhase)?,
                    )
                } else {
                    None
                },
                layout_window_start: self.root_layout_windows[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?
                    .0,
                layout_window_end: self.root_layout_windows[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?
                    .1,
                layout_generation: self.root_layout_generations[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?,
                entropy_quality: self.root_entropy_quality[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?,
                ordinary_bulk_windows: [None; shared::memory_control_ordinary::MAX_ORDINARY_INITIAL_BULK_WINDOWS],
            };
            match lifecycle.prepare_boot_initial_layout_seal(space, seal) {
                Ok(token) => {
                    prepared[root_index].write(token);
                    prepared_count += 1;
                }
                Err(status) => {
                    for token in prepared.iter_mut().take(prepared_count).rev() {
                        // SAFETY: only the canonical prepared prefix is initialized. Seal
                        // preparation is effect-free, so dropping it needs no authority abort.
                        unsafe { token.assume_init_drop() };
                    }
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            }
        }

        for root_index in 0..prepared_count {
            // SAFETY: the full canonical prefix was prepared above and each token is consumed
            // exactly once in this infallible commit loop.
            let token = unsafe { prepared[root_index].assume_init_read() };
            let address_space = token.address_space();
            let seal = token.seal();
            let seal_digest = token.seal_digest();
            let committed = lifecycle.commit_initial_layout_seal(token);
            assert_eq!(committed.slot, address_space.slot);
            assert_eq!(committed.generation, address_space.generation);
            self.root_layout_seals[root_index] = Some(seal);
            self.root_seal_digests[root_index] = Some(seal_digest);
        }
        self.phase = BootMaterializerPhase::LayoutsSealed;
        Ok(())
    }

    /// 用一份 trusted BootMonotonic snapshot 对全部 sealed roots 做 effect-free preflight，
    /// 随后才一次性消费 canonical lifecycle capacity prefix。成功后 materializer 持有
    /// exact BootRootLaunchDraft；没有 RawHandle、caller table 或逐 root 可观察相位。
    pub(crate) fn seal_root_launch_drafts<
        C: BootMonotonicSource,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        clock: &mut C,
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
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::LayoutsSealed
            || self.reserved_launch_count != self.blueprint.root_count as usize
            || self.drafted_launch_count != 0
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;
        let now = clock
            .snapshot()
            .map_err(|_| BootMaterializerError::ClockUnavailable)?;
        let mut plans =
            [const { MaybeUninit::<PreparedBootRootLaunchPlan>::uninit() }; MAX_BOOT_ROOTS];
        let mut initial_handle_deadlines = [[None; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS];
        let mut prepared_count = 0usize;

        for root_index in 0..self.blueprint.root_count as usize {
            let source = transaction
                .root(root_index)
                .map_err(|_| BootMaterializerError::WrongTransaction)?;
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            if source.blueprint != root
                || source.execution_context.root_role_id != root.role.raw()
                || source.execution_context.package_revision_digest != root.package_revision_digest
            {
                return Err(BootMaterializerError::WrongRoot);
            }
            let header = source.image_plan.header();
            let entry = self
                .record(root.root_index, header.entry_mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?
                .mapping();
            let stack = self
                .record(root.root_index, header.stack_mapping_index)
                .ok_or(BootMaterializerError::InvalidLayout)?
                .mapping();
            let tls = match header.tls_mapping_index {
                NO_MAPPING_INDEX => None,
                mapping_index => Some(
                    self.record(root.root_index, mapping_index)
                        .ok_or(BootMaterializerError::InvalidLayout)?
                        .mapping(),
                ),
            };
            let seal =
                self.root_layout_seals[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let deadline_ticks = now
                .ticks
                .checked_add(root.launch_timeout_ticks)
                .ok_or(BootMaterializerError::DeadlineOverflow)?;
            for handle_index in 0..root.initial_handle_count as usize {
                let approval = transaction
                    .initial_handle_approval(root_index, handle_index)
                    .map_err(|_| BootMaterializerError::WrongTransaction)?;
                if approval.bundle_digest() != self.blueprint.bundle_digest
                    || approval.trust_policy_epoch() != self.blueprint.trust_policy_epoch
                    || approval.root_index() != root.root_index
                    || approval.root_role() != root.role
                    || approval.initial_handle_plan_digest() != root.initial_handle_plan_digest
                    || approval.handle_index() != handle_index as u32
                    || approval.boot_attempt() != self.source_boot_attempt
                    || approval.physical_slot_generation() != self.source_physical_slot_generation
                    || approval.source_lease_epoch() != self.source_lease_epoch
                {
                    return Err(BootMaterializerError::WrongTransaction);
                }
                let ticks = now
                    .ticks
                    .checked_add(approval.deadline_window_ticks())
                    .ok_or(BootMaterializerError::DeadlineOverflow)?;
                initial_handle_deadlines[root_index][handle_index] =
                    Some(Deadline::new(ticks, now.clock_epoch));
            }
            let spec = BootRootLaunchSpec {
                context: self.root_contexts[root_index].ok_or(BootMaterializerError::WrongPhase)?,
                launch: seal.launch_operation,
                assembly: seal.assembly_revision,
                abi_revision: header.kernel_abi_revision,
                execution_class: header.execution_class,
                deadline: AbsoluteDeadline::new(deadline_ticks, now.clock_epoch),
                entry,
                entry_offset: header.entry_offset,
                stack,
                initial_sp_offset: self.root_initial_sp_offsets[root_index]
                    .ok_or(BootMaterializerError::WrongPhase)?,
                tls,
                tls_offset: header.tls_offset,
                initial_handle_count: root.initial_handle_count,
            };
            // SAFETY: successful lifecycle reservation initialized the exact canonical prefix;
            // no capacity token is consumed until every root plan exists.
            let capacity = unsafe { self.root_launch_capacity[root_index].assume_init_ref() };
            match lifecycle.prepare_boot_root_launch_draft(capacity, spec) {
                Ok(plan) => {
                    plans[root_index].write(plan);
                    prepared_count += 1;
                }
                Err(status) => {
                    for plan in plans.iter_mut().take(prepared_count).rev() {
                        // SAFETY: prepare is effect-free and initialized only this prefix.
                        unsafe { plan.assume_init_drop() };
                    }
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            }
        }

        for root_index in 0..prepared_count {
            // SAFETY: full canonical capacity/plan prefixes are initialized and each move-only
            // value is consumed exactly once by an infallible lifecycle commit.
            let capacity = unsafe { self.root_launch_capacity[root_index].assume_init_read() };
            let plan = unsafe { plans[root_index].assume_init_read() };
            let draft = lifecycle.commit_boot_root_launch_draft(capacity, plan);
            self.root_launch_drafts[root_index].write(draft);
        }
        self.root_initial_handle_deadlines = initial_handle_deadlines;
        self.drafted_launch_count = prepared_count;
        self.phase = BootMaterializerPhase::LaunchDraftsPrepared;
        Ok(())
    }

    /// Exact absolute deadline precomputed from the generation-local trusted clock snapshot and
    /// one semantic approval. Object producers may consume it only while the launch drafts and
    /// protected source transaction remain live; they must not sample time again.
    pub(crate) fn initial_handle_deadline(
        &self,
        root_index: usize,
        handle_index: usize,
    ) -> Result<Deadline, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::LaunchDraftsPrepared {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.root_initial_handle_deadlines
            .get(root_index)
            .and_then(|root| root.get(handle_index))
            .copied()
            .flatten()
            .ok_or(BootMaterializerError::WrongRoot)
    }

    fn initial_handle_grant_bounds(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        handle_index: usize,
    ) -> Result<
        (
            InitialHandleIntent,
            GrantBounds,
            Option<BootEndpointPolicyProfile>,
            Option<BootMachineFacetPolicyProfile>,
            Option<BootDevicePolicyProfile>,
        ),
        BootMaterializerError,
    > {
        self.require_transaction(transaction)?;
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if handle_index >= root.initial_handle_count as usize {
            return Err(BootMaterializerError::WrongRoot);
        }
        let approval = transaction
            .initial_handle_approval(root_index, handle_index)
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        if approval.bundle_digest() != self.blueprint.bundle_digest
            || approval.trust_policy_epoch() != self.blueprint.trust_policy_epoch
            || approval.root_index() != root.root_index
            || approval.root_role() != root.role
            || approval.initial_handle_plan_digest() != root.initial_handle_plan_digest
            || approval.handle_index() != handle_index as u32
            || approval.boot_attempt() != self.source_boot_attempt
            || approval.physical_slot_generation() != self.source_physical_slot_generation
            || approval.source_lease_epoch() != self.source_lease_epoch
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let intent = approval.intent();
        let bounds = GrantBounds::new(
            Rights::from_bits(intent.rights),
            self.initial_handle_deadline(root_index, handle_index)?,
            intent.operation_budget,
            intent.delegation_depth,
        );
        Ok((
            intent,
            bounds,
            approval.endpoint_profile(),
            approval.machine_facet_profile(),
            approval.device_profile(),
        ))
    }

    /// Resolve ProcessSelf only to the target root's exact lifecycle Process observation.
    pub(crate) fn prepare_process_self_handle<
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
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        handle_index: usize,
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
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        let (intent, bounds, _, _, _) =
            self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
        if intent.source_kind != BootHandleSourceKind::ProcessSelf {
            return Err(BootMaterializerError::WrongRoot);
        }
        let draft = self.root_launch_draft(root_index)?;
        lifecycle
            .prepare_boot_process_self_handle(draft, intent.target_slot, bounds)
            .map_err(BootMaterializerError::AuthorityRejected)
    }

    /// Resolve the PM's signed RootStartPermit intent to the exact source root lifecycle permit.
    pub(crate) fn prepare_root_start_permit_handle<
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
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        handle_index: usize,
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
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        let (intent, bounds, _, _, _) =
            self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
        let source_root_index = usize::try_from(intent.source_root_index)
            .map_err(|_| BootMaterializerError::WrongRoot)?;
        if intent.source_kind != BootHandleSourceKind::RootStartPermit
            || root_index as u32 != self.blueprint.pm_root_index
            || source_root_index == root_index
            || source_root_index >= self.blueprint.root_count as usize
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        let owner = self.root_launch_draft(root_index)?;
        let source = self.root_launch_draft(source_root_index)?;
        lifecycle
            .prepare_boot_root_start_permit_handle(owner, source, intent.target_slot, bounds)
            .map_err(BootMaterializerError::AuthorityRejected)
    }

    fn root_launch_draft(
        &self,
        root_index: usize,
    ) -> Result<&BootRootLaunchDraft, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::LaunchDraftsPrepared
                | BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
                | BootMaterializerPhase::PmStarted
                | BootMaterializerPhase::PmStartFailed
                | BootMaterializerPhase::MmStarted
                | BootMaterializerPhase::MmStartFailed
                | BootMaterializerPhase::LaunchDraftsFailed
        ) || root_index >= self.drafted_launch_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        // SAFETY: LaunchDraftsPrepared owns the exact canonical initialized draft prefix.
        Ok(unsafe { self.root_launch_drafts[root_index].assume_init_ref() })
    }

    #[cfg(test)]
    pub(crate) fn root_launch_draft_for_test(
        &self,
        root_index: usize,
    ) -> Result<&BootRootLaunchDraft, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::LaunchDraftsPrepared
                | BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
                | BootMaterializerPhase::LaunchDraftsFailed
                | BootMaterializerPhase::UnpublishedRollbackPending
        ) || root_index >= self.drafted_launch_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        Ok(unsafe { self.root_launch_drafts[root_index].assume_init_ref() })
    }

    #[cfg(test)]
    pub(crate) fn root_seal_digest_for_test(
        &self,
        root_index: usize,
    ) -> Result<[u8; 32], BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::LaunchDraftsPrepared
                | BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
                | BootMaterializerPhase::LaunchDraftsFailed
                | BootMaterializerPhase::UnpublishedRollbackPending
        ) || root_index >= self.drafted_launch_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)
    }

    /// Resolve the one signed BootMemoryHandoff intent through its dedicated linear authority.
    /// This is the only source kind whose complete producer authority exists today; no generic
    /// object fallback is permitted for the other kinds.
    pub(crate) fn prepare_boot_memory_handoff_handle(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        handle_index: usize,
        handoff: &mut BootMemoryHandoffAuthority,
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        let (intent, bounds, _, _, _) =
            self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
        if intent.source_kind != BootHandleSourceKind::BootMemoryHandoff {
            return Err(BootMaterializerError::WrongRoot);
        }
        let draft = self.root_launch_draft(root_index)?;
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        let object = handoff
            .mint(
                self.generation,
                draft.role(),
                draft.process(),
                draft.lifecycle_epoch(),
                registry.registry_digest(),
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let revocation = handoff
            .current_revocation(object)
            .expect("fresh handoff mint must expose its exact current revocation stamp");
        let grant = GrantCeiling::new(bounds, revocation);
        match PreparedBootInitialHandle::from_typed_producer(intent.target_slot, object, grant) {
            Ok(prepared) => Ok(prepared),
            Err(status) => {
                handoff.release(object);
                Err(BootMaterializerError::AuthorityRejected(status))
            }
        }
    }

    /// Resolve the unique signed MemoryControl intent into a distinct Prepared runtime-control
    /// object. It shares the exact MM root with BootMemoryHandoff but never shares that object's
    /// slot, generation, state or one-shot import authority.
    pub(crate) fn prepare_memory_control_handle(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        root_index: usize,
        handle_index: usize,
        memory_control: &mut MemoryControlAuthority,
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        let (intent, bounds, endpoint_profile, machine_profile, device_profile) =
            self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
        if intent.source_kind != BootHandleSourceKind::MemoryControl
            || root_index as u32 != self.blueprint.mm_root_index
            || endpoint_profile.is_some()
            || machine_profile.is_some()
            || device_profile.is_some()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let draft = self.root_launch_draft(root_index)?;
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        #[cfg(feature = "c4-memory-import")]
        let anonymous_transfer_digest = self
            .import_window_projection
            .as_ref()
            .ok_or(BootMaterializerError::WrongPhase)?
            .transfer_digest();
        let object = memory_control
            .mint(
                self.generation,
                root.root_index,
                draft.role(),
                draft.process(),
                draft.lifecycle_epoch(),
                draft.address_space(),
                registry.registry_digest(),
                self.blueprint
                    .driver_dma_window_count_total()
                    .ok_or(BootMaterializerError::CapacityExceeded)?,
                self.blueprint
                    .bulk_buffer_window_count_total()
                    .and_then(|count| count.checked_add(self.blueprint.ordinary_bulk_windows.iter().flatten().count()))
                    .ok_or(BootMaterializerError::CapacityExceeded)?,
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;
        #[cfg(feature = "c4-memory-import")]
        {
            if let Err(status) = memory_control.stage_anonymous_import(
                object,
                self.blueprint.memory_policy,
                anonymous_transfer_digest,
                registry.next_object_slot(),
                registry.object_slot_generation_high_water(),
                registry.next_mapping_id(),
                registry.next_security_scope_id(),
            ) {
                memory_control.release(object);
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        }
        let revocation = memory_control
            .current_revocation(object)
            .expect("fresh MemoryControl mint must expose its revocation stamp");
        match PreparedBootInitialHandle::from_typed_producer(
            intent.target_slot,
            object,
            GrantCeiling::new(bounds, revocation),
        ) {
            Ok(prepared) => Ok(prepared),
            Err(status) => {
                memory_control.release(object);
                Err(BootMaterializerError::AuthorityRejected(status))
            }
        }
    }

    /// Resolve a machine-owned initial-handle intent to a root-bound view object. The object is
    /// not the underlying HiveBase/clock authority and cannot be retained; it only carries the
    /// exact signed grant into this root's unpublished table.
    fn prepare_machine_facet_handle(
        &self,
        root_index: usize,
        handle_index: usize,
        intent: InitialHandleIntent,
        bounds: GrantBounds,
        endpoint_profile: Option<BootEndpointPolicyProfile>,
        machine_profile: Option<BootMachineFacetPolicyProfile>,
        machine_facets: &mut BootMachineFacetAuthority,
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        if endpoint_profile.is_some() {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let profile = machine_profile.ok_or(BootMaterializerError::WrongTransaction)?;
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let draft = self.root_launch_draft(root_index)?;
        let binding = BootMachineFacetBinding {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            boot_attempt: self.source_boot_attempt,
            physical_slot_generation: self.source_physical_slot_generation,
            trust_policy_epoch: self.blueprint.trust_policy_epoch,
            source_lease_epoch: self.source_lease_epoch,
            root_index: root.root_index,
            root_role: root.role,
            process: draft.process(),
            prepared_lifecycle_epoch: draft.lifecycle_epoch(),
            initial_handle_plan_digest: root.initial_handle_plan_digest,
            handle_index: handle_index as u32,
            interface_id: intent.interface_id,
            interface_revision: intent.interface_revision,
            clock_epoch: bounds.deadline.clock_epoch,
            timebase_frequency: self.source_timebase_frequency,
        };
        let object = match intent.source_kind {
            BootHandleSourceKind::HiveBaseGateway => machine_facets
                .mint_gateway(binding, intent.resource_key, profile)
                .map_err(BootMaterializerError::AuthorityRejected)?,
            BootHandleSourceKind::BootMonotonicClock => machine_facets
                .mint_clock(binding, profile)
                .map_err(BootMaterializerError::AuthorityRejected)?,
            _ => return Err(BootMaterializerError::WrongRoot),
        };
        let revocation = machine_facets
            .current_revocation(object)
            .expect("fresh machine facet must expose its exact revocation stamp");
        match PreparedBootInitialHandle::from_typed_producer(
            intent.target_slot,
            object,
            GrantCeiling::new(bounds, revocation),
        ) {
            Ok(prepared) => Ok(prepared),
            Err(status) => {
                machine_facets.release(object);
                Err(BootMaterializerError::AuthorityRejected(status))
            }
        }
    }

    /// Reserve the final driver-local Device ObjectRef while the authenticated source transaction
    /// still owns the signed intent and machine profile. No physical id or HiveBase lease exists
    /// at this point; the exact object and grant are what enter the BootStaged table snapshot.
    fn prepare_boot_device_handle<const DEVICES: usize, const DEVICE_ATTACHMENTS: usize>(
        &self,
        root_index: usize,
        handle_index: usize,
        intent: InitialHandleIntent,
        bounds: GrantBounds,
        endpoint_profile: Option<BootEndpointPolicyProfile>,
        machine_profile: Option<BootMachineFacetPolicyProfile>,
        device_profile: Option<BootDevicePolicyProfile>,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        if intent.source_kind != BootHandleSourceKind::Device
            || endpoint_profile.is_some()
            || machine_profile.is_some()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let profile = device_profile.ok_or(BootMaterializerError::WrongTransaction)?;
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let draft = self.root_launch_draft(root_index)?;
        let reserved = devices
            .reserve_boot_device(BootDeviceReservationSpec {
                boot_generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                boot_attempt: self.source_boot_attempt,
                physical_slot_generation: self.source_physical_slot_generation,
                trust_policy_epoch: self.blueprint.trust_policy_epoch,
                source_lease_epoch: self.source_lease_epoch,
                root_index: root.root_index,
                root_role: root.role,
                initial_handle_plan_digest: root.initial_handle_plan_digest,
                handle_index: handle_index as u32,
                symbolic_resource_key: intent.resource_key,
                platform_resource_digest: profile.platform_resource_digest,
                device_class: profile.device_class,
                isolation: profile.isolation,
                interface_id: intent.interface_id,
                interface_revision: intent.interface_revision,
                activation_policy_revision: profile.activation_policy_revision,
                normal_block_start_lba: profile.normal_block_start_lba,
                logical_block_bytes: profile.logical_block_bytes,
                driver: draft.process(),
                driver_lifecycle_epoch: draft.lifecycle_epoch(),
                workspace: draft.context().workspace.workspace,
                address_space: draft.address_space(),
                grant_bounds: bounds,
            })
            .map_err(BootMaterializerError::AuthorityRejected)?;
        match PreparedBootInitialHandle::from_typed_producer(
            intent.target_slot,
            reserved.device(),
            reserved.grant(),
        ) {
            Ok(prepared) => Ok(prepared),
            Err(status) => {
                devices.release(reserved.device());
                Err(BootMaterializerError::AuthorityRejected(status))
            }
        }
    }

    /// Resolve the complete signed InitialHandle graph while the authenticated source and all
    /// unpublished launch drafts are still jointly owned. Provider Endpoints are created first;
    /// the second pass then produces every root capability in canonical root/record order.
    fn prepare_audit_stream_handle<const INVOCATIONS: usize>(
        &self,
        root_index: usize,
        _handle_index: usize,
        intent: InitialHandleIntent,
        bounds: GrantBounds,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<PreparedBootInitialHandle, BootMaterializerError> {
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if root.root_index != C3_AUDIT_ROOT_INDEX
            || intent.resource_key != 0
            || intent.source_root_index != shared::boot_root::NO_ROOT_INDEX
            || AUDIT_SPOOL_RECORD_BYTES != shared::kernel_abi::AUDIT_STREAM_RECORD_BYTES
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let spool_pages = if shared::system_boot::m1_audit_post_ready_sink_owner(
            root.root_index,
            root.role.raw(),
            root.entry_contract,
        ) {
            shared::system_boot::M1_AUDIT_SPOOL_BYTES / ROOT_PAGE_BYTES
        } else {
            u64::from(AUDIT_SPOOL_PAGES)
        };
        let mut spool_count = 0usize;
        for record in self.objects.iter().flatten().copied() {
            if record.root_index == root.root_index
                && record.kind == MappingObjectKind::Anonymous
                && record.source == BootMemoryObjectSource::ZeroFill
                && record.page_count == spool_pages
                && record.size == spool_pages * ROOT_PAGE_BYTES
                && record.read
                && record.write
                && !record.execute
                && record.share == PageShareMode::Private
            {
                spool_count += 1;
            }
        }
        if spool_count != 1
            || self
                .live_page_facts
                .iter()
                .flatten()
                .filter(|fact| fact.identity().root_index() == root.root_index)
                .count()
                != root.resident_pages() as usize
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let draft = self.root_launch_draft(root_index)?;
        let object = invocations
            .mint_audit_stream(
                self.generation,
                root.root_index,
                root.role,
                draft.process(),
                draft.lifecycle_epoch(),
                draft.address_space(),
                AUDIT_SPOOL_RECORD_CAPACITY,
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let revocation = invocations
            .current_revocation(object)
            .expect("freshly minted AuditStream has an exact live revocation");
        match PreparedBootInitialHandle::from_typed_producer(
            intent.target_slot,
            object,
            GrantCeiling::new(bounds, revocation),
        ) {
            Ok(prepared) => Ok(prepared),
            Err(status) => {
                invocations.release(object);
                Err(BootMaterializerError::AuthorityRejected(status))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_initial_handle_producers<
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::LaunchDraftsPrepared
            || self.endpoint_count != 0
            || self.prepared_initial_handle_count != 0
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.require_transaction(transaction)?;

        let result = (|| {
            for root_index in 0..self.blueprint.root_count as usize {
                let root = self
                    .blueprint
                    .root(root_index)
                    .ok_or(BootMaterializerError::WrongRoot)?;
                for handle_index in 0..root.initial_handle_count as usize {
                    let (intent, _, profile, _, _) =
                        self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
                    if intent.source_kind != BootHandleSourceKind::EndpointProvider {
                        continue;
                    }
                    let profile = profile.ok_or(BootMaterializerError::WrongTransaction)?;
                    let draft = self.root_launch_draft(root_index)?;
                    let context = draft.context();
                    let publication = EndpointPublication {
                        package_instance_id: [context.package_instance.raw(), 0],
                        workspace_id: [context.workspace.workspace.raw(), 0],
                        interface_id: intent.interface_id,
                        interface_revision: intent.interface_revision,
                        operation_set_id: profile.operation_set_id,
                        invocation_policy_id: profile.invocation_policy_id,
                    };
                    let issuer = PermitIssuer::BootServiceSet {
                        generation: transaction.generation(),
                    };
                    let policy_set = transaction
                        .invocation_policies_mut()
                        .map_err(|_| BootMaterializerError::WrongTransaction)?
                        .install_profile_set(
                            issuer,
                            InvocationPolicySetKey::from_publication(publication),
                            profile.rules,
                        )
                        .map_err(|error| {
                            BootMaterializerError::AuthorityRejected(error.kernel_status())
                        })?;
                    let endpoint = endpoints
                        .create_unpublished(draft.process(), intent.resource_units)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let policies = transaction
                        .invocation_policies()
                        .map_err(|_| BootMaterializerError::WrongTransaction)?;
                    let publication_permit = match publication_permits.seal_boot(
                        draft,
                        policies,
                        endpoint,
                        publication,
                        policy_set,
                    ) {
                        Ok(permit) => permit,
                        Err(status) => {
                            endpoints.release(endpoint);
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    };
                    if self.endpoint_count >= MAX_BOOT_INITIAL_HANDLES {
                        publication_permits
                            .abort_prepared(publication_permit, endpoint, draft.process())
                            .expect("fresh boot publication permit must be abortable");
                        endpoints.release(endpoint);
                        return Err(BootMaterializerError::CapacityExceeded);
                    }
                    self.endpoint_journal[self.endpoint_count] = Some(BootEndpointJournal {
                        resource_key: intent.resource_key,
                        provider_root_index: root_index as u32,
                        provider_handle_index: handle_index as u32,
                        interface_id: intent.interface_id,
                        interface_revision: intent.interface_revision,
                        queue_capacity: intent.resource_units,
                        endpoint,
                        publication_permit,
                        provider_reference_in_handle: false,
                    });
                    self.endpoint_count += 1;
                }
            }
            #[cfg(feature = "c4-memory-import")]
            let mut prepared_peer_endpoints = 0usize;
            #[cfg(not(feature = "c4-memory-import"))]
            let prepared_peer_endpoints = 0usize;

            for root_index in 0..self.blueprint.root_count as usize {
                let root = self
                    .blueprint
                    .root(root_index)
                    .ok_or(BootMaterializerError::WrongRoot)?;
                for handle_index in 0..root.initial_handle_count as usize {
                    let (intent, bounds, profile, machine_profile, device_profile) =
                        self.initial_handle_grant_bounds(transaction, root_index, handle_index)?;
                    let journal_index = initial_handle_journal_index(root_index, handle_index);
                    if self.initial_handles[journal_index].is_some() {
                        return Err(BootMaterializerError::WrongPhase);
                    }
                    let prepared = match intent.source_kind {
                        BootHandleSourceKind::ProcessSelf => self.prepare_process_self_handle(
                            transaction,
                            root_index,
                            handle_index,
                            lifecycle,
                        )?,
                        BootHandleSourceKind::RootStartPermit => self
                            .prepare_root_start_permit_handle(
                                transaction,
                                root_index,
                                handle_index,
                                lifecycle,
                            )?,
                        BootHandleSourceKind::EndpointProvider
                        | BootHandleSourceKind::EndpointClient => {
                            if intent.source_kind == BootHandleSourceKind::EndpointClient
                                && profile.is_some()
                            {
                                return Err(BootMaterializerError::WrongTransaction);
                            }
                            let endpoint_index = self
                                .find_endpoint_for_intent(root_index, handle_index, intent)
                                .ok_or(BootMaterializerError::WrongTransaction)?;
                            let endpoint = self.endpoint_journal[endpoint_index]
                                .expect("endpoint lookup returned an occupied journal entry")
                                .endpoint;
                            if intent.source_kind == BootHandleSourceKind::EndpointClient {
                                endpoints
                                    .retain(endpoint)
                                    .map_err(BootMaterializerError::AuthorityRejected)?;
                            }
                            let revocation = match endpoints.current_revocation(endpoint) {
                                Ok(revocation) => revocation,
                                Err(status) => {
                                    if intent.source_kind == BootHandleSourceKind::EndpointClient {
                                        endpoints.release(endpoint);
                                    }
                                    return Err(BootMaterializerError::AuthorityRejected(status));
                                }
                            };
                            match PreparedBootInitialHandle::from_typed_producer(
                                intent.target_slot,
                                endpoint,
                                GrantCeiling::new(bounds, revocation),
                            ) {
                                Ok(prepared) => {
                                    if intent.source_kind == BootHandleSourceKind::EndpointProvider
                                    {
                                        self.endpoint_journal[endpoint_index]
                                            .as_mut()
                                            .expect("endpoint journal entry remains live")
                                            .provider_reference_in_handle = true;
                                    }
                                    prepared
                                }
                                Err(status) => {
                                    if intent.source_kind == BootHandleSourceKind::EndpointClient {
                                        endpoints.release(endpoint);
                                    }
                                    return Err(BootMaterializerError::AuthorityRejected(status));
                                }
                            }
                        }
                        BootHandleSourceKind::BootMemoryHandoff => self
                            .prepare_boot_memory_handoff_handle(
                                transaction,
                                root_index,
                                handle_index,
                                handoff,
                            )?,
                        BootHandleSourceKind::MemoryControl => self.prepare_memory_control_handle(
                            transaction,
                            root_index,
                            handle_index,
                            memory_control,
                        )?,
                        BootHandleSourceKind::HiveBaseGateway
                        | BootHandleSourceKind::BootMonotonicClock => self
                            .prepare_machine_facet_handle(
                                root_index,
                                handle_index,
                                intent,
                                bounds,
                                profile,
                                machine_profile,
                                machine_facets,
                            )?,
                        BootHandleSourceKind::Device => self.prepare_boot_device_handle(
                            root_index,
                            handle_index,
                            intent,
                            bounds,
                            profile,
                            machine_profile,
                            device_profile,
                            devices,
                        )?,
                        BootHandleSourceKind::M1SystemEndpointClient => {
                            #[cfg(feature = "c4-memory-import")]
                            {
                                let endpoint = endpoints
                                    .prepare_boot_system_peer_import(
                                        transaction,
                                        self.root_launch_draft(root_index)?,
                                        root_index,
                                        handle_index,
                                    )
                                    .map_err(BootMaterializerError::AuthorityRejected)?;
                                let prepared = match endpoints
                                    .current_revocation(endpoint)
                                    .and_then(|revocation| {
                                        PreparedBootInitialHandle::from_typed_producer(
                                            intent.target_slot,
                                            endpoint,
                                            GrantCeiling::new(bounds, revocation),
                                        )
                                    }) {
                                    Ok(prepared) => prepared,
                                    Err(status) => {
                                        endpoints.release(endpoint);
                                        return Err(BootMaterializerError::AuthorityRejected(
                                            status,
                                        ));
                                    }
                                };
                                prepared_peer_endpoints += 1;
                                prepared
                            }
                            #[cfg(not(feature = "c4-memory-import"))]
                            return Err(BootMaterializerError::AuthorityRejected(
                                KernelStatus::OperationDenied,
                            ));
                        }
                        BootHandleSourceKind::AuditStream => self.prepare_audit_stream_handle(
                            root_index,
                            handle_index,
                            intent,
                            bounds,
                            invocations,
                        )?,
                        BootHandleSourceKind::SystemLaunchIssuer => {
                            let approval = transaction.initial_handle_approval(root_index, handle_index)
                                .map_err(|_| BootMaterializerError::WrongTransaction)?;
                            lifecycle.prepare_boot_system_issuer_handle(
                                self.root_launch_draft(root_index)?, &approval, bounds,
                            ).map_err(BootMaterializerError::AuthorityRejected)?
                        }
                    };
                    self.initial_handle_objects[journal_index] = Some(prepared.object());
                    self.initial_handles[journal_index] = Some(prepared);
                    self.prepared_initial_handle_count += 1;
                }
            }
            if self.prepared_initial_handle_count
                != self.blueprint.requirements.initial_handle_slots as usize
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            if self.endpoint_count + prepared_peer_endpoints
                != self.blueprint.requirements.endpoint_objects as usize
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            self.capture_runtime_dma_profiles(transaction, memory_control)?;
            self.capture_runtime_bulk_profiles(transaction, memory_control)?;
            Ok(())
        })();

        match result {
            Ok(()) => {
                self.phase = BootMaterializerPhase::InitialHandleProducersPrepared;
                Ok(())
            }
            Err(error) => {
                self.discard_prepared_initial_handle_producers(
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    memory_control,
                    machine_facets,
                    devices,
                    invocations,
                )?;
                Err(error)
            }
        }
    }

    /// Preflight all root tables before the first BootStaged mutation, then commit the exact
    /// canonical handle sets and bind the MM handoff to its actual table snapshot.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stage_prepared_initial_handles<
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::InitialHandleProducersPrepared {
            return Err(BootMaterializerError::WrongPhase);
        }
        let mut plans =
            [const { MaybeUninit::<crate::lifecycle::PreparedBootRootHandleStaging>::uninit() };
                MAX_BOOT_ROOTS];
        let mut prepared_roots = 0usize;
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let start = initial_handle_journal_index(root_index, 0);
            let end = start + root.initial_handle_count as usize;
            let draft = self.root_launch_draft(root_index)?;
            match lifecycle
                .prepare_boot_root_handle_staging(draft, &self.initial_handles[start..end])
            {
                Ok(plan) => {
                    plans[root_index].write(plan);
                    prepared_roots += 1;
                }
                Err(status) => {
                    for plan in plans.iter_mut().take(prepared_roots).rev() {
                        // SAFETY: staging preflight is effect-free and initialized this prefix.
                        unsafe { plan.assume_init_drop() };
                    }
                    self.discard_prepared_initial_handle_producers(
                        lifecycle,
                        endpoints,
                        publication_permits,
                        handoff,
                        memory_control,
                        machine_facets,
                        devices,
                        invocations,
                    )?;
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            }
        }

        for root_index in 0..prepared_roots {
            let root = self
                .blueprint
                .root(root_index)
                .expect("whole-generation preflight fixed every root");
            let start = initial_handle_journal_index(root_index, 0);
            let end = start + root.initial_handle_count as usize;
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let plan = unsafe { plans[root_index].assume_init_read() };
            let snapshot = lifecycle.commit_boot_root_handle_staging(
                draft,
                plan,
                &mut self.initial_handles[start..end],
            );
            self.root_initial_handle_snapshots[root_index] = Some(snapshot);
        }
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .expect("staging preflight fixed every root");
            let snapshot = self.root_initial_handle_snapshots[root_index]
                .expect("staging commit produced a non-zero table snapshot");
            for handle_index in 0..root.initial_handle_count as usize {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(root_index, handle_index)]
                .expect("producer journal retains every committed object identity");
                if object.kind == HandleType::BootMemoryHandoff {
                    handoff.commit_initial_table_binding(object, snapshot);
                } else if object.kind == HandleType::MemoryControl {
                    memory_control.commit_initial_table_binding(object, snapshot);
                } else if object.kind == HandleType::Device {
                    devices
                        .bind_boot_initial_handle_table(object, snapshot)
                        .expect("staged boot Device must accept its exact root table snapshot");
                } else if object.kind == HandleType::AuditStream {
                    invocations
                        .commit_audit_initial_table_binding(object, snapshot)
                        .expect("staged AuditStream must bind its exact root table snapshot");
                }
            }
        }
        self.phase = BootMaterializerPhase::InitialHandlesStaged;
        Ok(())
    }

    /// Abort either the complete producer set or the complete BootStaged table set. All table and
    /// publication-permit preflights finish before the first mutation; callers may then continue
    /// through the existing launch-draft/page rollback path.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn abort_initial_handle_staging<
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase == BootMaterializerPhase::InitialHandleProducersPrepared {
            self.preflight_complete_initial_handle_cleanup(
                endpoints,
                handoff,
                memory_control,
                machine_facets,
                devices,
                invocations,
                true,
            )?;
            return self.discard_prepared_initial_handle_producers(
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                memory_control,
                machine_facets,
                devices,
                invocations,
            );
        }
        if self.phase != BootMaterializerPhase::InitialHandlesStaged {
            return Err(BootMaterializerError::WrongPhase);
        }

        let mut plans = [const { MaybeUninit::<crate::lifecycle::PreparedBootRootHandleAbort>::uninit() };
            MAX_BOOT_ROOTS];
        let mut prepared_roots = 0usize;
        for root_index in 0..self.blueprint.root_count as usize {
            let draft = self.root_launch_draft(root_index)?;
            match lifecycle.prepare_boot_root_handle_abort(draft) {
                Ok(plan) => {
                    plans[root_index].write(plan);
                    prepared_roots += 1;
                }
                Err(status) => {
                    for plan in plans.iter_mut().take(prepared_roots).rev() {
                        // SAFETY: abort preflight is effect-free and initialized this prefix.
                        unsafe { plan.assume_init_drop() };
                    }
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            }
        }
        let permit_generations = self.preflight_endpoint_permit_abort(publication_permits)?;
        if let Err(error) = self.preflight_complete_initial_handle_cleanup(
            endpoints,
            handoff,
            memory_control,
            machine_facets,
            devices,
            invocations,
            true,
        ) {
            for plan in plans.iter_mut().take(prepared_roots).rev() {
                // SAFETY: handle-abort preflight initialized this exact prefix and no commit ran.
                unsafe { plan.assume_init_drop() };
            }
            return Err(error);
        }
        self.commit_endpoint_permit_abort(publication_permits, &permit_generations);
        let mut router = BootObjectRouter::new_with_audit(
            endpoints,
            handoff,
            memory_control,
            machine_facets,
            Some(devices),
            invocations,
        );
        for root_index in (0..prepared_roots).rev() {
            let plan = unsafe { plans[root_index].assume_init_read() };
            lifecycle.commit_boot_root_handle_abort(plan, &mut router);
        }
        self.clear_initial_handle_journal();
        self.phase = BootMaterializerPhase::LaunchDraftsFailed;
        Ok(())
    }

    /// Normalize only the two fully unpublished initial-handle construction phases.  The
    /// generation ledger must still own every root lease and must have no started root.  Mixed
    /// publication (`PmStartFailed`/`MmStartFailed`, a Consumed permit, or a Published Endpoint)
    /// is deliberately rejected by the phase and exact permit/endpoint preflights.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn normalize_unpublished_initial_handle_state<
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
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<bool, BootMaterializerError> {
        match self.phase {
            BootMaterializerPhase::InitialHandleProducersPrepared
            | BootMaterializerPhase::InitialHandlesStaged => {
                self.preflight_initial_handle_normalization_ledger(ledger)?;
                self.abort_initial_handle_staging(
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    memory_control,
                    machine_facets,
                    devices,
                    invocations,
                )?;
                Ok(true)
            }
            BootMaterializerPhase::PmStartFailed
            | BootMaterializerPhase::MmStartFailed
            | BootMaterializerPhase::PmStarted
            | BootMaterializerPhase::MmStarted => Err(BootMaterializerError::WrongPhase),
            _ => Ok(false),
        }
    }

    /// Live-transaction form of unpublished initial-handle normalization. Production must retain
    /// the transaction (and therefore the protected source borrow) until local rollback retires;
    /// it cannot drop the transaction merely to recover a direct ledger borrow.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn normalize_failed_materialization_initial_handles<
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
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<bool, BootMaterializerError> {
        match self.phase {
            BootMaterializerPhase::InitialHandleProducersPrepared
            | BootMaterializerPhase::InitialHandlesStaged => {
                if transaction.phase() != BootGenerationPhase::RootViewsUnpublished {
                    return Err(BootMaterializerError::LedgerRejected(
                        BootGenerationLedgerError::WrongPhase,
                    ));
                }
                for root_index in 0..self.blueprint.root_count as usize {
                    let root = self
                        .blueprint
                        .root(root_index)
                        .ok_or(BootMaterializerError::WrongRoot)?;
                    let draft = self.root_launch_draft(root_index)?;
                    transaction
                        .preflight_materializer_root_view_lease(
                            root_index,
                            self.generation,
                            root.role,
                            draft.address_space(),
                        )
                        .map_err(BootMaterializerError::LedgerRejected)?;
                }
                self.abort_initial_handle_staging(
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    memory_control,
                    machine_facets,
                    devices,
                    invocations,
                )?;
                Ok(true)
            }
            BootMaterializerPhase::PmStartFailed
            | BootMaterializerPhase::MmStartFailed
            | BootMaterializerPhase::PmStarted
            | BootMaterializerPhase::MmStarted => Err(BootMaterializerError::WrongPhase),
            _ => Ok(false),
        }
    }

    fn preflight_initial_handle_normalization_ledger(
        &self,
        ledger: &BootGenerationLedger,
    ) -> Result<(), BootMaterializerError> {
        match ledger.phase() {
            BootGenerationPhase::RootViewsUnpublished => {
                for root_index in 0..self.blueprint.root_count as usize {
                    let root = self
                        .blueprint
                        .root(root_index)
                        .ok_or(BootMaterializerError::WrongRoot)?;
                    let draft = self.root_launch_draft(root_index)?;
                    ledger
                        .preflight_materializer_root_view_lease(
                            root_index,
                            self.generation,
                            root.role,
                            draft.address_space(),
                        )
                        .map_err(BootMaterializerError::LedgerRejected)?;
                }
                Ok(())
            }
            BootGenerationPhase::SourceReleasePending | BootGenerationPhase::RootsMaterialized
                if ledger.unpublished_root_leases_ready_for_rollback() =>
            {
                Ok(())
            }
            _ => Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase,
            )),
        }
    }

    fn verify_pm_start_failed_root_plan(
        &self,
        root_index: usize,
        plan: BootRootStartPlan,
        draft: &BootRootLaunchDraft,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<(), BootMaterializerError> {
        let seal_digest = self
            .root_seal_digests
            .get(root_index)
            .copied()
            .flatten()
            .ok_or(BootMaterializerError::WrongPhase)?;
        if plan.generation() != self.generation
            || plan.root_index() != root_index as u32
            || plan.process() != draft.process()
            || plan.thread() != draft.thread()
            || plan.permit() != draft.permit()
            || plan.launch_authority() != draft.authority()
            || plan.system_issuer() != draft.system_issuer()
            || plan.launch_operation() != draft.launch()
            || plan.role() != draft.role()
            || plan.address_space() != draft.address_space()
            || plan.context() != draft.context()
            || plan.lifecycle_epoch() != draft.lifecycle_epoch()
            || plan.initial_layout_seal_digest() != seal_digest
            || plan.initial_handle_table() != initial_handle_table
            || draft.boot_generation() != self.generation
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        Ok(())
    }

    /// Normalize the non-PM producer/table side of a failed PM start.  `fail_pm_start` has
    /// already committed PM's exact StartFailed fact, PM table abort and PM permit abort before
    /// installing `PmStartFailed`; that phase plus the immutable journal is the bounded witness
    /// for PM.  This routine therefore never inspects or touches a PM publication permit.  It
    /// only removes the still-prepared non-PM producer state so the existing ledger-owned D130
    /// rollback can perform detach, fault rollback and StartFailed publication for those roots.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn normalize_pm_start_failed_children<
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<bool, BootMaterializerError> {
        match self.phase {
            BootMaterializerPhase::PmStartFailed => {}
            BootMaterializerPhase::MmStartFailed => return Err(BootMaterializerError::WrongPhase),
            _ => return Ok(false),
        }
        let normalization = ledger
            .preflight_pm_start_failed_normalization(self.generation, endpoints.wait_core_mut())
            .map_err(BootMaterializerError::LedgerRejected)?;
        let pm_root_index = self.blueprint.pm_root_index as usize;
        let pm_root = normalization.pm_root();
        let pm_draft = self.root_launch_draft(pm_root_index)?;
        let pm_snapshot = self.root_initial_handle_snapshots[pm_root_index]
            .ok_or(BootMaterializerError::WrongPhase)?;
        self.verify_pm_start_failed_root_plan(pm_root_index, pm_root, pm_draft, pm_snapshot)?;
        let pm_termination = ledger
            .root_termination_fact(pm_root.process())
            .map_err(BootMaterializerError::LedgerRejected)?
            .ok_or(BootMaterializerError::WrongPhase)?;
        let pm_exit = ExitOperationId::new(pm_root.lifecycle_epoch().raw())
            .ok_or(BootMaterializerError::WrongPhase)?;
        lifecycle
            .verify_boot_root_terminal_fact(pm_root.process(), pm_exit, pm_termination)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if !lifecycle
            .handles(pm_root.process())
            .map_err(BootMaterializerError::AuthorityRejected)?
            .is_quiescent()
        {
            return Err(BootMaterializerError::AuthorityRejected(
                KernelStatus::StalePermit,
            ));
        }

        let root_count = self.blueprint.root_count as usize;
        let mut table_aborts: [Option<PreparedBootRootHandleAbort>; MAX_BOOT_ROOTS] =
            [const { None }; MAX_BOOT_ROOTS];
        for root_index in 0..root_count {
            if root_index == pm_root_index {
                continue;
            }
            let root = normalization
                .root(root_index)
                .ok_or(BootMaterializerError::WrongPhase)?;
            let draft = self.root_launch_draft(root_index)?;
            let staged_snapshot = lifecycle
                .boot_root_initial_handle_snapshot(draft)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let recorded_snapshot = self.root_initial_handle_snapshots[root_index]
                .ok_or(BootMaterializerError::WrongPhase)?;
            self.verify_pm_start_failed_root_plan(root_index, root, draft, staged_snapshot)?;
            if staged_snapshot != recorded_snapshot {
                return Err(BootMaterializerError::WrongTransaction);
            }
            table_aborts[root_index] = Some(
                lifecycle
                    .prepare_boot_root_handle_abort(draft)
                    .map_err(BootMaterializerError::AuthorityRejected)?,
            );
        }

        let mut permit_generations = [None; MAX_BOOT_INITIAL_HANDLES];
        for index in 0..self.endpoint_count {
            let record = self.endpoint_journal[index].ok_or(BootMaterializerError::WrongPhase)?;
            if record.provider_root_index as usize == pm_root_index {
                // PM publication permits were already aborted by fail_pm_start. `Consumed`
                // would mean publication won and is never an unpublished-rollback witness. The
                // PmStartFailed phase and immutable journal are the bounded witness for this
                // exact abort; do not query the arena or attempt a second abort here.
                continue;
            }
            let provider = self
                .root_launch_draft(record.provider_root_index as usize)?
                .process();
            permit_generations[index] = Some(
                publication_permits
                    .preflight_abort_prepared(record.publication_permit, record.endpoint, provider)
                    .map_err(BootMaterializerError::AuthorityRejected)?,
            );
        }

        // PM's table has already released its references.  Count only still-staged non-PM
        // handles, then add the producer-owned reference when it was not represented by a table
        // handle.  A live Unpublished endpoint must match that exact remaining count; a PM
        // endpoint whose remaining count is zero may already have been destroyed by PM abort.
        for index in 0..self.endpoint_count {
            let record = self.endpoint_journal[index].ok_or(BootMaterializerError::WrongPhase)?;
            let mut references = self.initial_handle_objects[..]
                .iter()
                .enumerate()
                .filter(|(object_index, object)| {
                    let root_index = *object_index / MAX_INITIAL_HANDLE_ENTRIES;
                    root_index != pm_root_index
                        && object.is_some_and(|object| object == record.endpoint)
                })
                .count() as u32;
            if !record.provider_reference_in_handle {
                references = references
                    .checked_add(1)
                    .ok_or(BootMaterializerError::WrongPhase)?;
            }
            if references == 0 && record.provider_root_index as usize == pm_root_index {
                match endpoints.publication(record.endpoint) {
                    Err(KernelStatus::StaleHandle) => continue,
                    Err(KernelStatus::OperationDenied) => {
                        return Err(BootMaterializerError::AuthorityRejected(
                            KernelStatus::StalePermit,
                        ));
                    }
                    Ok(_) => {
                        return Err(BootMaterializerError::AuthorityRejected(
                            KernelStatus::AlreadyCompleted,
                        ));
                    }
                    Err(status) => return Err(BootMaterializerError::AuthorityRejected(status)),
                }
            }
            let provider = self
                .root_launch_draft(record.provider_root_index as usize)?
                .process();
            endpoints
                .preflight_unpublished_reference_set(record.endpoint, provider, references)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }

        for root_index in 0..root_count {
            if root_index == pm_root_index {
                continue;
            }
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            for handle_index in 0..root.initial_handle_count as usize {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(root_index, handle_index)]
                .ok_or(BootMaterializerError::WrongPhase)?;
                let result = match object.kind {
                    HandleType::BootMemoryHandoff => handoff.preflight_unpublished_return(object),
                    HandleType::MemoryControl => {
                        memory_control.preflight_unpublished_return(object)
                    }
                    HandleType::Clock | HandleType::HiveBaseGateway => {
                        machine_facets.preflight_unpublished_return(object)
                    }
                    HandleType::Device => devices.preflight_unpublished_return(object),
                    HandleType::AuditStream => {
                        invocations.preflight_audit_unpublished_return(object)
                    }
                    HandleType::Endpoint => self
                        .preflight_initial_endpoint_return(
                            endpoints,
                            root_index,
                            handle_index,
                            object,
                            Some(pm_root_index),
                        )
                        .map_err(|error| match error {
                            BootMaterializerError::AuthorityRejected(status) => status,
                            _ => KernelStatus::StalePermit,
                        }),
                    HandleType::Process | HandleType::StartPermit | HandleType::LaunchAuthority => Ok(()),
                    _ => Err(KernelStatus::WrongHandleType),
                };
                result.map_err(BootMaterializerError::AuthorityRejected)?;
            }
        }

        // All fallible checks are complete.  From this point every operation is the typed
        // prepared commit half; no recoverable error may be introduced after the first mutation.
        for index in (0..self.endpoint_count).rev() {
            let record = self.endpoint_journal[index]
                .expect("normalization preflight fixed the dense endpoint journal");
            if record.provider_root_index as usize != pm_root_index {
                publication_permits.commit_abort_prepared(
                    record.publication_permit,
                    permit_generations[index].expect("non-PM permit preflight is complete"),
                );
            }
        }
        {
            let mut router = BootObjectRouter::new_with_audit(
                endpoints,
                handoff,
                memory_control,
                machine_facets,
                Some(devices),
                invocations,
            );
            for root_index in (0..root_count).rev() {
                if root_index == pm_root_index {
                    continue;
                }
                lifecycle.commit_boot_root_handle_abort(
                    table_aborts[root_index]
                        .take()
                        .expect("non-PM table abort preflight is complete"),
                    &mut router,
                );
            }
        }
        for index in (0..self.endpoint_count).rev() {
            let record = self.endpoint_journal[index]
                .expect("endpoint journal remains immutable until final cleanup");
            if !record.provider_reference_in_handle {
                endpoints.release(record.endpoint);
            }
        }
        ledger.commit_pm_start_failed_wait_source_cleanup(normalization, endpoints.wait_core_mut());
        self.clear_initial_handle_journal();
        self.phase = BootMaterializerPhase::LaunchDraftsFailed;
        Ok(true)
    }

    /// Transfer each complete verified bulk profile, its owner-root set digest and the exact
    /// Endpoint ObjectRef staged at its sealed target slot into MemoryControl's Prepared journal.
    /// Retaining only a key/slot projection would lose runtime policy authority and let a later
    /// Close/reuse redirect the profile.
    fn capture_runtime_bulk_profiles(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        memory_control: &mut MemoryControlAuthority,
    ) -> Result<(), BootMaterializerError> {
        self.require_transaction(transaction)?;
        let memory_control_object = self.mm_memory_control_object()?;
        let mut local_index = 0;
        for owner_index in 0..self.blueprint.root_count as usize {
            let owner_source = transaction
                .root(owner_index)
                .map_err(|_| BootMaterializerError::WrongTransaction)?;
            for profile in owner_source.bulk_buffer_window_profiles
                [..owner_source.blueprint.bulk_buffer_window_count() as usize]
                .iter()
                .copied()
                .flatten()
            {
                let mut handle = None;
                for index in 0..owner_source.blueprint.initial_handle_count as usize {
                    let intent = owner_source
                        .initial_handles
                        .intent(index)
                        .map_err(|_| BootMaterializerError::WrongTransaction)?;
                    if intent.target_slot == profile.endpoint_client_slot {
                        if handle.replace((index, intent)).is_some() {
                            return Err(BootMaterializerError::WrongTransaction);
                        }
                    }
                }
                let (handle_index, intent) =
                    handle.ok_or(BootMaterializerError::WrongTransaction)?;
                let endpoint = self.initial_handle_objects
                    [initial_handle_journal_index(owner_index, handle_index)]
                .filter(|object| object.kind == HandleType::Endpoint)
                .ok_or(BootMaterializerError::WrongPhase)?;
                let binding = if intent.source_kind == BootHandleSourceKind::M1SystemEndpointClient
                    && intent.source_root_index == shared::boot_root::NO_ROOT_INDEX
                {
                    MemoryControlBulkProfileBinding::from_peer_materializer(
                        owner_index as u32,
                        profile,
                        owner_source.blueprint.bulk_buffer_window_policy_digest(),
                        endpoint,
                    )
                } else {
                    let record = self.bulk_windows.get(local_index).copied().flatten()
                        .ok_or(BootMaterializerError::WrongTransaction)?;
                    local_index += 1;
                    if record.owner_root_index != owner_index as u32
                        || record.profile_key != profile.profile_key.raw()
                        || record.endpoint_client_slot != profile.endpoint_client_slot
                        || record.provider_root_index != intent.source_root_index
                    {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                    let owner = self.root_launch_draft(owner_index)?;
                    let provider = self.root_launch_draft(record.provider_root_index as usize)?;
                    MemoryControlBulkProfileBinding::from_materializer(
                        record,
                        owner.process(),
                        owner.address_space(),
                        endpoint,
                        provider.process(),
                        provider.address_space(),
                    )
                }
                .ok_or(BootMaterializerError::WrongTransaction)?;
                memory_control
                    .stage_bulk_profile(memory_control_object, binding)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
            }
        }
        if local_index != self.bulk_window_count {
            return Err(BootMaterializerError::WrongTransaction);
        }
        for profile in self.blueprint.ordinary_bulk_windows.iter().copied().flatten() {
            let binding = MemoryControlBulkProfileBinding::from_ordinary_machine_policy(profile)
                .ok_or(BootMaterializerError::WrongTransaction)?;
            memory_control.stage_bulk_profile(memory_control_object, binding)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        Ok(())
    }

    /// Transfer each complete verified DMA profile, its per-root set digest and the exact Device
    /// ObjectRef already prepared for that root into MemoryControl. This must finish before the
    /// boot source or initial-producer journal can retire.
    fn capture_runtime_dma_profiles(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
        memory_control: &mut MemoryControlAuthority,
    ) -> Result<(), BootMaterializerError> {
        self.require_transaction(transaction)?;
        let memory_control_object = self.mm_memory_control_object()?;
        let mut staged = 0usize;
        for owner_root_index in 0..self.blueprint.root_count as usize {
            let root = transaction
                .root(owner_root_index)
                .map_err(|_| BootMaterializerError::WrongTransaction)?;
            let expected_count = root.blueprint.driver_dma_window_count() as usize;
            if crate::boot_generation::driver_dma_window_policy_projection_digest(
                &root.driver_dma_window_profiles,
                expected_count,
            ) != Some(root.blueprint.driver_dma_window_policy_digest())
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            if expected_count == 0 {
                continue;
            }

            let mut device_handle_index = None;
            for handle_index in 0..root.blueprint.initial_handle_count as usize {
                let intent = root
                    .initial_handles
                    .intent(handle_index)
                    .map_err(|_| BootMaterializerError::WrongTransaction)?;
                if intent.source_kind == BootHandleSourceKind::Device
                    && device_handle_index.replace(handle_index).is_some()
                {
                    return Err(BootMaterializerError::WrongTransaction);
                }
            }
            let device_handle_index =
                device_handle_index.ok_or(BootMaterializerError::WrongTransaction)?;
            let device = self.initial_handle_objects
                [initial_handle_journal_index(owner_root_index, device_handle_index)]
            .filter(|object| object.kind == HandleType::Device)
            .ok_or(BootMaterializerError::WrongPhase)?;

            for profile in root.driver_dma_window_profiles[..expected_count]
                .iter()
                .copied()
                .flatten()
            {
                let binding =
                    MemoryControlDmaProfileBinding::from_materializer(root, profile, device)
                        .ok_or(BootMaterializerError::WrongTransaction)?;
                memory_control
                    .stage_dma_profile(memory_control_object, binding)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                staged += 1;
            }
        }
        if Some(staged) != self.blueprint.driver_dma_window_count_total() {
            return Err(BootMaterializerError::WrongTransaction);
        }
        Ok(())
    }

    pub(crate) fn initial_handle_object(
        &self,
        root_index: usize,
        handle_index: usize,
    ) -> Option<ObjectRef> {
        if self.phase == BootMaterializerPhase::Retired
            || root_index >= MAX_BOOT_ROOTS
            || handle_index >= MAX_INITIAL_HANDLE_ENTRIES
        {
            return None;
        }
        self.initial_handle_objects
            .get(initial_handle_journal_index(root_index, handle_index))
            .copied()
            .flatten()
    }

    pub(crate) fn initial_handle_snapshot(
        &self,
        root_index: usize,
    ) -> Option<HandleTableSnapshotId> {
        if self.phase == BootMaterializerPhase::Retired {
            return None;
        }
        self.root_initial_handle_snapshots
            .get(root_index)
            .copied()
            .flatten()
    }

    /// Close the actual published journal into the D114 ledger. This is the sole production
    /// producer of capacity/root materialization receipts: it recomputes every root from live
    /// object, mapping, resident, layout, lifecycle and InitialHandleTable facts before asking the
    /// short-lived transaction to perform its all-or-nothing ledger commit.
    pub(crate) fn commit_resident_receipts(
        &mut self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
    ) -> Result<BootResidentMaterializationReceipt, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::InitialHandlesStaged
            || transaction.generation() != self.generation
            || transaction.blueprint_ref() != &self.blueprint
            || self.drafted_launch_count != self.blueprint.root_count as usize
            || self.reserved_launch_count != self.blueprint.root_count as usize
            || self.owned_address_space_count != self.blueprint.root_count as usize
            || self.reserved_mapping_count != self.blueprint.requirements.mapping_records as usize
            || self.object_count != self.blueprint.requirements.memory_objects as usize
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
            || self.prepared_initial_handle_count
                != self.blueprint.requirements.initial_handle_slots as usize
            // Local clients may alias their provider's Endpoint. Peer imports have their own
            // receiver-local identity. Count unique actual objects in the original staged journal;
            // endpoint_count remains solely the local publication/permit journal length.
            || self
                .initial_handle_objects
                .iter()
                .enumerate()
                .filter(|(index, object)| {
                    object.is_some_and(|object| {
                        object.kind == HandleType::Endpoint
                            && !self.initial_handle_objects[..*index].contains(&Some(object))
                    })
                })
                .count()
                != self.blueprint.requirements.endpoint_objects as usize
            || self
                .initial_handle_objects
                .iter()
                .flatten()
                .filter(|object| object.kind == HandleType::Device)
                .count()
                != self.blueprint.requirements.device_objects as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        // The receipt is a private in-memory snapshot written once by complete_object_registry
        // from these same fields; no external participant or storage sits between the write and
        // this read, so the former field-by-field re-comparison is gone.

        let capacity_digest = self.capacity_journal_digest(registry)?;
        let capacity = BootCapacityReservationReceipt::from_materializer(
            self.generation,
            self.blueprint.bundle_digest,
            self.source_lease_epoch,
            self.blueprint.requirements,
            capacity_digest,
        )
        .ok_or(BootMaterializerError::WrongTransaction)?;

        let mut receipts = [None; MAX_BOOT_ROOTS];
        for root_index in 0..self.blueprint.root_count as usize {
            receipts[root_index] = Some(self.root_materialization_receipt(root_index, registry)?);
        }
        transaction
            .commit_verified_resident_set(capacity, &receipts)
            .map_err(BootMaterializerError::LedgerRejected)
    }

    /// RootsMaterialized 后唯一的 PM-first StartCommit composite。Every fallible lifecycle,
    /// Endpoint, machine-facet and ledger check completes before the first mutation. The commit
    /// then publishes PM-owned child permits, provider endpoints, root-bound machine facets and
    /// the ledger transition before Process Live / initial Thread Ready become schedulable.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_pm<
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
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        now: Deadline,
    ) -> Result<StartFact, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::InitialHandlesStaged {
            return Err(BootMaterializerError::WrongPhase);
        }
        let pm_root_index = self.blueprint.pm_root_index as usize;
        let pm_root = self
            .blueprint
            .root(pm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let pm_table = self.root_initial_handle_snapshots[pm_root_index]
            .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
            .ok_or(BootMaterializerError::WrongPhase)?;
        let pinned_permit_mask = self.pm_start_permit_mask(pm_root_index)?;
        let expected_permit_mask =
            boot_root_mask(self.blueprint.root_count) & !(1u16 << self.blueprint.pm_root_index);
        if pinned_permit_mask != expected_permit_mask {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let pm_draft = self.root_launch_draft(pm_root_index)?;
        let admission = ledger
            .preflight_pm_start_admission(
                self.generation,
                pm_draft.process(),
                pm_table,
                pinned_permit_mask,
            )
            .map_err(BootMaterializerError::LedgerRejected)?;

        let root_plan = admission.root_start();
        self.preflight_start_failure_available(
            ledger,
            lifecycle,
            publication_permits,
            fault,
            resident,
            pm_root_index,
            pm_draft,
            root_plan,
            None,
        )?;
        // WaitSource creation remains retryable because arm destroys any partial private prefix.
        // Once it returns, every later rejection consumes this exact terminal outcome.
        let ledger_plan = ledger
            .arm_pm_start_wait_facets(admission, endpoints.wait_core_mut())
            .map_err(BootMaterializerError::LedgerRejected)?;
        let lease = ledger
            .preflight_root_view_lease(root_plan)
            .expect("PM admission and late arm preserve the exact root-view lease");

        let preflight = (|| {
            let thread = ThreadKey::new(root_plan.thread().slot, root_plan.thread().generation)
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let context = root_plan.context();
            let origin = FaultOrigin {
                subject: context.subject,
                workspace: context.workspace.workspace,
                package_instance: context.package_instance,
            };
            let publish_plan = fault
                .preflight_publish_initial_views(
                    lease,
                    thread,
                    root_plan.process(),
                    root_plan.lifecycle_epoch(),
                    origin,
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let pm_context = pm_draft.context();
            let lifecycle_plan = {
                let router = BootObjectRouter::new_with_memory_control(
                    endpoints,
                    handoff,
                    memory_control,
                    machine_facets,
                    Some(devices),
                );
                lifecycle
                    .preflight_boot_start_commit_from_ledger(root_plan, None, &router, now)
                    .map_err(BootMaterializerError::AuthorityRejected)?
            };

            let mut publication_plans: [Option<PreparedBootRootPublication>;
                MAX_INITIAL_HANDLE_ENTRIES] = [const { None }; MAX_INITIAL_HANDLE_ENTRIES];
            let mut publication_plan_count = 0usize;
            let mut endpoint_plan_count = 0usize;
            for handle_index in 0..pm_root.initial_handle_count as usize {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(pm_root_index, handle_index)]
                .ok_or(BootMaterializerError::WrongPhase)?;
                if let Some(record) = self.endpoint_journal[..self.endpoint_count]
                    .iter()
                    .flatten()
                    .find(|record| {
                        record.provider_root_index == pm_root_index as u32
                            && record.provider_handle_index == handle_index as u32
                    })
                    .copied()
                {
                    let slot = publication_plans
                        .get_mut(publication_plan_count)
                        .ok_or(BootMaterializerError::CapacityExceeded)?;
                    *slot = Some(PreparedBootRootPublication::Endpoint(
                        endpoints
                            .preflight_boot_publication(
                                publication_permits,
                                record.publication_permit,
                                record.endpoint,
                                pm_draft.process(),
                                pm_context,
                            )
                            .map_err(BootMaterializerError::AuthorityRejected)?,
                    ));
                    publication_plan_count += 1;
                    endpoint_plan_count += 1;
                    continue;
                }
                match object.kind {
                    HandleType::HiveBaseGateway | HandleType::Clock => {
                        let slot = publication_plans
                            .get_mut(publication_plan_count)
                            .ok_or(BootMaterializerError::CapacityExceeded)?;
                        *slot = Some(PreparedBootRootPublication::MachineFacet(
                            machine_facets
                                .preflight_activate(
                                    object,
                                    self.generation,
                                    pm_root.role,
                                    pm_draft.process(),
                                    pm_draft.lifecycle_epoch(),
                                    pm_table,
                                )
                                .map_err(BootMaterializerError::AuthorityRejected)?,
                        ));
                        publication_plan_count += 1;
                    }
                    HandleType::BootMemoryHandoff => {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                    _ => {}
                }
            }
            if endpoint_plan_count
                != self.endpoint_journal[..self.endpoint_count]
                    .iter()
                    .flatten()
                    .filter(|record| record.provider_root_index == pm_root_index as u32)
                    .count()
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            Ok((
                lifecycle_plan,
                publication_plans,
                publication_plan_count,
                endpoint_plan_count,
                publish_plan,
            ))
        })();
        let (
            lifecycle_plan,
            mut publication_plans,
            publication_plan_count,
            endpoint_plan_count,
            publish_plan,
        ) = match preflight {
            Ok(prepared) => prepared,
            Err(error) => {
                let status = match error {
                    BootMaterializerError::AuthorityRejected(status) => status as u64,
                    _ => KernelStatus::OperationDenied as u64,
                };
                let wakes = self.fail_pm_start(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    memory_control,
                    machine_facets,
                    devices,
                    fault,
                    resident,
                    status,
                );
                assert!(
                    wakes.as_slice().is_empty(),
                    "PM is not schedulable before its failed StartCommit"
                );
                return Err(error);
            }
        };

        let fact = lifecycle.commit_boot_start_with(
            lifecycle_plan,
            BootStartPublicationEffects {
                provides_ipc: endpoint_plan_count != 0,
                requires_device_reclaim: false,
            },
            |fact, _lifecycle| {
                let lease = ledger.take_root_view_lease(root_plan);
                fault.commit_publish_initial_views(lease, publish_plan);
                for plan in publication_plans[..publication_plan_count]
                    .iter_mut()
                    .map(Option::take)
                    .flatten()
                {
                    match plan {
                        PreparedBootRootPublication::Endpoint(plan) => {
                            endpoints.commit_boot_publication(publication_permits, plan);
                        }
                        PreparedBootRootPublication::MachineFacet(plan) => {
                            machine_facets.commit_activate(plan, fact);
                        }
                    }
                }
                ledger.commit_pm_started(ledger_plan, fact);
            },
        );
        self.phase = BootMaterializerPhase::PmStarted;
        Ok(fact)
    }

    /// Accept PM initialization failure only while this materializer still owns the pre-MM
    /// registry. The generation/D90 half atomically freezes PM, terminalizes every unstarted root
    /// and returns the Prepared handoff. Physical page/backing reclamation is deliberately a
    /// resumable follow-up: `PmReadyFailurePending` keeps this journal as the unique cleanup owner
    /// and prevents MM start, import, normal rollback, or materializer destruction.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    #[cfg(test)]
    pub(crate) fn fail_pm_ready<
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
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        handoff: &mut BootMemoryHandoffAuthority,
        invocations: &mut InvocationArena<INVOCATIONS>,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        pm_process: ObjectRef,
        exit: ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootMaterializerError>
    {
        self.preflight_pm_ready_failure()?;
        let committed = terminate_boot_pm_ready_failed_from_materializer(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            invocations,
            memory_control,
            machine_facets,
            devices,
            fault,
            resident,
            pm_process,
            exit,
            status,
            failure_digest,
        )
        .map_err(|error| match error {
            BootPmTerminationError::LedgerRejected(error) => {
                BootMaterializerError::LedgerRejected(error)
            }
            BootPmTerminationError::AuthorityRejected(status) => {
                BootMaterializerError::AuthorityRejected(status)
            }
        })?;
        self.commit_pm_ready_failure();
        Ok(committed)
    }

    /// Read-only materializer admission paired with the PM ReadyFailed D90 transaction.
    pub(crate) fn preflight_pm_ready_failure(&self) -> Result<(), BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::PmStarted | BootMaterializerPhase::PmReadyFailurePending
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        Ok(())
    }

    /// Consume the materializer side after the prevalidated PM ReadyFailed D90 commits.
    pub(crate) fn commit_pm_ready_failure(&mut self) {
        assert!(matches!(
            self.phase,
            BootMaterializerPhase::PmStarted | BootMaterializerPhase::PmReadyFailurePending
        ));
        if self.phase == BootMaterializerPhase::PmStarted {
            // Child producers are terminal; D90 owns PM's attachment snapshot. Retain only
            // page/layout and launch cleanup facts for the resumable physical teardown.
            self.clear_initial_handle_journal();
            self.phase = BootMaterializerPhase::PmReadyFailurePending;
        }
    }

    #[cfg(test)]
    pub(crate) const fn pm_ready_failure_cleanup_pending(&self) -> bool {
        matches!(self.phase, BootMaterializerPhase::PmReadyFailurePending)
    }

    /// Narrow MM entry: effect-free admission and the success/terminal finish live in separate
    /// non-inlined frames so their linear tokens can never reserve one combined VU stack frame.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_mm<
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
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        permit: ObjectRef,
        now: Deadline,
        scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
    ) -> Result<
        BootGenerationWaitCommit<StartFact, WAIT_THREADS>,
        BootMaterializerStartError<WAIT_THREADS>,
    > {
        scratch.clear_publication_plans();
        let ledger_plan = self.preflight_mm_start_identity(ledger, endpoints, permit)?;
        // Identity admission and terminal-cleanup admission are siblings: the former's
        // complete return/error storage retires before the latter walks VM/resident state.
        // No authority changes between them, so these are the same validated launch drafts.
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let mm_draft = self.root_launch_draft(mm_root_index)?;
        let pm_draft = self.root_launch_draft(self.blueprint.pm_root_index as usize)?;
        self.preflight_start_failure_available(
            ledger,
            lifecycle,
            publication_permits,
            fault,
            resident,
            mm_root_index,
            mm_draft,
            ledger_plan.root_start(),
            Some(pm_draft.process()),
        )?;
        let result = self.finish_mm_start(
            ledger,
            ledger_plan,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            memory_control,
            machine_facets,
            devices,
            fault,
            permit,
            now,
            scratch,
        );
        scratch.clear_publication_plans();
        match result {
            Ok(start) => Ok(start),
            Err((error, ledger_plan)) => {
                let status = match error {
                    BootMaterializerError::AuthorityRejected(status) => status as u64,
                    _ => KernelStatus::OperationDenied as u64,
                };
                let wakes = self.fail_non_pm_start(
                    ledger,
                    ledger_plan,
                    lifecycle,
                    endpoints,
                    publication_permits,
                    handoff,
                    memory_control,
                    machine_facets,
                    devices,
                    fault,
                    resident,
                    status,
                );
                Err(BootMaterializerStartError::new(error, wakes))
            }
        }
    }

    /// Effect-free MM identity admission. Dependency rejection remains retryable because
    /// neither the ledger nor any producer is mutated here.
    #[inline(never)]
    fn preflight_mm_start_identity<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        endpoints: &EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        permit: ObjectRef,
    ) -> Result<PreparedBootRootStart, BootMaterializerStartError<WAIT_THREADS>> {
        if self.phase != BootMaterializerPhase::PmStarted {
            return Err(BootMaterializerError::WrongPhase.into());
        }
        let pm_root_index = self.blueprint.pm_root_index as usize;
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let pm_draft = self.root_launch_draft(pm_root_index)?;
        let mm_draft = self.root_launch_draft(mm_root_index)?;
        let mm_root = self
            .blueprint
            .root(mm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        self.root_initial_handle_snapshots[mm_root_index]
            .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
            .ok_or(BootMaterializerError::WrongPhase)?;
        let ledger_plan = ledger
            .preflight_permit_start_with_wait(pm_draft.process(), permit, endpoints.wait_core())
            .map_err(BootMaterializerError::LedgerRejected)?;
        let root_plan = ledger_plan.root_start();
        if root_plan.root_index() != self.blueprint.mm_root_index
            || root_plan.permit() != permit
            || root_plan.process() != mm_draft.process()
            || root_plan.thread() != mm_draft.thread()
            || root_plan.role() != mm_root.role
            || root_plan.generation() != self.generation
        {
            return Err(BootMaterializerError::WrongRoot.into());
        }
        Ok(ledger_plan)
    }

    /// Start SYSTEM MM through the only non-PM boot composite that may run while this
    /// materializer still owns the boot registry. The ledger/DAG admission is checked first and
    /// remains retryable; after it succeeds, every later authority rejection is terminal and uses
    /// the exact typed table/D90 cleanup path.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn finish_mm_start<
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
        ledger_plan: PreparedBootRootStart,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        permit: ObjectRef,
        now: Deadline,
        scratch: &mut BootStartScratch<PUBLICATION_PERMITS>,
    ) -> Result<
        BootGenerationWaitCommit<StartFact, WAIT_THREADS>,
        (BootMaterializerError, PreparedBootRootStart),
    > {
        assert_eq!(self.phase, BootMaterializerPhase::PmStarted);
        let pm_root_index = self.blueprint.pm_root_index as usize;
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let pm_draft = self
            .root_launch_draft(pm_root_index)
            .expect("MM admission fixed the exact PM draft");
        let mm_draft = self
            .root_launch_draft(mm_root_index)
            .expect("MM admission fixed the exact MM draft");
        let mm_root = self
            .blueprint
            .root(mm_root_index)
            .expect("MM admission fixed the exact MM root");
        let mm_table = self.root_initial_handle_snapshots[mm_root_index]
            .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
            .expect("MM admission fixed the exact initial table snapshot");

        let root_plan = ledger_plan.root_start();
        assert_eq!(root_plan.root_index(), self.blueprint.mm_root_index);
        assert_eq!(root_plan.permit(), permit);
        assert_eq!(root_plan.process(), mm_draft.process());
        assert_eq!(root_plan.thread(), mm_draft.thread());
        assert_eq!(root_plan.role(), mm_root.role);
        assert_eq!(root_plan.generation(), self.generation);
        let lease = ledger
            .preflight_root_view_lease(root_plan)
            .expect("MM admission proved the exact root-view lease");

        macro_rules! terminal_mm_start {
            ($error:expr) => {{
                let error = $error;
                return Err((error, ledger_plan));
            }};
        }
        macro_rules! finish_try {
            ($result:expr) => {{
                match $result {
                    Ok(value) => value,
                    Err(error) => terminal_mm_start!(error),
                }
            }};
        }

        let thread = finish_try!(ThreadKey::new(
            root_plan.thread().slot,
            root_plan.thread().generation
        )
        .ok_or(BootMaterializerError::WrongTransaction));
        let context = root_plan.context();
        let origin = FaultOrigin {
            subject: context.subject,
            workspace: context.workspace.workspace,
            package_instance: context.package_instance,
        };
        let publish_plan = finish_try!(fault
            .preflight_publish_initial_views(
                lease,
                thread,
                root_plan.process(),
                root_plan.lifecycle_epoch(),
                origin,
            )
            .map_err(BootMaterializerError::AuthorityRejected));
        let mm_context = mm_draft.context();
        let lifecycle_plan = {
            let router = BootObjectRouter::new_with_memory_control(
                endpoints,
                handoff,
                memory_control,
                machine_facets,
                Some(devices),
            );
            finish_try!(lifecycle
                .preflight_boot_start_commit_from_ledger(
                    root_plan,
                    Some(pm_draft.process()),
                    &router,
                    now,
                )
                .map_err(BootMaterializerError::AuthorityRejected))
        };

        let mut publication_plan_count = 0usize;
        let mut endpoint_plan_count = 0usize;
        let mut handoff_object = None;
        for handle_index in 0..mm_root.initial_handle_count as usize {
            let object = finish_try!(self.initial_handle_objects
                [initial_handle_journal_index(mm_root_index, handle_index)]
            .ok_or(BootMaterializerError::WrongPhase));
            if let Some(record) = self.endpoint_journal[..self.endpoint_count]
                .iter()
                .flatten()
                .find(|record| {
                    record.provider_root_index == mm_root_index as u32
                        && record.provider_handle_index == handle_index as u32
                })
                .copied()
            {
                let slot = finish_try!(scratch
                    .publication_plans_mut()
                    .get_mut(publication_plan_count)
                    .ok_or(BootMaterializerError::CapacityExceeded));
                *slot = Some(PreparedBootRootPublication::Endpoint(finish_try!(
                    endpoints
                        .preflight_boot_publication(
                            publication_permits,
                            record.publication_permit,
                            record.endpoint,
                            mm_draft.process(),
                            mm_context,
                        )
                        .map_err(BootMaterializerError::AuthorityRejected)
                )));
                publication_plan_count += 1;
                endpoint_plan_count += 1;
                continue;
            }
            match object.kind {
                HandleType::BootMemoryHandoff => {
                    if handoff_object.replace(object).is_some() {
                        terminal_mm_start!(BootMaterializerError::WrongTransaction);
                    }
                }
                HandleType::HiveBaseGateway | HandleType::Clock => {
                    let slot = finish_try!(scratch
                        .publication_plans_mut()
                        .get_mut(publication_plan_count)
                        .ok_or(BootMaterializerError::CapacityExceeded));
                    *slot = Some(PreparedBootRootPublication::MachineFacet(finish_try!(
                        machine_facets
                            .preflight_activate(
                                object,
                                self.generation,
                                mm_root.role,
                                mm_draft.process(),
                                mm_draft.lifecycle_epoch(),
                                mm_table,
                            )
                            .map_err(BootMaterializerError::AuthorityRejected)
                    )));
                    publication_plan_count += 1;
                }
                _ => {}
            }
        }
        if endpoint_plan_count
            != self.endpoint_journal[..self.endpoint_count]
                .iter()
                .flatten()
                .filter(|record| record.provider_root_index == mm_root_index as u32)
                .count()
        {
            terminal_mm_start!(BootMaterializerError::WrongTransaction);
        }
        let handoff_object =
            finish_try!(handoff_object.ok_or(BootMaterializerError::WrongTransaction));
        let registry = finish_try!(self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase));
        let handoff_plan = finish_try!(handoff
            .preflight_arm(
                handoff_object,
                self.generation,
                mm_root.role,
                mm_draft.process(),
                mm_draft.lifecycle_epoch(),
                mm_table,
                registry.registry_digest(),
            )
            .map_err(BootMaterializerError::AuthorityRejected));

        let mut committed_wakes = None;
        let fact = lifecycle.commit_boot_start_with(
            lifecycle_plan,
            BootStartPublicationEffects {
                provides_ipc: endpoint_plan_count != 0,
                requires_device_reclaim: false,
            },
            |fact, lifecycle_view| {
                let lease = ledger.take_root_view_lease(root_plan);
                fault.commit_publish_initial_views(lease, publish_plan);
                let handoff_object = handoff_plan.object();
                handoff.commit_arm(handoff_plan, fact);
                let armed = handoff
                    .armed_fact(handoff_object, fact)
                    .expect("same-gate handoff arm must expose the exact committed fact");
                self.import_window
                    .arm(armed, lifecycle_view)
                    .expect("pre-sealed window must bind to the exact MM StartFact");
                for plan in scratch.publication_plans_mut()[..publication_plan_count]
                    .iter_mut()
                    .filter_map(Option::take)
                {
                    match plan {
                        PreparedBootRootPublication::Endpoint(plan) => {
                            endpoints.commit_boot_publication(publication_permits, plan);
                        }
                        PreparedBootRootPublication::MachineFacet(plan) => {
                            machine_facets.commit_activate(plan, fact);
                        }
                    }
                }
                committed_wakes = Some(ledger.commit_root_started_with_wait(
                    ledger_plan,
                    fact,
                    endpoints.wait_core_mut(),
                ));
            },
        );
        self.phase = BootMaterializerPhase::MmStarted;
        Ok(BootGenerationWaitCommit::new(
            fact,
            committed_wakes.expect("StartCommit closure commits ledger readiness"),
        ))
    }

    /// Persist a bounded MM initialization observation without changing lifecycle, generation,
    /// materializer or handoff phase. The caller identity is an unforgeable lifecycle token; the
    /// unique handoff object and registry are re-derived from this journal, and the authority must
    /// still prove the exact object Armed for the same StartFact.
    pub(crate) fn record_mm_initialization_failure<C: BootMonotonicSource>(
        &self,
        ledger: &mut BootGenerationLedger,
        handoff: &BootMemoryHandoffAuthority,
        clock: &mut C,
        caller: PreparedBootRootReady,
        presented_handoff: ObjectRef,
        stage: MmInitializationFailureStage,
        status: KernelStatus,
        failure_digest: [u8; 32],
    ) -> Result<BootMmInitializationDiagnostic, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::MmStarted {
            return Err(BootMaterializerError::WrongPhase);
        }
        let start = caller.into_start_fact();
        let (expected_handoff, registry) = self.preflight_mm_started_context(start)?;
        if presented_handoff != expected_handoff {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let handoff_fact = handoff
            .armed_fact(expected_handoff, start)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if handoff_fact.registry_snapshot_digest() != registry.registry_digest() {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let observed_at = clock
            .snapshot()
            .map_err(|_| BootMaterializerError::ClockUnavailable)?;
        ledger
            .record_mm_initialization_diagnostic(
                handoff_fact,
                stage,
                status,
                failure_digest,
                observed_at,
            )
            .map_err(BootMaterializerError::LedgerRejected)
    }

    /// Recompute the complete MM-started authority context before exposing the sealed transport
    /// window. The raw handle selects the one root-pinned object but contributes no identity or
    /// registry facts of its own.
    pub(crate) fn describe_mm_import_window(
        &self,
        handoff: &BootMemoryHandoffAuthority,
        start: StartFact,
        presented_handoff: ObjectRef,
    ) -> Result<crate::boot_import_window::BootImportWindowDescription, BootMaterializerError> {
        let (expected_handoff, registry) = self.preflight_mm_started_context(start)?;
        if presented_handoff != expected_handoff {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let armed = handoff
            .armed_fact(expected_handoff, start)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if armed.generation() != self.generation
            || armed.registry_snapshot_digest() != registry.registry_digest()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        self.import_window
            .describe(expected_handoff, start)
            .map_err(BootMaterializerError::AuthorityRejected)
    }

    /// Transfer the fully verified registry to SYSTEM MM and publish first Ready in one composite.
    ///
    /// The move-only gateway plan survives the safe, resumable middle state: every temporary PTE
    /// is closed and fenced before HiveBase may scrub its backing, and the window is never reopened
    /// after that point. Only a fully recycled `Closed` window may enter the final infallible import,
    /// materializer-retirement, handoff-consumption and Ready publication gate.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_boot_memory_handoff_and_mm_ready_outcome<
        G: BootMemoryImportGateway,
        R: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        gateway: &mut G,
        caller: PreparedBootRootReady,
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
        resident_gateway: &mut R,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        presented_handoff: ObjectRef,
        ready_contract_digest: [u8; 32],
        output: &mut MaybeUninit<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>>,
    ) -> Result<BootMaterializerCommitOutcome, BootMaterializerError> {
        let mut admission = MaybeUninit::uninit();
        self.prepare_mm_ready_admission_into(
            handoff,
            memory_control,
            caller,
            presented_handoff,
            ready_contract_digest,
            &mut admission,
        )?;
        // SAFETY: the effect-free producer initialized every field on success.
        let admission = unsafe { admission.assume_init_mut() };
        self.preflight_mm_ready_ledger_admission(ledger, admission, waits)?;
        match self.prepare_mm_ready_until_closed(
            admission,
            gateway,
            lifecycle,
            resident_gateway,
            resident,
        )? {
            MmReadyPrecloseOutcome::Retry(outcome) => Ok(outcome),
            MmReadyPrecloseOutcome::Closed => self.commit_mm_ready_after_closed(
                ledger,
                handoff,
                memory_control,
                gateway,
                // Transfer each original linear plan only after Closed. The backing
                // MaybeUninit is never read or dropped after these moves.
                unsafe {
                    PreparedMmReadyClosedPlans {
                        handoff: core::ptr::addr_of!(admission.handoff).read(),
                        memory_control: core::ptr::addr_of!(admission.memory_control).read(),
                    }
                },
                waits,
                output,
            ),
        }
    }

    /// Effect-free MM admission before any external staging. Write plans and request directly
    /// into the caller's slot; no WaitCore token survives resumable close/scrub progress.
    #[inline(never)]
    fn prepare_mm_ready_admission_into(
        &self,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        caller: PreparedBootRootReady,
        presented_handoff: ObjectRef,
        ready_contract_digest: [u8; 32],
        output: &mut MaybeUninit<PreparedMmReadyAdmission>,
    ) -> Result<(), BootMaterializerError> {
        let start = caller.into_start_fact();
        let (_roots, registry, transfer_digest) =
            self.preflight_mm_transfer(start, presented_handoff)?;
        let memory_control_object = self.mm_memory_control_object()?;
        let handoff = handoff
            .preflight_import_commit(
                presented_handoff,
                start,
                transfer_digest,
                ready_contract_digest,
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let memory_control = memory_control
            .preflight_activate(memory_control_object, start, registry.registry_digest())
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let request = BootMemoryImportCommitRequest {
            fact: handoff.fact(),
            root_count: self.blueprint.root_count,
            object_count: registry.object_count(),
            resident_page_count: u32::try_from(self.reserved_page_count)
                .map_err(|_| BootMaterializerError::CapacityExceeded)?,
            bulk_buffer_window_count: u32::try_from(self.bulk_window_count)
                .map_err(|_| BootMaterializerError::CapacityExceeded)?,
        };
        let output = output.as_mut_ptr();
        // All fallible admission checks precede these writes to unpublished storage.
        unsafe {
            core::ptr::addr_of_mut!((*output).handoff).write(handoff);
            core::ptr::addr_of_mut!((*output).memory_control).write(memory_control);
            core::ptr::addr_of_mut!((*output).request).write(request);
            core::ptr::addr_of_mut!((*output).start).write(start);
            core::ptr::addr_of_mut!((*output).presented_handoff).write(presented_handoff);
        }
        Ok(())
    }

    /// Prove the eventual ledger/WaitCore transition before external MM staging. The proof is
    /// deliberately destroyed on success because progress through close/scrub may retry; the
    /// Closed finalization sibling rebuilds the exact token immediately before commit.
    #[inline(never)]
    fn preflight_mm_ready_ledger_admission<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        admission: &PreparedMmReadyAdmission,
        waits: &WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Result<(), BootMaterializerError> {
        let mut output =
            MaybeUninit::<crate::boot_generation_ledger::PreparedBootMmReady<THREADS>>::uninit();
        unsafe {
            ledger.preflight_mm_handoff_ready_into(
                &admission.handoff,
                &admission.memory_control,
                waits,
                output.as_mut_ptr(),
            )
        }
        .map_err(BootMaterializerError::LedgerRejected)?;
        // SAFETY: direct-output preflight initialized the token; it is intentionally consumed
        // without commit because the later close/scrub progress can return a typed retry.
        unsafe { core::ptr::drop_in_place(output.as_mut_ptr()) };
        Ok(())
    }

    /// Resumable MM Ready admission. This sibling leaf owns only the pre-close digest, gateway
    /// and scrub/recycle state; the exact WaitCore batch is deliberately created by the Closed
    /// sibling after this frame returns.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn prepare_mm_ready_until_closed<
        G: BootMemoryImportGateway,
        R: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        admission: &PreparedMmReadyAdmission,
        gateway: &mut G,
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
        resident_gateway: &mut R,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<MmReadyPrecloseOutcome, BootMaterializerError> {
        // Close/scrub needs only these observations. Keep the original activation plans in
        // the caller until Closed, rather than moving them through this progress frame.
        let request = admission.request;
        let start = admission.start;
        let presented_handoff = admission.presented_handoff;
        if let Some(prepared) = self.prepared_mm_import.as_ref() {
            if prepared.request() != request {
                return Err(BootMaterializerError::WrongTransaction);
            }
        } else {
            let prepared = match gateway
                .prepare_import(request)
                .map_err(BootMaterializerError::AuthorityRejected)?
            {
                BootMemoryImportPrepareOutcome::Complete(prepared) => prepared,
                BootMemoryImportPrepareOutcome::Retry(retry) => {
                    if retry.request != request {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                    return Ok(MmReadyPrecloseOutcome::Retry(
                        BootMaterializerCommitOutcome::Retry {
                            stage: BootMaterializerRetryStage::ImportPrepare,
                            status: retry.status,
                        },
                    ));
                }
            };
            if prepared.request() != request {
                return Err(BootMaterializerError::WrongTransaction);
            }
            self.prepared_mm_import = Some(prepared);
        }

        match self.import_window.phase() {
            BootImportWindowPhase::Armed => {
                self.assert_import_window_close_unmaps_available();
                let prepared = self
                    .import_window
                    .prepare_close(
                        presented_handoff,
                        start,
                        lifecycle,
                        resident,
                        &mut self.prepared_page_unmaps,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                self.import_window.commit_close(
                    prepared,
                    lifecycle,
                    resident,
                    &mut self.prepared_page_unmaps,
                );
            }
            BootImportWindowPhase::Closing | BootImportWindowPhase::Closed => {}
            _ => return Err(BootMaterializerError::WrongPhase),
        }

        if self.import_window.phase() == BootImportWindowPhase::Closing {
            for index in 0..self.import_window.page_count() {
                if !self.import_window.page_needs_scrub(index) {
                    continue;
                }
                let request = self
                    .import_window
                    .scrub_request(index)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let scrubbed = match resident_gateway
                    .scrub_backing(request)
                    .map_err(BootMaterializerError::AuthorityRejected)?
                {
                    BootResidentScrubOutcome::Complete(scrubbed) => scrubbed,
                    BootResidentScrubOutcome::Retry(retry) => {
                        if retry.request() != request {
                            return Err(BootMaterializerError::WrongTransaction);
                        }
                        return Ok(MmReadyPrecloseOutcome::Retry(
                            BootMaterializerCommitOutcome::Retry {
                                stage: BootMaterializerRetryStage::ResidentScrub,
                                status: retry.status(),
                            },
                        ));
                    }
                };
                let prepared = self
                    .import_window
                    .prepare_recycle_page(index, scrubbed, resident)
                    .map_err(|(status, _)| BootMaterializerError::AuthorityRejected(status))?;
                self.import_window.commit_recycle_page(prepared, resident);
            }
        }
        if self.import_window.phase() != BootImportWindowPhase::Closed {
            return Err(BootMaterializerError::WrongPhase);
        }

        Ok(MmReadyPrecloseOutcome::Closed)
    }

    /// Closed-only MM Ready finalization. The WaitCore batch is born and consumed within this
    /// sibling frame, immediately before the existing infallible commit leaf.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn commit_mm_ready_after_closed<
        G: BootMemoryImportGateway,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        gateway: &mut G,
        plans: PreparedMmReadyClosedPlans,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: &mut MaybeUninit<BootGenerationWaitCommit<BootGenerationHealth, THREADS>>,
    ) -> Result<BootMaterializerCommitOutcome, BootMaterializerError> {
        let mut ledger_plan = MaybeUninit::uninit();
        unsafe {
            ledger.preflight_mm_handoff_ready_into(
                &plans.handoff,
                &plans.memory_control,
                waits,
                ledger_plan.as_mut_ptr(),
            )
        }
        .map_err(BootMaterializerError::LedgerRejected)?;
        // SAFETY: the direct-output preflight initialized every field exactly once and returned
        // success; no fallible operation can occur before the final leaf consumes this token.
        let ledger_plan = unsafe { ledger_plan.assume_init_mut() };
        let prepared_import = self
            .prepared_mm_import
            .take()
            .expect("Ready preflight retains the exact MM import plan");
        self.commit_mm_ready_tail(
            gateway,
            prepared_import,
            handoff,
            plans.handoff,
            memory_control,
            plans.memory_control,
            ledger,
            ledger_plan,
            waits,
            output,
        );
        Ok(BootMaterializerCommitOutcome::Committed)
    }

    /// The closed-window commit leaf. All identity, phase and WaitCore/publication proofs are
    /// complete at entry; this exact tail therefore has no fallible surface or recovery branch.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn commit_mm_ready_tail<
        G: BootMemoryImportGateway,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &mut self,
        gateway: &mut G,
        prepared_import: PreparedBootMemoryImport,
        handoff: &mut BootMemoryHandoffAuthority,
        handoff_plan: PreparedBootMemoryHandoffCommit,
        memory_control: &mut MemoryControlAuthority,
        memory_control_plan: PreparedMemoryControlActivation,
        ledger: &mut BootGenerationLedger,
        ledger_plan: &mut crate::boot_generation_ledger::PreparedBootMmReady<THREADS>,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
        output: &mut MaybeUninit<BootGenerationWaitCommit<BootGenerationHealth, THREADS>>,
    ) {
        gateway.commit_import(prepared_import);
        self.commit_retire_registry();
        let committed = handoff.commit_import(handoff_plan);
        let active_memory_control = memory_control.commit_activate(memory_control_plan);
        ledger.commit_mm_handoff_ready_into(
            ledger_plan,
            committed,
            active_memory_control,
            waits,
            output,
        );
    }

    fn preflight_mm_transfer(
        &self,
        start: StartFact,
        presented_handoff: ObjectRef,
    ) -> Result<
        (
            [Option<BootMemoryImportRoot>; MAX_BOOT_ROOTS],
            BootObjectRegistryReceipt,
            [u8; 32],
        ),
        BootMaterializerError,
    > {
        if self.phase != BootMaterializerPhase::MmStarted {
            return Err(BootMaterializerError::WrongPhase);
        }
        let (expected_handoff, registry) = self.preflight_mm_started_context(start)?;
        if expected_handoff != presented_handoff {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let (roots, substrate_registry, transfer_digest) = self.preflight_import_substrate()?;
        let projection = self
            .import_window_projection
            .ok_or(BootMaterializerError::WrongPhase)?;
        if substrate_registry != registry || projection.transfer_digest() != transfer_digest {
            return Err(BootMaterializerError::WrongTransaction);
        }
        Ok((roots, registry, transfer_digest))
    }

    fn preflight_import_substrate(
        &self,
    ) -> Result<
        (
            [Option<BootMemoryImportRoot>; MAX_BOOT_ROOTS],
            BootObjectRegistryReceipt,
            [u8; 32],
        ),
        BootMaterializerError,
    > {
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        // The receipt is a private in-memory snapshot written once by complete_object_registry
        // from these same journal fields, with no external participant or storage between the
        // write and this read; the former field-by-field re-comparison and the O(n)
        // recomputed_registry_digest rehash are gone.
        let mut roots = [None; MAX_BOOT_ROOTS];

        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let object_set =
                self.root_receipts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let address_space =
                self.root_address_spaces[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let placement_digest = self.root_layout_digests[root_index]
                .filter(|digest| !digest_is_zero(digest))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let (layout_window_start, layout_window_end) =
                self.root_layout_windows[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            if object_set.generation != self.generation
                || object_set.root_index != root_index as u32
                || object_set.role != root.role
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            roots[root_index] = Some(BootMemoryImportRoot {
                #[cfg(feature = "c4-memory-import")]
                memory_limits: root.memory_limits,
                root_index: root_index as u32,
                role: root.role,
                address_space,
                layout_generation: self.root_layout_generations[root_index]
                    .ok_or(BootMaterializerError::WrongPhase)?,
                layout_window_start,
                layout_window_end,
                placement_digest,
                security_scope: object_set.security_scope,
                first_object_slot: object_set.first_object_slot,
                object_count: object_set.object_count,
                object_set_digest: object_set.object_set_digest,
            });
        }

        for index in 0..self.object_count {
            if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                return Err(BootMaterializerError::WrongPhase);
            }
            let object = self.objects[index].ok_or(BootMaterializerError::WrongPhase)?;
            let mapping = self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?;
            let address_space =
                self.mapping_address_spaces[index].ok_or(BootMaterializerError::WrongPhase)?;
            if mapping.binding.object != object.object
                || mapping.binding.security_scope != object.security_scope
                || mapping.binding.security_class != object.security_class
                || mapping.binding.workspace != object.workspace
                || address_space.generation == 0
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }
        for index in 0..self.reserved_page_count {
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            let fact = self.live_page_facts[index].ok_or(BootMaterializerError::WrongPhase)?;
            let _policy = self.content_policies[index].ok_or(BootMaterializerError::WrongPhase)?;
            self.validate_live_page(index, location, fact)?;
        }
        let root_count = self.blueprint.root_count as usize;
        let substrate = BootMemorySubstrateStream {
            #[cfg(feature = "c4-memory-import")]
            memory_policy: self.blueprint.memory_policy,
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            registry,
            transfer_digest: [0; 32],
            roots: &roots[..root_count],
            objects: &self.objects[..self.object_count],
            mapping_records: &self.mapping_records[..self.reserved_mapping_count],
            mapping_address_spaces: &self.mapping_address_spaces[..self.reserved_mapping_count],
            page_locations: &self.page_locations[..self.reserved_page_count],
            live_page_facts: &self.live_page_facts[..self.reserved_page_count],
            content_policies: &self.content_policies[..self.reserved_page_count],
            bulk_windows: &self.bulk_windows[..self.bulk_window_count],
        };
        let transfer_digest = substrate.canonical_transfer_digest()?;
        Ok((roots, registry, transfer_digest))
    }

    /// Shared preflight for successful registry import and non-terminal initialization
    /// diagnostics. It verifies one exact MM StartFact, the unique handoff object and the complete
    /// materializer registry before either path may observe or mutate state.
    fn preflight_mm_started_context(
        &self,
        start: StartFact,
    ) -> Result<(ObjectRef, BootObjectRegistryReceipt), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::MmStarted
            || self.drafted_launch_count != self.blueprint.root_count as usize
            || self.reserved_launch_count != self.blueprint.root_count as usize
            || self.owned_address_space_count != self.blueprint.root_count as usize
            || self.object_count != self.blueprint.requirements.memory_objects as usize
            || self.reserved_mapping_count != self.blueprint.requirements.mapping_records as usize
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let mm_root = self
            .blueprint
            .root(mm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if mm_root_index >= self.drafted_launch_count {
            return Err(BootMaterializerError::WrongPhase);
        }
        // SAFETY: MmStarted retains the complete canonical launch-draft prefix.
        let mm_draft = unsafe { self.root_launch_drafts[mm_root_index].assume_init_ref() };
        let mm_seal_digest = self.root_seal_digests[mm_root_index]
            .filter(|digest| !digest_is_zero(digest))
            .ok_or(BootMaterializerError::WrongPhase)?;
        if start.process != mm_draft.process()
            || start.thread != mm_draft.thread()
            || start.address_space != mm_draft.address_space()
            || start.lifecycle_epoch != mm_draft.lifecycle_epoch()
            || start.context != mm_draft.context()
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: self.generation,
                    role: mm_root.role,
                })
            || start.issuer
                != (crate::lifecycle::PermitIssuer::BootServiceSet {
                    generation: self.generation,
                })
            || start.initial_layout_seal_digest != mm_seal_digest
            || start.start_commit_sequence == 0
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let handoff_object = self.mm_handoff_object()?;
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        let recomputed_registry_digest = object_registry_digest(
            self.generation,
            &self.blueprint,
            &self.objects,
            &self.root_receipts,
            self.object_count,
            self.next_mapping_id,
            self.next_security_scope_id,
        );
        if registry.generation != self.generation
            || registry.bundle_digest != self.blueprint.bundle_digest
            || registry.object_count != self.object_count as u32
            || registry.root_count != self.blueprint.root_count
            || registry.next_object_slot != self.object_count as u32
            || registry.object_slot_generation_high_water == 0
            || registry.next_mapping_id != self.next_mapping_id
            || registry.next_security_scope_id != self.next_security_scope_id
            || registry.registry_digest != recomputed_registry_digest
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        Ok((handoff_object, registry))
    }

    fn mm_handoff_object(&self) -> Result<ObjectRef, BootMaterializerError> {
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let mm_root = self
            .blueprint
            .root(mm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let mut found = None;
        for handle_index in 0..mm_root.initial_handle_count as usize {
            let object = self.initial_handle_objects
                [initial_handle_journal_index(mm_root_index, handle_index)]
            .ok_or(BootMaterializerError::WrongPhase)?;
            if object.kind == HandleType::BootMemoryHandoff && found.replace(object).is_some() {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }
        found.ok_or(BootMaterializerError::WrongTransaction)
    }

    fn mm_memory_control_object(&self) -> Result<ObjectRef, BootMaterializerError> {
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let mm_root = self
            .blueprint
            .root(mm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let mut found = None;
        for handle_index in 0..mm_root.initial_handle_count as usize {
            let object = self.initial_handle_objects
                [initial_handle_journal_index(mm_root_index, handle_index)]
            .ok_or(BootMaterializerError::WrongPhase)?;
            if object.kind == HandleType::MemoryControl && found.replace(object).is_some() {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }
        found.ok_or(BootMaterializerError::WrongTransaction)
    }

    /// The only materializer path that initializes `prepared_page_unmaps` also marks the same
    /// canonical page prefix `PublishedRollbackPrepared`. Import-window close is admitted only
    /// while that prefix is absent, so its direct-output slots cannot alias a live rollback token.
    fn assert_import_window_close_unmaps_available(&self) {
        assert!(self.reserved_page_count <= PAGES);
        assert!(!matches!(
            self.phase,
            BootMaterializerPhase::PublishedRollbackPrepared
                | BootMaterializerPhase::PublishedRollbackDetached
        ));
        assert!(self.page_phases[..self.reserved_page_count]
            .iter()
            .all(|phase| {
                !matches!(
                    phase,
                    BootPageJournalPhase::PublishedRollbackPrepared
                        | BootPageJournalPhase::Detached
                )
            }));
    }

    /// Validate the original pre-Ready namespace after physical teardown. These are historical
    /// materializer records; exact lifecycle final plans must also be prepared before effects.
    pub(crate) fn prepare_terminal_registry_retirement(
        &self,
        ledger: &BootGenerationLedger,
        armed: crate::boot_memory_handoff::BootMemoryHandoffArmedFact,
        termination: TerminationFact,
        control: ObjectRef,
    ) -> Result<PreparedBootRegistryRetirement, BootMaterializerError> {
        let (handoff, registry) = self.preflight_mm_started_context(armed.start())?;
        let (recomputed_registry, transfer_digest) =
            self.preflight_terminal_registry_inventory(ledger)?;
        self.import_window
            .preflight_terminal_binding(armed)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if handoff != armed.object()
            || registry != recomputed_registry
            || registry.registry_digest() != armed.registry_snapshot_digest()
            || armed.generation() != self.generation
            || control != self.mm_memory_control_object()?
            || ledger
                .root_termination_fact(termination.process)
                .map_err(BootMaterializerError::LedgerRejected)?
                != Some(termination)
            || termination.cause == TerminationCause::StartFailed
            || termination.process != armed.start().process
            || termination.lifecycle_epoch != armed.start().lifecycle_epoch
            || termination.address_space != Some(armed.start().address_space)
            || termination.context != Some(armed.start().context)
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let prepared_import = self
            .prepared_mm_import
            .as_ref()
            .map(PreparedBootMemoryImport::request);
        if let Some(request) = prepared_import {
            let fact = request.fact();
            let mm = self
                .blueprint
                .root(self.blueprint.mm_root_index as usize)
                .ok_or(BootMaterializerError::WrongRoot)?;
            if fact.generation() != armed.generation()
                || fact.mm_role() != armed.mm_role()
                || fact.start() != armed.start()
                || fact.initial_handle_table() != armed.initial_handle_table()
                || fact.registry_snapshot_digest() != armed.registry_snapshot_digest()
                || fact.transfer_digest() != transfer_digest
                || fact.ready_contract_digest() != mm.ready_contract_digest
                || fact.import_operation_digest() == [0; 32]
                || request.root_count() != self.blueprint.root_count
                || request.object_count() != self.object_count as u32
                || request.resident_page_count() != self.reserved_page_count as u32
                || request.bulk_buffer_window_count() != self.bulk_window_count as u32
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }
        Ok(PreparedBootRegistryRetirement {
            registry,
            started_mm: Some((armed, control)),
            termination,
            mm_root_index: self.blueprint.mm_root_index,
            prepared_import,
        })
    }

    /// A failed MM never armed its handoff or published MemoryControl. Its original ledger
    /// rollback and registry still participate in the same canonical root final wave.
    pub(crate) fn prepare_start_failed_registry_retirement(
        &self,
        ledger: &BootGenerationLedger,
        termination: TerminationFact,
    ) -> Result<PreparedBootRegistryRetirement, BootMaterializerError> {
        self.preflight_mm_start_failed_context(ledger, termination)?;
        if self.prepared_mm_import.is_some() {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let (registry, _) = self.preflight_terminal_registry_inventory(ledger)?;
        Ok(PreparedBootRegistryRetirement {
            registry,
            started_mm: None,
            termination,
            mm_root_index: self.blueprint.mm_root_index,
            prepared_import: None,
        })
    }

    fn preflight_terminal_registry_inventory(
        &self,
        ledger: &BootGenerationLedger,
    ) -> Result<(BootObjectRegistryReceipt, [u8; 32]), BootMaterializerError> {
        if self.import_window.phase() != BootImportWindowPhase::Closed
            || self.initial_view_token_count != 0
            || self.root_fault_rollbacks.iter().any(Option::is_some)
            || self.rejected_import_backing.is_some()
            || self.drafted_launch_count != self.blueprint.root_count as usize
            || self.reserved_launch_count != self.blueprint.root_count as usize
            || self.owned_address_space_count != self.blueprint.root_count as usize
            || self.object_count != self.blueprint.requirements.memory_objects as usize
            || self.reserved_mapping_count != self.blueprint.requirements.mapping_records as usize
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let (_, registry, transfer_digest) = self.preflight_import_substrate()?;
        if ledger
            .known_root_mask()
            .map_err(BootMaterializerError::LedgerRejected)?
            .count_ones()
            != self.blueprint.root_count
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        for index in 0..self.blueprint.root_count as usize {
            if self.root_materialization_receipt(index, registry)?
                != ledger
                    .root_materialization_receipt(index)
                    .map_err(BootMaterializerError::LedgerRejected)?
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }
        Ok((registry, transfer_digest))
    }

    /// All canonical root completions and acknowledgments have committed in the same gate.
    /// The plan preserves the original identity after MM's final close consumed its bindings.
    pub(crate) fn commit_terminal_registry_retirement<G: BootMemoryImportGateway>(
        &mut self,
        prepared: PreparedBootRegistryRetirement,
        gateway: &mut G,
    ) {
        match prepared.started_mm {
            Some((armed, _)) => {
                assert_eq!(self.phase, BootMaterializerPhase::MmStarted);
                assert!(self.import_window.preflight_terminal_binding(armed).is_ok());
            }
            None => {
                assert_eq!(self.phase, BootMaterializerPhase::MmStartFailed);
                assert_eq!(prepared.termination.cause, TerminationCause::StartFailed);
                assert!(prepared.prepared_import.is_none());
            }
        }
        assert_eq!(self.object_registry_receipt, Some(prepared.registry));
        assert_eq!(
            self.prepared_mm_import
                .as_ref()
                .map(PreparedBootMemoryImport::request),
            prepared.prepared_import
        );
        if let Some(candidate) = self.prepared_mm_import.take() {
            gateway.retire_import(candidate);
        }
        self.commit_retire_registry();
    }

    /// Registry ownership was transferred to MM or every canonical root was reclaimed.
    /// Erase the original materializer records in the same infallible tail before Retired is visible.
    fn commit_retire_registry(&mut self) {
        assert!(matches!(
            self.phase,
            BootMaterializerPhase::MmStarted | BootMaterializerPhase::MmStartFailed
        ));
        assert_eq!(self.import_window.phase(), BootImportWindowPhase::Closed);
        assert!(self.prepared_mm_import.is_none());
        assert_eq!(self.initial_view_token_count, 0);

        for slot in &mut self.root_launch_capacity {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.root_launch_drafts[..self.drafted_launch_count] {
            // SAFETY: MmStarted retains the exact canonical initialized draft prefix. The
            // lifecycle authority and published PM handles now own the operational truth, so the
            // materializer witness is deliberately destroyed rather than transferred as policy.
            unsafe { slot.assume_init_drop() };
        }
        for slot in &mut self.root_launch_drafts {
            *slot = MaybeUninit::uninit();
        }
        self.root_contexts.fill(None);
        self.root_address_spaces.fill(None);
        self.owned_address_space_count = 0;
        self.reserved_launch_count = 0;
        self.drafted_launch_count = 0;

        self.mapping_phases.fill(BootMappingJournalPhase::Empty);
        for slot in &mut self.mapping_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_mapping_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.mapping_removal_tokens {
            *slot = MaybeUninit::uninit();
        }
        self.mapping_address_spaces.fill(None);
        self.mapping_records.fill(None);
        self.reserved_mapping_count = 0;

        self.page_phases.fill(BootPageJournalPhase::Empty);
        self.page_locations.fill(None);
        for slot in &mut self.resident_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.acquired_backing_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.leaf_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.materializing_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_page_maps {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_page_unmaps {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.resident_install_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.resident_release_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_scrub_tokens {
            *slot = MaybeUninit::uninit();
        }
        self.resident_claims.fill(None);
        self.content_policies.fill(None);
        self.live_page_facts.fill(None);
        self.reserved_page_count = 0;

        self.root_layout_digests.fill(None);
        self.root_layout_generations.fill(None);
        self.root_layout_windows.fill(None);
        self.root_initial_sp_offsets.fill(None);
        self.root_entropy_quality.fill(None);
        self.root_import_windows.fill(None);
        self.import_window.reset_after_mm_import();
        self.import_window_projection = None;
        self.import_build_cursor = BootImportBuildCursor::Inactive;
        self.rejected_import_backing = None;
        self.root_layout_seals.fill(None);
        self.root_seal_digests.fill(None);
        for deadlines in &mut self.root_initial_handle_deadlines {
            deadlines.fill(None);
        }
        self.clear_initial_handle_journal();

        self.object_registry_receipt = None;
        self.objects.fill(None);
        self.bulk_windows.fill(None);
        self.bulk_window_count = 0;
        self.root_scopes.fill(None);
        self.root_receipts.fill(None);
        self.object_count = 0;
        self.next_capacity_root_index = 0;
        self.next_backing_page = 0;
        self.next_content_page = 0;
        self.next_root_index = 0;
        self.next_mapping_id = 0;
        self.next_security_scope_id = 0;
        self.next_package_instance_id = 0;
        self.rollback_released_objects = 0;
        self.rollback_released_mappings = 0;
        self.rollback_released_pages = 0;
        self.rollback_released_root_launches = 0;
        self.rollback_released_address_spaces = 0;
        self.rollback_digest_state = [0; 32];
        self.phase = BootMaterializerPhase::Retired;
    }

    /// Prepare the ledger/table/publication prefix of one terminal outcome without mutating any
    /// authority. A single root can own at most one endpoint publication per initial handle.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn prepare_start_failure_prefix<
        'ledger,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const PUBLICATION_PERMITS: usize,
    >(
        &self,
        ledger: &'ledger BootGenerationLedger,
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
        publication_permits: &PublicationPermitArena<PUBLICATION_PERMITS>,
        root_index: usize,
        draft: &BootRootLaunchDraft,
        root_plan: BootRootStartPlan,
        coordinator: Option<ObjectRef>,
        output: &mut MaybeUninit<PreparedBootStartFailureOutcome>,
    ) -> Result<
        &'ledger crate::fault::UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
        BootMaterializerError,
    > {
        let output = output.as_mut_ptr();
        let lease = ledger
            .preflight_root_view_lease(root_plan)
            .map_err(BootMaterializerError::LedgerRejected)?;
        let table_abort = lifecycle
            .prepare_boot_root_handle_abort(draft)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        unsafe { core::ptr::addr_of_mut!((*output).table_abort).write(table_abort) };
        let start_failure = lifecycle
            .prepare_boot_start_failure(draft, coordinator)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        unsafe {
            core::ptr::addr_of_mut!((*output).start_failure).write(start_failure);
            write_none(core::ptr::addr_of_mut!((*output).endpoint_aborts));
        }
        // The array is initialized above; the other fields are written only after their own
        // preflights succeed. No caller observes a partial, drop-free outcome on error.
        let endpoint_aborts = unsafe { &mut *core::ptr::addr_of_mut!((*output).endpoint_aborts) };
        let mut endpoint_abort_count = 0usize;
        for record in self.endpoint_journal[..self.endpoint_count]
            .iter()
            .flatten()
            .copied()
        {
            if record.provider_root_index != root_index as u32 {
                continue;
            }
            let generation = publication_permits
                .preflight_abort_prepared(
                    record.publication_permit,
                    record.endpoint,
                    draft.process(),
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let slot = endpoint_aborts
                .get_mut(endpoint_abort_count)
                .ok_or(BootMaterializerError::CapacityExceeded)?;
            *slot = Some((record.publication_permit, generation));
            endpoint_abort_count += 1;
        }
        unsafe {
            core::ptr::addr_of_mut!((*output).endpoint_abort_count).write(endpoint_abort_count)
        };
        Ok(lease)
    }

    /// Prepare the complete terminal outcome for one root without mutating any authority. A
    /// single root can own at most one endpoint publication per initial handle; generation-wide
    /// journal capacity must never leak into this stack-only token.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn prepare_start_failure_outcome_into<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const PUBLICATION_PERMITS: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &self,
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
        publication_permits: &PublicationPermitArena<PUBLICATION_PERMITS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        root_index: usize,
        draft: &BootRootLaunchDraft,
        root_plan: BootRootStartPlan,
        coordinator: Option<ObjectRef>,
        output: &mut MaybeUninit<PreparedBootStartFailureOutcome>,
    ) -> Result<(), BootMaterializerError> {
        let lease = self.prepare_start_failure_prefix(
            ledger,
            lifecycle,
            publication_permits,
            root_index,
            draft,
            root_plan,
            coordinator,
            output,
        )?;
        let output = output.as_mut_ptr();
        let detach = lifecycle
            .preflight_boot_unpublished_detach(root_plan, lease, fault, resident)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if root_index == self.blueprint.mm_root_index as usize {
            self.import_window
                .preflight_root_detach_close(lifecycle, resident, &detach)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        unsafe { core::ptr::addr_of_mut!((*output).detach).write(detach) };
        let fault_rollback = fault
            .prepare_unpublished_fault_rollback(&lease)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        unsafe { core::ptr::addr_of_mut!((*output).fault_rollback).write(fault_rollback) };
        Ok(())
    }

    /// Effect-free terminal-boundary admission. The large cleanup token is deliberately dropped
    /// in this sibling frame; a later failure re-prepares it from unchanged exact authorities.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn preflight_start_failure_available<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const PUBLICATION_PERMITS: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &self,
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
        publication_permits: &PublicationPermitArena<PUBLICATION_PERMITS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        root_index: usize,
        draft: &BootRootLaunchDraft,
        root_plan: BootRootStartPlan,
        coordinator: Option<ObjectRef>,
    ) -> Result<(), BootMaterializerError> {
        let mut output = MaybeUninit::uninit();
        self.prepare_start_failure_outcome_into(
            ledger,
            lifecycle,
            publication_permits,
            fault,
            resident,
            root_index,
            draft,
            root_plan,
            coordinator,
            &mut output,
        )?;
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn commit_non_pm_start_failure<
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
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        ledger_plan: PreparedBootRootStart,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        status: u64,
        failure_storage: &mut MaybeUninit<PreparedBootStartFailureOutcome>,
    ) -> WakeBatch<WAIT_THREADS> {
        // SAFETY: the sibling preflight initialized every field before this commit tail runs.
        // Each move-only proof is consumed once below; the drop-free MaybeUninit backing is
        // discarded after the final ledger transition.
        let failure_outcome = unsafe { failure_storage.assume_init_mut() };
        let root_plan = ledger_plan.root_start();
        let window_close = self
            .import_window
            .prepare_prestart_root_detach(lifecycle, resident, &failure_outcome.detach)
            .expect("MM failure admission fixed the original window and root detach together");
        let detached = lifecycle.commit_boot_unpublished_detach(
            unsafe { core::ptr::addr_of!(failure_outcome.detach).read() },
            resident,
        );
        self.import_window
            .commit_root_detach(window_close, &detached, lifecycle, resident);
        ledger.commit_terminal_root_fault_rollback(
            root_plan,
            unsafe { core::ptr::addr_of!(failure_outcome.fault_rollback).read() },
            fault,
        );

        for (permit, generation) in failure_outcome.endpoint_aborts
            [..failure_outcome.endpoint_abort_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(permit, generation);
        }
        let mut router = BootObjectRouter::new_with_memory_control(
            endpoints,
            handoff,
            memory_control,
            machine_facets,
            Some(devices),
        );
        lifecycle.commit_boot_root_handle_abort(
            unsafe { core::ptr::addr_of!(failure_outcome.table_abort).read() },
            &mut router,
        );
        let termination = lifecycle.commit_boot_start_failure(
            unsafe { core::ptr::addr_of!(failure_outcome.start_failure).read() },
            status,
        );
        let commit = ledger.commit_unstarted_root_failure_with_wait(
            ledger_plan.failure_plan(),
            termination,
            endpoints.wait_core_mut(),
        );
        self.phase = BootMaterializerPhase::MmStartFailed;
        commit.into_parts().1
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn fail_non_pm_start<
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
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        ledger_plan: PreparedBootRootStart,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        status: u64,
    ) -> WakeBatch<WAIT_THREADS> {
        let root_plan = ledger_plan.root_start();
        let root_index = root_plan.root_index() as usize;
        let draft = self
            .root_launch_draft(root_index)
            .expect("admitted boot root retains its exact launch draft");
        let pm_draft = self
            .root_launch_draft(self.blueprint.pm_root_index as usize)
            .expect("active generation retains its exact PM launch draft");
        let mut failure_storage = MaybeUninit::uninit();
        self.prepare_start_failure_outcome_into(
            ledger,
            lifecycle,
            publication_permits,
            fault,
            resident,
            root_index,
            draft,
            root_plan,
            Some(pm_draft.process()),
            &mut failure_storage,
        )
        .expect("effect-free admission proved exact non-PM terminal cleanup");
        self.commit_non_pm_start_failure(
            ledger,
            ledger_plan,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            memory_control,
            machine_facets,
            devices,
            fault,
            resident,
            status,
            &mut failure_storage,
        )
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn fail_pm_start<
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
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        ledger_plan: PreparedBootPmStart,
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        status: u64,
    ) -> WakeBatch<WAIT_THREADS> {
        let root_plan = ledger_plan.root_start();
        let root_index = root_plan.root_index() as usize;
        let draft = self
            .root_launch_draft(root_index)
            .expect("admitted PM retains its exact launch draft");
        let mut failure_storage = MaybeUninit::uninit();
        self.prepare_start_failure_outcome_into(
            ledger,
            lifecycle,
            publication_permits,
            fault,
            resident,
            root_index,
            draft,
            root_plan,
            None,
            &mut failure_storage,
        )
        .expect("effect-free admission proved exact PM terminal cleanup");
        // SAFETY: successful preparation initialized every field. Each move-only proof is
        // consumed once below; the drop-free MaybeUninit backing is then discarded.
        let failure_outcome = unsafe { failure_storage.assume_init_mut() };
        lifecycle.commit_boot_unpublished_detach(
            unsafe { core::ptr::addr_of!(failure_outcome.detach).read() },
            resident,
        );
        let lease = ledger.take_root_view_lease(root_plan);
        let fault_rollback = fault
            .commit_unpublished_fault_rollback(lease, unsafe {
                core::ptr::addr_of!(failure_outcome.fault_rollback).read()
            })
            .expect("PM start-failure preflight fixed the exact unpublished fault rollback");
        self.root_fault_rollbacks[root_index] = Some(fault_rollback);

        for (permit, generation) in failure_outcome.endpoint_aborts
            [..failure_outcome.endpoint_abort_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(permit, generation);
        }
        let mut router = BootObjectRouter::new_with_memory_control(
            endpoints,
            handoff,
            memory_control,
            machine_facets,
            Some(devices),
        );
        lifecycle.commit_boot_root_handle_abort(
            unsafe { core::ptr::addr_of!(failure_outcome.table_abort).read() },
            &mut router,
        );
        let termination = lifecycle.commit_boot_start_failure(
            unsafe { core::ptr::addr_of!(failure_outcome.start_failure).read() },
            status,
        );
        let commit =
            ledger.commit_pm_start_failed(ledger_plan, termination, endpoints.wait_core_mut());
        self.phase = BootMaterializerPhase::PmStartFailed;
        commit.into_parts().1
    }

    fn pm_start_permit_mask(&self, pm_root_index: usize) -> Result<u16, BootMaterializerError> {
        let pm_root = self
            .blueprint
            .root(pm_root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let mut mask = 0u16;
        for handle_index in 0..pm_root.initial_handle_count as usize {
            let object = self.initial_handle_objects
                [initial_handle_journal_index(pm_root_index, handle_index)]
            .ok_or(BootMaterializerError::WrongPhase)?;
            if object.kind != HandleType::StartPermit {
                continue;
            }
            let mut matched = None;
            for root_index in 0..self.blueprint.root_count as usize {
                if root_index == pm_root_index {
                    continue;
                }
                let draft = self.root_launch_draft(root_index)?;
                if draft.permit() == object {
                    if matched.replace(root_index).is_some() {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                }
            }
            let root_index = matched.ok_or(BootMaterializerError::WrongTransaction)?;
            let bit = 1u16 << root_index;
            if mask & bit != 0 {
                return Err(BootMaterializerError::WrongTransaction);
            }
            mask |= bit;
        }
        Ok(mask)
    }

    fn capacity_journal_digest(
        &self,
        registry: BootObjectRegistryReceipt,
    ) -> Result<[u8; 32], BootMaterializerError> {
        let mut hasher = blake3::Hasher::new();
        hasher.update(CAPACITY_RECEIPT_DIGEST_DOMAIN);
        hash_materializer_provenance(&mut hasher, self);
        hash_requirements(&mut hasher, self.blueprint.requirements);
        hasher.update(&registry.registry_digest);

        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let draft = self.root_launch_draft(root_index)?;
            let address_space =
                self.root_address_spaces[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let object_set =
                self.root_receipts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let placement =
                self.root_layout_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let seal =
                self.root_layout_seals[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let seal_digest =
                self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let table = self.root_initial_handle_snapshots[root_index]
                .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
                .ok_or(BootMaterializerError::WrongPhase)?;
            if draft.boot_generation() != self.generation
                || draft.role() != root.role
                || draft.address_space() != address_space
                || draft.context().process != draft.process()
                || object_set.generation != self.generation
                || object_set.root_index != root_index as u32
                || object_set.role != root.role
                || seal.generation != self.generation.raw()
                || seal.layout_generation
                    != self.root_layout_generations[root_index]
                        .ok_or(BootMaterializerError::WrongPhase)?
                || seal_digest != crate::lifecycle::initial_layout_seal_digest_for_authority(&seal)
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            hasher.update(&(root_index as u32).to_le_bytes());
            hasher.update(&root.role.raw().to_le_bytes());
            hash_boot_root_draft(&mut hasher, draft);
            hasher.update(&address_space.slot.to_le_bytes());
            hasher.update(&address_space.generation.to_le_bytes());
            hasher.update(&placement);
            hasher.update(&seal_digest);
            hasher.update(&table.bytes());
            hash_root_object_receipt(&mut hasher, object_set);
        }
        for index in 0..self.reserved_mapping_count {
            if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                return Err(BootMaterializerError::WrongPhase);
            }
            hash_record(
                &mut hasher,
                self.objects[index].ok_or(BootMaterializerError::WrongPhase)?,
            );
            hash_mapping_record(
                &mut hasher,
                self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?,
            );
        }
        for index in 0..self.reserved_page_count {
            if self.page_phases[index] != BootPageJournalPhase::Published {
                return Err(BootMaterializerError::WrongPhase);
            }
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            let fact = self.live_page_facts[index].ok_or(BootMaterializerError::WrongPhase)?;
            self.validate_live_page(index, location, fact)?;
            hash_page_capacity(&mut hasher, location, fact);
        }
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            for handle_index in 0..root.initial_handle_count as usize {
                hash_object_ref(
                    &mut hasher,
                    self.initial_handle_objects
                        [initial_handle_journal_index(root_index, handle_index)]
                    .ok_or(BootMaterializerError::WrongPhase)?,
                );
            }
        }
        let digest = *hasher.finalize().as_bytes();
        // Finalized by BLAKE3 over nonempty kernel-owned journal content in the same call; a
        // zero digest is not constructible and is not re-checked here.
        Ok(digest)
    }

    fn root_materialization_receipt(
        &self,
        root_index: usize,
        registry: BootObjectRegistryReceipt,
    ) -> Result<BootRootMaterializationReceipt, BootMaterializerError> {
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let draft = self.root_launch_draft(root_index)?;
        let object_set = self.root_receipts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
        let final_layout_digest =
            self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
        let placement_digest =
            self.root_layout_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
        let layout_generation =
            self.root_layout_generations[root_index].ok_or(BootMaterializerError::WrongPhase)?;
        let table = self.root_initial_handle_snapshots[root_index]
            .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
            .ok_or(BootMaterializerError::WrongPhase)?;
        let mut resident_pages = 0u64;
        let mut hasher = blake3::Hasher::new();
        hasher.update(ROOT_MATERIALIZATION_DIGEST_DOMAIN);
        hash_materializer_provenance(&mut hasher, self);
        hasher.update(&(root_index as u32).to_le_bytes());
        hasher.update(&root.role.raw().to_le_bytes());
        hasher.update(&boot_root_input_digest(root));
        hash_boot_root_draft(&mut hasher, draft);
        hasher.update(&placement_digest);
        hasher.update(&layout_generation.to_le_bytes());
        hasher.update(&final_layout_digest);
        hasher.update(&table.bytes());
        hasher.update(&registry.registry_digest);
        hash_root_object_receipt(&mut hasher, object_set);

        let object_start = object_set.first_object_slot as usize;
        let object_end = object_start
            .checked_add(object_set.object_count as usize)
            .ok_or(BootMaterializerError::WrongPhase)?;
        if object_end > self.object_count {
            return Err(BootMaterializerError::WrongPhase);
        }
        for index in object_start..object_end {
            let object = self.objects[index].ok_or(BootMaterializerError::WrongPhase)?;
            let mapping = self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?;
            if object.root_index != root_index as u32
                || object.role != root.role
                || self.mapping_address_spaces[index] != Some(draft.address_space())
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            hash_record(&mut hasher, object);
            hash_mapping_record(&mut hasher, mapping);
        }
        for index in 0..self.reserved_page_count {
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            if location.root_index != root_index as u32 {
                continue;
            }
            let fact = self.live_page_facts[index].ok_or(BootMaterializerError::WrongPhase)?;
            self.validate_live_page(index, location, fact)?;
            hash_live_page(
                &mut hasher,
                location,
                fact,
                self.content_policies[index].ok_or(BootMaterializerError::WrongPhase)?,
            );
            resident_pages += 1;
        }
        if resident_pages != root.resident_pages() {
            return Err(BootMaterializerError::WrongPhase);
        }
        for handle_index in 0..root.initial_handle_count as usize {
            hash_object_ref(
                &mut hasher,
                self.initial_handle_objects[initial_handle_journal_index(root_index, handle_index)]
                    .ok_or(BootMaterializerError::WrongPhase)?,
            );
        }
        let materialization_digest = *hasher.finalize().as_bytes();
        BootRootMaterializationReceipt::from_materializer(
            self.generation,
            self.blueprint.bundle_digest,
            self.source_lease_epoch,
            root_index as u32,
            root.role,
            boot_root_input_digest(root),
            draft.process(),
            draft.thread(),
            draft.address_space(),
            draft.authority(),
            draft.system_issuer(),
            draft.launch(),
            draft.permit(),
            draft.context(),
            draft.lifecycle_epoch(),
            final_layout_digest,
            table,
            resident_pages,
            resident_pages,
            materialization_digest,
        )
        .ok_or(BootMaterializerError::WrongPhase)
    }

    fn validate_live_page(
        &self,
        index: usize,
        location: BootPageLocation,
        fact: BootResidentPageFact,
    ) -> Result<(), BootMaterializerError> {
        if self.page_phases[index] != BootPageJournalPhase::Published
            || fact.identity()
                != BootResidentPageIdentity::new(
                    self.generation,
                    self.source_lease_epoch,
                    location.root_index,
                    location.mapping_index,
                    location.page_index,
                )
                .ok_or(BootMaterializerError::WrongPhase)?
            || fact.backing_operation() == 0
            || fact.content_operation() == 0
            || digest_is_zero(&fact.content_digest())
            || fact.page().gpa_for_authority() == 0
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let object_slot = self.object_slot_for_location(location)?;
        let object = self.objects[object_slot].ok_or(BootMaterializerError::WrongPhase)?;
        let mapping = self.mapping_records[object_slot].ok_or(BootMaterializerError::WrongPhase)?;
        let expected_gva = mapping
            .base
            .checked_add(u64::from(location.page_index) * ROOT_PAGE_BYTES)
            .ok_or(BootMaterializerError::InvalidLayout)?;
        if expected_gva != location.gva
            || mapping.binding.object != object.object
            || mapping.binding.security_scope != object.security_scope
            || mapping.binding.security_class != object.security_class
            || mapping.binding.workspace != object.workspace
        {
            return Err(BootMaterializerError::InvalidLayout);
        }
        let policy = self.content_policies[index].ok_or(BootMaterializerError::WrongPhase)?;
        match (policy, fact.source(), fact.seal_epoch()) {
            (
                BootResidentContentPolicy::ZeroPrivate
                | BootResidentContentPolicy::CopyPrivate { .. },
                ResidentPageSource::OwnedInitialized,
                0,
            )
            | (
                BootResidentContentPolicy::CopySealed { .. },
                ResidentPageSource::VerifiedImmutable,
                1..,
            ) => {}
            _ => return Err(BootMaterializerError::WrongPhase),
        }
        for previous in self.live_page_facts[..index].iter().flatten() {
            if previous.page().resident_id() == fact.page().resident_id()
                || previous.page().gpa_for_authority() == fact.page().gpa_for_authority()
            {
                return Err(BootMaterializerError::WrongPhase);
            }
        }
        Ok(())
    }

    pub(crate) fn endpoint_publication_permit(
        &self,
        resource_key: u64,
    ) -> Option<(u32, ObjectRef, PublicationPermitId)> {
        if self.phase == BootMaterializerPhase::Retired {
            return None;
        }
        self.endpoint_journal[..self.endpoint_count]
            .iter()
            .flatten()
            .find(|record| record.resource_key == resource_key)
            .map(|record| {
                (
                    record.provider_root_index,
                    record.endpoint,
                    record.publication_permit,
                )
            })
    }

    fn find_endpoint_for_intent(
        &self,
        root_index: usize,
        handle_index: usize,
        intent: InitialHandleIntent,
    ) -> Option<usize> {
        self.endpoint_journal[..self.endpoint_count]
            .iter()
            .position(|entry| {
                entry.is_some_and(|record| {
                    record.resource_key == intent.resource_key
                        && record.provider_root_index == intent.source_root_index
                        && record.interface_id == intent.interface_id
                        && record.interface_revision == intent.interface_revision
                        && record.queue_capacity == intent.resource_units
                        && (intent.source_kind == BootHandleSourceKind::EndpointClient
                            || (record.provider_root_index == root_index as u32
                                && record.provider_handle_index == handle_index as u32))
                })
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn discard_prepared_initial_handle_producers<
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
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &mut InvocationArena<INVOCATIONS>,
    ) -> Result<(), BootMaterializerError> {
        self.preflight_complete_initial_handle_cleanup(
            endpoints,
            handoff,
            memory_control,
            machine_facets,
            devices,
            invocations,
            false,
        )?;
        let permit_generations = self.preflight_endpoint_permit_abort(publication_permits)?;
        for root_index in (0..self.blueprint.root_count as usize).rev() {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let draft = self.root_launch_draft(root_index)?;
            for handle_index in (0..root.initial_handle_count as usize).rev() {
                if let Some(prepared) = self.initial_handles
                    [initial_handle_journal_index(root_index, handle_index)]
                .as_ref()
                {
                    if matches!(
                        prepared.object().kind,
                        HandleType::Process | HandleType::StartPermit | HandleType::LaunchAuthority
                    ) {
                        lifecycle
                            .preflight_return_unstaged_boot_lifecycle_handle(draft, prepared)
                            .map_err(BootMaterializerError::AuthorityRejected)?;
                    } else if prepared.object().kind == HandleType::AuditStream {
                        invocations
                            .preflight_audit_unpublished_return(prepared.object())
                            .map_err(BootMaterializerError::AuthorityRejected)?;
                    }
                }
            }
        }

        self.commit_endpoint_permit_abort(publication_permits, &permit_generations);
        for root_index in (0..self.blueprint.root_count as usize).rev() {
            let root = self
                .blueprint
                .root(root_index)
                .expect("producer cleanup preflight fixed every root");
            for handle_index in (0..root.initial_handle_count as usize).rev() {
                let index = initial_handle_journal_index(root_index, handle_index);
                let Some(prepared) = self.initial_handles[index].take() else {
                    continue;
                };
                match prepared.object().kind {
                    HandleType::Process | HandleType::StartPermit | HandleType::LaunchAuthority => {
                        let draft =
                            unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
                        lifecycle.commit_return_unstaged_boot_lifecycle_handle(draft, prepared);
                    }
                    HandleType::Endpoint => prepared.return_to_producer(endpoints),
                    HandleType::BootMemoryHandoff => prepared.return_to_producer(handoff),
                    HandleType::MemoryControl => prepared.return_to_producer(memory_control),
                    HandleType::HiveBaseGateway | HandleType::Clock => {
                        prepared.return_to_producer(machine_facets)
                    }
                    HandleType::Device => prepared.return_to_producer(devices),
                    HandleType::AuditStream => prepared.return_to_producer(invocations),
                    _ => unreachable!("only implemented typed boot producers enter the journal"),
                }
                self.initial_handle_objects[index] = None;
                self.prepared_initial_handle_count -= 1;
            }
        }
        for index in (0..self.endpoint_count).rev() {
            let record = self.endpoint_journal[index]
                .take()
                .expect("endpoint journal is a dense canonical prefix");
            if !record.provider_reference_in_handle {
                endpoints.release(record.endpoint);
            }
        }
        self.endpoint_count = 0;
        self.root_initial_handle_snapshots = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::LaunchDraftsFailed;
        Ok(())
    }

    fn preflight_endpoint_permit_abort<const PUBLICATION_PERMITS: usize>(
        &self,
        publication_permits: &PublicationPermitArena<PUBLICATION_PERMITS>,
    ) -> Result<[u32; MAX_BOOT_INITIAL_HANDLES], BootMaterializerError> {
        let mut generations = [0u32; MAX_BOOT_INITIAL_HANDLES];
        for index in 0..self.endpoint_count {
            let record = self.endpoint_journal[index].ok_or(BootMaterializerError::WrongPhase)?;
            let provider = self
                .root_launch_draft(record.provider_root_index as usize)?
                .process();
            generations[index] = publication_permits
                .preflight_abort_prepared(record.publication_permit, record.endpoint, provider)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        Ok(generations)
    }

    #[allow(clippy::too_many_arguments)]
    fn preflight_complete_initial_handle_cleanup<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
    >(
        &self,
        endpoints: &mut EndpointAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            WAIT_THREADS,
            WAIT_SOURCES,
            WAIT_REGISTRATIONS,
        >,
        handoff: &mut BootMemoryHandoffAuthority,
        memory_control: &mut MemoryControlAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        invocations: &InvocationArena<INVOCATIONS>,
        require_complete_provider_handles: bool,
    ) -> Result<(), BootMaterializerError> {
        for index in 0..self.endpoint_count {
            let record = self.endpoint_journal[index].ok_or(BootMaterializerError::WrongPhase)?;
            if require_complete_provider_handles && !record.provider_reference_in_handle {
                return Err(BootMaterializerError::WrongPhase);
            }
            let provider = self
                .root_launch_draft(record.provider_root_index as usize)?
                .process();
            let reference_count = self
                .initial_handle_objects
                .iter()
                .flatten()
                .filter(|object| **object == record.endpoint)
                .count();
            let mut reference_count =
                u32::try_from(reference_count).map_err(|_| BootMaterializerError::WrongPhase)?;
            if !record.provider_reference_in_handle {
                reference_count = reference_count
                    .checked_add(1)
                    .ok_or(BootMaterializerError::WrongPhase)?;
            }
            endpoints
                .preflight_unpublished_reference_set(record.endpoint, provider, reference_count)
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }

        for (index, object) in self
            .initial_handle_objects
            .iter()
            .enumerate()
            .filter_map(|(index, object)| object.map(|object| (index, object)))
        {
            let result = match object.kind {
                HandleType::BootMemoryHandoff => handoff.preflight_unpublished_return(object),
                HandleType::MemoryControl => memory_control.preflight_unpublished_return(object),
                HandleType::Clock | HandleType::HiveBaseGateway => {
                    machine_facets.preflight_unpublished_return(object)
                }
                HandleType::Device => devices.preflight_unpublished_return(object),
                HandleType::AuditStream => invocations.preflight_audit_unpublished_return(object),
                HandleType::Endpoint => {
                    self.preflight_initial_endpoint_return(
                        endpoints,
                        index / MAX_INITIAL_HANDLE_ENTRIES,
                        index % MAX_INITIAL_HANDLE_ENTRIES,
                        object,
                        None,
                    )?;
                    continue;
                }
                HandleType::Process | HandleType::StartPermit | HandleType::LaunchAuthority => continue,
                _ => endpoints.current_revocation(object).map(|_| ()),
            };
            result.map_err(BootMaterializerError::AuthorityRejected)?;
        }
        Ok(())
    }

    fn preflight_initial_endpoint_return<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        &self,
        endpoints: &EndpointAuthority<'_, ENDPOINTS, QUEUE, THREADS, SOURCES, REGISTRATIONS>,
        root_index: usize,
        handle_index: usize,
        object: ObjectRef,
        excluded_root: Option<usize>,
    ) -> Result<(), BootMaterializerError> {
        if self.endpoint_journal[..self.endpoint_count]
            .iter()
            .flatten()
            .any(|record| record.endpoint == object)
        {
            // The preceding complete local-provider journal preflight fixed its exact refcount.
            return Ok(());
        }
        let root = self
            .blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let references = self
            .initial_handle_objects
            .iter()
            .enumerate()
            .filter(|(index, candidate)| {
                excluded_root != Some(*index / MAX_INITIAL_HANDLE_ENTRIES)
                    && candidate.is_some_and(|candidate| candidate == object)
            })
            .count();
        let references =
            u32::try_from(references).map_err(|_| BootMaterializerError::WrongPhase)?;
        endpoints
            .preflight_boot_peer_import_reference_set(
                object,
                self.root_launch_draft(root_index)?,
                root.root_index,
                handle_index as u32,
                root.initial_handle_plan_digest,
                references,
            )
            .map_err(BootMaterializerError::AuthorityRejected)
    }

    fn commit_endpoint_permit_abort<const PUBLICATION_PERMITS: usize>(
        &mut self,
        publication_permits: &mut PublicationPermitArena<PUBLICATION_PERMITS>,
        generations: &[u32; MAX_BOOT_INITIAL_HANDLES],
    ) {
        for index in (0..self.endpoint_count).rev() {
            let record = self.endpoint_journal[index]
                .expect("permit abort preflight fixed every endpoint journal entry");
            publication_permits
                .commit_abort_prepared(record.publication_permit, generations[index]);
        }
    }

    fn clear_initial_handle_journal(&mut self) {
        for slot in &mut self.initial_handles {
            *slot = None;
        }
        self.initial_handle_objects.fill(None);
        self.root_initial_handle_snapshots.fill(None);
        self.prepared_initial_handle_count = 0;
        self.endpoint_journal.fill(None);
        self.endpoint_count = 0;
    }

    fn preflight_materializer_root_view_rollback<
        const THREADS: usize,
        const ADDRESS_SPACES: usize,
    >(
        &self,
        ledger: &BootGenerationLedger,
        fault: &FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
    ) -> Result<(), BootMaterializerError> {
        if ledger.phase() != BootGenerationPhase::RootViewsUnpublished
            || self.initial_view_token_count != 0
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let root_count = self.blueprint.root_count as usize;
        for root_index in 0..root_count {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let address_space = self.root_address_space(root_index as u32)?;
            let lease = ledger
                .preflight_materializer_root_view_lease(
                    root_index,
                    self.generation,
                    root.role,
                    address_space,
                )
                .map_err(BootMaterializerError::LedgerRejected)?;
            let mut mapping_count = 0usize;
            let mut previous_mapping = None;
            for index in 0..self.reserved_mapping_count {
                if self.mapping_address_spaces[index] != Some(address_space) {
                    continue;
                }
                if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                    return Err(BootMaterializerError::WrongPhase);
                }
                let record =
                    self.mapping_records[index].ok_or(BootMaterializerError::WrongPhase)?;
                if previous_mapping.is_some_and(|previous| previous >= record.id.raw()) {
                    return Err(BootMaterializerError::InvalidLayout);
                }
                let view = fault
                    .unpublished_view_observation(lease, record.id)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                if view.state != MappingViewState::Active || !view.matches_record(record) {
                    return Err(BootMaterializerError::AuthorityRejected(
                        KernelStatus::OperationDenied,
                    ));
                }
                previous_mapping = Some(record.id.raw());
                mapping_count += 1;
            }
            if mapping_count != lease.count() as usize
                || mapping_count == 0
                || (0..lease.count() as usize).any(|index| lease.epoch(index) == Some(0))
            {
                return Err(BootMaterializerError::LedgerRejected(
                    BootGenerationLedgerError::InvalidRootReceipt,
                ));
            }
        }
        for index in 0..self.reserved_page_count {
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            if self.page_phases[index] != BootPageJournalPhase::Published
                || self.live_page_facts[index].is_none()
                || location.object_slot as usize >= self.reserved_mapping_count
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            let object_slot = self.object_slot_for_location(location)?;
            if self.mapping_phases[object_slot] != BootMappingJournalPhase::Live {
                return Err(BootMaterializerError::WrongPhase);
            }
        }
        Ok(())
    }

    /// Roll back a fully published or sealed-but-unbound boot page set. A sealed generation is
    /// first returned to Building under the same mutation gate; any later prepare failure aborts
    /// the removal prefix and restores every exact seal before returning. The first call prepares every
    /// exact MappingRecord removal, PTE unmap and resident attachment release before changing one
    /// PTE. A prepare failure aborts all reservations and leaves the complete live set visible.
    /// After detach begins the transaction only moves forward; gateway scrub failure is resumable
    /// from the exact reverse page without rebuilding any authority token.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rollback_published_pages<
        G: BootResidentGateway,
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        mut ledger: Option<&mut BootGenerationLedger>,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        loop {
            match self.rollback_published_pages_step(
                ledger.as_deref_mut(),
                lifecycle,
                fault,
                gateway,
                objects,
                waits,
                resident,
                1,
            )? {
                BootPublishedRollbackOutcome::Progressed => {}
                retired @ BootPublishedRollbackOutcome::Retired(_) => return Ok(retired),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rollback_published_pages_step<
        G: BootResidentGateway,
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        mut ledger: Option<&mut BootGenerationLedger>,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        mut scrub_budget: usize,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if scrub_budget == 0 {
            return Err(BootMaterializerError::WrongPhase);
        }
        if self.phase == BootMaterializerPhase::Retired {
            return Err(BootMaterializerError::WrongPhase);
        }
        // This low-level D130 tail never interprets a failed StartCommit directly.  The unique
        // production aggregate must first convert PmStartFailed through the typed child
        // normalizer into LaunchDraftsFailed; MmStartFailed still coexists with a live/published
        // PM and remains published-D90-only.  Reject both raw phases before consulting or
        // mutating any ledger/authority.
        if matches!(
            self.phase,
            BootMaterializerPhase::PmStartFailed | BootMaterializerPhase::MmStartFailed
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        let rollback_entry = BootMaterializerPhase::PagesPublished;
        let rollback_prepared = BootMaterializerPhase::PublishedRollbackPrepared;
        let rollback_detached = BootMaterializerPhase::PublishedRollbackDetached;
        let root_views_unpublished = ledger
            .as_deref()
            .is_some_and(|ledger| ledger.phase() == BootGenerationPhase::RootViewsUnpublished);
        let root_views_rollback_pending = ledger
            .as_deref()
            .is_some_and(|ledger| ledger.phase() == BootGenerationPhase::RootViewsRollbackPending);
        let root_views_draft = ledger.as_deref().is_some_and(|ledger| {
            ledger.phase() == BootGenerationPhase::RootViewsUnpublished
                && matches!(
                    self.phase,
                    BootMaterializerPhase::LaunchDraftsPrepared
                        | BootMaterializerPhase::LaunchDraftsFailed
                )
        });
        let draft_rollback_continuation = root_views_rollback_pending
            && self.phase == BootMaterializerPhase::UnpublishedRollbackPending;
        // Drafts have no ledger root receipts yet.  Their unpublished rollback therefore uses
        // the exact draft identity and keeps the ledger in its closed rollback-pending phase.
        if root_views_draft {
            if self.close_import_window_for_prestart_rollback(
                lifecycle,
                gateway,
                resident,
                &mut scrub_budget,
            )? {
                return Ok(BootPublishedRollbackOutcome::Progressed);
            }
            let ledger = ledger
                .as_deref_mut()
                .expect("draft rollback requires the RootViewsUnpublished ledger");
            self.rollback_draft_owned_roots(ledger, lifecycle, fault, objects, resident)?;
        }

        if root_views_draft || draft_rollback_continuation {
            let ledger = ledger
                .as_deref_mut()
                .expect("draft rollback continuation requires its ledger");
            return self.rollback_draft_continuation(
                ledger,
                lifecycle,
                gateway,
                waits,
                resident,
                scrub_budget,
            );
        }

        if matches!(
            self.phase,
            BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        if matches!(
            self.phase,
            BootMaterializerPhase::PagesPublished
                | BootMaterializerPhase::ImportWindowSealed
                | BootMaterializerPhase::LayoutsSealed
        ) && ledger.is_none()
        {
            return Err(BootMaterializerError::LedgerRejected(
                BootGenerationLedgerError::WrongPhase,
            ));
        }
        if root_views_unpublished
            && matches!(
                self.phase,
                BootMaterializerPhase::PagesPublished
                    | BootMaterializerPhase::ImportWindowSealed
                    | BootMaterializerPhase::LayoutsSealed
            )
        {
            self.preflight_materializer_root_view_rollback(
                ledger
                    .as_deref()
                    .expect("RootViewsUnpublished rollback requires its ledger"),
                fault,
            )?;
        }
        let ledger_owned_prepublication = ledger
            .as_deref()
            .is_some_and(BootGenerationLedger::unpublished_root_leases_ready_for_rollback)
            || self.phase == BootMaterializerPhase::UnpublishedRollbackPending
            || root_views_draft
            || root_views_rollback_pending;
        if matches!(
            self.phase,
            BootMaterializerPhase::PagesPublished | BootMaterializerPhase::ImportWindowSealed
        ) && self.import_window.phase() != BootImportWindowPhase::Vacant
            && self.import_window.phase() != BootImportWindowPhase::Closed
        {
            if self.close_import_window_before_layout_seal(
                lifecycle,
                gateway,
                resident,
                &mut scrub_budget,
            )? {
                return Ok(BootPublishedRollbackOutcome::Progressed);
            }
            self.phase = BootMaterializerPhase::PagesPublished;
        }
        // Once the resident set has crossed into the generation ledger, the old dense
        // MappingRecord-removal path is no longer legal: those roots are DraftBound and their
        // exact fault-view leases are the rollback authority.  The complete root admission is
        // effect-free; only after every root has a detach, handle-abort and StartFailed plan do
        // we consume the leases and begin the irreversible detach sequence.
        if ledger_owned_prepublication
            && !root_views_draft
            && !root_views_rollback_pending
            && matches!(
                self.phase,
                BootMaterializerPhase::LaunchDraftsPrepared
                    | BootMaterializerPhase::LaunchDraftsFailed
                    | BootMaterializerPhase::UnpublishedRollbackPending
            )
        {
            let ledger = ledger.expect("ledger-owned rollback requires the generation ledger");
            if matches!(
                self.phase,
                BootMaterializerPhase::LaunchDraftsPrepared
                    | BootMaterializerPhase::LaunchDraftsFailed
            ) {
                if self.close_import_window_for_prestart_rollback(
                    lifecycle,
                    gateway,
                    resident,
                    &mut scrub_budget,
                )? {
                    return Ok(BootPublishedRollbackOutcome::Progressed);
                }
            }
            return self.rollback_ledger_owned_prepublication(
                ledger,
                lifecycle,
                fault,
                gateway,
                objects,
                waits,
                resident,
                scrub_budget,
            );
        }

        if self.phase == BootMaterializerPhase::LayoutsSealed {
            if self.close_import_window_for_prestart_rollback(
                lifecycle,
                gateway,
                resident,
                &mut scrub_budget,
            )? {
                return Ok(BootPublishedRollbackOutcome::Progressed);
            }
        }

        // A sealed transport window can only be closed monotonically. Once its PTEs are gone,
        // rollback retries continue from Building semantic layouts; they must never recreate the
        // temporary readable projection merely to restore an earlier seal.
        let rollback_sealed_layouts = self.phase == BootMaterializerPhase::LayoutsSealed;
        let restore_seals_on_prepare_failure =
            rollback_sealed_layouts && self.import_window_projection.is_none();
        if rollback_sealed_layouts {
            self.rollback_sealed_layouts(lifecycle)?;
        }
        if self.phase == rollback_entry {
            // Validate the complete journal before the first lifecycle reservation. This prevents
            // an internal hole from leaving a prefix of live mappings in RemovalPrepared.
            for index in 0..self.reserved_mapping_count {
                if self.mapping_phases[index] != BootMappingJournalPhase::Live
                    || self.objects[index].is_none()
                    || self.mapping_records[index].is_none()
                    || self.mapping_address_spaces[index].is_none()
                {
                    if restore_seals_on_prepare_failure {
                        self.restore_layout_seals(lifecycle);
                    }
                    return Err(BootMaterializerError::WrongPhase);
                }
            }
            for index in 0..self.reserved_page_count {
                let Some(location) = self.page_locations[index] else {
                    if restore_seals_on_prepare_failure {
                        self.restore_layout_seals(lifecycle);
                    }
                    return Err(BootMaterializerError::WrongPhase);
                };
                if self.page_phases[index] != BootPageJournalPhase::Published
                    || location.object_slot as usize >= self.reserved_mapping_count
                    || self.object_slot_for_location(location).is_err()
                    || self.live_page_facts[index].is_none()
                {
                    if restore_seals_on_prepare_failure {
                        self.restore_layout_seals(lifecycle);
                    }
                    return Err(BootMaterializerError::WrongPhase);
                }
            }
            let mut prepared_mappings = 0usize;
            for index in 0..self.reserved_mapping_count {
                if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                    self.abort_published_rollback_preparation(
                        lifecycle,
                        0,
                        prepared_mappings,
                        rollback_entry,
                    );
                    if restore_seals_on_prepare_failure {
                        self.restore_layout_seals(lifecycle);
                    }
                    return Err(BootMaterializerError::WrongPhase);
                }
                let object = self.objects[index]
                    .expect("published rollback preflight fixed every object record");
                let record = self.mapping_records[index]
                    .expect("published rollback preflight fixed every mapping record");
                let address_space = self.mapping_address_spaces[index]
                    .expect("published rollback preflight fixed every AddressSpace");
                let removal = match lifecycle.prepare_live_initial_mapping_removal(
                    address_space,
                    object.mapping_index as usize,
                    record,
                ) {
                    Ok(removal) => removal,
                    Err(status) => {
                        self.abort_published_rollback_preparation(
                            lifecycle,
                            0,
                            prepared_mappings,
                            rollback_entry,
                        );
                        if restore_seals_on_prepare_failure {
                            self.restore_layout_seals(lifecycle);
                        }
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                self.mapping_removal_tokens[index].write(removal);
                self.mapping_phases[index] = BootMappingJournalPhase::RemovalPrepared;
                prepared_mappings += 1;
            }

            let mut prepared_pages = 0usize;
            for index in 0..self.reserved_page_count {
                if self.page_phases[index] != BootPageJournalPhase::Published {
                    self.abort_published_rollback_preparation(
                        lifecycle,
                        prepared_pages,
                        prepared_mappings,
                        rollback_entry,
                    );
                    if restore_seals_on_prepare_failure {
                        self.restore_layout_seals(lifecycle);
                    }
                    return Err(BootMaterializerError::WrongPhase);
                }
                let location = self.page_locations[index]
                    .expect("published rollback preflight fixed every page location");
                let object_slot = location.object_slot as usize;
                // SAFETY: every mapping was just moved to RemovalPrepared above.
                let removal = unsafe { self.mapping_removal_tokens[object_slot].assume_init_ref() };
                let fact = self.live_page_facts[index]
                    .expect("published rollback preflight fixed every resident fact");
                let page = fact.page().resident_id();
                let page_unmap =
                    match lifecycle.prepare_initial_page_unmap(removal, location.gva, page) {
                        Ok(page_unmap) => page_unmap,
                        Err(status) => {
                            self.abort_published_rollback_preparation(
                                lifecycle,
                                prepared_pages,
                                prepared_mappings,
                                rollback_entry,
                            );
                            if restore_seals_on_prepare_failure {
                                self.restore_layout_seals(lifecycle);
                            }
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    };
                let release = match resident.prepare_release_at(
                    page,
                    removal.address_space(),
                    location.gva,
                ) {
                    Ok(release) => release,
                    Err(status) => {
                        lifecycle.abort_initial_page_unmap(removal, page_unmap);
                        self.abort_published_rollback_preparation(
                            lifecycle,
                            prepared_pages,
                            prepared_mappings,
                            rollback_entry,
                        );
                        if restore_seals_on_prepare_failure {
                            self.restore_layout_seals(lifecycle);
                        }
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                self.prepared_page_unmaps[index].write(page_unmap);
                self.resident_release_tokens[index].write(release);
                self.page_phases[index] = BootPageJournalPhase::PublishedRollbackPrepared;
                prepared_pages += 1;
            }
            self.phase = rollback_prepared;
        }

        if self.phase == rollback_prepared {
            assert!(self.mapping_phases[..self.reserved_mapping_count]
                .iter()
                .all(|phase| *phase == BootMappingJournalPhase::RemovalPrepared));
            assert!(self.page_phases[..self.reserved_page_count]
                .iter()
                .all(|phase| *phase == BootPageJournalPhase::PublishedRollbackPrepared));

            for index in (0..self.reserved_page_count).rev() {
                let location = self.page_locations[index]
                    .expect("rollback preparation fixed every page location");
                let object_slot = location.object_slot as usize;
                let fact = self.live_page_facts[index]
                    .expect("rollback preparation fixed every live page fact");
                // SAFETY: PublishedRollbackPrepared owns all three exact tokens.
                let removal = unsafe { self.mapping_removal_tokens[object_slot].assume_init_ref() };
                let release = unsafe { self.resident_release_tokens[index].assume_init_ref() };
                assert_eq!(release.page(), fact.page().resident_id());
                assert_eq!(release.address_space(), removal.address_space());
                assert_eq!(release.gva(), location.gva);
                let page_unmap = unsafe { self.prepared_page_unmaps[index].assume_init_read() };
                let detached = lifecycle.commit_initial_page_unmap(removal, page_unmap);
                assert_eq!(detached, release.page());
                let release = unsafe { self.resident_release_tokens[index].assume_init_read() };
                resident.commit_release(release);
                self.page_phases[index] = BootPageJournalPhase::Detached;
            }
            for index in (0..self.reserved_mapping_count).rev() {
                // SAFETY: every page belonging to this exact token was detached above.
                let removal = unsafe { self.mapping_removal_tokens[index].assume_init_read() };
                lifecycle.commit_live_initial_mapping_removal(removal);
                self.mapping_phases[index] = BootMappingJournalPhase::Removed;
            }
            self.phase = rollback_detached;
        }

        if self.phase != rollback_detached {
            return Err(BootMaterializerError::WrongPhase);
        }

        while self.reserved_page_count != 0 {
            let index = self.reserved_page_count - 1;
            let location = self.page_locations[index]
                .expect("detached page journal must retain its canonical location");
            if self.page_phases[index] == BootPageJournalPhase::Detached {
                let fact = self.live_page_facts[index]
                    .expect("detached page journal must retain exact resident fact");
                let scrub = match gateway.scrub_backing(
                    ResidentScrubRequest::new(fact.page().resident_id(), fact.backing_operation())
                        .expect("published resident fact retains non-zero backing operation"),
                ) {
                    Ok(scrub) => require_scrub_complete(scrub)?,
                    Err(status) => {
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                self.prepared_scrub_tokens[index].write(scrub);
                self.page_phases[index] = BootPageJournalPhase::ScrubReadyDetached;
                scrub_budget -= 1;
                if scrub_budget == 0 {
                    return Ok(BootPublishedRollbackOutcome::Progressed);
                }
            }
            if self.page_phases[index] != BootPageJournalPhase::ScrubReadyDetached {
                return Err(BootMaterializerError::WrongPhase);
            }
            let fact = self.live_page_facts[index]
                .expect("scrub-ready page journal must retain exact resident fact");
            // SAFETY: ScrubReadyDetached owns the exact scrub receipt until recycle commit.
            let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_ref() };
            let recycle = resident
                .prepare_recycle(fact.page().resident_id(), scrub)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_read() };
            resident.commit_recycle(recycle, scrub);
            fold_rollback_page(&mut self.rollback_digest_state, location);
            self.rollback_released_pages += 1;
            self.resident_claims[index] = None;
            self.content_policies[index] = None;
            self.live_page_facts[index] = None;
            self.page_locations[index] = None;
            self.page_phases[index] = BootPageJournalPhase::Empty;
            self.reserved_page_count -= 1;
        }
        while self.reserved_mapping_count != 0 {
            let index = self.reserved_mapping_count - 1;
            if self.mapping_phases[index] != BootMappingJournalPhase::Removed {
                return Err(BootMaterializerError::WrongPhase);
            }
            self.reserved_mapping_count -= 1;
            self.mapping_phases[index] = BootMappingJournalPhase::Empty;
            self.mapping_records[index] = None;
            self.mapping_address_spaces[index] = None;
            fold_rollback_mapping(&mut self.rollback_digest_state, index as u32);
            self.rollback_released_mappings += 1;
        }
        while self.object_count != 0 {
            self.object_count -= 1;
            let record = self.objects[self.object_count]
                .take()
                .expect("allocated prefix cannot contain a hole");
            fold_rollback_object(&mut self.rollback_digest_state, record);
            self.rollback_released_objects += 1;
        }
        if root_views_unpublished {
            let ledger = ledger
                .as_deref_mut()
                .expect("RootViewsUnpublished rollback requires its ledger");
            for root_index in 0..self.blueprint.root_count as usize {
                let address_space = self
                    .root_address_space(root_index as u32)
                    .expect("root-view rollback preflight fixed every address space");
                let role = self
                    .blueprint
                    .root(root_index)
                    .expect("root-view rollback preflight fixed every root")
                    .role;
                let lease = ledger.take_materializer_root_view_lease(
                    root_index,
                    self.generation,
                    role,
                    address_space,
                );
                fault.rollback_unpublished_views(lease);
            }
            ledger.mark_root_views_rollback_pending();
        }
        self.release_root_lifecycle_capacity(lifecycle, resident)?;
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.root_contexts = [None; MAX_BOOT_ROOTS];
        self.root_layout_digests = [None; MAX_BOOT_ROOTS];
        self.root_layout_generations = [None; MAX_BOOT_ROOTS];
        self.root_initial_sp_offsets = [None; MAX_BOOT_ROOTS];
        self.root_entropy_quality = [None; MAX_BOOT_ROOTS];
        self.root_layout_seals = [None; MAX_BOOT_ROOTS];
        self.root_seal_digests = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::Retired;
        if root_views_unpublished || root_views_rollback_pending {
            ledger
                .as_deref_mut()
                .expect("root-view rollback completion requires its ledger")
                .complete_root_views_rollback_to_inventory_bound();
        }
        Ok(BootPublishedRollbackOutcome::Retired(
            BootMaterializerRollbackReceipt {
                generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                source_lease_epoch: self.source_lease_epoch,
                m1_local_source: self.source_m1_local_identity,
                released_objects: self.rollback_released_objects,
                released_mappings: self.rollback_released_mappings,
                released_pages: self.rollback_released_pages,
                released_root_launches: self.rollback_released_root_launches,
                released_address_spaces: self.rollback_released_address_spaces,
                rollback_digest: self.rollback_digest_state,
            },
        ))
    }

    // Keep whole-root rollback arrays off the earlier import-window close stack. Each
    // non-inlined phase owns and consumes its local plans under the existing mutation gate.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn rollback_draft_owned_roots<
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        objects: &mut O,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<(), BootMaterializerError> {
        let root_count = self.drafted_launch_count;
        if root_count != self.blueprint.root_count as usize {
            return Err(BootMaterializerError::WrongPhase);
        }
        let mut prepared =
            [const { MaybeUninit::<PreparedDraftOwnedRootRollback>::uninit() }; MAX_BOOT_ROOTS];
        let mut lease_mapping_count = 0usize;
        let mut actual_unique_pages = 0u64;
        let mut actual_leaf_attachments = 0u64;
        for root_index in 0..root_count {
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let seal_digest =
                self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let lease = ledger
                .preflight_materializer_root_view_lease(
                    root_index,
                    self.generation,
                    draft.role(),
                    draft.address_space(),
                )
                .map_err(BootMaterializerError::LedgerRejected)?;
            lease_mapping_count = lease_mapping_count
                .checked_add(lease.count() as usize)
                .ok_or(BootMaterializerError::WrongPhase)?;
            let detach = lifecycle
                .preflight_boot_unpublished_detach_from_draft(
                    draft,
                    seal_digest,
                    lease,
                    fault,
                    resident,
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let fault_rollback = fault
                .prepare_unpublished_fault_rollback(&lease)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            actual_unique_pages = actual_unique_pages
                .checked_add(u64::from(detach.unique_page_count()))
                .ok_or(BootMaterializerError::WrongPhase)?;
            actual_leaf_attachments = actual_leaf_attachments
                .checked_add(u64::from(detach.leaf_count()))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let table_abort = lifecycle
                .prepare_boot_root_handle_abort(draft)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let start_failure = lifecycle
                .prepare_boot_start_failure(draft, None)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            prepared[root_index].write(PreparedDraftOwnedRootRollback {
                root_index,
                detach,
                fault_rollback,
                table_abort,
                start_failure,
            });
        }
        if lease_mapping_count != self.reserved_mapping_count
            || lease_mapping_count != self.blueprint.requirements.mapping_records as usize
            || actual_unique_pages != self.reserved_page_count as u64
            || actual_leaf_attachments != self.reserved_page_count as u64
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
            || self.reserved_mapping_count != self.blueprint.requirements.mapping_records as usize
            || self.object_count != self.blueprint.requirements.memory_objects as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        // The sealed mapping journal, exact ledger lease counts, and resident reverse scan
        // jointly prove the canonical root/page bijection.  Fold and report those observed
        // totals; the reserved counters are checked only as a consistency bound, never as
        // the source of the rollback receipt.
        let mut actual_digest = self.rollback_digest_state;
        let mut actual_mapping_count = 0usize;
        let mut actual_object_count = 0usize;
        for root_index in 0..root_count {
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let prepared = unsafe { prepared[root_index].assume_init_ref() };
            fold_rollback_root_draft(&mut actual_digest, root_index as u32, draft);
            fold_rollback_unpublished_draft_detach(
                &mut actual_digest,
                root_index as u32,
                draft,
                &prepared.detach,
            );
        }
        for index in 0..self.reserved_mapping_count {
            if self.mapping_phases[index] != BootMappingJournalPhase::Live
                || self.mapping_records[index].is_none()
                || self.mapping_address_spaces[index].is_none()
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            fold_rollback_mapping(&mut actual_digest, index as u32);
            actual_mapping_count += 1;
        }
        for index in 0..self.reserved_page_count {
            let location = self.page_locations[index].ok_or(BootMaterializerError::WrongPhase)?;
            if self.page_phases[index] != BootPageJournalPhase::Published
                || self.live_page_facts[index].is_none()
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            fold_rollback_page(&mut actual_digest, location);
        }
        for index in 0..self.object_count {
            let object = self.objects[index].ok_or(BootMaterializerError::WrongPhase)?;
            fold_rollback_object(&mut actual_digest, object);
            actual_object_count += 1;
        }
        if actual_mapping_count != lease_mapping_count || actual_object_count != self.object_count {
            return Err(BootMaterializerError::WrongPhase);
        }
        for root_index in 0..root_count {
            let prepared = unsafe { prepared[root_index].assume_init_read() };
            let draft = unsafe { self.root_launch_drafts[prepared.root_index].assume_init_ref() };
            lifecycle.commit_boot_unpublished_detach(prepared.detach, resident);
            let lease = ledger.take_materializer_root_view_lease(
                prepared.root_index,
                self.generation,
                draft.role(),
                draft.address_space(),
            );
            let fault_rollback = fault
                .commit_unpublished_fault_rollback(lease, prepared.fault_rollback)
                .expect("draft rollback preflight fixed the exact unpublished fault rollback");
            self.root_fault_rollbacks[prepared.root_index] = Some(fault_rollback);
            lifecycle.commit_boot_root_handle_abort(prepared.table_abort, objects);
            let termination = lifecycle.commit_boot_start_failure(prepared.start_failure, 0);
            assert_eq!(termination.process, draft.process());
            assert_eq!(termination.lifecycle_epoch, draft.lifecycle_epoch());
            assert_eq!(termination.address_space, Some(draft.address_space()));
            assert_eq!(termination.context, Some(draft.context()));
            assert_eq!(termination.cause, TerminationCause::StartFailed);
            fold_rollback_termination(&mut actual_digest, termination);
        }
        ledger.mark_root_views_rollback_pending();
        self.rollback_digest_state = actual_digest;
        self.rollback_released_pages = actual_unique_pages;
        self.rollback_released_mappings = actual_mapping_count as u32;
        self.rollback_released_objects = actual_object_count as u32;
        self.rollback_released_root_launches = root_count as u32;
        self.rollback_released_address_spaces = root_count as u32;
        self.phase = BootMaterializerPhase::UnpublishedRollbackPending;
        Ok(())
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn rollback_draft_continuation<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        gateway: &mut G,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        mut scrub_budget: usize,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        let root_count = self.drafted_launch_count;
        for root_index in 0..root_count {
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let exit = ExitOperationId::new(draft.lifecycle_epoch().raw())
                .ok_or(BootMaterializerError::WrongPhase)?;
            while let Some(request) = lifecycle
                .next_resident_scrub_request(draft.process(), exit, resident)
                .map_err(BootMaterializerError::AuthorityRejected)?
            {
                let receipt = require_scrub_complete(
                    gateway
                        .scrub_backing(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                )?;
                lifecycle
                    .commit_resident_scrub(draft.process(), exit, resident, receipt)
                    .map_err(|(status, _)| BootMaterializerError::AuthorityRejected(status))?;
                scrub_budget -= 1;
                if scrub_budget == 0 {
                    return Ok(BootPublishedRollbackOutcome::Progressed);
                }
            }
        }
        // Whole-generation rollback identity belongs to this aggregate, not each root plan.
        if self.source_lease_epoch == 0
            || self.blueprint.bundle_digest == [0; 32]
            || self.rollback_digest_state == [0; 32]
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let mut finalizations = [const {
            MaybeUninit::<PreparedUnpublishedRollbackFinalRelease<MAX_LAYOUT_MAPPINGS>>::uninit()
        }; MAX_BOOT_ROOTS];
        for root_index in 0..root_count {
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let seal_digest =
                self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let fault_rollback =
                self.root_fault_rollbacks[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            finalizations[root_index].write(
                lifecycle
                    .prepare_unpublished_rollback_final_release(
                        draft,
                        root_index as u32,
                        seal_digest,
                        fault_rollback,
                        resident,
                        waits,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?,
            );
        }
        for root_index in 0..root_count {
            let finalization = unsafe { finalizations[root_index].assume_init_read() };
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let seal_digest = self.root_seal_digests[root_index].expect(
                "post-final-release draft rollback tail must consume the preflighted seal digest",
            );
            let completion =
                lifecycle.commit_unpublished_rollback_final_release(finalization, waits, resident);
            ledger
                .record_root_views_rollback_completion(root_index, draft, seal_digest, completion)
                .expect(
                    "post-final-release draft rollback tail must record the exact root completion",
                );
            lifecycle
                .acknowledge_completion(completion.process, completion.exit)
                .expect(
                    "post-final-release draft rollback tail must exact-ack the recorded completion",
                );
            ledger
                .acknowledge_unpublished_root_completion(completion.process, completion.exit)
                .expect("post-final-release draft rollback tail must retain the exact ack marker");
            self.root_fault_rollbacks[root_index] = None;
            unsafe { self.root_launch_drafts[root_index].assume_init_drop() };
        }
        self.drafted_launch_count = 0;
        for index in 0..self.reserved_page_count {
            self.page_phases[index] = BootPageJournalPhase::Empty;
            self.page_locations[index] = None;
            self.resident_claims[index] = None;
            self.content_policies[index] = None;
            self.live_page_facts[index] = None;
        }
        for slot in &mut self.resident_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.acquired_backing_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.leaf_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.materializing_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_page_maps {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_page_unmaps {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.resident_install_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.resident_release_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_scrub_tokens {
            *slot = MaybeUninit::uninit();
        }
        self.reserved_page_count = 0;
        for index in 0..self.reserved_mapping_count {
            self.mapping_phases[index] = BootMappingJournalPhase::Empty;
            self.mapping_records[index] = None;
            self.mapping_address_spaces[index] = None;
        }
        self.reserved_mapping_count = 0;
        for slot in &mut self.mapping_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.prepared_mapping_tokens {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.mapping_removal_tokens {
            *slot = MaybeUninit::uninit();
        }
        while self.object_count != 0 {
            self.object_count -= 1;
            self.objects[self.object_count]
                .take()
                .expect("draft rollback object journal is dense");
        }
        self.owned_address_space_count = 0;
        self.reserved_launch_count = 0;
        self.initial_view_token_count = 0;
        for handle in &mut self.initial_handles {
            *handle = None;
        }
        self.initial_handle_objects.fill(None);
        self.root_initial_handle_snapshots.fill(None);
        self.prepared_initial_handle_count = 0;
        self.endpoint_journal.fill(None);
        self.endpoint_count = 0;
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.root_contexts = [None; MAX_BOOT_ROOTS];
        self.root_layout_digests = [None; MAX_BOOT_ROOTS];
        self.root_layout_generations = [None; MAX_BOOT_ROOTS];
        self.root_initial_sp_offsets = [None; MAX_BOOT_ROOTS];
        self.root_entropy_quality = [None; MAX_BOOT_ROOTS];
        self.root_layout_seals = [None; MAX_BOOT_ROOTS];
        self.root_seal_digests = [None; MAX_BOOT_ROOTS];
        self.root_fault_rollbacks = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::Retired;
        ledger.complete_root_views_rollback_to_inventory_bound();
        return Ok(BootPublishedRollbackOutcome::Retired(
            BootMaterializerRollbackReceipt {
                generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                source_lease_epoch: self.source_lease_epoch,
                m1_local_source: self.source_m1_local_identity,
                released_objects: self.rollback_released_objects,
                released_mappings: self.rollback_released_mappings,
                released_pages: self.rollback_released_pages,
                released_root_launches: self.rollback_released_root_launches,
                released_address_spaces: self.rollback_released_address_spaces,
                rollback_digest: self.rollback_digest_state,
            },
        ));
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn rollback_ledger_owned_prepublication<
        G: BootResidentGateway,
        O: ObjectAccess,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        mut scrub_budget: usize,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if matches!(
            self.phase,
            BootMaterializerPhase::LaunchDraftsPrepared | BootMaterializerPhase::LaunchDraftsFailed
        ) {
            let root_count = self.blueprint.root_count as usize;
            let mut prepared = [const { MaybeUninit::<PreparedLedgerOwnedRootRollback>::uninit() };
                MAX_BOOT_ROOTS];
            let mut prepared_mask = [false; MAX_BOOT_ROOTS];
            for root_index in 0..root_count {
                let root = ledger
                    .root_start_plan_for_unpublished_rollback(root_index)
                    .map_err(BootMaterializerError::LedgerRejected)?;
                let lease = match ledger.preflight_terminal_root_view_lease(root) {
                    Ok(lease) => lease,
                    Err(error) => {
                        if let Some(termination) = ledger
                            .root_start_failed_without_lease(root)
                            .map_err(BootMaterializerError::LedgerRejected)?
                        {
                            let exit = ExitOperationId::new(root.lifecycle_epoch().raw())
                                .ok_or(BootMaterializerError::WrongPhase)?;
                            lifecycle
                                .verify_boot_root_terminal_fact(root.process(), exit, termination)
                                .map_err(BootMaterializerError::AuthorityRejected)?;
                            continue;
                        }
                        return Err(BootMaterializerError::LedgerRejected(error));
                    }
                };
                let detach = lifecycle
                    .preflight_boot_unpublished_detach(root, lease, fault, resident)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let fault_rollback = fault
                    .prepare_unpublished_fault_rollback(&lease)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let table_abort = lifecycle
                    .prepare_boot_root_handle_abort_from_ledger(root)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let start_failure = lifecycle
                    .prepare_boot_start_failure_from_ledger(root, None)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                prepared[root_index].write(PreparedLedgerOwnedRootRollback {
                    root,
                    detach,
                    fault_rollback,
                    table_abort,
                    start_failure,
                });
                prepared_mask[root_index] = true;
            }
            let mut actual_digest = self.rollback_digest_state;
            let mut actual_mappings = 0u32;
            let mut actual_objects = 0u32;
            let mut actual_pages = 0u64;
            let mut actual_leaf_attachments = 0u64;
            for root_index in 0..root_count {
                let root = ledger
                    .root_start_plan_for_unpublished_rollback(root_index)
                    .map_err(BootMaterializerError::LedgerRejected)?;
                if !prepared_mask[root_index] {
                    let exit = ExitOperationId::new(root.lifecycle_epoch().raw())
                        .ok_or(BootMaterializerError::WrongPhase)?;
                    let termination = ledger
                        .root_termination_fact(root.process())
                        .map_err(BootMaterializerError::LedgerRejected)?
                        .ok_or(BootMaterializerError::WrongPhase)?;
                    let (pages, leaves, vm_digest, resident_digest) = lifecycle
                        .detached_boot_root_counts(root.process(), exit, termination)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    actual_pages = actual_pages
                        .checked_add(u64::from(pages))
                        .ok_or(BootMaterializerError::WrongPhase)?;
                    actual_leaf_attachments = actual_leaf_attachments
                        .checked_add(u64::from(leaves))
                        .ok_or(BootMaterializerError::WrongPhase)?;
                    fold_rollback_existing_detach(
                        &mut actual_digest,
                        root,
                        pages,
                        leaves,
                        vm_digest,
                        resident_digest,
                    );
                    fold_rollback_termination(&mut actual_digest, termination);
                    continue;
                }
                let prepared = unsafe { prepared[root_index].assume_init_ref() };
                fold_rollback_unpublished_detach(
                    &mut actual_digest,
                    prepared.root,
                    &prepared.detach,
                );
                actual_pages = actual_pages
                    .checked_add(u64::from(prepared.detach.unique_page_count()))
                    .ok_or(BootMaterializerError::WrongPhase)?;
                actual_leaf_attachments = actual_leaf_attachments
                    .checked_add(u64::from(prepared.detach.leaf_count()))
                    .ok_or(BootMaterializerError::WrongPhase)?;
            }
            for index in 0..self.reserved_mapping_count {
                if self.mapping_records[index].is_none() {
                    return Err(BootMaterializerError::WrongPhase);
                }
                let Some(object) = self.objects[index] else {
                    return Err(BootMaterializerError::WrongPhase);
                };
                if self.mapping_phases[index] != BootMappingJournalPhase::Live {
                    return Err(BootMaterializerError::WrongPhase);
                }
                fold_rollback_mapping(&mut actual_digest, index as u32);
                fold_rollback_object(&mut actual_digest, object);
                actual_mappings = actual_mappings
                    .checked_add(1)
                    .ok_or(BootMaterializerError::WrongPhase)?;
                actual_objects = actual_objects
                    .checked_add(1)
                    .ok_or(BootMaterializerError::WrongPhase)?;
            }
            for index in 0..self.reserved_page_count {
                let Some(location) = self.page_locations[index] else {
                    return Err(BootMaterializerError::WrongPhase);
                };
                if self.page_phases[index] != BootPageJournalPhase::Published
                    || self.live_page_facts[index].is_none()
                {
                    return Err(BootMaterializerError::WrongPhase);
                }
                fold_rollback_page(&mut actual_digest, location);
            }
            if actual_mappings != self.reserved_mapping_count as u32
                || actual_objects != self.object_count as u32
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            if actual_pages != self.reserved_page_count as u64
                || actual_leaf_attachments != self.reserved_page_count as u64
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            for root_index in 0..root_count {
                if !prepared_mask[root_index] {
                    continue;
                }
                let prepared = unsafe { prepared[root_index].assume_init_read() };
                lifecycle.commit_boot_unpublished_detach(prepared.detach, resident);
                let lease = ledger.take_terminal_root_view_lease(prepared.root);
                let fault_rollback = fault
                    .commit_unpublished_fault_rollback(lease, prepared.fault_rollback)
                    .expect(
                        "ledger-owned rollback preflight fixed the exact unpublished fault rollback",
                    );
                self.root_fault_rollbacks[prepared.root.root_index() as usize] =
                    Some(fault_rollback);
                lifecycle.commit_boot_root_handle_abort(prepared.table_abort, objects);
                let termination = lifecycle.commit_boot_start_failure(prepared.start_failure, 0);
                assert_eq!(termination.process, prepared.root.process());
                assert_eq!(termination.lifecycle_epoch, prepared.root.lifecycle_epoch());
                assert_eq!(
                    termination.address_space,
                    Some(prepared.root.address_space())
                );
                assert_eq!(termination.context, Some(prepared.root.context()));
                ledger.record_unpublished_root_start_failed(prepared.root, termination);
                fold_rollback_termination(&mut actual_digest, termination);
            }
            self.drafted_launch_count = root_count;
            self.rollback_released_pages = actual_pages;
            self.rollback_released_mappings = actual_mappings;
            self.rollback_released_objects = actual_objects;
            self.rollback_released_root_launches = root_count as u32;
            self.rollback_released_address_spaces = root_count as u32;
            self.rollback_digest_state = actual_digest;
            self.phase = BootMaterializerPhase::UnpublishedRollbackPending;
        }

        // Detached pages are scrubbed through lifecycle's exact D130 cursor.  A provider
        // failure leaves both the cursor and the materializer phase intact for retry.
        for root_index in 0..self.blueprint.root_count as usize {
            let root = ledger
                .root_start_plan_for_unpublished_rollback(root_index)
                .map_err(BootMaterializerError::LedgerRejected)?;
            let process = root.process();
            let exit = ExitOperationId::new(root.lifecycle_epoch().raw())
                .ok_or(BootMaterializerError::WrongPhase)?;
            while let Some(request) = lifecycle
                .next_resident_scrub_request(process, exit, resident)
                .map_err(BootMaterializerError::AuthorityRejected)?
            {
                let receipt = require_scrub_complete(
                    gateway
                        .scrub_backing(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                )?;
                lifecycle
                    .commit_resident_scrub(process, exit, resident, receipt)
                    .map_err(|(status, _)| BootMaterializerError::AuthorityRejected(status))?;
                scrub_budget -= 1;
                if scrub_budget == 0 {
                    return Ok(BootPublishedRollbackOutcome::Progressed);
                }
            }
        }

        // All D90 scrub/finalization checks are now complete.  Consume the retained launch
        // drafts in one last effect-free preflight, then close each AS and its authority.
        if self.source_lease_epoch == 0
            || self.blueprint.bundle_digest == [0; 32]
            || self.rollback_digest_state == [0; 32]
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let root_count = self.blueprint.root_count as usize;
        let mut finalizations = [const { MaybeUninit::<PreparedLedgerOwnedRootFinalRelease>::uninit() };
            MAX_BOOT_ROOTS];
        for root_index in 0..root_count {
            let root = ledger
                .root_start_plan_for_unpublished_rollback(root_index)
                .map_err(BootMaterializerError::LedgerRejected)?;
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            let fault_rollback =
                self.root_fault_rollbacks[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let final_release = lifecycle
                .prepare_unpublished_rollback_final_release(
                    draft,
                    root.root_index(),
                    root.initial_layout_seal_digest(),
                    fault_rollback,
                    resident,
                    waits,
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            finalizations[root_index].write(PreparedLedgerOwnedRootFinalRelease {
                root,
                final_release,
            });
        }
        for root_index in 0..root_count {
            let prepared = unsafe { finalizations[root_index].assume_init_read() };
            let completion = lifecycle.commit_unpublished_rollback_final_release(
                prepared.final_release,
                waits,
                resident,
            );
            ledger
                .record_unpublished_root_completion(prepared.root, completion)
                .expect(
                    "post-final-release ledger rollback tail must record the exact root completion",
                );
            lifecycle
                .acknowledge_completion(completion.process, completion.exit)
                .expect("post-final-release ledger rollback tail must exact-ack the recorded completion");
            ledger
                .acknowledge_unpublished_root_completion(completion.process, completion.exit)
                .expect("post-final-release ledger rollback tail must retain the exact ack marker");
            self.root_fault_rollbacks[root_index] = None;
            unsafe { self.root_launch_drafts[root_index].assume_init_drop() };
        }
        self.drafted_launch_count = 0;
        self.reserved_page_count = 0;
        self.reserved_mapping_count = 0;
        self.object_count = 0;
        self.owned_address_space_count = 0;
        ledger.commit_materializer_unpublished_rollback();
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.root_contexts = [None; MAX_BOOT_ROOTS];
        self.root_layout_digests = [None; MAX_BOOT_ROOTS];
        self.root_layout_generations = [None; MAX_BOOT_ROOTS];
        self.root_initial_sp_offsets = [None; MAX_BOOT_ROOTS];
        self.root_entropy_quality = [None; MAX_BOOT_ROOTS];
        self.root_layout_seals = [None; MAX_BOOT_ROOTS];
        self.root_seal_digests = [None; MAX_BOOT_ROOTS];
        self.root_fault_rollbacks = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::Retired;
        return Ok(BootPublishedRollbackOutcome::Retired(
            BootMaterializerRollbackReceipt {
                generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                source_lease_epoch: self.source_lease_epoch,
                m1_local_source: self.source_m1_local_identity,
                released_objects: self.rollback_released_objects,
                released_mappings: self.rollback_released_mappings,
                released_pages: self.rollback_released_pages,
                released_root_launches: self.rollback_released_root_launches,
                released_address_spaces: self.rollback_released_address_spaces,
                rollback_digest: self.rollback_digest_state,
            },
        ));
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn rollback_sealed_layouts<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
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
    ) -> Result<(), BootMaterializerError> {
        let mut prepared =
            [const { MaybeUninit::<PreparedBootLayoutRollback>::uninit() }; MAX_BOOT_ROOTS];
        let mut prepared_count = 0usize;
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let address_space = self.root_address_space(root_index as u32)?;
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                address_space.slot,
                address_space.generation,
            )
            .ok_or(BootMaterializerError::InvalidLayout)?;
            let seal_digest =
                self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            match lifecycle.prepare_boot_layout_rollback(
                space,
                self.generation,
                root.role,
                seal_digest,
            ) {
                Ok(token) => {
                    prepared[root_index].write(token);
                    prepared_count += 1;
                }
                Err(status) => {
                    for token in prepared.iter_mut().take(prepared_count).rev() {
                        // SAFETY: prepare is effect-free; only the prefix is initialized.
                        unsafe { token.assume_init_drop() };
                    }
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            }
        }
        for token in prepared.iter_mut().take(prepared_count) {
            // SAFETY: the full prefix is initialized and consumed once.
            lifecycle.commit_boot_layout_rollback(unsafe { token.assume_init_read() });
        }
        self.phase = BootMaterializerPhase::PagesPublished;
        Ok(())
    }

    /// Recover the exact failed-MM identity from its original ledger and materializer records.
    /// This observes the retained rollback fact; it never recreates or consumes a view lease.
    pub(crate) fn preflight_mm_start_failed_context(
        &self,
        ledger: &BootGenerationLedger,
        termination: TerminationFact,
    ) -> Result<BootRootStartPlan, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::MmStartFailed {
            return Err(BootMaterializerError::WrongPhase);
        }
        let mm_index = self.blueprint.mm_root_index as usize;
        let mm_root = self
            .blueprint
            .root(mm_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        let draft = self.root_launch_draft(mm_index)?;
        let plan = ledger
            .root_start_plan_for_unpublished_rollback(mm_index)
            .map_err(BootMaterializerError::LedgerRejected)?;
        let seal_digest =
            self.root_seal_digests[mm_index].ok_or(BootMaterializerError::WrongPhase)?;
        if plan.generation() != self.generation
            || plan.root_index() != self.blueprint.mm_root_index
            || plan.role() != mm_root.role
            || plan.process() != draft.process()
            || plan.thread() != draft.thread()
            || plan.permit() != draft.permit()
            || plan.launch_authority() != draft.authority()
            || plan.system_issuer() != draft.system_issuer()
            || plan.launch_operation() != draft.launch()
            || plan.address_space() != draft.address_space()
            || plan.lifecycle_epoch() != draft.lifecycle_epoch()
            || plan.context() != draft.context()
            || plan.initial_layout_seal_digest() != seal_digest
            || draft.boot_generation() != self.generation
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        ledger
            .retained_terminal_root_fault_rollback(plan)
            .map_err(BootMaterializerError::LedgerRejected)?;
        let recorded = ledger
            .root_termination_fact(plan.process())
            .map_err(BootMaterializerError::LedgerRejected)?
            .ok_or(BootMaterializerError::WrongPhase)?;
        if recorded != termination
            || termination.process != plan.process()
            || termination.exit
                != ExitOperationId::new(plan.lifecycle_epoch().raw())
                    .ok_or(BootMaterializerError::WrongTransaction)?
            || termination.lifecycle_epoch != plan.lifecycle_epoch()
            || termination.address_space != Some(plan.address_space())
            || termination.context != Some(plan.context())
            || termination.cause != TerminationCause::StartFailed
            || termination.actor != crate::lifecycle::TerminationActor::Kernel
            || termination.attachment_count != 0
            || termination.attachments.iter().any(Option::is_some)
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        self.import_window
            .preflight_terminal_root_binding(plan.generation(), plan.role(), plan.address_space())
            .map_err(BootMaterializerError::AuthorityRejected)?;
        Ok(plan)
    }

    /// Advance the original pre-Ready transport under the terminal idle gate. A started MM
    /// first closes its window; a failed MM already owns Closing page proofs from root detach.
    /// Both paths scrub at most one page per call and retain registry ownership until final release.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn progress_terminal_import_window<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        armed: Option<crate::boot_memory_handoff::BootMemoryHandoffArmedFact>,
        termination: TerminationFact,
    ) -> Result<bool, KernelStatus> {
        if lifecycle.termination_fact(termination.process)? != termination {
            return Err(KernelStatus::StalePermit);
        }
        let address_space = match armed {
            Some(armed) => {
                if self.phase != BootMaterializerPhase::MmStarted
                    || armed.generation() != self.generation
                    || termination.cause == TerminationCause::StartFailed
                    || termination.process != armed.start().process
                    || termination.lifecycle_epoch != armed.start().lifecycle_epoch
                    || termination.context != Some(armed.start().context)
                    || termination.address_space != Some(armed.start().address_space)
                {
                    return Err(KernelStatus::StalePermit);
                }
                self.import_window.preflight_terminal_binding(armed)?;
                armed.start().address_space
            }
            None => {
                let plan = self
                    .preflight_mm_start_failed_context(ledger, termination)
                    .map_err(|error| match error {
                        BootMaterializerError::AuthorityRejected(status) => status,
                        BootMaterializerError::LedgerRejected(_) => KernelStatus::StalePermit,
                        _ => KernelStatus::WrongState,
                    })?;
                plan.address_space()
            }
        };
        if self.import_window.phase() == BootImportWindowPhase::Closed {
            return Ok(false);
        }
        let space = address_space;
        let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let expected_phase = if armed.is_some() {
            crate::lifecycle::AddressSpacePhase::Frozen
        } else {
            crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub
        };
        if !lifecycle.execution_inactive()
            || lifecycle.address_space_phase(object)? != expected_phase
        {
            return Err(KernelStatus::WrongState);
        }
        match self.import_window.phase() {
            BootImportWindowPhase::Armed => {
                let armed = armed.ok_or(KernelStatus::WrongState)?;
                self.assert_import_window_close_unmaps_available();
                let prepared = self.import_window.prepare_close(
                    armed.object(),
                    armed.start(),
                    lifecycle,
                    resident,
                    &mut self.prepared_page_unmaps,
                )?;
                self.import_window.commit_close(
                    prepared,
                    lifecycle,
                    resident,
                    &mut self.prepared_page_unmaps,
                );
                Ok(true)
            }
            BootImportWindowPhase::Closing => {
                for index in 0..self.import_window.page_count() {
                    if !self.import_window.page_needs_scrub(index) {
                        continue;
                    }
                    let request = self.import_window.scrub_request(index)?;
                    let receipt = match gateway.scrub_backing(request)? {
                        BootResidentScrubOutcome::Complete(receipt) => receipt,
                        BootResidentScrubOutcome::Retry(retry) => {
                            if retry.request() != request {
                                return Err(KernelStatus::StalePermit);
                            }
                            return Err(retry.status());
                        }
                    };
                    let prepared = self
                        .import_window
                        .prepare_recycle_page(index, receipt, resident)
                        .map_err(|(status, _)| status)?;
                    self.import_window.commit_recycle_page(prepared, resident);
                    return Ok(true);
                }
                Err(KernelStatus::WrongState)
            }
            _ => Err(KernelStatus::WrongState),
        }
    }

    fn close_import_window_for_prestart_rollback<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        scrub_budget: &mut usize,
    ) -> Result<bool, BootMaterializerError> {
        match self.import_window.phase() {
            BootImportWindowPhase::Sealed => {
                self.assert_import_window_close_unmaps_available();
                let prepared = self
                    .import_window
                    .prepare_prestart_close(lifecycle, resident, &mut self.prepared_page_unmaps)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                self.import_window.commit_close(
                    prepared,
                    lifecycle,
                    resident,
                    &mut self.prepared_page_unmaps,
                );
            }
            BootImportWindowPhase::Closing | BootImportWindowPhase::Closed => {}
            _ => return Err(BootMaterializerError::WrongPhase),
        }
        if self.import_window.phase() == BootImportWindowPhase::Closing {
            for index in 0..self.import_window.page_count() {
                if !self.import_window.page_needs_scrub(index) {
                    continue;
                }
                let request = self
                    .import_window
                    .scrub_request(index)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let scrubbed = require_scrub_complete(
                    gateway
                        .scrub_backing(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                )?;
                let prepared = self
                    .import_window
                    .prepare_recycle_page(index, scrubbed, resident)
                    .map_err(|(status, _)| BootMaterializerError::AuthorityRejected(status))?;
                self.import_window.commit_recycle_page(prepared, resident);
                *scrub_budget -= 1;
                if *scrub_budget == 0 {
                    return Ok(true);
                }
            }
        }
        if self.import_window.phase() != BootImportWindowPhase::Closed {
            return Err(BootMaterializerError::WrongPhase);
        }
        Ok(false)
    }

    /// Terminal teardown before InitialLayoutSeal exists. At most one canonical tail page can be
    /// non-live; it is returned first, then the complete live prefix is unfenced from the Building
    /// AddressSpace and scrubbed. The transport journal is monotonically closed and never rebuilt.
    fn close_import_window_before_layout_seal<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
        scrub_budget: &mut usize,
    ) -> Result<bool, BootMaterializerError> {
        if self.import_window.phase() == BootImportWindowPhase::Vacant {
            return Ok(false);
        }
        if let Some(rejected) = self.rejected_import_backing.take() {
            if let Err((status, returned)) = gateway.abort_acquired_import_window_backing(rejected)
            {
                self.rejected_import_backing = Some(returned);
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
        }
        while self.import_window.has_nonlive_building_tail() {
            let scrubbed = match self
                .import_window
                .building_tail_scrub_request()
                .map_err(BootMaterializerError::AuthorityRejected)?
            {
                Some(request) => Some(require_scrub_complete(
                    gateway
                        .scrub_backing(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                )?),
                None => None,
            };
            let consumed_scrub = scrubbed.is_some();
            self.import_window
                .abort_building_tail(scrubbed, lifecycle, resident)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            if consumed_scrub {
                *scrub_budget -= 1;
                if *scrub_budget == 0 {
                    return Ok(true);
                }
            }
        }
        if matches!(
            self.import_window.phase(),
            BootImportWindowPhase::Building
                | BootImportWindowPhase::PagesLive
                | BootImportWindowPhase::Sealed
        ) {
            if self.import_window.live_page_count() == 0 {
                self.import_window
                    .close_empty_build()
                    .map_err(BootMaterializerError::AuthorityRejected)?;
            } else {
                self.assert_import_window_close_unmaps_available();
                self.import_window
                    .abort_building(lifecycle, resident, &mut self.prepared_page_unmaps)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
            }
        }
        if self.import_window.phase() == BootImportWindowPhase::Closing {
            for index in 0..self.import_window.page_count() {
                if !self.import_window.page_needs_scrub(index) {
                    continue;
                }
                let request = self
                    .import_window
                    .scrub_request(index)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                let scrubbed = require_scrub_complete(
                    gateway
                        .scrub_backing(request)
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                )?;
                let prepared = self
                    .import_window
                    .prepare_recycle_page(index, scrubbed, resident)
                    .map_err(|(status, _)| BootMaterializerError::AuthorityRejected(status))?;
                self.import_window.commit_recycle_page(prepared, resident);
                *scrub_budget -= 1;
                if *scrub_budget == 0 {
                    return Ok(true);
                }
            }
        }
        if self.import_window.phase() != BootImportWindowPhase::Closed {
            return Err(BootMaterializerError::WrongPhase);
        }
        self.import_window_projection = None;
        self.import_build_cursor = BootImportBuildCursor::Inactive;
        self.rejected_import_backing = None;
        Ok(false)
    }

    fn abort_published_rollback_preparation<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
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
        prepared_pages: usize,
        prepared_mappings: usize,
        retry_phase: BootMaterializerPhase,
    ) {
        for index in (0..prepared_pages).rev() {
            let location = self.page_locations[index]
                .expect("prepared rollback prefix must retain every page location");
            let object_slot = location.object_slot as usize;
            // SAFETY: the prepared prefix owns both tokens; resident release prepare is
            // effect-free, while lifecycle abort consumes the exact VM token and decrements the
            // exact mapping removal count.
            unsafe { self.resident_release_tokens[index].assume_init_drop() };
            let page_unmap = unsafe { self.prepared_page_unmaps[index].assume_init_read() };
            let removal = unsafe { self.mapping_removal_tokens[object_slot].assume_init_ref() };
            lifecycle.abort_initial_page_unmap(removal, page_unmap);
            self.page_phases[index] = BootPageJournalPhase::Published;
        }
        for index in (0..prepared_mappings).rev() {
            // SAFETY: every page token was returned above, leaving the exact removal count zero.
            let removal = unsafe { self.mapping_removal_tokens[index].assume_init_read() };
            lifecycle.abort_live_initial_mapping_removal(removal);
            self.mapping_phases[index] = BootMappingJournalPhase::Live;
        }
        self.phase = retry_phase;
    }

    /// Pre-publication whole-generation rollback. Exact VM leaf reservations are returned before
    /// resident slots, then mapping slots and object identities are cleared in reverse order.
    /// The method accepts a failed/partial capacity phase, but never permits per-root retry.
    pub(crate) fn abort_prepublication<
        G: BootResidentGateway,
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
        fault: &mut FaultDispatchAuthority<THREADS, ADDRESS_SPACES, MAX_LAYOUT_MAPPINGS>,
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootMaterializerRollbackReceipt, BootMaterializerError> {
        if matches!(
            self.phase,
            BootMaterializerPhase::PagesPublished
                | BootMaterializerPhase::ImportWindowSealed
                | BootMaterializerPhase::LayoutsSealed
                | BootMaterializerPhase::LaunchDraftsPrepared
                | BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
                | BootMaterializerPhase::PmStarted
                | BootMaterializerPhase::MmStarted
                | BootMaterializerPhase::PublishedRollbackPrepared
                | BootMaterializerPhase::PublishedRollbackDetached
                | BootMaterializerPhase::Retired
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        while self.reserved_page_count != 0 {
            let index = self.reserved_page_count - 1;
            let location = self.page_locations[index]
                .expect("reserved page journal must retain its canonical location");

            // External scrub/revoke is prepared first and retained as a move-only receipt. A
            // gateway failure therefore leaves every kernel authority token untouched and the
            // same reverse slot remains resumable.
            let scrub_phase = match self.page_phases[index] {
                BootPageJournalPhase::Materializing
                | BootPageJournalPhase::VmBoundMaterializing => {
                    // SAFETY: both phases retain the exact Materializing token.
                    let page = unsafe { self.materializing_tokens[index].assume_init_ref() };
                    let scrub = match gateway.scrub_backing(
                        ResidentScrubRequest::new(page.page(), page.backing_operation())
                            .expect("materializing page retains non-zero backing operation"),
                    ) {
                        Ok(receipt) => require_scrub_complete(receipt)?,
                        Err(status) => {
                            self.phase = BootMaterializerPhase::MaterializationFailed;
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    };
                    self.prepared_scrub_tokens[index].write(scrub);
                    if self.page_phases[index] == BootPageJournalPhase::Materializing {
                        BootPageJournalPhase::ScrubReadyMaterializing
                    } else {
                        BootPageJournalPhase::ScrubReadyVmBoundMaterializing
                    }
                }
                BootPageJournalPhase::LiveVmPrepared | BootPageJournalPhase::InstallPrepared => {
                    let fact = self.live_page_facts[index]
                        .expect("live journal phase must retain exact resident fact");
                    let scrub = match gateway.scrub_backing(
                        ResidentScrubRequest::new(
                            fact.page().resident_id(),
                            fact.backing_operation(),
                        )
                        .expect("live resident fact retains non-zero backing operation"),
                    ) {
                        Ok(receipt) => require_scrub_complete(receipt)?,
                        Err(status) => {
                            self.phase = BootMaterializerPhase::MaterializationFailed;
                            return Err(BootMaterializerError::AuthorityRejected(status));
                        }
                    };
                    self.prepared_scrub_tokens[index].write(scrub);
                    if self.page_phases[index] == BootPageJournalPhase::LiveVmPrepared {
                        BootPageJournalPhase::ScrubReadyLiveVmPrepared
                    } else {
                        BootPageJournalPhase::ScrubReadyInstallPrepared
                    }
                }
                phase => phase,
            };
            self.page_phases[index] = scrub_phase;

            match self.page_phases[index] {
                BootPageJournalPhase::CapacityReserved => {
                    // SAFETY: CapacityReserved owns both original reservation tokens.
                    let leaf = unsafe { self.leaf_tokens[index].assume_init_read() };
                    lifecycle.abort_initial_leaf_reservation(leaf);
                    let page = unsafe { self.resident_tokens[index].assume_init_read() };
                    resident.abort_reserved_boot_page(page);
                }
                BootPageJournalPhase::BackingAcquired => {
                    // SAFETY: BackingAcquired retains the external receipt and both capacity
                    // tokens. Failed gateway abort returns receipt ownership for a later retry.
                    let receipt = unsafe { self.acquired_backing_tokens[index].assume_init_read() };
                    if let Err((status, receipt)) = gateway.abort_acquired_backing(receipt) {
                        self.acquired_backing_tokens[index].write(receipt);
                        self.phase = BootMaterializerPhase::MaterializationFailed;
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                    let leaf = unsafe { self.leaf_tokens[index].assume_init_read() };
                    lifecycle.abort_initial_leaf_reservation(leaf);
                    let page = unsafe { self.resident_tokens[index].assume_init_read() };
                    resident.abort_reserved_boot_page(page);
                }
                BootPageJournalPhase::ScrubReadyMaterializing
                | BootPageJournalPhase::ScrubReadyVmBoundMaterializing => {
                    // SAFETY: scrub-ready materializing phases retain both exact tokens.
                    let page = unsafe { self.materializing_tokens[index].assume_init_ref() };
                    let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_ref() };
                    let prepared = resident
                        .prepare_abort_materializing(page, scrub)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    if self.page_phases[index]
                        == BootPageJournalPhase::ScrubReadyVmBoundMaterializing
                    {
                        let map = unsafe { self.prepared_page_maps[index].assume_init_read() };
                        lifecycle.abort_initial_prepared_page_map(map);
                    } else {
                        let leaf = unsafe { self.leaf_tokens[index].assume_init_read() };
                        lifecycle.abort_initial_leaf_reservation(leaf);
                    }
                    let page = unsafe { self.materializing_tokens[index].assume_init_read() };
                    let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_read() };
                    resident.commit_abort_materializing(page, prepared, scrub);
                }
                BootPageJournalPhase::ScrubReadyInstallPrepared => {
                    // First remove the resident install reservation and canonical mapping-page
                    // progress. The scrub receipt remains journaled, so a later internal
                    // preflight failure resumes as ScrubReadyLiveVmPrepared without re-scrubbing.
                    let install = unsafe { self.resident_install_tokens[index].assume_init_read() };
                    resident.abort_fault_install(install);
                    let object_slot = self
                        .object_slot_for_location(location)
                        .expect("journal location must retain its object mapping");
                    let mapping =
                        unsafe { self.prepared_mapping_tokens[object_slot].assume_init_ref() };
                    lifecycle.abort_initial_mapping_page_prepared(mapping, location.gva);
                    self.page_phases[index] = BootPageJournalPhase::ScrubReadyLiveVmPrepared;
                    continue;
                }
                BootPageJournalPhase::ScrubReadyLiveVmPrepared => {
                    let fact = self.live_page_facts[index]
                        .expect("scrub-ready live page must retain exact fact");
                    let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_ref() };
                    let recycle = resident
                        .prepare_recycle(fact.page().resident_id(), scrub)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let map = unsafe { self.prepared_page_maps[index].assume_init_read() };
                    lifecycle.abort_initial_prepared_page_map(map);
                    let scrub = unsafe { self.prepared_scrub_tokens[index].assume_init_read() };
                    resident.commit_recycle(recycle, scrub);
                    self.live_page_facts[index] = None;
                }
                BootPageJournalPhase::Empty
                | BootPageJournalPhase::Materializing
                | BootPageJournalPhase::VmBoundMaterializing
                | BootPageJournalPhase::LiveVmPrepared
                | BootPageJournalPhase::InstallPrepared
                | BootPageJournalPhase::Published
                | BootPageJournalPhase::PublishedRollbackPrepared
                | BootPageJournalPhase::Detached
                | BootPageJournalPhase::ScrubReadyDetached => {
                    unreachable!("abort normalization must select a terminal cleanup phase")
                }
            }
            fold_rollback_page(&mut self.rollback_digest_state, location);
            self.rollback_released_pages += 1;
            self.resident_claims[index] = None;
            self.content_policies[index] = None;
            self.page_locations[index] = None;
            self.page_phases[index] = BootPageJournalPhase::Empty;
            self.reserved_page_count -= 1;
        }
        while self.reserved_mapping_count != 0 {
            self.reserved_mapping_count -= 1;
            let index = self.reserved_mapping_count;
            match self.mapping_phases[index] {
                BootMappingJournalPhase::CapacityReserved => {
                    // SAFETY: CapacityReserved is set only after the mapping token is initialized
                    // and this reverse transition consumes it exactly once.
                    let mapping = unsafe { self.mapping_tokens[index].assume_init_read() };
                    lifecycle.abort_initial_mapping_slot(mapping);
                }
                BootMappingJournalPhase::RecordPrepared => {
                    // SAFETY: RecordPrepared is set only after commit stored the exact prepared
                    // token. No page phase exists yet, so its prepared/committed counts are zero.
                    let mapping = unsafe { self.prepared_mapping_tokens[index].assume_init_read() };
                    lifecycle.abort_prepared_initial_mapping(mapping);
                    self.mapping_records[index] = None;
                    self.mapping_address_spaces[index] = None;
                }
                BootMappingJournalPhase::Empty
                | BootMappingJournalPhase::Live
                | BootMappingJournalPhase::RemovalPrepared
                | BootMappingJournalPhase::Removed => {
                    unreachable!("allocated mapping journal prefix cannot contain a hole")
                }
            }
            self.mapping_phases[index] = BootMappingJournalPhase::Empty;
            fold_rollback_mapping(&mut self.rollback_digest_state, index as u32);
            self.rollback_released_mappings += 1;
        }
        while self.object_count != 0 {
            self.object_count -= 1;
            let record = self.objects[self.object_count]
                .take()
                .expect("allocated prefix cannot contain a hole");
            fold_rollback_object(&mut self.rollback_digest_state, record);
            self.rollback_released_objects += 1;
        }
        if self.initial_view_token_count != 0 {
            self.abort_staged_initial_view_tokens(fault, self.initial_view_token_count);
        }
        self.release_root_lifecycle_capacity(lifecycle, resident)?;
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.root_contexts = [None; MAX_BOOT_ROOTS];
        self.root_layout_digests = [None; MAX_BOOT_ROOTS];
        self.root_layout_generations = [None; MAX_BOOT_ROOTS];
        self.root_initial_sp_offsets = [None; MAX_BOOT_ROOTS];
        self.root_entropy_quality = [None; MAX_BOOT_ROOTS];
        self.root_layout_seals = [None; MAX_BOOT_ROOTS];
        self.root_seal_digests = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::Retired;
        Ok(BootMaterializerRollbackReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            m1_local_source: self.source_m1_local_identity,
            released_objects: self.rollback_released_objects,
            released_mappings: self.rollback_released_mappings,
            released_pages: self.rollback_released_pages,
            released_root_launches: self.rollback_released_root_launches,
            released_address_spaces: self.rollback_released_address_spaces,
            rollback_digest: self.rollback_digest_state,
        })
    }

    fn release_root_lifecycle_capacity<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
    >(
        &mut self,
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
    ) -> Result<(), BootMaterializerError> {
        while self.reserved_launch_count != 0 {
            let root_index = self.reserved_launch_count - 1;
            // SAFETY：successful lifecycle reserve initializes the exact canonical prefix;
            // decrement happens only after the move-only token is consumed successfully.
            let prepared = unsafe { self.root_launch_capacity[root_index].assume_init_read() };
            let mut next_digest = self.rollback_digest_state;
            fold_rollback_root_launch(&mut next_digest, root_index as u32, &prepared);
            if let Err((status, prepared)) = lifecycle.abort_boot_root_launch_capacity(prepared) {
                self.root_launch_capacity[root_index].write(prepared);
                return Err(BootMaterializerError::AuthorityRejected(status));
            }
            self.rollback_digest_state = next_digest;
            self.rollback_released_root_launches += 1;
            self.reserved_launch_count -= 1;
        }
        while self.owned_address_space_count != 0 {
            let root_index = self.owned_address_space_count - 1;
            let address_space =
                self.root_address_spaces[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                address_space.slot,
                address_space.generation,
            )
            .ok_or(BootMaterializerError::InvalidLayout)?;
            lifecycle
                .abort_building_address_space(space, resident)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            fold_rollback_address_space(
                &mut self.rollback_digest_state,
                root_index as u32,
                address_space,
            );
            self.rollback_released_address_spaces += 1;
            self.root_address_spaces[root_index] = None;
            self.owned_address_space_count -= 1;
        }
        Ok(())
    }

    pub(crate) fn record(
        &self,
        root_index: u32,
        mapping_index: u32,
    ) -> Option<BootMemoryObjectRecord> {
        if self.phase == BootMaterializerPhase::Retired {
            return None;
        }
        self.objects
            .iter()
            .flatten()
            .copied()
            .find(|record| record.root_index == root_index && record.mapping_index == mapping_index)
    }

    pub(crate) fn root_context(
        &self,
        root_index: u32,
    ) -> Result<BoundExecutionContext, BootMaterializerError> {
        if self.phase == BootMaterializerPhase::Retired {
            return Err(BootMaterializerError::WrongPhase);
        }
        let index = root_index as usize;
        if index >= self.blueprint.root_count as usize {
            return Err(BootMaterializerError::WrongRoot);
        }
        self.root_contexts[index].ok_or(BootMaterializerError::WrongPhase)
    }

    #[cfg(test)]
    pub(crate) const fn import_window_phase(&self) -> BootImportWindowPhase {
        self.import_window.phase()
    }

    #[cfg(test)]
    pub(crate) fn import_window_for_test(
        &mut self,
    ) -> &mut BootImportWindowAuthority<IMPORT_PAGES> {
        &mut self.import_window
    }

    #[cfg(test)]
    pub(crate) fn is_unpublished_rollback_pending(&self) -> bool {
        self.phase == BootMaterializerPhase::UnpublishedRollbackPending
    }

    fn root_address_space(&self, root_index: u32) -> Result<AddressSpaceId, BootMaterializerError> {
        let index = root_index as usize;
        if index >= self.blueprint.root_count as usize || index >= self.owned_address_space_count {
            return Err(BootMaterializerError::WrongRoot);
        }
        self.root_address_spaces[index].ok_or(BootMaterializerError::WrongPhase)
    }

    fn restore_layout_seals<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >(
        &mut self,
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
    ) {
        assert_eq!(self.phase, BootMaterializerPhase::PagesPublished);
        for root_index in 0..self.blueprint.root_count as usize {
            let address_space = self
                .root_address_space(root_index as u32)
                .expect("sealed rollback retained every root AddressSpace");
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                address_space.slot,
                address_space.generation,
            )
            .expect("root AddressSpace generation is non-zero");
            let seal = self.root_layout_seals[root_index]
                .expect("sealed rollback retained every InitialLayoutSeal");
            lifecycle
                .address_space_seal(space, seal)
                .expect("rollback abort restored the exact preflighted mapping/PTE set");
        }
        self.phase = BootMaterializerPhase::LayoutsSealed;
    }

    /// Freeze the exact semantic bulk-profile projection while the authenticated source lease is
    /// still live. This creates registry data only: provider placement and every runtime Buffer
    /// object remain absent until SYSTEM MM and MemoryControl later complete op6.
    fn capture_bulk_window_profiles(
        &mut self,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        self.require_transaction(transaction)?;
        self.bulk_windows.fill(None);
        self.bulk_window_count = 0;

        let expected_total = self
            .blueprint
            .bulk_buffer_window_count_total()
            .filter(|count| *count <= OBJECTS)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let mut profile_count = 0;
        for owner_root_index in 0..self.blueprint.root_count as usize {
            let root = transaction
                .root(owner_root_index)
                .map_err(|_| BootMaterializerError::WrongTransaction)?;
            let expected_count = root.blueprint.bulk_buffer_window_count() as usize;
            let profiles = &root.bulk_buffer_window_profiles[..expected_count];
            if crate::boot_generation::bulk_buffer_window_policy_projection_digest(
                &root.bulk_buffer_window_profiles,
                expected_count,
            ) != Some(root.blueprint.bulk_buffer_window_policy_digest())
            {
                return Err(BootMaterializerError::WrongTransaction);
            }

            for profile in profiles.iter().copied().flatten() {
                profile_count += 1;
                let intent = root
                    .initial_handles
                    .intent_at_slot(profile.endpoint_client_slot)
                    .map_err(|_| BootMaterializerError::WrongTransaction)?;
                if intent.source_kind == BootHandleSourceKind::M1SystemEndpointClient
                    && intent.source_root_index == shared::boot_root::NO_ROOT_INDEX
                {
                    continue;
                }
                if intent.source_kind != BootHandleSourceKind::EndpointClient
                    || intent.source_root_index as usize >= self.blueprint.root_count as usize
                    || intent.source_root_index as usize == owner_root_index
                {
                    return Err(BootMaterializerError::WrongTransaction);
                }
                let owner = self
                    .record(owner_root_index as u32, profile.owner_mapping_index)
                    .ok_or(BootMaterializerError::WrongTransaction)?;
                let provider_index = intent.source_root_index as usize;
                let provider_address_space = self.root_address_spaces[provider_index]
                    .ok_or(BootMaterializerError::WrongPhase)?;
                let provider_layout_generation = self.root_layout_generations[provider_index]
                    .ok_or(BootMaterializerError::WrongPhase)?;
                let (provider_layout_window_start, provider_layout_window_end) = self
                    .root_layout_windows[provider_index]
                    .ok_or(BootMaterializerError::WrongPhase)?;
                let slot = self.bulk_window_count;
                let record = BootMemoryImportBulkWindowRecord {
                    owner_root_index: owner_root_index as u32,
                    provider_root_index: intent.source_root_index,
                    profile_key: profile.profile_key.raw(),
                    owner_mapping_index: profile.owner_mapping_index,
                    endpoint_client_slot: profile.endpoint_client_slot,
                    page_count: profile.page_count,
                    mode: profile.mode as u8,
                    buffer_operation_budget: profile.buffer_operation_budget,
                    buffer_deadline_window_ticks: profile.buffer_deadline_window_ticks,
                    owner_mapping_id: owner.mapping.raw(),
                    owner_object: BootMemoryImportIdentity {
                        slot: owner.object.slot,
                        generation: owner.object.generation,
                    },
                    provider_address_space: BootMemoryImportIdentity {
                        slot: provider_address_space.slot,
                        generation: provider_address_space.generation,
                    },
                    provider_layout_generation,
                    provider_layout_window_start,
                    provider_layout_window_end,
                    policy_set_digest: root.blueprint.bulk_buffer_window_policy_digest(),
                };
                self.bulk_windows[slot] = Some(record);
                self.bulk_window_count += 1;
            }
        }
        if profile_count != expected_total {
            return Err(BootMaterializerError::WrongTransaction);
        }
        Ok(())
    }

    fn require_transaction(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        let source_lease = transaction
            .source_lease()
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        if transaction.generation() != self.generation
            || transaction.blueprint_ref() != &self.blueprint
            || source_lease.m1_local_source() != self.source_m1_local_identity
            || source_lease.boot_attempt() != self.source_boot_attempt
            || source_lease.physical_slot_generation() != self.source_physical_slot_generation
            || source_lease.source_lease_epoch() != self.source_lease_epoch
        {
            Err(BootMaterializerError::WrongTransaction)
        } else {
            Ok(())
        }
    }

    fn import_stream_sizes(&self) -> Result<(u64, u64), BootMaterializerError> {
        let exact_words = expected_stream_words(
            self.blueprint.root_count as usize,
            self.blueprint.requirements.memory_objects as usize,
            usize::try_from(self.blueprint.requirements.resident_pages())
                .map_err(|_| BootMaterializerError::CapacityExceeded)?,
            self.bulk_window_count,
        )
        .ok_or(BootMaterializerError::CapacityExceeded)?;
        let mapped_words = expected_stream_words(
            self.blueprint.root_count as usize,
            self.blueprint.requirements.memory_objects as usize,
            usize::try_from(self.blueprint.requirements.resident_pages())
                .map_err(|_| BootMaterializerError::CapacityExceeded)?,
            self.blueprint
                .bulk_buffer_window_count_total()
                .ok_or(BootMaterializerError::CapacityExceeded)?,
        )
        .ok_or(BootMaterializerError::CapacityExceeded)?;
        let exact_bytes = u64::try_from(exact_words)
            .ok()
            .and_then(|words| words.checked_mul(core::mem::size_of::<u64>() as u64))
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let mapped_bytes = u64::try_from(mapped_words)
            .ok()
            .and_then(|words| words.checked_mul(core::mem::size_of::<u64>() as u64))
            .ok_or(BootMaterializerError::CapacityExceeded)?
            .checked_add(vm::PAGE_SIZE - 1)
            .map(|bytes| bytes & !(vm::PAGE_SIZE - 1))
            .filter(|bytes| *bytes != 0)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let exact_bytes_usize =
            usize::try_from(exact_bytes).map_err(|_| BootMaterializerError::CapacityExceeded)?;
        if exact_bytes_usize > MM_BOOT_IMPORT_MAX_BYTES
            || mapped_bytes / vm::PAGE_SIZE > IMPORT_PAGES as u64
        {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        Ok((exact_bytes, mapped_bytes))
    }

    fn page_identity(
        &self,
        location: BootPageLocation,
    ) -> Result<BootResidentPageIdentity, BootMaterializerError> {
        BootResidentPageIdentity::new(
            self.generation,
            self.source_lease_epoch,
            location.root_index,
            location.mapping_index,
            location.page_index,
        )
        .ok_or(BootMaterializerError::InvalidLayout)
    }

    fn object_for_location(
        &self,
        location: BootPageLocation,
    ) -> Result<BootMemoryObjectRecord, BootMaterializerError> {
        self.record(location.root_index, location.mapping_index)
            .ok_or(BootMaterializerError::WrongPhase)
    }

    fn object_slot_for_location(
        &self,
        location: BootPageLocation,
    ) -> Result<usize, BootMaterializerError> {
        let slot = location.object_slot as usize;
        match self.objects.get(slot).copied().flatten() {
            Some(record)
                if slot < self.object_count
                    && record.root_index == location.root_index
                    && record.mapping_index == location.mapping_index =>
            {
                Ok(slot)
            }
            _ => Err(BootMaterializerError::WrongPhase),
        }
    }

    fn preflight_root_commit(
        &self,
        prepared: &PreparedBootRootObjects,
    ) -> Result<(), BootMaterializerError> {
        if self.phase != BootMaterializerPhase::ObjectRegistryOpen {
            return Err(BootMaterializerError::WrongPhase);
        }
        let root = self
            .blueprint
            .root(prepared.root_index as usize)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if prepared.generation != self.generation
            || prepared.bundle_digest != self.blueprint.bundle_digest
            || prepared.root_index != self.next_root_index
            || prepared.role != root.role
            || prepared.mapping_count != root.mapping_count
            || prepared.mapping_count == 0
            || self.root_receipts[prepared.root_index as usize].is_some()
            || self.root_scopes[prepared.root_index as usize].is_some()
            || prepared.digest
                != prepared_object_set_digest(
                    prepared.generation,
                    prepared.bundle_digest,
                    prepared.root_index,
                    prepared.role,
                    prepared.layout_generation,
                    prepared.context,
                    &prepared.objects,
                )
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        for index in 0..prepared.mapping_count as usize {
            if prepared.objects[index].is_none() {
                return Err(BootMaterializerError::WrongRoot);
            }
        }
        if prepared.objects[prepared.mapping_count as usize..]
            .iter()
            .any(Option::is_some)
        {
            return Err(BootMaterializerError::WrongRoot);
        }
        let final_objects = self
            .object_count
            .checked_add(prepared.mapping_count as usize)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        if final_objects > OBJECTS
            || final_objects > self.blueprint.requirements.memory_objects as usize
            || u32::try_from(final_objects).is_err()
        {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        self.next_mapping_id
            .checked_add(prepared.mapping_count as u64)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        self.next_security_scope_id
            .checked_add(1)
            .ok_or(BootMaterializerError::NamespaceExhausted)?;
        Ok(())
    }
}

pub(crate) fn validate_blueprint_capacity<const OBJECTS: usize, const PAGES: usize>(
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
) -> Result<(), BootMaterializerError> {
    if generation.raw() == 0 || digest_is_zero(&blueprint.bundle_digest) {
        return Err(BootMaterializerError::InvalidGeneration);
    }
    validate_blueprint_shape::<OBJECTS, PAGES>(blueprint)
}

/// Static admission used before `BootGenerationLedger::begin`.  It deliberately has no
/// generation argument: the check is source/blueprint-only and must not be rediscovered after a
/// live generation transaction has been minted.
pub(crate) fn validate_blueprint_admission<const OBJECTS: usize, const PAGES: usize>(
    blueprint: BootGenerationBlueprint,
) -> Result<(), BootMaterializerError> {
    validate_blueprint_shape::<OBJECTS, PAGES>(blueprint)
}

fn validate_blueprint_shape<const OBJECTS: usize, const PAGES: usize>(
    blueprint: BootGenerationBlueprint,
) -> Result<(), BootMaterializerError> {
    let resident_pages = usize::try_from(blueprint.requirements.resident_pages())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    if blueprint.root_count == 0
        || blueprint.root_count as usize > MAX_BOOT_ROOTS
        || blueprint.requirements.memory_objects != blueprint.requirements.mapping_records
        || blueprint.requirements.memory_objects as usize > OBJECTS
        || resident_pages > PAGES
        || blueprint.pm_root_index >= blueprint.root_count
        || blueprint.mm_root_index >= blueprint.root_count
        || blueprint.pm_root_index == blueprint.mm_root_index
    {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let mut objects = 0u32;
    for root_index in 0..blueprint.root_count as usize {
        let root = blueprint
            .root(root_index)
            .ok_or(BootMaterializerError::WrongRoot)?;
        if root.root_index != root_index as u32 || root.mapping_count == 0 {
            return Err(BootMaterializerError::WrongRoot);
        }
        objects = objects
            .checked_add(root.mapping_count)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
    }
    if objects != blueprint.requirements.memory_objects {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    Ok(())
}

const fn initial_handle_journal_index(root_index: usize, handle_index: usize) -> usize {
    root_index * MAX_INITIAL_HANDLE_ENTRIES + handle_index
}

fn validate_context(
    generation: BootGenerationId,
    root: BootRootMaterializationSource<'_>,
    context: BoundExecutionContext,
) -> Result<(), BootMaterializerError> {
    if context.process.kind != HandleType::Process
        || context.process.generation == 0
        || context.workspace.workspace.raw() != root.execution_context.system_workspace_id
        || context.workspace.generation != root.execution_context.workspace_generation
        || context.subject
            != (ExecutionSubject::BootRoot {
                generation,
                role: root.blueprint.role,
            })
    {
        return Err(BootMaterializerError::InvalidContext);
    }
    Ok(())
}

const fn object_policy(kind: RootImageMappingKind) -> (MappingObjectKind, PageShareMode) {
    match kind {
        RootImageMappingKind::SealedImage => (
            MappingObjectKind::SealedPackage,
            PageShareMode::ReadBorrowed,
        ),
        RootImageMappingKind::PrivateImage | RootImageMappingKind::ZeroedPrivate => {
            (MappingObjectKind::Anonymous, PageShareMode::Private)
        }
        RootImageMappingKind::Stack => (MappingObjectKind::Stack, PageShareMode::Private),
    }
}

fn mapping_record_from_object(object: BootMemoryObjectRecord) -> MappingRecord {
    MappingRecord {
        id: object.mapping,
        generation: object.mapping_generation,
        binding: MappingObjectBinding {
            object: object.object,
            object_page_base: 0,
            kind: object.kind,
            share: object.share,
            security_scope: object.security_scope,
            workspace: object.workspace,
            security_class: object.security_class,
        },
        charge_owner: object.charge_owner,
        read: object.read,
        write: object.write,
        execute: object.execute,
        content_sealed: object.kind == MappingObjectKind::SealedPackage,
        base: object.base,
        size: object.size,
        population: MappingPopulation::FullyMapped,
        alignment: object.alignment,
        guard_low_size: object.guard_low_size,
        guard_high_size: object.guard_high_size,
    }
}

fn page_claims_and_policy(
    object: BootMemoryObjectRecord,
    page_index: u32,
) -> Result<(BootResidentClaims, BootResidentContentPolicy), BootMaterializerError> {
    if u64::from(page_index) >= object.page_count {
        return Err(BootMaterializerError::InvalidLayout);
    }
    let claims = BootResidentClaims {
        object: object.object,
        object_page_index: u64::from(page_index),
        kind: object.kind,
        share: object.share,
        security_class: object.security_class,
        security_scope: object.security_scope,
        workspace: object.workspace,
    };
    let policy = match object.source {
        BootMemoryObjectSource::ZeroFill => BootResidentContentPolicy::ZeroPrivate,
        BootMemoryObjectSource::RootImageSlice {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            let page_delta = u64::from(page_index)
                .checked_mul(ROOT_PAGE_BYTES)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            let page_source_offset = source_offset
                .checked_add(page_delta)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            let remaining = source_bytes
                .checked_sub(page_delta)
                .ok_or(BootMaterializerError::InvalidLayout)?;
            let page_source_bytes = u32::try_from(remaining.min(ROOT_PAGE_BYTES))
                .map_err(|_| BootMaterializerError::InvalidLayout)?;
            if page_source_bytes == 0 {
                return Err(BootMaterializerError::InvalidLayout);
            }
            if object.kind == MappingObjectKind::SealedPackage {
                BootResidentContentPolicy::CopySealed {
                    root_image_digest,
                    source_offset: page_source_offset,
                    source_bytes: page_source_bytes,
                }
            } else {
                BootResidentContentPolicy::CopyPrivate {
                    root_image_digest,
                    source_offset: page_source_offset,
                    source_bytes: page_source_bytes,
                }
            }
        }
    };
    Ok((claims, policy))
}

fn content_source_bytes<'a>(
    root_image_bytes: &'a [u8],
    policy: BootResidentContentPolicy,
) -> Result<&'a [u8], BootMaterializerError> {
    let (offset, length) = match policy {
        BootResidentContentPolicy::ZeroPrivate => return Ok(&[]),
        BootResidentContentPolicy::CopyPrivate {
            source_offset,
            source_bytes,
            ..
        }
        | BootResidentContentPolicy::CopySealed {
            source_offset,
            source_bytes,
            ..
        } => (source_offset, u64::from(source_bytes)),
    };
    let end = offset
        .checked_add(length)
        .ok_or(BootMaterializerError::InvalidLayout)?;
    let start = usize::try_from(offset).map_err(|_| BootMaterializerError::InvalidLayout)?;
    let end = usize::try_from(end).map_err(|_| BootMaterializerError::InvalidLayout)?;
    root_image_bytes
        .get(start..end)
        .ok_or(BootMaterializerError::InvalidLayout)
}

fn encode_stream_record_words(
    tag: u64,
    ordinal: usize,
    payload_words: usize,
    field: usize,
    output: &mut [u64],
    encode: impl FnOnce(&mut [u64]) -> Result<(), BootMaterializerError>,
) -> Result<usize, BootMaterializerError> {
    if payload_words > BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let mut record = [0; BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
    record[0] = tag;
    record[1] = u64::try_from(ordinal).map_err(|_| BootMaterializerError::CapacityExceeded)?;
    record[2] = payload_words as u64;
    let length = BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + payload_words;
    encode(&mut record[BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..length])?;
    let remaining = record[..length].get(field..).ok_or(BootMaterializerError::CapacityExceeded)?;
    let count = output.len().min(remaining.len());
    output[..count].copy_from_slice(&remaining[..count]);
    Ok(count)
}

#[cfg(test)]
fn encode_stream_record_word(
    tag: u64,
    ordinal: usize,
    payload_words: usize,
    field: usize,
    encode: impl FnOnce(&mut [u64]) -> Result<(), BootMaterializerError>,
) -> Result<u64, BootMaterializerError> {
    match field {
        0 => return Ok(tag),
        1 => return u64::try_from(ordinal).map_err(|_| BootMaterializerError::CapacityExceeded),
        2 => {
            return u64::try_from(payload_words)
                .map_err(|_| BootMaterializerError::CapacityExceeded);
        }
        _ => {}
    }
    if payload_words > BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let mut payload = [0u64; BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
    encode(&mut payload[..payload_words])?;
    payload
        .get(field - BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS)
        .copied()
        .ok_or(BootMaterializerError::CapacityExceeded)
}

fn encode_boot_memory_import_header(
    substrate: &BootMemorySubstrateStream<'_>,
    logical_words: usize,
    output: &mut [u64; BOOT_MEMORY_IMPORT_HEADER_WORDS],
) -> Result<(), BootMaterializerError> {
    let root_count = u32::try_from(substrate.root_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    let object_count = u32::try_from(substrate.object_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    let page_count = u32::try_from(substrate.resident_page_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    let bulk_window_count = u32::try_from(substrate.bulk_buffer_window_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    output[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
    output[1] = u64::from(BOOT_MEMORY_IMPORT_STREAM_REVISION);
    output[2] =
        u64::try_from(logical_words).map_err(|_| BootMaterializerError::CapacityExceeded)?;
    output[3] = pack_u32(root_count, object_count);
    output[4] = pack_u32(page_count, bulk_window_count);
    output[5] = substrate.generation.raw();
    output[6] = substrate.source_lease_epoch;
    put_digest_words(output, 7, substrate.bundle_digest)?;
    output[11] = pack_u32(
        substrate.registry.next_object_slot(),
        substrate.registry.object_slot_generation_high_water(),
    );
    output[12] = substrate.registry.next_mapping_id();
    output[13] = substrate.registry.next_security_scope_id();
    put_digest_words(output, 14, substrate.registry.registry_digest())?;
    put_digest_words(output, 18, substrate.transfer_digest)?;
    #[cfg(feature = "c4-memory-import")]
    substrate
        .memory_policy
        .encode(&mut output[24..])
        .map_err(|_| BootMaterializerError::WrongTransaction)?;
    Ok(())
}

fn encode_boot_memory_import_root(
    root: Option<BootMemoryImportRoot>,
    output: &mut [u64],
) -> Result<(), BootMaterializerError> {
    if output.len() != BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let root = root.ok_or(BootMaterializerError::WrongPhase)?;
    output[0] = pack_u32(root.root_index, 0);
    output[1] = root.role.raw();
    output[2] = pack_identity(root.address_space.slot, root.address_space.generation);
    output[3] = u64::from(root.layout_generation);
    output[4] = root.layout_window_start;
    output[5] = root.layout_window_end;
    put_digest_words(output, 6, root.placement_digest)?;
    output[10] = root.security_scope.raw();
    output[11] = pack_u32(root.first_object_slot, root.object_count);
    put_digest_words(output, 12, root.object_set_digest)?;
    #[cfg(feature = "c4-memory-import")]
    output[16..19].copy_from_slice(&[
        root.memory_limits.virtual_pages,
        root.memory_limits.preserve_pages,
        root.memory_limits.resident_pages,
    ]);
    Ok(())
}

fn encode_boot_memory_import_object(
    object: Option<BootMemoryImportObject>,
    output: &mut [u64],
) -> Result<(), BootMaterializerError> {
    if output.len() != BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let BootMemoryImportObject {
        record,
        mapping,
        address_space,
    } = object.ok_or(BootMaterializerError::WrongPhase)?;
    output[0] = record.generation.raw();
    output[1] = pack_u32(record.root_index, record.mapping_index);
    output[2] = pack_identity(record.object.slot, record.object.generation);
    output[3] = record.mapping.raw();
    output[4] = u64::from(record.mapping_generation);
    output[5] = record.security_scope.raw();
    output[6] = record.workspace.raw();
    encode_charge_owner(output, 7, record.charge_owner)?;
    output[12] = mapping_object_flags(
        record.kind,
        record.share,
        record.read,
        record.write,
        record.execute,
    );
    output[13] = record.page_count;
    output[14] = record.base;
    output[15] = record.size;
    output[16] = record.alignment;
    output[17] = record.guard_low_size;
    output[18] = record.guard_high_size;
    match record.source {
        BootMemoryObjectSource::ZeroFill => output[19] = 0,
        BootMemoryObjectSource::RootImageSlice {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            output[19] = 1;
            put_digest_words(output, 20, root_image_digest)?;
            output[24] = source_offset;
            output[25] = source_bytes;
        }
    }

    output[26] = mapping.id.raw();
    output[27] = u64::from(mapping.generation);
    output[28] = pack_identity(
        mapping.binding.object.slot,
        mapping.binding.object.generation,
    );
    output[29] = mapping.binding.object_page_base;
    output[30] =
        u64::from(mapping.binding.kind as u8) | (u64::from(mapping.binding.share as u8) << 8);
    output[31] = mapping.binding.security_scope.raw();
    output[32] = mapping.binding.workspace.raw();
    encode_charge_owner(output, 33, mapping.charge_owner)?;
    let population = match mapping.population {
        MappingPopulation::FullyMapped => 0,
        MappingPopulation::DownwardStack { committed_size } => {
            output[41] = committed_size;
            1
        }
        MappingPopulation::CustodyLatent => return Err(BootMaterializerError::InvalidLayout),
        #[cfg(feature = "c4-memory-import")]
        MappingPopulation::AnonymousReserved => return Err(BootMaterializerError::InvalidLayout),
    };
    output[38] = u64::from(mapping.read)
        | (u64::from(mapping.write) << 1)
        | (u64::from(mapping.execute) << 2)
        | (u64::from(mapping.content_sealed) << 3)
        | (population << 8);
    output[39] = mapping.base;
    output[40] = mapping.size;
    output[42] = mapping.alignment;
    output[43] = mapping.guard_low_size;
    output[44] = mapping.guard_high_size;
    output[45] = pack_identity(address_space.slot, address_space.generation);
    output[46] = u64::from(record.security_class.raw());
    Ok(())
}

fn encode_boot_memory_import_page(
    page: Option<BootMemoryImportPage>,
    output: &mut [u64],
) -> Result<(), BootMaterializerError> {
    if output.len() != BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let page = page.ok_or(BootMaterializerError::WrongPhase)?;
    let identity = page.fact.identity();
    let resident = page.fact.page().resident_id();
    output[0] = pack_u32(page.root_index, page.mapping_index);
    output[1] = u64::from(page.page_index);
    output[2] = page.gva;
    output[3] = identity.generation().raw();
    output[4] = identity.source_lease_epoch();
    output[5] = pack_u32(identity.root_index(), identity.mapping_index());
    output[6] = u64::from(identity.page_index());
    output[7] = pack_identity(
        resident.slot_for_authority(),
        resident.generation_for_authority(),
    );
    output[8] = page.fact.backing_operation();
    output[9] = page.fact.content_operation();
    put_digest_words(output, 10, page.fact.content_digest())?;
    output[14] = page
        .fact
        .source()
        .boot_import_tag()
        .ok_or(BootMaterializerError::WrongPhase)?;
    output[15] = page.fact.seal_epoch();
    match page.content_policy {
        BootResidentContentPolicy::ZeroPrivate => output[16] = 0,
        BootResidentContentPolicy::CopyPrivate {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            output[16] = 1;
            put_digest_words(output, 17, root_image_digest)?;
            output[21] = source_offset;
            output[22] = u64::from(source_bytes);
        }
        BootResidentContentPolicy::CopySealed {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            output[16] = 2;
            put_digest_words(output, 17, root_image_digest)?;
            output[21] = source_offset;
            output[22] = u64::from(source_bytes);
        }
    }
    Ok(())
}

fn encode_boot_memory_import_bulk_window(
    record: Option<BootMemoryImportBulkWindowRecord>,
    output: &mut [u64],
) -> Result<(), BootMaterializerError> {
    if output.len() != BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let record = record.ok_or(BootMaterializerError::WrongPhase)?;
    output[0] = pack_u32(record.owner_root_index, record.provider_root_index);
    output[1] = record.profile_key;
    output[2] = pack_u32(record.owner_mapping_index, record.endpoint_client_slot);
    output[3] = u64::from(record.page_count) | (u64::from(record.mode) << 32);
    output[4] = record.buffer_operation_budget;
    output[5] = record.buffer_deadline_window_ticks;
    output[6] = record.owner_mapping_id;
    output[7] = pack_identity(record.owner_object.slot, record.owner_object.generation);
    output[8] = pack_identity(
        record.provider_address_space.slot,
        record.provider_address_space.generation,
    );
    output[9] = u64::from(record.provider_layout_generation);
    output[10] = record.provider_layout_window_start;
    output[11] = record.provider_layout_window_end;
    put_digest_words(output, 12, record.policy_set_digest)?;
    Ok(())
}

fn encode_charge_owner(
    output: &mut [u64],
    start: usize,
    owner: ChargeOwner,
) -> Result<(), BootMaterializerError> {
    let (generation, role) = boot_subject(owner.subject)?;
    output[start] = 2;
    output[start + 1] = generation;
    output[start + 2] = role;
    output[start + 3] = owner.workspace.raw();
    output[start + 4] = owner.package_instance.raw();
    Ok(())
}

fn boot_subject(subject: ExecutionSubject) -> Result<(u64, u64), BootMaterializerError> {
    match subject {
        ExecutionSubject::BootRoot { generation, role } => Ok((generation.raw(), role.raw())),
        ExecutionSubject::User(_) | ExecutionSubject::System { .. } => {
            Err(BootMaterializerError::InvalidContext)
        }
    }
}

fn mapping_object_flags(
    kind: MappingObjectKind,
    share: PageShareMode,
    read: bool,
    write: bool,
    execute: bool,
) -> u64 {
    u64::from(kind as u8)
        | (u64::from(share as u8) << 8)
        | (u64::from(read) << 16)
        | (u64::from(write) << 17)
        | (u64::from(execute) << 18)
}

fn put_digest_words(
    output: &mut [u64],
    start: usize,
    digest: [u8; 32],
) -> Result<(), BootMaterializerError> {
    let words = output
        .get_mut(start..start + 4)
        .ok_or(BootMaterializerError::CapacityExceeded)?;
    for (word, chunk) in words.iter_mut().zip(digest.chunks_exact(8)) {
        *word = u64::from_le_bytes(
            chunk
                .try_into()
                .map_err(|_| BootMaterializerError::CapacityExceeded)?,
        );
    }
    Ok(())
}

const fn pack_identity(slot: u32, generation: u32) -> u64 {
    pack_u32(slot, generation)
}

const fn pack_u32(low: u32, high: u32) -> u64 {
    low as u64 | ((high as u64) << 32)
}

fn prepared_object_set_digest(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    root_index: u32,
    role: RootRoleId,
    layout_generation: u32,
    context: BoundExecutionContext,
    objects: &[Option<PreparedBootMemoryObject>; MAX_ROOT_IMAGE_MAPPINGS],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OBJECT_SET_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&role.raw().to_le_bytes());
    hasher.update(&layout_generation.to_le_bytes());
    hash_context(&mut hasher, context);
    for object in objects.iter().flatten() {
        hasher.update(&object.mapping_index.to_le_bytes());
        hasher.update(&[object.kind as u8, object.share as u8]);
        hasher.update(&[object.security_class.raw()]);
        hasher.update(&object.page_count.to_le_bytes());
        hasher.update(&object.base.to_le_bytes());
        hasher.update(&object.size.to_le_bytes());
        hasher.update(&[object.read as u8, object.write as u8, object.execute as u8]);
        hasher.update(&object.alignment.to_le_bytes());
        hasher.update(&object.guard_low_size.to_le_bytes());
        hasher.update(&object.guard_high_size.to_le_bytes());
        hash_source(&mut hasher, object.source);
    }
    *hasher.finalize().as_bytes()
}

fn object_registry_digest<const OBJECTS: usize>(
    generation: BootGenerationId,
    blueprint: &BootGenerationBlueprint,
    objects: &[Option<BootMemoryObjectRecord>; OBJECTS],
    root_receipts: &[Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    next_mapping_id: u64,
    next_security_scope_id: u64,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OBJECT_REGISTRY_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&blueprint.bundle_digest);
    hasher.update(&(object_count as u32).to_le_bytes());
    hasher.update(&blueprint.root_count.to_le_bytes());
    hasher.update(&next_mapping_id.to_le_bytes());
    hasher.update(&next_security_scope_id.to_le_bytes());
    for record in objects.iter().take(object_count).flatten() {
        hash_record(&mut hasher, *record);
    }
    for receipt in root_receipts
        .iter()
        .take(blueprint.root_count as usize)
        .flatten()
    {
        hasher.update(&receipt.root_index.to_le_bytes());
        hasher.update(&receipt.role.raw().to_le_bytes());
        hasher.update(&receipt.security_scope.raw().to_le_bytes());
        hasher.update(&receipt.first_object_slot.to_le_bytes());
        hasher.update(&receipt.object_count.to_le_bytes());
        hasher.update(&receipt.object_set_digest);
    }
    #[cfg(feature = "c4-memory-import")]
    {
        // This blueprint was admitted before any object creation. Hash the exact wire policy
        // and child limits into the same registry receipt consumed by the Ready transaction.
        let mut policy_words = [0u64; 14];
        blueprint
            .memory_policy
            .encode(&mut policy_words)
            .expect("semantic admission validated the selected memory policy");
        for word in policy_words {
            hasher.update(&word.to_le_bytes());
        }
        for index in 0..blueprint.root_count as usize {
            let root = blueprint
                .root(index)
                .expect("admitted complete root prefix");
            hasher.update(&root.memory_limits.virtual_pages.to_le_bytes());
            hasher.update(&root.memory_limits.preserve_pages.to_le_bytes());
            hasher.update(&root.memory_limits.resident_pages.to_le_bytes());
        }
    }
    *hasher.finalize().as_bytes()
}

fn hash_materializer_provenance<
    const OBJECTS: usize,
    const PAGES: usize,
    const IMPORT_PAGES: usize,
>(
    hasher: &mut blake3::Hasher,
    materializer: &BootRootMaterializer<OBJECTS, PAGES, IMPORT_PAGES>,
) {
    hasher.update(&materializer.generation.raw().to_le_bytes());
    hasher.update(&materializer.blueprint.bundle_digest);
    hasher.update(&materializer.source_boot_attempt.to_le_bytes());
    hasher.update(&materializer.source_timebase_frequency.to_le_bytes());
    hasher.update(&materializer.source_physical_slot_generation.to_le_bytes());
    hasher.update(&materializer.source_lease_epoch.to_le_bytes());
}

fn hash_requirements(
    hasher: &mut blake3::Hasher,
    requirements: crate::boot_generation::BootGenerationRequirements,
) {
    hasher.update(&requirements.root_processes.to_le_bytes());
    hasher.update(&requirements.root_threads.to_le_bytes());
    hasher.update(&requirements.root_address_spaces.to_le_bytes());
    hasher.update(&requirements.root_start_permits.to_le_bytes());
    hasher.update(&requirements.root_launch_authorities.to_le_bytes());
    hasher.update(&requirements.system_issuer_authorities.to_le_bytes());
    hasher.update(&requirements.ordinary_child_authorities.to_le_bytes());
    hasher.update(&requirements.mapping_records.to_le_bytes());
    hasher.update(&requirements.memory_objects.to_le_bytes());
    hasher.update(&requirements.initial_handle_slots.to_le_bytes());
    hasher.update(&requirements.endpoint_objects.to_le_bytes());
    hasher.update(&requirements.device_objects.to_le_bytes());
    hasher.update(&requirements.immutable_image_pages.to_le_bytes());
    hasher.update(&requirements.private_image_pages.to_le_bytes());
    hasher.update(&requirements.zeroed_private_pages.to_le_bytes());
}

fn hash_boot_root_draft(hasher: &mut blake3::Hasher, draft: &BootRootLaunchDraft) {
    hash_object_ref(hasher, draft.process());
    hash_object_ref(hasher, draft.thread());
    hash_object_ref(hasher, draft.authority());
    if let Some(issuer) = draft.system_issuer() {
        hash_object_ref(hasher, issuer);
    }
    hash_object_ref(hasher, draft.permit());
    hasher.update(&draft.address_space().slot.to_le_bytes());
    hasher.update(&draft.address_space().generation.to_le_bytes());
    hasher.update(&draft.lifecycle_epoch().raw().to_le_bytes());
    hash_context(hasher, draft.context());
}

fn hash_root_object_receipt(hasher: &mut blake3::Hasher, receipt: BootRootObjectReceipt) {
    hasher.update(&receipt.generation.raw().to_le_bytes());
    hasher.update(&receipt.root_index.to_le_bytes());
    hasher.update(&receipt.role.raw().to_le_bytes());
    hasher.update(&receipt.security_scope.raw().to_le_bytes());
    hasher.update(&receipt.first_object_slot.to_le_bytes());
    hasher.update(&receipt.object_count.to_le_bytes());
    hasher.update(&receipt.object_set_digest);
}

fn hash_mapping_record(hasher: &mut blake3::Hasher, record: MappingRecord) {
    hasher.update(&record.id.raw().to_le_bytes());
    hasher.update(&record.generation.to_le_bytes());
    hasher.update(&record.binding.object.slot.to_le_bytes());
    hasher.update(&record.binding.object.generation.to_le_bytes());
    hasher.update(&record.binding.object_page_base.to_le_bytes());
    hasher.update(&[record.binding.kind as u8, record.binding.share as u8]);
    hasher.update(&record.binding.security_scope.raw().to_le_bytes());
    hasher.update(&[record.binding.security_class.raw()]);
    hasher.update(&record.binding.workspace.raw().to_le_bytes());
    hash_charge_owner(hasher, record.charge_owner);
    hasher.update(&[
        record.read as u8,
        record.write as u8,
        record.execute as u8,
        record.content_sealed as u8,
    ]);
    hasher.update(&record.base.to_le_bytes());
    hasher.update(&record.size.to_le_bytes());
    match record.population {
        MappingPopulation::FullyMapped => {
            hasher.update(&[0]);
        }
        MappingPopulation::DownwardStack { committed_size } => {
            hasher.update(&[1]);
            hasher.update(&committed_size.to_le_bytes());
        }
        MappingPopulation::CustodyLatent => {
            hasher.update(&[2]);
        }
        #[cfg(feature = "c4-memory-import")]
        MappingPopulation::AnonymousReserved => {
            hasher.update(&[3]);
        }
    }
    hasher.update(&record.alignment.to_le_bytes());
    hasher.update(&record.guard_low_size.to_le_bytes());
    hasher.update(&record.guard_high_size.to_le_bytes());
}

fn hash_page_capacity(
    hasher: &mut blake3::Hasher,
    location: BootPageLocation,
    fact: BootResidentPageFact,
) {
    hasher.update(&location.object_slot.to_le_bytes());
    hasher.update(&location.root_index.to_le_bytes());
    hasher.update(&location.mapping_index.to_le_bytes());
    hasher.update(&location.page_index.to_le_bytes());
    hasher.update(&location.gva.to_le_bytes());
    let page = fact.page();
    hasher.update(&page.resident_id().slot_for_authority().to_le_bytes());
    hasher.update(&page.resident_id().generation_for_authority().to_le_bytes());
    hasher.update(&page.gpa_for_authority().to_le_bytes());
}

fn hash_live_page(
    hasher: &mut blake3::Hasher,
    location: BootPageLocation,
    fact: BootResidentPageFact,
    policy: BootResidentContentPolicy,
) {
    hash_page_capacity(hasher, location, fact);
    hasher.update(&fact.backing_operation().to_le_bytes());
    hasher.update(&fact.content_operation().to_le_bytes());
    hasher.update(&fact.content_digest());
    hasher.update(&[fact.source() as u8]);
    hasher.update(&fact.seal_epoch().to_le_bytes());
    match policy {
        BootResidentContentPolicy::ZeroPrivate => {
            hasher.update(&[0]);
        }
        BootResidentContentPolicy::CopyPrivate {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            hasher.update(&[1]);
            hasher.update(&root_image_digest);
            hasher.update(&source_offset.to_le_bytes());
            hasher.update(&source_bytes.to_le_bytes());
        }
        BootResidentContentPolicy::CopySealed {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            hasher.update(&[2]);
            hasher.update(&root_image_digest);
            hasher.update(&source_offset.to_le_bytes());
            hasher.update(&source_bytes.to_le_bytes());
        }
    }
}

fn rollback_digest_seed(
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    m1_local_source: Option<shared::boot_bundle::M1LocalSourceIdentity>,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hasher.update(
        &m1_local_source
            .map(|identity| identity.canonical_bytes())
            .unwrap_or([0; 120]),
    );
    *hasher.finalize().as_bytes()
}

fn fold_rollback_page(state: &mut [u8; 32], location: BootPageLocation) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[1]);
    hasher.update(&location.root_index.to_le_bytes());
    hasher.update(&location.mapping_index.to_le_bytes());
    hasher.update(&location.page_index.to_le_bytes());
    hasher.update(&location.gva.to_le_bytes());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_mapping(state: &mut [u8; 32], canonical_slot: u32) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[2]);
    hasher.update(&canonical_slot.to_le_bytes());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_object(state: &mut [u8; 32], record: BootMemoryObjectRecord) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[3]);
    hash_record(&mut hasher, record);
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_root_launch(
    state: &mut [u8; 32],
    root_index: u32,
    prepared: &PreparedBootLaunchCapacity,
) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[4]);
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&prepared.boot_generation().raw().to_le_bytes());
    hasher.update(&prepared.role().raw().to_le_bytes());
    hash_object_ref(&mut hasher, prepared.process());
    hash_object_ref(&mut hasher, prepared.thread());
    hash_object_ref(&mut hasher, prepared.permit());
    hash_object_ref(&mut hasher, prepared.authority());
    if let Some(issuer) = prepared.system_issuer() {
        hash_object_ref(&mut hasher, issuer);
    }
    hasher.update(&prepared.address_space().slot.to_le_bytes());
    hasher.update(&prepared.address_space().generation.to_le_bytes());
    hasher.update(&prepared.lifecycle_epoch().raw().to_le_bytes());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_root_draft(state: &mut [u8; 32], root_index: u32, draft: &BootRootLaunchDraft) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[4]);
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&draft.boot_generation().raw().to_le_bytes());
    hasher.update(&draft.role().raw().to_le_bytes());
    hash_object_ref(&mut hasher, draft.process());
    hash_object_ref(&mut hasher, draft.thread());
    hash_object_ref(&mut hasher, draft.permit());
    hash_object_ref(&mut hasher, draft.authority());
    if let Some(issuer) = draft.system_issuer() {
        hash_object_ref(&mut hasher, issuer);
    }
    hasher.update(&draft.address_space().slot.to_le_bytes());
    hasher.update(&draft.address_space().generation.to_le_bytes());
    hasher.update(&draft.lifecycle_epoch().raw().to_le_bytes());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_address_space(
    state: &mut [u8; 32],
    root_index: u32,
    address_space: AddressSpaceId,
) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[5]);
    hasher.update(&root_index.to_le_bytes());
    hasher.update(&address_space.slot.to_le_bytes());
    hasher.update(&address_space.generation.to_le_bytes());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_unpublished_detach(
    state: &mut [u8; 32],
    root: crate::boot_generation_ledger::BootRootStartPlan,
    detach: &PreparedBootUnpublishedDetach,
) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[6]);
    hasher.update(&root.root_index().to_le_bytes());
    hash_object_ref(&mut hasher, root.process());
    hash_object_ref(&mut hasher, root.thread());
    hasher.update(&root.role().raw().to_le_bytes());
    hasher.update(&root.address_space().slot.to_le_bytes());
    hasher.update(&root.address_space().generation.to_le_bytes());
    hasher.update(&root.lifecycle_epoch().raw().to_le_bytes());
    hasher.update(&detach.leaf_count().to_le_bytes());
    hasher.update(&detach.unique_page_count().to_le_bytes());
    hasher.update(&detach.page_set_digest());
    hasher.update(&detach.prepare_digest());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_unpublished_draft_detach(
    state: &mut [u8; 32],
    root_index: u32,
    draft: &BootRootLaunchDraft,
    detach: &PreparedBootUnpublishedDetach,
) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[6]);
    hasher.update(&root_index.to_le_bytes());
    hash_object_ref(&mut hasher, draft.process());
    hash_object_ref(&mut hasher, draft.thread());
    hasher.update(&draft.role().raw().to_le_bytes());
    hasher.update(&draft.address_space().slot.to_le_bytes());
    hasher.update(&draft.address_space().generation.to_le_bytes());
    hasher.update(&draft.lifecycle_epoch().raw().to_le_bytes());
    hasher.update(&detach.leaf_count().to_le_bytes());
    hasher.update(&detach.unique_page_count().to_le_bytes());
    hasher.update(&detach.page_set_digest());
    hasher.update(&detach.prepare_digest());
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_existing_detach(
    state: &mut [u8; 32],
    root: crate::boot_generation_ledger::BootRootStartPlan,
    page_count: u32,
    leaf_count: u32,
    vm_leaf_digest: [u8; 32],
    resident_detach_digest: [u8; 32],
) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[8]);
    hasher.update(&root.root_index().to_le_bytes());
    hash_object_ref(&mut hasher, root.process());
    hasher.update(&root.address_space().slot.to_le_bytes());
    hasher.update(&root.address_space().generation.to_le_bytes());
    hasher.update(&root.lifecycle_epoch().raw().to_le_bytes());
    hasher.update(&page_count.to_le_bytes());
    hasher.update(&leaf_count.to_le_bytes());
    hasher.update(&vm_leaf_digest);
    hasher.update(&resident_detach_digest);
    *state = *hasher.finalize().as_bytes();
}

fn fold_rollback_termination(state: &mut [u8; 32], termination: TerminationFact) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(state);
    hasher.update(&[7]);
    hash_object_ref(&mut hasher, termination.process);
    hasher.update(&termination.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(&termination.exit.raw().to_le_bytes());
    if let Some(address_space) = termination.address_space {
        hasher.update(&[1]);
        hasher.update(&address_space.slot.to_le_bytes());
        hasher.update(&address_space.generation.to_le_bytes());
    } else {
        hasher.update(&[0]);
    }
    if let Some(context) = termination.context {
        hasher.update(&[1]);
        hash_context(&mut hasher, context);
    } else {
        hasher.update(&[0]);
    }
    hasher.update(&[termination.cause as u8, termination.actor as u8]);
    *state = *hasher.finalize().as_bytes();
}

fn hash_record(hasher: &mut blake3::Hasher, record: BootMemoryObjectRecord) {
    hasher.update(&record.generation.raw().to_le_bytes());
    hasher.update(&record.root_index.to_le_bytes());
    hasher.update(&record.role.raw().to_le_bytes());
    hasher.update(&record.mapping_index.to_le_bytes());
    hasher.update(&record.object.slot.to_le_bytes());
    hasher.update(&record.object.generation.to_le_bytes());
    hasher.update(&record.mapping.raw().to_le_bytes());
    hasher.update(&record.mapping_generation.to_le_bytes());
    hasher.update(&record.security_scope.raw().to_le_bytes());
    hasher.update(&[record.security_class.raw()]);
    hasher.update(&record.workspace.raw().to_le_bytes());
    hash_charge_owner(hasher, record.charge_owner);
    hasher.update(&[record.kind as u8, record.share as u8]);
    hasher.update(&record.page_count.to_le_bytes());
    hasher.update(&record.base.to_le_bytes());
    hasher.update(&record.size.to_le_bytes());
    hasher.update(&[record.read as u8, record.write as u8, record.execute as u8]);
    hasher.update(&record.alignment.to_le_bytes());
    hasher.update(&record.guard_low_size.to_le_bytes());
    hasher.update(&record.guard_high_size.to_le_bytes());
    hash_source(hasher, record.source);
}

fn hash_context(hasher: &mut blake3::Hasher, context: BoundExecutionContext) {
    hash_subject(hasher, context.subject);
    hasher.update(&context.workspace.workspace.raw().to_le_bytes());
    hasher.update(&context.workspace.generation.to_le_bytes());
    hasher.update(&context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, context.process);
}

fn hash_charge_owner(hasher: &mut blake3::Hasher, owner: ChargeOwner) {
    hash_subject(hasher, owner.subject);
    hasher.update(&owner.workspace.raw().to_le_bytes());
    hasher.update(&owner.package_instance.raw().to_le_bytes());
}

fn hash_source(hasher: &mut blake3::Hasher, source: BootMemoryObjectSource) {
    match source {
        BootMemoryObjectSource::RootImageSlice {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            hasher.update(&[0]);
            hasher.update(&root_image_digest);
            hasher.update(&source_offset.to_le_bytes());
            hasher.update(&source_bytes.to_le_bytes());
        }
        BootMemoryObjectSource::ZeroFill => {
            hasher.update(&[1]);
        }
    }
}

const fn boot_root_mask(root_count: u32) -> u16 {
    if root_count == 0 {
        0
    } else if root_count >= u16::BITS {
        u16::MAX
    } else {
        (1u16 << root_count) - 1
    }
}

#[cfg(test)]
mod resident_budget_tests {
    use super::*;

    #[test]
    fn production_budget_counts_semantic_and_transport_pages_together() {
        #[cfg(not(feature = "c4-memory-import"))]
        {
            assert_eq!(validate_production_resident_budget(16, 128, 959, 0), Ok(65));
            assert_eq!(
                validate_production_resident_budget(16, 128, 960, 0),
                Err(BootMaterializerError::CapacityExceeded)
            );
        }
        #[cfg(feature = "c4-memory-import")]
        {
            assert_eq!(crate::fault::PRODUCTION_RESIDENT_PAGES, 4096);
            assert!(vm::PRODUCTION_VM_LEAF_ATTACHMENTS >= crate::fault::PRODUCTION_RESIDENT_PAGES);
            assert_eq!(
                validate_production_resident_budget(16, 128, 3877, 0),
                Ok(219)
            );
            assert_eq!(
                validate_production_resident_budget(16, 128, 3878, 0),
                Err(BootMaterializerError::CapacityExceeded)
            );
            assert_eq!(
                validate_production_resident_budget(16, 128, 3872, 128),
                Ok(224)
            );
            assert_eq!(
                validate_production_resident_budget(16, 128, 3873, 128),
                Err(BootMaterializerError::CapacityExceeded)
            );

            // The semantic page cap fits by itself, but the import transport must share it.
            assert_eq!(4096, crate::fault::PRODUCTION_RESIDENT_PAGES);
            assert_eq!(
                validate_production_resident_budget(16, 128, 4096, 128),
                Err(BootMaterializerError::CapacityExceeded)
            );
        }
    }

    #[test]
    fn production_budget_uses_actual_schema_size() {
        assert_eq!(validate_production_resident_budget(2, 6, 14, 0), Ok(2));
        assert_eq!(validate_production_resident_budget(1, 1, 1, 0), Ok(1));
    }
}
