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

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_memory_import::{
        expected_stream_words, BootMemoryImportTransferHasher, BOOT_MEMORY_IMPORT_HEADER_WORDS,
        BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
        BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS, BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
        BOOT_MEMORY_IMPORT_STREAM_MAGIC, BOOT_MEMORY_IMPORT_STREAM_REVISION,
    },
    boot_root::{
        BootHandleSourceKind, InitialHandleIntent, RootImageMappingKind,
        MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS, NO_MAPPING_INDEX, ROOT_PAGE_BYTES,
    },
    kernel_abi::{AbsoluteDeadline, HandleType, KernelStatus},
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
        BootGenerationPhase, BootGenerationRollbackReceipt, BootGenerationUnhealthyReason,
        BootGenerationWaitCommit, BootResidentMaterializationReceipt,
        BootRootMaterializationReceipt, PreparedBootPmStart, PreparedBootRootStart,
    },
    boot_layout::{BootMappingPlacement, BootRootLayoutPlan},
    boot_machine_facets::{
        BootMachineFacetAuthority, BootMachineFacetBinding, PreparedBootMachineFacetActivation,
    },
    boot_memory_handoff::{
        BootMemoryHandoffAuthority, BootMemoryHandoffFailureReleaseReceipt, BootObjectRouter,
    },
    boot_start::{terminate_boot_pm_ready_failed_from_materializer, BootPmTerminationError},
    capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef, PreparedBootInitialHandle},
    device::{BootDeviceReservationSpec, DeviceAuthority},
    endpoint::{
        EndpointAuthority, EndpointPublication, PreparedBootEndpointPublication,
        PublicationPermitArena, PublicationPermitId, TrampolineId,
    },
    fault::{
        BootResidentBackingReceipt, BootResidentClaims, BootResidentContentPolicy,
        BootResidentPageFact, BootResidentPageIdentity, MaterializingResidentPage,
        PreparedResidentInstall, PreparedResidentRelease, PreparedResidentSlot,
        ResidentContentReceipt, ResidentPageAuthority, ResidentPageSource, ScrubbedResidentReceipt,
    },
    ipc_core::{IpcAuthority, IpcProviderDeath},
    lifecycle::{
        AddressSpaceId, AddressSpacePhase, AssemblyRevision, BootGenerationId, BootRootLaunchDraft,
        BootRootLaunchSpec, BootStartFailedHandback, BootStartPublicationEffects,
        BoundExecutionContext, ChargeOwner, CompletionRecord, ExecutionSubject, ExitOperationId,
        InitialLayoutSeal, InitialMappingPopulation, InitialPagerMode, LaunchOperationId,
        MappingId, MappingObjectBinding, MappingObjectKind, MappingRecord, MemoryObjectId,
        PackageInstanceId, PageShareMode, PreparedBootLaunchCapacity, PreparedBootLayoutRollback,
        PreparedBootRootLaunchHandback, PreparedBootRootLaunchPlan, PreparedBootRootReady,
        PreparedBootTerminalLayoutRollback, PreparedInitialLayoutSeal, PreparedInitialMapping,
        PreparedInitialMappingRemoval, PreparedMappingSlot, ProcessHandleTableAccess,
        ProcessPublicationAccess, RootRoleId, SecurityScopeId, StartCommitAuthority, StartFact,
        TerminationActor, TerminationCause, TerminationFact, WorkspaceId,
    },
    vm,
    wait::{WaitCore, WakeBatch},
};

const OBJECT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootObjectSet v1\0";
const OBJECT_REGISTRY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRegistry v1\0";
const CAPACITY_RECEIPT_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootCapacityJournal v2\0";
const ROOT_MATERIALIZATION_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootMaterialization v2\0";
const MATERIALIZER_ROLLBACK_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMaterializerRollback v1\0";
const FAILED_GENERATION_CLEANUP_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootFailedGenerationCleanup v1\0";
pub(crate) const MAX_BOOT_MEMORY_OBJECTS: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS;
pub(crate) const MAX_BOOT_RESIDENT_PAGES: usize = vm::PRODUCTION_VM_LEAF_ATTACHMENTS;
pub(crate) const MAX_BOOT_INITIAL_HANDLES: usize = MAX_BOOT_ROOTS * MAX_INITIAL_HANDLE_ENTRIES;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootScrubRequest {
    page: vm::ResidentPageId,
    backing_operation: u64,
}

impl BootScrubRequest {
    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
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

    fn scrub_backing(
        &mut self,
        request: BootScrubRequest,
    ) -> Result<ScrubbedResidentReceipt, KernelStatus>;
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
    released_objects: u32,
    released_mappings: u32,
    released_pages: u64,
    released_root_launches: u32,
    released_address_spaces: u32,
    rollback_digest: [u8; 32],
}

impl BootMaterializerRollbackReceipt {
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
    pub(crate) fn into_generation_rollback(
        self,
        source_lease_epoch: u64,
    ) -> Option<BootGenerationRollbackReceipt> {
        BootGenerationRollbackReceipt::from_materializer_cleanup(
            self.generation,
            self.bundle_digest,
            source_lease_epoch,
            self.released_objects,
            self.released_mappings,
            self.released_pages,
            self.released_root_launches,
            self.released_address_spaces,
            self.rollback_digest,
        )
    }
}

/// Final audit fact for a generation whose resident source was already committed and whose MM
/// then failed before first Ready. It is deliberately disjoint from
/// [`BootMaterializerRollbackReceipt`]: there is no conversion to a source/ledger rollback and no
/// capability to recover the retired materializer journal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootFailedGenerationCleanupReceipt {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    root_mask: u16,
    failed_handoff: ObjectRef,
    failure_digest: [u8; 32],
    released_objects: u32,
    released_mappings: u32,
    released_pages: u64,
    released_root_launches: u32,
    released_address_spaces: u32,
    cleanup_digest: [u8; 32],
}

impl BootFailedGenerationCleanupReceipt {
    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn failed_handoff(self) -> ObjectRef {
        self.failed_handoff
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

    pub(crate) const fn cleanup_digest(self) -> [u8; 32] {
        self.cleanup_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPublishedRollbackOutcome {
    /// Mapping/PTE/resident/backing cleanup is complete, but the failed generation still owns
    /// terminal Process/HandleTable/AddressSpace/LaunchAuthority and handoff cleanup obligations.
    MemoryReclaimed,
    /// Every materializer-owned lifecycle and memory resource is retired; only this variant may
    /// be bridged into a generation rollback receipt.
    Retired(BootMaterializerRollbackReceipt),
}

impl BootPublishedRollbackOutcome {
    #[cfg(test)]
    pub(crate) const fn retired_receipt(self) -> Option<BootMaterializerRollbackReceipt> {
        match self {
            Self::Retired(receipt) => Some(receipt),
            Self::MemoryReclaimed => None,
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
    LayoutsSealed,
    LaunchDraftsPrepared,
    InitialHandleProducersPrepared,
    InitialHandlesStaged,
    PmStarted,
    PmReadyFailurePending,
    PmStartFailed,
    MmStarted,
    MmReadyFailurePending,
    MmReadyFailureIpcReclaimed,
    MmReadyFailureAllIpcReclaimed,
    MmReadyFailureLayoutsRollback,
    MmReadyFailureRollbackPrepared,
    MmReadyFailureRollbackDetached,
    MmReadyFailureMemoryReclaimed,
    MmReadyFailureRootsFinalizing,
    MmReadyFailureRootsFinalized,
    MmStartFailed,
    LaunchDraftsFailed,
    LaunchHandbackD90,
    PublishedRollbackPrepared,
    PublishedRollbackDetached,
    MaterializationFailed,
    Retired,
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
    pub(crate) root_index: u32,
    pub(crate) role: RootRoleId,
    pub(crate) process: ObjectRef,
    pub(crate) thread: ObjectRef,
    pub(crate) address_space: AddressSpaceId,
    pub(crate) lifecycle_epoch: crate::lifecycle::LifecycleEpoch,
    pub(crate) context: BoundExecutionContext,
    pub(crate) placement_digest: [u8; 32],
    pub(crate) initial_layout_seal: InitialLayoutSeal,
    pub(crate) initial_layout_seal_digest: [u8; 32],
    pub(crate) initial_handle_table: HandleTableSnapshotId,
    pub(crate) security_scope: SecurityScopeId,
    pub(crate) first_object_slot: u32,
    pub(crate) object_count: u32,
    pub(crate) object_set_digest: [u8; 32],
    pub(crate) launch_authority: ObjectRef,
    pub(crate) launch_operation: LaunchOperationId,
    pub(crate) start_permit: ObjectRef,
    pub(crate) root_input_digest: [u8; 32],
    pub(crate) resident_pages: u64,
    pub(crate) resident_attachments: u64,
    pub(crate) materialization_digest: [u8; 32],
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

/// kernel 交给 MM adapter 的短期只读 canonical view。该值不实现 Clone/Copy，且
/// gateway 的 prepared receipt 不能借用它，因此 snapshot 在 syscall gate 外不可存活。
pub(crate) struct BootMemoryImportSnapshot<'a> {
    generation: BootGenerationId,
    bundle_digest: [u8; 32],
    source_lease_epoch: u64,
    registry: BootObjectRegistryReceipt,
    mm_start: StartFact,
    handoff_object: ObjectRef,
    transfer_digest: [u8; 32],
    import_operation_digest: [u8; 32],
    ready_contract_digest: [u8; 32],
    roots: &'a [Option<BootMemoryImportRoot>],
    objects: &'a [Option<BootMemoryObjectRecord>],
    mapping_records: &'a [Option<MappingRecord>],
    mapping_address_spaces: &'a [Option<AddressSpaceId>],
    page_locations: &'a [Option<BootPageLocation>],
    live_page_facts: &'a [Option<BootResidentPageFact>],
    content_policies: &'a [Option<BootResidentContentPolicy>],
}

impl BootMemoryImportSnapshot<'_> {
    pub(crate) const fn generation(&self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn bundle_digest(&self) -> [u8; 32] {
        self.bundle_digest
    }

    pub(crate) const fn source_lease_epoch(&self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn registry(&self) -> BootObjectRegistryReceipt {
        self.registry
    }

    pub(crate) const fn mm_start(&self) -> StartFact {
        self.mm_start
    }

    pub(crate) const fn handoff_object(&self) -> ObjectRef {
        self.handoff_object
    }

    pub(crate) const fn transfer_digest(&self) -> [u8; 32] {
        self.transfer_digest
    }

    pub(crate) const fn import_operation_digest(&self) -> [u8; 32] {
        self.import_operation_digest
    }

    pub(crate) const fn ready_contract_digest(&self) -> [u8; 32] {
        self.ready_contract_digest
    }

    pub(crate) const fn root_count(&self) -> usize {
        self.roots.len()
    }

    pub(crate) const fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub(crate) const fn resident_page_count(&self) -> usize {
        self.live_page_facts.len()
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

    fn stream_word_count(&self) -> Result<usize, BootMaterializerError> {
        expected_stream_words(
            self.root_count(),
            self.object_count(),
            self.resident_page_count(),
        )
        .ok_or(BootMaterializerError::CapacityExceeded)
    }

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
        let ordinal = relative / page_record_words;
        let field = relative % page_record_words;
        encode_stream_record_word(
            3,
            ordinal,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            field,
            |payload| encode_boot_memory_import_page(self.page(ordinal), payload),
        )
    }

    fn stream_chunk(&self, chunk_index: u64) -> Result<[u64; 3], BootMaterializerError> {
        let chunk_index =
            usize::try_from(chunk_index).map_err(|_| BootMaterializerError::CapacityExceeded)?;
        let start = chunk_index
            .checked_mul(3)
            .ok_or(BootMaterializerError::CapacityExceeded)?;
        let logical_words = self.stream_word_count()?;
        if start >= logical_words {
            return Err(BootMaterializerError::CapacityExceeded);
        }
        let mut chunk = [0u64; 3];
        for (offset, word) in chunk.iter_mut().enumerate() {
            let index = start + offset;
            if index < logical_words {
                *word = self.stream_word(index)?;
            }
        }
        Ok(chunk)
    }

    fn canonical_transfer_digest(&self) -> Result<[u8; 32], BootMaterializerError> {
        let mut hasher = BootMemoryImportTransferHasher::new();
        for index in 0..self.stream_word_count()? {
            hasher.update_word(index, self.stream_word(index)?);
        }
        let digest = hasher.finalize();
        if digest_is_zero(&digest) {
            return Err(BootMaterializerError::NamespaceExhausted);
        }
        Ok(digest)
    }
}

/// SYSTEM MM private import adapter。`PreparedImport` 必须 move-only；prepare Err 必须已经
/// 撤销任何私有 staging，prepare Ok 后 commit 必须不可失败。
pub(crate) trait BootMemoryImportGateway {
    type PreparedImport;

    fn prepare_import(
        &mut self,
        snapshot: BootMemoryImportSnapshot<'_>,
    ) -> Result<Self::PreparedImport, KernelStatus>;

    fn commit_import(&mut self, prepared: Self::PreparedImport);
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
> {
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
    source_boot_attempt: u64,
    source_physical_slot_generation: u64,
    source_lease_epoch: u64,
    phase: BootMaterializerPhase,
    root_launch_capacity: [MaybeUninit<PreparedBootLaunchCapacity>; MAX_BOOT_ROOTS],
    root_launch_drafts: [MaybeUninit<BootRootLaunchDraft>; MAX_BOOT_ROOTS],
    root_start_failed_handbacks: [MaybeUninit<BootStartFailedHandback>; MAX_BOOT_ROOTS],
    /// Locally minted package identity is meaningful only together with this exact
    /// `(BootRoot subject, SYSTEM workspace)` and never comes from a disk integer.
    root_contexts: [Option<BoundExecutionContext>; MAX_BOOT_ROOTS],
    root_address_spaces: [Option<AddressSpaceId>; MAX_BOOT_ROOTS],
    owned_address_space_count: usize,
    reserved_launch_count: usize,
    drafted_launch_count: usize,
    handback_count: usize,
    terminal_finalized_root_count: usize,
    failed_handoff_release: Option<BootMemoryHandoffFailureReleaseReceipt>,
    failed_generation_cleanup_receipt: Option<BootFailedGenerationCleanupReceipt>,
    mapping_phases: [BootMappingJournalPhase; OBJECTS],
    mapping_tokens: [MaybeUninit<PreparedMappingSlot>; OBJECTS],
    prepared_mapping_tokens: [MaybeUninit<PreparedInitialMapping>; OBJECTS],
    mapping_removal_tokens: [MaybeUninit<PreparedInitialMappingRemoval>; OBJECTS],
    mapping_address_spaces: [Option<AddressSpaceId>; OBJECTS],
    mapping_records: [Option<MappingRecord>; OBJECTS],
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
    root_initial_sp_offsets: [Option<u64>; MAX_BOOT_ROOTS],
    root_entropy_quality: [Option<u32>; MAX_BOOT_ROOTS],
    root_layout_seals: [Option<InitialLayoutSeal>; MAX_BOOT_ROOTS],
    root_seal_digests: [Option<[u8; 32]>; MAX_BOOT_ROOTS],
    root_initial_handle_deadlines: [[Option<Deadline>; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS],
    initial_handles: [Option<PreparedBootInitialHandle>; MAX_BOOT_INITIAL_HANDLES],
    initial_handle_objects: [Option<ObjectRef>; MAX_BOOT_INITIAL_HANDLES],
    root_initial_handle_snapshots: [Option<HandleTableSnapshotId>; MAX_BOOT_ROOTS],
    prepared_initial_handle_count: usize,
    endpoint_journal: [Option<BootEndpointJournal>; MAX_BOOT_INITIAL_HANDLES],
    endpoint_count: usize,
    object_registry_receipt: Option<BootObjectRegistryReceipt>,
    objects: [Option<BootMemoryObjectRecord>; OBJECTS],
    root_scopes: [Option<SecurityScopeId>; MAX_BOOT_ROOTS],
    root_receipts: [Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    next_root_index: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
    next_package_instance_id: u64,
}

impl<const OBJECTS: usize, const PAGES: usize> Drop for BootRootMaterializer<OBJECTS, PAGES> {
    fn drop(&mut self) {
        debug_assert_eq!(
            self.phase,
            BootMaterializerPhase::Retired,
            "dropping a live boot materializer would strand authority reservations"
        );
    }
}

impl<const OBJECTS: usize, const PAGES: usize> BootRootMaterializer<OBJECTS, PAGES> {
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
        validate_blueprint_capacity::<OBJECTS, PAGES>(generation, blueprint)?;
        let rollback_digest_state = rollback_digest_seed(generation, blueprint.bundle_digest);

        let this = out.as_mut_ptr();
        // SAFETY: every field is written exactly once and no reference to `Self` is formed until
        // all writes complete. Validation above is effect-free, so the error path leaves `out`
        // uninitialized rather than partially live.
        unsafe {
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).blueprint).write(blueprint);
            core::ptr::addr_of_mut!((*this).source_boot_attempt).write(source_lease.boot_attempt());
            core::ptr::addr_of_mut!((*this).source_physical_slot_generation)
                .write(source_lease.physical_slot_generation());
            core::ptr::addr_of_mut!((*this).source_lease_epoch).write(source_lease_epoch);
            core::ptr::addr_of_mut!((*this).phase)
                .write(BootMaterializerPhase::LifecycleCapacityOpen);
            core::ptr::addr_of_mut!((*this).root_launch_capacity)
                .write([const { MaybeUninit::uninit() }; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_launch_drafts)
                .write([const { MaybeUninit::uninit() }; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_start_failed_handbacks)
                .write([const { MaybeUninit::uninit() }; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_contexts).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_address_spaces).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).owned_address_space_count).write(0);
            core::ptr::addr_of_mut!((*this).reserved_launch_count).write(0);
            core::ptr::addr_of_mut!((*this).drafted_launch_count).write(0);
            core::ptr::addr_of_mut!((*this).handback_count).write(0);
            core::ptr::addr_of_mut!((*this).terminal_finalized_root_count).write(0);
            core::ptr::addr_of_mut!((*this).failed_handoff_release).write(None);
            core::ptr::addr_of_mut!((*this).failed_generation_cleanup_receipt).write(None);
            core::ptr::addr_of_mut!((*this).mapping_phases)
                .write([BootMappingJournalPhase::Empty; OBJECTS]);
            core::ptr::addr_of_mut!((*this).mapping_tokens)
                .write([const { MaybeUninit::uninit() }; OBJECTS]);
            core::ptr::addr_of_mut!((*this).prepared_mapping_tokens)
                .write([const { MaybeUninit::uninit() }; OBJECTS]);
            core::ptr::addr_of_mut!((*this).mapping_removal_tokens)
                .write([const { MaybeUninit::uninit() }; OBJECTS]);
            core::ptr::addr_of_mut!((*this).mapping_address_spaces).write([None; OBJECTS]);
            core::ptr::addr_of_mut!((*this).mapping_records).write([None; OBJECTS]);
            core::ptr::addr_of_mut!((*this).page_phases)
                .write([BootPageJournalPhase::Empty; PAGES]);
            core::ptr::addr_of_mut!((*this).page_locations).write([None; PAGES]);
            core::ptr::addr_of_mut!((*this).resident_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).acquired_backing_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).leaf_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).materializing_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).prepared_page_maps)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).prepared_page_unmaps)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).resident_install_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).resident_release_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).prepared_scrub_tokens)
                .write([const { MaybeUninit::uninit() }; PAGES]);
            core::ptr::addr_of_mut!((*this).resident_claims).write([None; PAGES]);
            core::ptr::addr_of_mut!((*this).content_policies).write([None; PAGES]);
            core::ptr::addr_of_mut!((*this).live_page_facts).write([None; PAGES]);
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
            core::ptr::addr_of_mut!((*this).root_layout_digests).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_layout_generations).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_initial_sp_offsets).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_entropy_quality).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_layout_seals).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_seal_digests).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_initial_handle_deadlines)
                .write([[None; MAX_INITIAL_HANDLE_ENTRIES]; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).initial_handles)
                .write([const { None }; MAX_BOOT_INITIAL_HANDLES]);
            core::ptr::addr_of_mut!((*this).initial_handle_objects)
                .write([None; MAX_BOOT_INITIAL_HANDLES]);
            core::ptr::addr_of_mut!((*this).root_initial_handle_snapshots)
                .write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).prepared_initial_handle_count).write(0);
            core::ptr::addr_of_mut!((*this).endpoint_journal)
                .write([None; MAX_BOOT_INITIAL_HANDLES]);
            core::ptr::addr_of_mut!((*this).endpoint_count).write(0);
            core::ptr::addr_of_mut!((*this).object_registry_receipt).write(None);
            core::ptr::addr_of_mut!((*this).objects).write([None; OBJECTS]);
            core::ptr::addr_of_mut!((*this).root_scopes).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_receipts).write([None; MAX_BOOT_ROOTS]);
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
            workspace,
            package_instance,
            process: prepared.process(),
        };
        self.next_package_instance_id = next_package_instance_id;
        self.root_contexts[root_index] = Some(context);
        self.root_launch_capacity[root_index].write(prepared);
        self.reserved_launch_count += 1;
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
        self.root_initial_sp_offsets[root_index] = Some(layout.initial_sp_offset());
        self.root_entropy_quality[root_index] = Some(layout.entropy_quality());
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
        if digest_is_zero(&digest) {
            return Err(BootMaterializerError::InvalidLayout);
        }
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
            workspace: prepared.context.workspace,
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
                workspace: prepared.context.workspace,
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
            self.blueprint.bundle_digest,
            &self.objects,
            &self.root_receipts,
            self.object_count,
            self.blueprint.root_count,
            self.next_mapping_id,
            self.next_security_scope_id,
        );
        if digest_is_zero(&registry_digest) {
            return Err(BootMaterializerError::NamespaceExhausted);
        }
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
        if self.phase != BootMaterializerPhase::PagesPublished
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
                layout_generation: self.root_layout_generations[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?,
                entropy_quality: self.root_entropy_quality[root_index]
                    .ok_or(BootMaterializerError::InvalidLayout)?,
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
            || self.handback_count != 0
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
                workspace_generation: source.execution_context.workspace_generation,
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
                | BootMaterializerPhase::MmStarted
                | BootMaterializerPhase::LaunchDraftsFailed
        ) || root_index >= self.drafted_launch_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        // SAFETY: LaunchDraftsPrepared owns the exact canonical initialized draft prefix.
        Ok(unsafe { self.root_launch_drafts[root_index].assume_init_ref() })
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
                driver: draft.process(),
                driver_lifecycle_epoch: draft.lifecycle_epoch(),
                workspace: draft.context().workspace,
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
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
                    let trampoline = TrampolineId::new(profile.trampoline_id)
                        .ok_or(BootMaterializerError::WrongTransaction)?;
                    let draft = self.root_launch_draft(root_index)?;
                    let endpoint = endpoints
                        .create_unpublished(draft.process(), intent.resource_units)
                        .map_err(BootMaterializerError::AuthorityRejected)?;
                    let context = draft.context();
                    let publication = EndpointPublication {
                        package_instance_id: [context.package_instance.raw(), 0],
                        workspace_id: [context.workspace.raw(), 0],
                        interface_id: intent.interface_id,
                        interface_revision: intent.interface_revision,
                        operation_set_id: profile.operation_set_id,
                        invocation_policy_id: profile.invocation_policy_id,
                    };
                    let publication_permit = match publication_permits.seal_boot(
                        draft,
                        endpoint,
                        publication,
                        trampoline,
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
            if self.endpoint_count != self.blueprint.requirements.endpoint_objects as usize {
                return Err(BootMaterializerError::WrongTransaction);
            }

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
                    machine_facets,
                    devices,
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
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
                        machine_facets,
                        devices,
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
                } else if object.kind == HandleType::Device {
                    devices
                        .bind_boot_initial_handle_table(object, snapshot)
                        .expect("staged boot Device must accept its exact root table snapshot");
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    ) -> Result<(), BootMaterializerError> {
        if self.phase == BootMaterializerPhase::InitialHandleProducersPrepared {
            return self.discard_prepared_initial_handle_producers(
                lifecycle,
                endpoints,
                publication_permits,
                handoff,
                machine_facets,
                devices,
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
        self.commit_endpoint_permit_abort(publication_permits, &permit_generations);
        let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
        for root_index in (0..prepared_roots).rev() {
            let plan = unsafe { plans[root_index].assume_init_read() };
            lifecycle.commit_boot_root_handle_abort(plan, &mut router);
        }
        self.clear_initial_handle_journal();
        self.phase = BootMaterializerPhase::LaunchDraftsFailed;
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
        &self,
        transaction: &mut BootGenerationMaterialization<'_, '_>,
    ) -> Result<BootResidentMaterializationReceipt, BootMaterializerError> {
        if self.phase != BootMaterializerPhase::InitialHandlesStaged
            || transaction.generation() != self.generation
            || transaction.blueprint() != self.blueprint
            || self.drafted_launch_count != self.blueprint.root_count as usize
            || self.reserved_launch_count != self.blueprint.root_count as usize
            || self.owned_address_space_count != self.blueprint.root_count as usize
            || self.reserved_mapping_count != self.blueprint.requirements.mapping_records as usize
            || self.object_count != self.blueprint.requirements.memory_objects as usize
            || self.reserved_page_count != self.blueprint.requirements.resident_pages() as usize
            || self.prepared_initial_handle_count
                != self.blueprint.requirements.initial_handle_slots as usize
            || self.endpoint_count != self.blueprint.requirements.endpoint_objects as usize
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
        if registry.generation != self.generation
            || registry.bundle_digest != self.blueprint.bundle_digest
            || registry.object_count as usize != self.object_count
            || registry.root_count != self.blueprint.root_count
            || digest_is_zero(&registry.registry_digest)
        {
            return Err(BootMaterializerError::WrongPhase);
        }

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
            .commit_verified_resident_set(capacity, receipts)
            .map_err(BootMaterializerError::LedgerRejected)
    }

    /// RootsMaterialized 后唯一的 PM-first StartCommit composite。Every fallible lifecycle,
    /// Endpoint, machine-facet and ledger check completes before the first mutation. The commit
    /// then publishes PM-owned child permits, provider endpoints, root-bound machine facets and
    /// the ledger transition before Process Live / initial Thread Ready become schedulable.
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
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
        ledger
            .arm_start_permit_wait_facets(endpoints.wait_core_mut())
            .map_err(BootMaterializerError::LedgerRejected)?;
        let ledger_plan = ledger
            .preflight_pm_start(
                self.generation,
                pm_draft.process(),
                pm_table,
                pinned_permit_mask,
                endpoints.wait_core_mut(),
            )
            .map_err(BootMaterializerError::LedgerRejected)?;

        let preflight = (|| {
            let pm_context = pm_draft.context();
            let lifecycle_plan = {
                let router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
                lifecycle
                    .preflight_boot_start_commit_from_ledger(
                        ledger_plan.root_start(),
                        None,
                        &router,
                        now,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?
            };

            let mut endpoint_plans: [Option<PreparedBootEndpointPublication>;
                MAX_BOOT_INITIAL_HANDLES] = [const { None }; MAX_BOOT_INITIAL_HANDLES];
            let mut endpoint_plan_count = 0usize;
            for record in self.endpoint_journal[..self.endpoint_count]
                .iter()
                .flatten()
                .copied()
            {
                if record.provider_root_index != pm_root_index as u32 {
                    continue;
                }
                let plan = endpoints
                    .preflight_boot_publication(
                        publication_permits,
                        record.publication_permit,
                        record.endpoint,
                        pm_draft.process(),
                        pm_context,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                endpoint_plans[endpoint_plan_count] = Some(plan);
                endpoint_plan_count += 1;
            }

            let mut facet_plans: [Option<PreparedBootMachineFacetActivation>;
                MAX_INITIAL_HANDLE_ENTRIES] = [const { None }; MAX_INITIAL_HANDLE_ENTRIES];
            let mut facet_plan_count = 0usize;
            for handle_index in 0..pm_root.initial_handle_count as usize {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(pm_root_index, handle_index)]
                .ok_or(BootMaterializerError::WrongPhase)?;
                match object.kind {
                    HandleType::HiveBaseGateway | HandleType::Clock => {
                        let plan = machine_facets
                            .preflight_activate(
                                object,
                                self.generation,
                                pm_root.role,
                                pm_draft.process(),
                                pm_draft.lifecycle_epoch(),
                                pm_table,
                            )
                            .map_err(BootMaterializerError::AuthorityRejected)?;
                        facet_plans[facet_plan_count] = Some(plan);
                        facet_plan_count += 1;
                    }
                    HandleType::BootMemoryHandoff => {
                        return Err(BootMaterializerError::WrongTransaction)
                    }
                    _ => {}
                }
            }
            Ok((
                lifecycle_plan,
                endpoint_plans,
                endpoint_plan_count,
                facet_plans,
                facet_plan_count,
            ))
        })();
        let (
            lifecycle_plan,
            mut endpoint_plans,
            endpoint_plan_count,
            mut facet_plans,
            facet_plan_count,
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
                    machine_facets,
                    devices,
                    status,
                )?;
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
            |fact| {
                for plan in endpoint_plans[..endpoint_plan_count]
                    .iter_mut()
                    .map(Option::take)
                    .flatten()
                {
                    endpoints.commit_boot_publication(publication_permits, plan);
                }
                for plan in facet_plans[..facet_plan_count]
                    .iter_mut()
                    .map(Option::take)
                    .flatten()
                {
                    machine_facets.commit_activate(plan, fact);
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        pm_process: ObjectRef,
        exit: ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootMaterializerError>
    {
        if !matches!(
            self.phase,
            BootMaterializerPhase::PmStarted | BootMaterializerPhase::PmReadyFailurePending
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        let first_commit = self.phase == BootMaterializerPhase::PmStarted;
        let committed = terminate_boot_pm_ready_failed_from_materializer(
            ledger,
            lifecycle,
            endpoints,
            publication_permits,
            handoff,
            machine_facets,
            devices,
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
        if first_commit {
            // All unpublished child tables and their producer references are now terminal. PM's
            // live attachment snapshot belongs to D90; the materializer keeps only page/layout
            // and launch cleanup facts for the resumable physical teardown.
            self.clear_initial_handle_journal();
            self.phase = BootMaterializerPhase::PmReadyFailurePending;
        }
        Ok(committed)
    }

    #[cfg(test)]
    pub(crate) const fn pm_ready_failure_cleanup_pending(&self) -> bool {
        matches!(self.phase, BootMaterializerPhase::PmReadyFailurePending)
    }

    /// Start SYSTEM MM through the only non-PM boot composite that may run while this
    /// materializer still owns the boot registry. The ledger/DAG admission is checked first and
    /// remains retryable; after it succeeds, every later authority rejection is terminal and uses
    /// the exact typed table/D90 cleanup path.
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        now: Deadline,
    ) -> Result<
        BootGenerationWaitCommit<StartFact, WAIT_THREADS>,
        BootMaterializerStartError<WAIT_THREADS>,
    > {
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
        let mm_table = self.root_initial_handle_snapshots[mm_root_index]
            .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
            .ok_or(BootMaterializerError::WrongPhase)?;

        // DependencyNotReady and all other admission errors precede the terminal boundary. PM may
        // retry after the exact direct dependencies publish typed Ready facts.
        let ledger_plan = ledger
            .preflight_root_start_with_wait(
                self.generation,
                pm_draft.process(),
                self.blueprint.mm_root_index,
                endpoints.wait_core_mut(),
            )
            .map_err(BootMaterializerError::LedgerRejected)?;

        let preflight = (|| {
            let mm_context = mm_draft.context();
            let lifecycle_plan = {
                let router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
                lifecycle
                    .preflight_boot_start_commit_from_ledger(
                        ledger_plan.root_start(),
                        Some(pm_draft.process()),
                        &router,
                        now,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?
            };

            let mut endpoint_plans: [Option<PreparedBootEndpointPublication>;
                MAX_BOOT_INITIAL_HANDLES] = [const { None }; MAX_BOOT_INITIAL_HANDLES];
            let mut endpoint_plan_count = 0usize;
            for record in self.endpoint_journal[..self.endpoint_count]
                .iter()
                .flatten()
                .copied()
            {
                if record.provider_root_index != mm_root_index as u32 {
                    continue;
                }
                endpoint_plans[endpoint_plan_count] = Some(
                    endpoints
                        .preflight_boot_publication(
                            publication_permits,
                            record.publication_permit,
                            record.endpoint,
                            mm_draft.process(),
                            mm_context,
                        )
                        .map_err(BootMaterializerError::AuthorityRejected)?,
                );
                endpoint_plan_count += 1;
            }

            let mut facet_plans: [Option<PreparedBootMachineFacetActivation>;
                MAX_INITIAL_HANDLE_ENTRIES] = [const { None }; MAX_INITIAL_HANDLE_ENTRIES];
            let mut facet_plan_count = 0usize;
            let mut handoff_object = None;
            for handle_index in 0..mm_root.initial_handle_count as usize {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(mm_root_index, handle_index)]
                .ok_or(BootMaterializerError::WrongPhase)?;
                match object.kind {
                    HandleType::BootMemoryHandoff => {
                        if handoff_object.replace(object).is_some() {
                            return Err(BootMaterializerError::WrongTransaction);
                        }
                    }
                    HandleType::HiveBaseGateway | HandleType::Clock => {
                        facet_plans[facet_plan_count] = Some(
                            machine_facets
                                .preflight_activate(
                                    object,
                                    self.generation,
                                    mm_root.role,
                                    mm_draft.process(),
                                    mm_draft.lifecycle_epoch(),
                                    mm_table,
                                )
                                .map_err(BootMaterializerError::AuthorityRejected)?,
                        );
                        facet_plan_count += 1;
                    }
                    _ => {}
                }
            }
            let handoff_object = handoff_object.ok_or(BootMaterializerError::WrongTransaction)?;
            let registry = self
                .object_registry_receipt
                .ok_or(BootMaterializerError::WrongPhase)?;
            let handoff_plan = handoff
                .preflight_arm(
                    handoff_object,
                    self.generation,
                    mm_root.role,
                    mm_draft.process(),
                    mm_draft.lifecycle_epoch(),
                    mm_table,
                    registry.registry_digest(),
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            Ok((
                lifecycle_plan,
                handoff_plan,
                endpoint_plans,
                endpoint_plan_count,
                facet_plans,
                facet_plan_count,
            ))
        })();

        let (
            lifecycle_plan,
            handoff_plan,
            mut endpoint_plans,
            endpoint_plan_count,
            mut facet_plans,
            facet_plan_count,
        ) = match preflight {
            Ok(prepared) => prepared,
            Err(error) => {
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
                    machine_facets,
                    devices,
                    pm_draft.process(),
                    mm_root_index,
                    status,
                )?;
                return Err(BootMaterializerStartError::new(error, wakes));
            }
        };

        let mut committed_wakes = None;
        let fact = lifecycle.commit_boot_start_with(
            lifecycle_plan,
            BootStartPublicationEffects {
                provides_ipc: endpoint_plan_count != 0,
                requires_device_reclaim: false,
            },
            |fact| {
                handoff.commit_arm(handoff_plan, fact);
                for plan in endpoint_plans[..endpoint_plan_count]
                    .iter_mut()
                    .filter_map(Option::take)
                {
                    endpoints.commit_boot_publication(publication_permits, plan);
                }
                for plan in facet_plans[..facet_plan_count]
                    .iter_mut()
                    .filter_map(Option::take)
                {
                    machine_facets.commit_activate(plan, fact);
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

    /// Terminate SYSTEM MM before its first Ready publication without pretending that registry
    /// import occurred. All fallible checks cover the current Live MM identity, Armed handoff,
    /// materializer registry, ledger terminal readiness and the empty MM child-launch closure.
    /// The commit freezes MM, records the handoff failure and poisons the generation; physical
    /// D90/page/endpoint cleanup remains owned by this journal in `MmReadyFailurePending`.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub(crate) fn fail_mm_ready<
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
        handoff: &mut BootMemoryHandoffAuthority,
        mm_process: ObjectRef,
        exit: ExitOperationId,
        status: u32,
        failure_digest: [u8; 32],
    ) -> Result<BootGenerationWaitCommit<TerminationFact, WAIT_THREADS>, BootMaterializerError>
    {
        if self.phase == BootMaterializerPhase::MmReadyFailurePending {
            let handoff_object = self.mm_handoff_object()?;
            let handoff_fact = handoff
                .failed_fact(handoff_object)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let (verified_object, registry) =
                self.preflight_mm_started_context(handoff_fact.start())?;
            if verified_object != handoff_object
                || handoff_fact.start().process != mm_process
                || handoff_fact.registry_snapshot_digest() != registry.registry_digest()
                || handoff_fact.failure_digest() != failure_digest
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            ledger
                .observe_root_ready_failure(mm_process, failure_digest)
                .map_err(BootMaterializerError::LedgerRejected)?;
            let recorded = ledger
                .root_termination_fact(mm_process)
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let lifecycle_fact = lifecycle
                .termination_fact(mm_process)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            if recorded != lifecycle_fact
                || recorded.exit != exit
                || recorded.cause != TerminationCause::InitializationFailed
                || recorded.actor != TerminationActor::ProcessSelf
                || recorded.status != u64::from(status)
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            return Ok(BootGenerationWaitCommit::new(recorded, WakeBatch::new()));
        }
        if self.phase != BootMaterializerPhase::MmStarted {
            return Err(BootMaterializerError::WrongPhase);
        }

        let caller = lifecycle
            .preflight_boot_root_ready(mm_process)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let start = caller.into_start_fact();
        let (handoff_object, registry) = self.preflight_mm_started_context(start)?;
        let handoff_plan = handoff
            .preflight_ready_failure(handoff_object, start, failure_digest)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if handoff_plan.fact().registry_snapshot_digest() != registry.registry_digest() {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let ledger_plan = ledger
            .preflight_mm_ready_failure_with_wait(&handoff_plan, endpoints.wait_core_mut())
            .map_err(BootMaterializerError::LedgerRejected)?;
        let lifecycle_plan = lifecycle
            .preflight_boot_mm_ready_failure_with_waits(
                ledger_plan.root(),
                exit,
                u64::from(status),
                endpoints.wait_core_mut(),
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;

        let termination = lifecycle
            .commit_boot_mm_ready_failure_with_waits(lifecycle_plan, endpoints.wait_core_mut());
        let handoff_fact = handoff.commit_ready_failure(handoff_plan);
        let (_, wakes) = ledger
            .commit_mm_ready_failure_with_wait(
                ledger_plan,
                handoff_fact,
                termination,
                endpoints.wait_core_mut(),
            )
            .into_parts();
        self.phase = BootMaterializerPhase::MmReadyFailurePending;
        Ok(BootGenerationWaitCommit::new(termination, wakes))
    }

    #[cfg(test)]
    pub(crate) const fn mm_ready_failure_cleanup_pending(&self) -> bool {
        matches!(
            self.phase,
            BootMaterializerPhase::MmReadyFailurePending
                | BootMaterializerPhase::MmReadyFailureIpcReclaimed
                | BootMaterializerPhase::MmReadyFailureAllIpcReclaimed
                | BootMaterializerPhase::MmReadyFailureLayoutsRollback
                | BootMaterializerPhase::MmReadyFailureRollbackPrepared
                | BootMaterializerPhase::MmReadyFailureRollbackDetached
                | BootMaterializerPhase::MmReadyFailureMemoryReclaimed
                | BootMaterializerPhase::MmReadyFailureRootsFinalizing
                | BootMaterializerPhase::MmReadyFailureRootsFinalized
        )
    }

    /// First monotonic physical-cleanup step after SYSTEM MM fails before Ready. The logical
    /// failure transaction already froze the exact Process and retained this materializer as the
    /// sole registry owner. This bridge now begins D90 reclaim, closes every provider Endpoint and
    /// pending Invocation through the full IPC authority, and consumes its opaque receipt iff the
    /// frozen lifecycle snapshot says MM published a provider surface. It deliberately leaves the
    /// initial HandleTable, AddressSpace and resident/backing journal intact for later substages.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reclaim_mm_ready_failure_ipc<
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
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const IPC_SOURCES: usize,
        const IPC_REGISTRATIONS: usize,
        O: ObjectAccess,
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
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            IPC_SOURCES,
            IPC_REGISTRATIONS,
        >,
        handoff: &BootMemoryHandoffAuthority,
        external_objects: &mut O,
        mm_process: ObjectRef,
        exit: ExitOperationId,
        now: Deadline,
    ) -> Result<IpcProviderDeath<IPC_THREADS>, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::MmReadyFailurePending
                | BootMaterializerPhase::MmReadyFailureIpcReclaimed
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        let handoff_object = self.mm_handoff_object()?;
        let handoff_fact = handoff
            .failed_fact(handoff_object)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let (verified_object, registry) =
            self.preflight_mm_started_context(handoff_fact.start())?;
        if verified_object != handoff_object
            || handoff_fact.start().process != mm_process
            || handoff_fact.registry_snapshot_digest() != registry.registry_digest()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let recorded = ledger
            .root_termination_fact(mm_process)
            .map_err(BootMaterializerError::LedgerRejected)?
            .ok_or(BootMaterializerError::WrongTransaction)?;
        let lifecycle_fact = lifecycle
            .termination_fact(mm_process)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        if recorded != lifecycle_fact
            || recorded.exit != exit
            || recorded.cause != TerminationCause::InitializationFailed
            || recorded.actor != TerminationActor::ProcessSelf
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let requires_ipc = lifecycle
            .reclaim_requires_ipc(mm_process, exit)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        lifecycle
            .begin_reclaim(mm_process, exit)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let death = {
            let table = lifecycle
                .reclaim_table(mm_process)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            ipc.provider_died(mm_process, table, external_objects, now)
                .map_err(BootMaterializerError::AuthorityRejected)?
        };
        if requires_ipc {
            lifecycle
                .record_ipc_reclaim_receipt(mm_process, exit, death.receipt())
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        self.phase = BootMaterializerPhase::MmReadyFailureIpcReclaimed;
        Ok(death)
    }

    /// Close the second and last possibly-published provider surface only after the existing PM
    /// termination composite has frozen PM and terminalized every still-unstarted root. Before MM
    /// Ready, policy permits only PM and MM to have reached StartCommit; proving every root's
    /// ledger/lifecycle termination pair keeps the later whole-generation page rollback dense and
    /// avoids inventing a per-root sparse registry.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reclaim_pm_after_mm_ready_failure_ipc<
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
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const IPC_SOURCES: usize,
        const IPC_REGISTRATIONS: usize,
        O: ObjectAccess,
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
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            IPC_SOURCES,
            IPC_REGISTRATIONS,
        >,
        handoff: &BootMemoryHandoffAuthority,
        external_objects: &mut O,
        pm_process: ObjectRef,
        exit: ExitOperationId,
        now: Deadline,
    ) -> Result<IpcProviderDeath<IPC_THREADS>, BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::MmReadyFailureIpcReclaimed
                | BootMaterializerPhase::MmReadyFailureAllIpcReclaimed
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        let handoff_object = self.mm_handoff_object()?;
        let handoff_fact = handoff
            .failed_fact(handoff_object)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let (verified_object, registry) =
            self.preflight_mm_started_context(handoff_fact.start())?;
        if verified_object != handoff_object
            || handoff_fact.registry_snapshot_digest() != registry.registry_digest()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let pm_root_index = self.blueprint.pm_root_index as usize;
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let expected_started = (1u16 << pm_root_index) | (1u16 << mm_root_index);
        let health = ledger
            .health()
            .ok_or(BootMaterializerError::WrongTransaction)?;
        if health.started_mask != expected_started
            || health.ready_mask != 1u16 << pm_root_index
            || self.drafted_launch_count != self.blueprint.root_count as usize
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let mut pm_termination = None;
        for root_index in 0..self.blueprint.root_count as usize {
            // SAFETY: both accepted phases retain the complete launch-draft prefix as the exact
            // identity journal for this failed generation.
            let process =
                unsafe { self.root_launch_drafts[root_index].assume_init_ref() }.process();
            let recorded = ledger
                .root_termination_fact(process)
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let lifecycle_fact = lifecycle
                .termination_fact(process)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            if recorded != lifecycle_fact {
                return Err(BootMaterializerError::WrongTransaction);
            }
            if root_index == pm_root_index {
                pm_termination = Some(recorded);
            }
        }
        let pm_termination = pm_termination.ok_or(BootMaterializerError::WrongTransaction)?;
        if pm_termination.process != pm_process
            || pm_termination.exit != exit
            || matches!(
                pm_termination.cause,
                TerminationCause::StartFailed | TerminationCause::InitializationFailed
            )
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let requires_ipc = lifecycle
            .reclaim_requires_ipc(pm_process, exit)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        lifecycle
            .begin_reclaim(pm_process, exit)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let death = {
            let table = lifecycle
                .reclaim_table(pm_process)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            ipc.provider_died(pm_process, table, external_objects, now)
                .map_err(BootMaterializerError::AuthorityRejected)?
        };
        if requires_ipc {
            lifecycle
                .record_ipc_reclaim_receipt(pm_process, exit, death.receipt())
                .map_err(BootMaterializerError::AuthorityRejected)?;
        }
        self.phase = BootMaterializerPhase::MmReadyFailureAllIpcReclaimed;
        Ok(death)
    }

    /// Move every exact failed-generation AddressSpace into lifecycle's teardown-only rollback
    /// state. All roots are prepared before the first transition; after commit, ordinary mapping
    /// construction remains structurally unavailable and later page-detach failure can only retry
    /// forward against the same dense materializer journal.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin_mm_ready_failure_layout_rollback<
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
        handoff: &BootMemoryHandoffAuthority,
    ) -> Result<(), BootMaterializerError> {
        if self.phase == BootMaterializerPhase::MmReadyFailureLayoutsRollback {
            for root_index in 0..self.blueprint.root_count as usize {
                let root = self
                    .blueprint
                    .root(root_index)
                    .ok_or(BootMaterializerError::WrongRoot)?;
                // SAFETY: the committed rollback phase retains the complete draft identity
                // prefix; no launch token is consumed by the layout transition.
                let process =
                    unsafe { self.root_launch_drafts[root_index].assume_init_ref() }.process();
                let termination = ledger
                    .root_termination_fact(process)
                    .map_err(BootMaterializerError::LedgerRejected)?
                    .ok_or(BootMaterializerError::WrongTransaction)?;
                lifecycle
                    .validate_boot_terminal_layout_rollback(
                        process,
                        termination.exit,
                        self.generation,
                        root.role,
                        self.root_seal_digests[root_index]
                            .ok_or(BootMaterializerError::WrongPhase)?,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?;
            }
            return Ok(());
        }
        if self.phase != BootMaterializerPhase::MmReadyFailureAllIpcReclaimed {
            return Err(BootMaterializerError::WrongPhase);
        }
        let handoff_object = self.mm_handoff_object()?;
        let handoff_fact = handoff
            .failed_fact(handoff_object)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let (verified_object, registry) =
            self.preflight_mm_started_context(handoff_fact.start())?;
        if verified_object != handoff_object
            || handoff_fact.registry_snapshot_digest() != registry.registry_digest()
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        for root_index in 0..self.blueprint.root_count as usize {
            self.blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            // SAFETY: AllIpcReclaimed retains the complete canonical draft prefix.
            let process =
                unsafe { self.root_launch_drafts[root_index].assume_init_ref() }.process();
            let termination = ledger
                .root_termination_fact(process)
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let lifecycle_fact = lifecycle
                .termination_fact(process)
                .map_err(BootMaterializerError::AuthorityRejected)?;
            if termination != lifecycle_fact {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }

        let mut prepared =
            [const { MaybeUninit::<PreparedBootTerminalLayoutRollback>::uninit() }; MAX_BOOT_ROOTS];
        let mut prepared_count = 0usize;
        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .expect("failed-generation preflight fixed every canonical root");
            // SAFETY: AllIpcReclaimed retains the complete canonical draft prefix.
            let process =
                unsafe { self.root_launch_drafts[root_index].assume_init_ref() }.process();
            let termination = ledger
                .root_termination_fact(process)
                .expect("failed-generation preflight fixed the ledger root")
                .expect("failed-generation preflight fixed its termination fact");
            let token = match lifecycle.prepare_boot_terminal_layout_rollback(
                process,
                termination.exit,
                self.generation,
                root.role,
                self.root_seal_digests[root_index]
                    .expect("failed-generation preflight fixed the seal digest"),
            ) {
                Ok(token) => token,
                Err(status) => {
                    for token in prepared.iter_mut().take(prepared_count).rev() {
                        // SAFETY: prepare is effect-free and initialized only this prefix.
                        unsafe { token.assume_init_drop() };
                    }
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
            };
            prepared[root_index].write(token);
            prepared_count += 1;
        }
        for token in prepared.iter_mut().take(prepared_count) {
            // SAFETY: full-batch preflight initialized the prefix; every token commits once.
            lifecycle.commit_boot_terminal_layout_rollback(unsafe { token.assume_init_read() });
        }
        self.phase = BootMaterializerPhase::MmReadyFailureLayoutsRollback;
        Ok(())
    }

    /// SYSTEM MM 的第二线性化点。caller 只能来自当前 Live MM Process；presented handoff
    /// 必须是其 sealed initial table 中的唯一 object。所有 fallible kernel checks 先完成，
    /// gateway prepare 是最后一个可失败点，之后的 ownership/retirement/Ready commit 不可失败。
    pub(crate) fn commit_boot_memory_handoff_and_mm_ready<
        G: BootMemoryImportGateway,
        const WAIT_THREADS: usize,
        const WAIT_SOURCES: usize,
        const WAIT_REGISTRATIONS: usize,
    >(
        &mut self,
        ledger: &mut BootGenerationLedger,
        handoff: &mut BootMemoryHandoffAuthority,
        gateway: &mut G,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        caller: PreparedBootRootReady,
        presented_handoff: ObjectRef,
        ready_contract_digest: [u8; 32],
    ) -> Result<BootGenerationWaitCommit<BootGenerationHealth, WAIT_THREADS>, BootMaterializerError>
    {
        let start = caller.into_start_fact();
        let (roots, registry, transfer_digest) =
            self.preflight_mm_transfer(start, presented_handoff)?;
        let handoff_plan = handoff
            .preflight_import_commit(
                presented_handoff,
                start,
                transfer_digest,
                ready_contract_digest,
            )
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let ledger_plan = ledger
            .preflight_mm_handoff_ready(&handoff_plan, waits)
            .map_err(BootMaterializerError::LedgerRejected)?;
        let import_operation_digest = handoff_plan.fact().import_operation_digest();
        let root_count = self.blueprint.root_count as usize;
        let prepared_import = gateway
            .prepare_import(BootMemoryImportSnapshot {
                generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                source_lease_epoch: self.source_lease_epoch,
                registry,
                mm_start: start,
                handoff_object: presented_handoff,
                transfer_digest,
                import_operation_digest,
                ready_contract_digest,
                roots: &roots[..root_count],
                objects: &self.objects[..self.object_count],
                mapping_records: &self.mapping_records[..self.reserved_mapping_count],
                mapping_address_spaces: &self.mapping_address_spaces[..self.reserved_mapping_count],
                page_locations: &self.page_locations[..self.reserved_page_count],
                live_page_facts: &self.live_page_facts[..self.reserved_page_count],
                content_policies: &self.content_policies[..self.reserved_page_count],
            })
            .map_err(BootMaterializerError::AuthorityRejected)?;

        // No fallible operation is permitted below this line. The order is the authority order:
        // MM private registry first, then materializer retirement, handoff consumption, ledger
        // fact and finally the externally visible Ready bit.
        gateway.commit_import(prepared_import);
        self.commit_retire_after_mm_import();
        let committed = handoff.commit_import(handoff_plan);
        Ok(ledger.commit_mm_handoff_ready(ledger_plan, committed, waits))
    }

    /// Read-only SYSTEM MM bootstrap transport. The caller identity and one-shot handoff are
    /// revalidated for every call; reads carry no cursor or import authority.
    pub(crate) fn describe_boot_memory_import_stream(
        &self,
        start: StartFact,
        presented_handoff: ObjectRef,
    ) -> Result<(u32, u64, u64), BootMaterializerError> {
        self.with_boot_memory_import_snapshot(start, presented_handoff, |snapshot| {
            Ok((
                BOOT_MEMORY_IMPORT_STREAM_REVISION,
                u64::try_from(snapshot.stream_word_count()?)
                    .map_err(|_| BootMaterializerError::CapacityExceeded)?,
                3,
            ))
        })
    }

    pub(crate) fn read_boot_memory_import_stream_chunk(
        &self,
        start: StartFact,
        presented_handoff: ObjectRef,
        chunk_index: u64,
    ) -> Result<[u64; 3], BootMaterializerError> {
        self.with_boot_memory_import_snapshot(start, presented_handoff, |snapshot| {
            snapshot.stream_chunk(chunk_index)
        })
    }

    fn with_boot_memory_import_snapshot<T>(
        &self,
        start: StartFact,
        presented_handoff: ObjectRef,
        inspect: impl FnOnce(&BootMemoryImportSnapshot<'_>) -> Result<T, BootMaterializerError>,
    ) -> Result<T, BootMaterializerError> {
        let (roots, registry, transfer_digest) =
            self.preflight_mm_transfer(start, presented_handoff)?;
        let root_count = self.blueprint.root_count as usize;
        inspect(&BootMemoryImportSnapshot {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            registry,
            mm_start: start,
            handoff_object: presented_handoff,
            transfer_digest,
            import_operation_digest: [0; 32],
            ready_contract_digest: [0; 32],
            roots: &roots[..root_count],
            objects: &self.objects[..self.object_count],
            mapping_records: &self.mapping_records[..self.reserved_mapping_count],
            mapping_address_spaces: &self.mapping_address_spaces[..self.reserved_mapping_count],
            page_locations: &self.page_locations[..self.reserved_page_count],
            live_page_facts: &self.live_page_facts[..self.reserved_page_count],
            content_policies: &self.content_policies[..self.reserved_page_count],
        })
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

        let _capacity_digest = self.capacity_journal_digest(registry)?;
        let mut roots = [None; MAX_BOOT_ROOTS];

        for root_index in 0..self.blueprint.root_count as usize {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let draft = self.root_launch_draft(root_index)?;
            let object_set =
                self.root_receipts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let address_space =
                self.root_address_spaces[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let placement_digest = self.root_layout_digests[root_index]
                .filter(|digest| !digest_is_zero(digest))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let initial_layout_seal =
                self.root_layout_seals[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let initial_layout_seal_digest = self.root_seal_digests[root_index]
                .filter(|digest| !digest_is_zero(digest))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let initial_handle_table = self.root_initial_handle_snapshots[root_index]
                .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
                .ok_or(BootMaterializerError::WrongPhase)?;
            if object_set.generation != self.generation
                || object_set.root_index != root_index as u32
                || object_set.role != root.role
                || draft.address_space() != address_space
                || draft.context().process != draft.process()
                || initial_layout_seal.generation != self.generation.raw()
                || initial_layout_seal_digest
                    != crate::lifecycle::initial_layout_seal_digest_for_authority(
                        &initial_layout_seal,
                    )
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            let root_materialization = self.root_materialization_receipt(root_index, registry)?;
            roots[root_index] = Some(BootMemoryImportRoot {
                root_index: root_index as u32,
                role: root.role,
                process: draft.process(),
                thread: draft.thread(),
                address_space,
                lifecycle_epoch: draft.lifecycle_epoch(),
                context: draft.context(),
                placement_digest,
                initial_layout_seal,
                initial_layout_seal_digest,
                initial_handle_table,
                security_scope: object_set.security_scope,
                first_object_slot: object_set.first_object_slot,
                object_count: object_set.object_count,
                object_set_digest: object_set.object_set_digest,
                launch_authority: root_materialization.launch_authority(),
                launch_operation: root_materialization.launch_operation(),
                start_permit: root_materialization.start_permit(),
                root_input_digest: root_materialization.root_input_digest(),
                resident_pages: root_materialization.resident_pages(),
                resident_attachments: root_materialization.resident_attachments(),
                materialization_digest: root_materialization.materialization_digest(),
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
        let snapshot = BootMemoryImportSnapshot {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            registry,
            mm_start: start,
            handoff_object: presented_handoff,
            transfer_digest: [0; 32],
            import_operation_digest: [0; 32],
            ready_contract_digest: [0; 32],
            roots: &roots[..root_count],
            objects: &self.objects[..self.object_count],
            mapping_records: &self.mapping_records[..self.reserved_mapping_count],
            mapping_address_spaces: &self.mapping_address_spaces[..self.reserved_mapping_count],
            page_locations: &self.page_locations[..self.reserved_page_count],
            live_page_facts: &self.live_page_facts[..self.reserved_page_count],
            content_policies: &self.content_policies[..self.reserved_page_count],
        };
        let transfer_digest = snapshot.canonical_transfer_digest()?;
        Ok((roots, registry, transfer_digest))
    }

    /// Shared preflight for the two mutually exclusive exits from `MmStarted`: successful
    /// registry import or first-Ready failure. It verifies one exact MM StartFact, the unique
    /// handoff object and the complete materializer registry before either path may mutate state.
    fn preflight_mm_started_context(
        &self,
        start: StartFact,
    ) -> Result<(ObjectRef, BootObjectRegistryReceipt), BootMaterializerError> {
        if !matches!(
            self.phase,
            BootMaterializerPhase::MmStarted
                | BootMaterializerPhase::MmReadyFailurePending
                | BootMaterializerPhase::MmReadyFailureIpcReclaimed
                | BootMaterializerPhase::MmReadyFailureAllIpcReclaimed
                | BootMaterializerPhase::MmReadyFailureLayoutsRollback
        ) || self.drafted_launch_count != self.blueprint.root_count as usize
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
        // SAFETY: both accepted phases retain the complete canonical launch-draft prefix; the
        // pending failure phase keeps it precisely for exact-idempotent recovery and cleanup.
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
            self.blueprint.bundle_digest,
            &self.objects,
            &self.root_receipts,
            self.object_count,
            self.blueprint.root_count,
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

    /// MM has committed the exact imported snapshot, so the boot materializer must stop being a
    /// second policy/registry owner. This is the infallible half of the same mutation gate: all
    /// typed journal views and their logical initialized prefixes are erased before `Retired`
    /// becomes observable. The lifecycle, VM, resident, Endpoint and MM authorities retain their
    /// own canonical mechanism state; this method only destroys the materializer's shadow copy.
    fn commit_retire_after_mm_import(&mut self) {
        assert_eq!(self.phase, BootMaterializerPhase::MmStarted);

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
        for slot in &mut self.root_start_failed_handbacks {
            *slot = MaybeUninit::uninit();
        }
        self.root_contexts.fill(None);
        self.root_address_spaces.fill(None);
        self.owned_address_space_count = 0;
        self.reserved_launch_count = 0;
        self.drafted_launch_count = 0;
        self.handback_count = 0;
        self.terminal_finalized_root_count = 0;
        self.failed_handoff_release = None;
        self.failed_generation_cleanup_receipt = None;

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
        self.root_initial_sp_offsets.fill(None);
        self.root_entropy_quality.fill(None);
        self.root_layout_seals.fill(None);
        self.root_seal_digests.fill(None);
        for deadlines in &mut self.root_initial_handle_deadlines {
            deadlines.fill(None);
        }
        self.clear_initial_handle_journal();

        self.object_registry_receipt = None;
        self.objects.fill(None);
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        coordinator: ObjectRef,
        root_index: usize,
        status: u64,
    ) -> Result<WakeBatch<WAIT_THREADS>, BootMaterializerError> {
        let draft = self.root_launch_draft(root_index)?;
        let table_abort = lifecycle
            .prepare_boot_root_handle_abort(draft)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let start_failure = lifecycle
            .prepare_boot_start_failure(draft, Some(coordinator))
            .map_err(BootMaterializerError::AuthorityRejected)?;

        let mut endpoint_aborts = [None; MAX_BOOT_INITIAL_HANDLES];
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
            endpoint_aborts[endpoint_abort_count] = Some((record.publication_permit, generation));
            endpoint_abort_count += 1;
        }

        for (permit, generation) in endpoint_aborts[..endpoint_abort_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(permit, generation);
        }
        let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
        lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
        let termination = lifecycle.commit_boot_start_failure(start_failure, status);
        let commit =
            ledger.commit_root_start_failed(ledger_plan, termination, endpoints.wait_core_mut());
        self.phase = BootMaterializerPhase::MmStartFailed;
        Ok(commit.into_parts().1)
    }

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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        status: u64,
    ) -> Result<WakeBatch<WAIT_THREADS>, BootMaterializerError> {
        let pm_root_index = self.blueprint.pm_root_index as usize;
        let pm_draft = self.root_launch_draft(pm_root_index)?;
        let table_abort = lifecycle
            .prepare_boot_root_handle_abort(pm_draft)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let start_failure = lifecycle
            .prepare_boot_start_failure(pm_draft, None)
            .map_err(BootMaterializerError::AuthorityRejected)?;

        let mut endpoint_aborts = [None; MAX_BOOT_INITIAL_HANDLES];
        let mut endpoint_abort_count = 0usize;
        for record in self.endpoint_journal[..self.endpoint_count]
            .iter()
            .flatten()
            .copied()
        {
            if record.provider_root_index != pm_root_index as u32 {
                continue;
            }
            let generation = publication_permits
                .preflight_abort_prepared(
                    record.publication_permit,
                    record.endpoint,
                    pm_draft.process(),
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;
            endpoint_aborts[endpoint_abort_count] = Some((record.publication_permit, generation));
            endpoint_abort_count += 1;
        }

        for (permit, generation) in endpoint_aborts[..endpoint_abort_count]
            .iter()
            .flatten()
            .copied()
        {
            publication_permits.commit_abort_prepared(permit, generation);
        }
        let mut router = BootObjectRouter::new(endpoints, handoff, machine_facets, devices);
        lifecycle.commit_boot_root_handle_abort(table_abort, &mut router);
        let termination = lifecycle.commit_boot_start_failure(start_failure, status);
        let commit =
            ledger.commit_pm_start_failed(ledger_plan, termination, endpoints.wait_core_mut());
        self.phase = BootMaterializerPhase::PmStartFailed;
        Ok(commit.into_parts().1)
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
        if digest_is_zero(&digest) {
            Err(BootMaterializerError::NamespaceExhausted)
        } else {
            Ok(digest)
        }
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
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
    ) -> Result<(), BootMaterializerError> {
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
                        HandleType::Process | HandleType::StartPermit
                    ) {
                        lifecycle
                            .preflight_return_unstaged_boot_lifecycle_handle(draft, prepared)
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
                    HandleType::Process | HandleType::StartPermit => {
                        let draft =
                            unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
                        lifecycle.commit_return_unstaged_boot_lifecycle_handle(draft, prepared);
                    }
                    HandleType::Endpoint => prepared.return_to_producer(endpoints),
                    HandleType::BootMemoryHandoff => prepared.return_to_producer(handoff),
                    HandleType::HiveBaseGateway | HandleType::Clock => {
                        prepared.return_to_producer(machine_facets)
                    }
                    HandleType::Device => prepared.return_to_producer(devices),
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
        objects: &mut O,
        waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootPublishedRollbackOutcome, BootMaterializerError> {
        if self.phase == BootMaterializerPhase::Retired {
            return Err(BootMaterializerError::WrongPhase);
        }
        if self.phase == BootMaterializerPhase::MmReadyFailureMemoryReclaimed {
            if self.reserved_page_count != 0
                || self.reserved_mapping_count != 0
                || self.object_count != 0
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            for root_index in 0..self.blueprint.root_count as usize {
                let root = self
                    .blueprint
                    .root(root_index)
                    .ok_or(BootMaterializerError::WrongRoot)?;
                // SAFETY: failed-generation memory cleanup retains the full canonical draft
                // prefix until typed D90 finalization releases each root.
                let process =
                    unsafe { self.root_launch_drafts[root_index].assume_init_ref() }.process();
                let termination = lifecycle
                    .termination_fact(process)
                    .map_err(BootMaterializerError::AuthorityRejected)?;
                lifecycle
                    .validate_boot_terminal_layout_rollback(
                        process,
                        termination.exit,
                        self.generation,
                        root.role,
                        self.root_seal_digests[root_index]
                            .ok_or(BootMaterializerError::WrongPhase)?,
                    )
                    .map_err(BootMaterializerError::AuthorityRejected)?;
            }
            return Ok(BootPublishedRollbackOutcome::MemoryReclaimed);
        }
        let mm_ready_failure = matches!(
            self.phase,
            BootMaterializerPhase::MmReadyFailureLayoutsRollback
                | BootMaterializerPhase::MmReadyFailureRollbackPrepared
                | BootMaterializerPhase::MmReadyFailureRollbackDetached
        );
        let (rollback_entry, rollback_prepared, rollback_detached) = if mm_ready_failure {
            (
                BootMaterializerPhase::MmReadyFailureLayoutsRollback,
                BootMaterializerPhase::MmReadyFailureRollbackPrepared,
                BootMaterializerPhase::MmReadyFailureRollbackDetached,
            )
        } else {
            (
                BootMaterializerPhase::PagesPublished,
                BootMaterializerPhase::PublishedRollbackPrepared,
                BootMaterializerPhase::PublishedRollbackDetached,
            )
        };
        if matches!(
            self.phase,
            BootMaterializerPhase::InitialHandleProducersPrepared
                | BootMaterializerPhase::InitialHandlesStaged
        ) {
            return Err(BootMaterializerError::WrongPhase);
        }
        if matches!(
            self.phase,
            BootMaterializerPhase::LaunchDraftsPrepared | BootMaterializerPhase::LaunchDraftsFailed
        ) {
            let mut prepared =
                [const { MaybeUninit::<PreparedBootRootLaunchHandback>::uninit() }; MAX_BOOT_ROOTS];
            let mut prepared_count = 0usize;
            for root_index in 0..self.drafted_launch_count {
                // SAFETY: LaunchDraftsPrepared owns the exact canonical initialized prefix.
                let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
                match lifecycle.prepare_boot_root_launch_handback(draft) {
                    Ok(plan) => {
                        prepared[root_index].write(plan);
                        prepared_count += 1;
                    }
                    Err(status) => {
                        for plan in prepared.iter_mut().take(prepared_count).rev() {
                            // SAFETY: handback prepare is effect-free; only the prefix exists.
                            unsafe { plan.assume_init_drop() };
                        }
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                }
            }
            for root_index in (0..prepared_count).rev() {
                // SAFETY: whole-generation preflight fixed both full prefixes. Both tokens are
                // consumed once by an infallible handback commit.
                let draft = unsafe { self.root_launch_drafts[root_index].assume_init_read() };
                let mut next_digest = self.rollback_digest_state;
                fold_rollback_root_draft(&mut next_digest, root_index as u32, &draft);
                let plan = unsafe { prepared[root_index].assume_init_read() };
                let handback = lifecycle.commit_boot_root_launch_handback(draft, plan);
                self.root_start_failed_handbacks[root_index].write(handback);
                self.rollback_digest_state = next_digest;
            }
            self.drafted_launch_count = 0;
            self.handback_count = prepared_count;
            self.phase = BootMaterializerPhase::LaunchHandbackD90;
        }

        if self.phase == BootMaterializerPhase::LaunchHandbackD90 {
            while self.handback_count != 0 {
                let root_index = self.handback_count - 1;
                // SAFETY: handback commit initialized the full canonical array. Decrement only
                // follows D90 finalize + authority close; failures restore the exact token.
                let handback =
                    unsafe { self.root_start_failed_handbacks[root_index].assume_init_read() };
                let process = handback.process();
                let exit = handback.rollback_exit_operation();
                let d90 = lifecycle
                    .declare_exit_with_waits(
                        process,
                        exit,
                        TerminationCause::StartFailed,
                        TerminationActor::Kernel,
                        0,
                        objects,
                        waits,
                    )
                    .and_then(|_| lifecycle.begin_reclaim(process, exit))
                    .and_then(|_| lifecycle.record_boot_empty_handle_table_reclaim(&handback, exit))
                    .and_then(|_| {
                        lifecycle
                            .finalize_with_waits_and_resident(
                                process, exit, objects, waits, resident,
                            )
                            .map(|_| ())
                    });
                if let Err(status) = d90 {
                    self.root_start_failed_handbacks[root_index].write(handback);
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
                if let Err((status, handback)) =
                    lifecycle.close_boot_start_failed_authority(handback)
                {
                    self.root_start_failed_handbacks[root_index].write(handback);
                    return Err(BootMaterializerError::AuthorityRejected(status));
                }
                self.rollback_released_root_launches += 1;
                self.reserved_launch_count -= 1;
                self.handback_count -= 1;
            }
            self.phase = BootMaterializerPhase::LayoutsSealed;
        }

        let restore_seals_on_prepare_failure = self.phase == BootMaterializerPhase::LayoutsSealed;
        if restore_seals_on_prepare_failure {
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
                let scrub = match gateway.scrub_backing(BootScrubRequest {
                    page: fact.page().resident_id(),
                    backing_operation: fact.backing_operation(),
                }) {
                    Ok(scrub) => scrub,
                    Err(status) => {
                        return Err(BootMaterializerError::AuthorityRejected(status));
                    }
                };
                self.prepared_scrub_tokens[index].write(scrub);
                self.page_phases[index] = BootPageJournalPhase::ScrubReadyDetached;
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
        if mm_ready_failure {
            self.phase = BootMaterializerPhase::MmReadyFailureMemoryReclaimed;
            return Ok(BootPublishedRollbackOutcome::MemoryReclaimed);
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
        Ok(BootPublishedRollbackOutcome::Retired(
            BootMaterializerRollbackReceipt {
                generation: self.generation,
                bundle_digest: self.blueprint.bundle_digest,
                released_objects: self.rollback_released_objects,
                released_mappings: self.rollback_released_mappings,
                released_pages: self.rollback_released_pages,
                released_root_launches: self.rollback_released_root_launches,
                released_address_spaces: self.rollback_released_address_spaces,
                rollback_digest: self.rollback_digest_state,
            },
        ))
    }

    /// Complete the D90-owned half of an MM-Ready failed generation after every resident page,
    /// mapping and memory object has been detached and scrubbed. Roots finalize in reverse
    /// canonical order. Each iteration performs all fallible lifecycle/WaitCore checks before an
    /// infallible commit closes the exact HandleTable, reclaims its teardown-only AddressSpace,
    /// recycles Process/Thread/permit publication and revokes the root LaunchAuthority.
    ///
    /// A failed MM handoff observation is consumed only by closing MM's exact table; the handoff
    /// authority mints the retained receipt in that same release hook. `RootsFinalized` remains a
    /// recoverable cleanup subphase: it does not retire this materializer or fabricate a source
    /// rollback receipt for a source lease that was already consumed at RootsMaterialized.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finalize_mm_ready_failure_roots<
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
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const IPC_SOURCES: usize,
        const IPC_REGISTRATIONS: usize,
        const RESIDENTS: usize,
        const ATTACHMENTS: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        O: ObjectAccess,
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
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            IPC_SOURCES,
            IPC_REGISTRATIONS,
        >,
        handoff: &mut BootMemoryHandoffAuthority,
        machine_facets: &mut BootMachineFacetAuthority,
        devices: &mut DeviceAuthority<DEVICES, DEVICE_ATTACHMENTS>,
        external_objects: &mut O,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<(), BootMaterializerError> {
        let root_count = self.blueprint.root_count as usize;
        let mm_root_index = self.blueprint.mm_root_index as usize;
        if self.phase == BootMaterializerPhase::MmReadyFailureMemoryReclaimed {
            if self.reserved_page_count != 0
                || self.reserved_mapping_count != 0
                || self.object_count != 0
                || self.terminal_finalized_root_count != 0
                || self.drafted_launch_count != root_count
                || self.reserved_launch_count != root_count
                || self.owned_address_space_count != root_count
            {
                return Err(BootMaterializerError::WrongPhase);
            }
            self.phase = BootMaterializerPhase::MmReadyFailureRootsFinalizing;
        }
        if !matches!(
            self.phase,
            BootMaterializerPhase::MmReadyFailureRootsFinalizing
                | BootMaterializerPhase::MmReadyFailureRootsFinalized
        ) || self.terminal_finalized_root_count > root_count
            || self.drafted_launch_count + self.terminal_finalized_root_count != root_count
            || self.reserved_launch_count + self.terminal_finalized_root_count != root_count
            || self.owned_address_space_count + self.terminal_finalized_root_count != root_count
        {
            return Err(BootMaterializerError::WrongPhase);
        }

        let handoff_object = if let Some(receipt) = self.failed_handoff_release {
            receipt.object()
        } else {
            self.mm_handoff_object()?
        };
        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        let expected_handoff_fact = if let Some(receipt) = self.failed_handoff_release {
            receipt.fact()
        } else {
            handoff
                .failed_fact(handoff_object)
                .map_err(BootMaterializerError::AuthorityRejected)?
        };
        let mm_resident_root = ledger
            .root_materialization_receipt(mm_root_index)
            .map_err(BootMaterializerError::LedgerRejected)?;
        if expected_handoff_fact.generation() != self.generation
            || expected_handoff_fact.mm_role()
                != self
                    .blueprint
                    .root(mm_root_index)
                    .ok_or(BootMaterializerError::WrongRoot)?
                    .role
            || expected_handoff_fact.start().process != mm_resident_root.process()
            || expected_handoff_fact.initial_handle_table()
                != self.root_initial_handle_snapshots[mm_root_index]
                    .ok_or(BootMaterializerError::WrongPhase)?
            || expected_handoff_fact.registry_snapshot_digest() != registry.registry_digest()
            || digest_is_zero(&expected_handoff_fact.failure_digest())
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        // A retry after one or more root commits must prove the exact completed suffix from the
        // ledger's immutable resident identities and lifecycle tombstones before touching the
        // next root.
        for root_index in root_count - self.terminal_finalized_root_count..root_count {
            let resident_root = ledger
                .root_materialization_receipt(root_index)
                .map_err(BootMaterializerError::LedgerRejected)?;
            let recorded = ledger
                .root_termination_fact(resident_root.process())
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let completion = lifecycle
                .completion_record(resident_root.process())
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                resident_root.address_space().slot,
                resident_root.address_space().generation,
            )
            .ok_or(BootMaterializerError::WrongTransaction)?;
            if resident_root.generation() != self.generation
                || resident_root.root_index() as usize != root_index
                || completion.termination != recorded
                || completion.exit != recorded.exit
                || !completion.handle_reclaimed
                || !completion.address_space_reclaimed
                || lifecycle.address_space_phase(space) != Ok(AddressSpacePhase::Reclaimed)
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
        }

        if self.phase == BootMaterializerPhase::MmReadyFailureRootsFinalized {
            return if self.terminal_finalized_root_count == root_count
                && self.failed_handoff_release.is_some()
            {
                Ok(())
            } else {
                Err(BootMaterializerError::WrongPhase)
            };
        }

        while self.terminal_finalized_root_count != root_count {
            let root_index = root_count - self.terminal_finalized_root_count - 1;
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let resident_root = ledger
                .root_materialization_receipt(root_index)
                .map_err(BootMaterializerError::LedgerRejected)?;
            // SAFETY: RootsFinalizing retains the exact unfinalized canonical draft prefix;
            // progress consumes only its last element after the full D90 commit succeeds.
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_ref() };
            if resident_root.generation() != self.generation
                || resident_root.root_index() as usize != root_index
                || resident_root.role() != root.role
                || resident_root.process() != draft.process()
                || resident_root.thread() != draft.thread()
                || resident_root.start_permit() != draft.permit()
                || resident_root.address_space() != draft.address_space()
                || resident_root.launch_authority() != draft.authority()
                || resident_root.expected_context() != draft.context()
                || resident_root.prepared_lifecycle_epoch() != draft.lifecycle_epoch()
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            let recorded = ledger
                .root_termination_fact(draft.process())
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let lifecycle_fact = lifecycle
                .termination_fact(draft.process())
                .map_err(BootMaterializerError::AuthorityRejected)?;
            if recorded != lifecycle_fact
                || recorded.lifecycle_epoch != draft.lifecycle_epoch()
                || recorded.address_space != Some(draft.address_space())
                || recorded.context != Some(draft.context())
            {
                return Err(BootMaterializerError::WrongTransaction);
            }
            let handoff_count = lifecycle
                .reclaim_table(draft.process())
                .map_err(BootMaterializerError::AuthorityRejected)?
                .object_handle_count(handoff_object);
            if handoff_count != usize::from(root_index == mm_root_index) {
                return Err(BootMaterializerError::WrongTransaction);
            }
            let prepared = lifecycle
                .prepare_boot_terminal_finalize(
                    draft,
                    recorded.exit,
                    self.root_seal_digests[root_index].ok_or(BootMaterializerError::WrongPhase)?,
                    ipc.wait_core(),
                    resident,
                )
                .map_err(BootMaterializerError::AuthorityRejected)?;

            // No fallible operation is permitted below this line for the current root. The wait
            // split exists only to end the WaitCore borrow before the IPC object router borrow.
            lifecycle.commit_boot_terminal_wait_unbind(&prepared, ipc.wait_core_mut());
            let failed_release = {
                let mut ipc_objects = ipc.object_router(external_objects);
                let mut objects =
                    BootObjectRouter::new(&mut ipc_objects, handoff, machine_facets, devices);
                let finalized =
                    lifecycle.commit_boot_terminal_finalize(prepared, &mut objects, resident);
                assert_eq!(finalized.process, draft.process());
                assert_eq!(finalized.exit, recorded.exit);
                objects.take_failed_handoff_release()
            };
            if root_index == mm_root_index {
                let receipt = failed_release
                    .expect("MM terminal HandleTable must consume its unique failed handoff");
                assert_eq!(receipt.object(), handoff_object);
                assert_eq!(receipt.fact(), expected_handoff_fact);
                assert!(self.failed_handoff_release.replace(receipt).is_none());
            } else {
                assert!(failed_release.is_none());
            }

            // SAFETY: the exact reverse draft was just finalized and its authority revoked in
            // the same lifecycle commit. No later fallible step observes this move-only witness.
            let draft = unsafe { self.root_launch_drafts[root_index].assume_init_read() };
            fold_rollback_root_draft(&mut self.rollback_digest_state, root_index as u32, &draft);
            fold_rollback_address_space(
                &mut self.rollback_digest_state,
                root_index as u32,
                draft.address_space(),
            );
            self.rollback_released_root_launches += 1;
            self.rollback_released_address_spaces += 1;
            self.drafted_launch_count -= 1;
            self.reserved_launch_count -= 1;
            self.owned_address_space_count -= 1;
            self.root_address_spaces[root_index] = None;
            self.terminal_finalized_root_count += 1;
        }
        self.phase = BootMaterializerPhase::MmReadyFailureRootsFinalized;
        Ok(())
    }

    /// Audit and retire the last materializer-owned shadow state of an MM-first-Ready failed
    /// generation. This step owns no live resource mutation: all Process, HandleTable,
    /// AddressSpace, resident and handoff authorities must already expose their exact terminal
    /// facts. The returned receipt can report cleanup to the recovery coordinator but can never
    /// be converted into a source rollback.
    pub(crate) fn retire_mm_ready_failure_generation<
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
        ledger: &BootGenerationLedger,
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
        handoff: &BootMemoryHandoffAuthority,
    ) -> Result<BootFailedGenerationCleanupReceipt, BootMaterializerError> {
        if self.phase == BootMaterializerPhase::Retired {
            return self
                .failed_generation_cleanup_receipt
                .ok_or(BootMaterializerError::WrongPhase);
        }
        let root_count = self.blueprint.root_count as usize;
        let requirements = self.blueprint.requirements;
        let mm_root_index = self.blueprint.mm_root_index as usize;
        let expected_started_mask =
            (1u16 << self.blueprint.pm_root_index) | (1u16 << self.blueprint.mm_root_index);
        let expected_ready_mask = 1u16 << self.blueprint.pm_root_index;
        if self.phase != BootMaterializerPhase::MmReadyFailureRootsFinalized
            || self.failed_generation_cleanup_receipt.is_some()
            || self.terminal_finalized_root_count != root_count
            || self.drafted_launch_count != 0
            || self.reserved_launch_count != 0
            || self.owned_address_space_count != 0
            || self.handback_count != 0
            || self.reserved_page_count != 0
            || self.reserved_mapping_count != 0
            || self.object_count != 0
            || self.rollback_released_objects != requirements.memory_objects
            || self.rollback_released_mappings != requirements.mapping_records
            || self.rollback_released_pages != requirements.resident_pages()
            || self.rollback_released_root_launches != self.blueprint.root_count
            || self.rollback_released_address_spaces != self.blueprint.root_count
            || self.root_address_spaces.iter().any(Option::is_some)
            || self
                .mapping_phases
                .iter()
                .any(|phase| *phase != BootMappingJournalPhase::Empty)
            || self
                .page_phases
                .iter()
                .any(|phase| *phase != BootPageJournalPhase::Empty)
            || self.mapping_address_spaces.iter().any(Option::is_some)
            || self.mapping_records.iter().any(Option::is_some)
            || self.page_locations.iter().any(Option::is_some)
            || self.resident_claims.iter().any(Option::is_some)
            || self.content_policies.iter().any(Option::is_some)
            || self.live_page_facts.iter().any(Option::is_some)
            || self.objects.iter().any(Option::is_some)
            || self.initial_handles.iter().any(Option::is_some)
            || self.prepared_initial_handle_count != requirements.initial_handle_slots as usize
        {
            return Err(BootMaterializerError::WrongPhase);
        }
        let health = ledger.health().ok_or(BootMaterializerError::WrongPhase)?;
        if ledger.phase() != BootGenerationPhase::Unhealthy
            || health.generation != self.generation
            || health.started_mask != expected_started_mask
            || health.ready_mask != expected_ready_mask
            || health.unhealthy
                != Some((
                    mm_root_index as u32,
                    BootGenerationUnhealthyReason::RootReadyFailed,
                ))
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let registry = self
            .object_registry_receipt
            .ok_or(BootMaterializerError::WrongPhase)?;
        if registry.generation() != self.generation
            || registry.bundle_digest() != self.blueprint.bundle_digest
            || registry.object_count() != requirements.memory_objects
            || registry.root_count() != self.blueprint.root_count
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        let handoff_release = self
            .failed_handoff_release
            .ok_or(BootMaterializerError::WrongPhase)?;
        handoff
            .validate_failed_release(handoff_release)
            .map_err(BootMaterializerError::AuthorityRejected)?;
        let handoff_fact = handoff_release.fact();
        if handoff_fact.generation() != self.generation
            || handoff_fact.registry_snapshot_digest() != registry.registry_digest()
            || digest_is_zero(&handoff_fact.failure_digest())
        {
            return Err(BootMaterializerError::WrongTransaction);
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(FAILED_GENERATION_CLEANUP_DIGEST_DOMAIN);
        hasher.update(&self.generation.raw().to_le_bytes());
        hasher.update(&self.blueprint.bundle_digest);
        hasher.update(&self.source_lease_epoch.to_le_bytes());
        hasher.update(&boot_root_mask(self.blueprint.root_count).to_le_bytes());
        hasher.update(&health.started_mask.to_le_bytes());
        hasher.update(&health.ready_mask.to_le_bytes());
        hasher.update(&(mm_root_index as u32).to_le_bytes());
        hasher.update(&[BootGenerationUnhealthyReason::RootReadyFailed as u8]);
        hasher.update(&self.rollback_released_objects.to_le_bytes());
        hasher.update(&self.rollback_released_mappings.to_le_bytes());
        hasher.update(&self.rollback_released_pages.to_le_bytes());
        hasher.update(&self.rollback_released_root_launches.to_le_bytes());
        hasher.update(&self.rollback_released_address_spaces.to_le_bytes());
        hasher.update(&self.rollback_digest_state);
        hash_object_registry_receipt(&mut hasher, registry);

        let mut observed_handoff_count = 0usize;
        for root_index in 0..root_count {
            let root = self
                .blueprint
                .root(root_index)
                .ok_or(BootMaterializerError::WrongRoot)?;
            let resident_root = ledger
                .root_materialization_receipt(root_index)
                .map_err(BootMaterializerError::LedgerRejected)?;
            let termination = ledger
                .root_termination_fact(resident_root.process())
                .map_err(BootMaterializerError::LedgerRejected)?
                .ok_or(BootMaterializerError::WrongTransaction)?;
            let completion = lifecycle
                .completion_record(resident_root.process())
                .map_err(BootMaterializerError::AuthorityRejected)?;
            let object_receipt =
                self.root_receipts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let scope = self.root_scopes[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let context =
                self.root_contexts[root_index].ok_or(BootMaterializerError::WrongPhase)?;
            let layout_digest = self.root_layout_digests[root_index]
                .filter(|digest| !digest_is_zero(digest))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let seal_digest = self.root_seal_digests[root_index]
                .filter(|digest| !digest_is_zero(digest))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let initial_table = self.root_initial_handle_snapshots[root_index]
                .filter(|snapshot| !digest_is_zero(&snapshot.bytes()))
                .ok_or(BootMaterializerError::WrongPhase)?;
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                resident_root.address_space().slot,
                resident_root.address_space().generation,
            )
            .ok_or(BootMaterializerError::WrongTransaction)?;
            if resident_root.generation() != self.generation
                || resident_root.root_index() as usize != root_index
                || resident_root.role() != root.role
                || resident_root.expected_context() != context
                || resident_root.prepared_lifecycle_epoch() != termination.lifecycle_epoch
                || resident_root.final_layout_digest() != seal_digest
                || resident_root.initial_handle_table() != initial_table
                || object_receipt.generation != self.generation
                || object_receipt.root_index as usize != root_index
                || object_receipt.role != root.role
                || object_receipt.security_scope != scope
                || termination.process != resident_root.process()
                || termination.address_space != Some(resident_root.address_space())
                || termination.context != Some(context)
                || completion.termination != termination
                || completion.process != resident_root.process()
                || completion.exit != termination.exit
                || completion.finalized.process != resident_root.process()
                || completion.finalized.exit != termination.exit
                || !completion.handle_reclaimed
                || !completion.address_space_reclaimed
                || lifecycle.address_space_phase(space) != Ok(AddressSpacePhase::Reclaimed)
            {
                return Err(BootMaterializerError::WrongTransaction);
            }

            hasher.update(&(root_index as u32).to_le_bytes());
            hasher.update(&resident_root.materialization_digest());
            hash_root_object_receipt(&mut hasher, object_receipt);
            hash_context(&mut hasher, context);
            hasher.update(&layout_digest);
            hasher.update(&seal_digest);
            hasher.update(&initial_table.bytes());
            hash_completion_record(&mut hasher, completion);
            for handle_index in 0..MAX_INITIAL_HANDLE_ENTRIES {
                let object = self.initial_handle_objects
                    [initial_handle_journal_index(root_index, handle_index)];
                if handle_index < root.initial_handle_count as usize {
                    let object = object.ok_or(BootMaterializerError::WrongPhase)?;
                    hash_object_ref(&mut hasher, object);
                    observed_handoff_count +=
                        usize::from(object.kind == HandleType::BootMemoryHandoff);
                    if object.kind == HandleType::Endpoint
                        && !self.endpoint_journal[..self.endpoint_count]
                            .iter()
                            .flatten()
                            .any(|entry| entry.endpoint == object)
                    {
                        return Err(BootMaterializerError::WrongTransaction);
                    }
                } else if object.is_some() {
                    return Err(BootMaterializerError::WrongPhase);
                }
            }
        }
        if self.root_contexts[root_count..].iter().any(Option::is_some)
            || self.root_receipts[root_count..].iter().any(Option::is_some)
            || self.root_scopes[root_count..].iter().any(Option::is_some)
            || self.root_layout_digests[root_count..]
                .iter()
                .any(Option::is_some)
            || self.root_seal_digests[root_count..]
                .iter()
                .any(Option::is_some)
            || self.root_initial_handle_snapshots[root_count..]
                .iter()
                .any(Option::is_some)
            || observed_handoff_count != 1
            || self.endpoint_count != requirements.endpoint_objects as usize
            || self.endpoint_journal[..self.endpoint_count]
                .iter()
                .any(Option::is_none)
            || self.endpoint_journal[self.endpoint_count..]
                .iter()
                .any(Option::is_some)
            || self.endpoint_journal[..self.endpoint_count]
                .iter()
                .flatten()
                .any(|entry| !self.initial_handle_objects.contains(&Some(entry.endpoint)))
        {
            return Err(BootMaterializerError::WrongTransaction);
        }
        hash_object_ref(&mut hasher, handoff_release.object());
        hash_start_fact(&mut hasher, handoff_fact.start());
        hasher.update(&handoff_fact.mm_role().raw().to_le_bytes());
        hasher.update(&handoff_fact.initial_handle_table().bytes());
        hasher.update(&handoff_fact.registry_snapshot_digest());
        hasher.update(&handoff_fact.failure_digest());
        let cleanup_digest = *hasher.finalize().as_bytes();
        assert!(!digest_is_zero(&cleanup_digest));
        let receipt = BootFailedGenerationCleanupReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            source_lease_epoch: self.source_lease_epoch,
            root_mask: boot_root_mask(self.blueprint.root_count),
            failed_handoff: handoff_release.object(),
            failure_digest: handoff_fact.failure_digest(),
            released_objects: self.rollback_released_objects,
            released_mappings: self.rollback_released_mappings,
            released_pages: self.rollback_released_pages,
            released_root_launches: self.rollback_released_root_launches,
            released_address_spaces: self.rollback_released_address_spaces,
            cleanup_digest,
        };
        self.commit_retire_after_failed_generation(receipt);
        Ok(receipt)
    }

    /// Infallible shadow scrub after the complete failed-generation audit. Every move-only token
    /// was consumed by earlier substages; this only removes stale identity/history copies before
    /// publishing Retired and retaining the opaque exact-retry receipt.
    fn commit_retire_after_failed_generation(
        &mut self,
        receipt: BootFailedGenerationCleanupReceipt,
    ) {
        assert_eq!(
            self.phase,
            BootMaterializerPhase::MmReadyFailureRootsFinalized
        );
        for slot in &mut self.root_launch_capacity {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.root_launch_drafts {
            *slot = MaybeUninit::uninit();
        }
        for slot in &mut self.root_start_failed_handbacks {
            *slot = MaybeUninit::uninit();
        }
        self.root_contexts.fill(None);
        self.root_address_spaces.fill(None);
        self.root_layout_digests.fill(None);
        self.root_layout_generations.fill(None);
        self.root_initial_sp_offsets.fill(None);
        self.root_entropy_quality.fill(None);
        self.root_layout_seals.fill(None);
        self.root_seal_digests.fill(None);
        for deadlines in &mut self.root_initial_handle_deadlines {
            deadlines.fill(None);
        }
        self.clear_initial_handle_journal();

        self.mapping_phases.fill(BootMappingJournalPhase::Empty);
        self.mapping_address_spaces.fill(None);
        self.mapping_records.fill(None);
        self.page_phases.fill(BootPageJournalPhase::Empty);
        self.page_locations.fill(None);
        self.resident_claims.fill(None);
        self.content_policies.fill(None);
        self.live_page_facts.fill(None);
        self.objects.fill(None);
        self.root_scopes.fill(None);
        self.root_receipts.fill(None);
        self.object_registry_receipt = None;

        self.owned_address_space_count = 0;
        self.reserved_launch_count = 0;
        self.drafted_launch_count = 0;
        self.handback_count = 0;
        self.terminal_finalized_root_count = 0;
        self.failed_handoff_release = None;
        self.reserved_mapping_count = 0;
        self.reserved_page_count = 0;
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
        self.failed_generation_cleanup_receipt = Some(receipt);
        self.phase = BootMaterializerPhase::Retired;
    }

    /// Abort the effect-free published rollback reservation prefix. Resident release plans do
    /// not mutate their authority; VM and lifecycle reservations are returned in strict reverse
    /// order, restoring the exact PagesPublished state.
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
        gateway: &mut G,
        resident: &mut ResidentPageAuthority<RESIDENTS, ATTACHMENTS>,
    ) -> Result<BootMaterializerRollbackReceipt, BootMaterializerError> {
        if matches!(
            self.phase,
            BootMaterializerPhase::PagesPublished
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
                    let scrub = match gateway.scrub_backing(BootScrubRequest {
                        page: page.page(),
                        backing_operation: page.backing_operation(),
                    }) {
                        Ok(receipt) => receipt,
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
                    let scrub = match gateway.scrub_backing(BootScrubRequest {
                        page: fact.page().resident_id(),
                        backing_operation: fact.backing_operation(),
                    }) {
                        Ok(receipt) => receipt,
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

    fn require_transaction(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        let source_lease = transaction
            .source_lease()
            .map_err(|_| BootMaterializerError::WrongTransaction)?;
        if transaction.generation() != self.generation
            || transaction.blueprint() != self.blueprint
            || source_lease.boot_attempt() != self.source_boot_attempt
            || source_lease.physical_slot_generation() != self.source_physical_slot_generation
            || source_lease.source_lease_epoch() != self.source_lease_epoch
        {
            Err(BootMaterializerError::WrongTransaction)
        } else {
            Ok(())
        }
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
        || context.workspace.raw() != root.execution_context.system_workspace_id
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
        },
        charge_owner: object.charge_owner,
        read: object.read,
        write: object.write,
        execute: object.execute,
        content_sealed: object.kind == MappingObjectKind::SealedPackage,
        base: object.base,
        size: object.size,
        initial_population: InitialMappingPopulation::FullyMapped,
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
                .map_err(|_| BootMaterializerError::CapacityExceeded)
        }
        _ => {}
    }
    if payload_words > BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS {
        return Err(BootMaterializerError::CapacityExceeded);
    }
    let mut payload = [0u64; BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
    encode(&mut payload[..payload_words])?;
    payload
        .get(field - BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS)
        .copied()
        .ok_or(BootMaterializerError::CapacityExceeded)
}

fn encode_boot_memory_import_header(
    snapshot: &BootMemoryImportSnapshot<'_>,
    logical_words: usize,
    output: &mut [u64; BOOT_MEMORY_IMPORT_HEADER_WORDS],
) -> Result<(), BootMaterializerError> {
    let root_count = u32::try_from(snapshot.root_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    let object_count = u32::try_from(snapshot.object_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    let page_count = u32::try_from(snapshot.resident_page_count())
        .map_err(|_| BootMaterializerError::CapacityExceeded)?;
    output[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
    output[1] = u64::from(BOOT_MEMORY_IMPORT_STREAM_REVISION);
    output[2] =
        u64::try_from(logical_words).map_err(|_| BootMaterializerError::CapacityExceeded)?;
    output[3] = pack_u32(root_count, object_count);
    output[4] = pack_u32(page_count, 0);
    output[5] = snapshot.generation.raw();
    output[6] = snapshot.source_lease_epoch;
    put_digest_words(output, 7, snapshot.bundle_digest)?;
    output[11] = pack_u32(
        snapshot.registry.next_object_slot(),
        snapshot.registry.object_slot_generation_high_water(),
    );
    output[12] = snapshot.registry.next_mapping_id();
    output[13] = snapshot.registry.next_security_scope_id();
    put_digest_words(output, 14, snapshot.registry.registry_digest())?;
    put_digest_words(output, 18, snapshot.transfer_digest)?;
    put_object_ref_words(output, 22, snapshot.mm_start.process)?;
    put_object_ref_words(output, 24, snapshot.mm_start.thread)?;
    output[26] = snapshot.mm_start.launch.raw();
    output[27] = snapshot.mm_start.lifecycle_epoch.raw();
    put_digest_words(
        output,
        28,
        *snapshot.mm_start.initial_grant_digest.as_bytes(),
    )?;
    put_digest_words(output, 32, snapshot.mm_start.initial_layout_seal_digest)?;
    output[36] = pack_identity(
        snapshot.mm_start.address_space.slot,
        snapshot.mm_start.address_space.generation,
    );
    output[37] = match snapshot.mm_start.issuer {
        crate::lifecycle::PermitIssuer::BootServiceSet { generation } => generation.raw(),
        crate::lifecycle::PermitIssuer::Assembler { .. } => {
            return Err(BootMaterializerError::InvalidContext)
        }
    };
    let (subject_generation, subject_role) = boot_subject(snapshot.mm_start.context.subject)?;
    output[38] = subject_generation;
    output[39] = subject_role;
    output[40] = snapshot.mm_start.context.workspace.raw();
    output[41] = snapshot.mm_start.context.package_instance.raw();
    put_object_ref_words(output, 42, snapshot.mm_start.context.process)?;
    output[44] = u64::from(snapshot.mm_start.abi_revision);
    output[45] = snapshot.mm_start.start_commit_sequence;
    put_object_ref_words(output, 46, snapshot.handoff_object)?;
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
    put_object_ref_words(output, 2, root.process)?;
    put_object_ref_words(output, 4, root.thread)?;
    output[6] = pack_identity(root.address_space.slot, root.address_space.generation);
    output[7] = root.lifecycle_epoch.raw();
    let (subject_generation, subject_role) = boot_subject(root.context.subject)?;
    output[8] = subject_generation;
    output[9] = subject_role;
    output[10] = root.context.workspace.raw();
    output[11] = root.context.package_instance.raw();
    put_object_ref_words(output, 12, root.context.process)?;
    put_digest_words(output, 14, root.placement_digest)?;
    output[18] = root.initial_layout_seal.generation;
    output[19] = root.initial_layout_seal.launch_operation.raw();
    output[20] = root.initial_layout_seal.assembly_revision.raw();
    put_digest_words(output, 21, root.initial_layout_seal.mapping_set_digest)?;
    match root.initial_layout_seal.pager {
        InitialPagerMode::BootWired { generation, role } => {
            output[25] = 1;
            output[26] = generation.raw();
            output[27] = role.raw();
        }
        InitialPagerMode::ServicePager(_) => return Err(BootMaterializerError::InvalidLayout),
    }
    output[28] = u64::from(root.initial_layout_seal.startup_abi_revision);
    output[29] = root
        .initial_layout_seal
        .startup_mapping
        .map(MappingId::raw)
        .unwrap_or(0);
    output[30] = pack_u32(
        root.initial_layout_seal.startup_data_offset,
        root.initial_layout_seal.startup_data_bytes,
    );
    output[31] = root
        .initial_layout_seal
        .env_mapping
        .map(MappingId::raw)
        .unwrap_or(0);
    output[32] = pack_u32(
        root.initial_layout_seal.layout_generation,
        root.initial_layout_seal.entropy_quality,
    );
    put_digest_words(output, 33, root.initial_layout_seal_digest)?;
    put_digest_words(output, 37, root.initial_handle_table.bytes())?;
    output[41] = root.security_scope.raw();
    output[42] = pack_u32(root.first_object_slot, root.object_count);
    put_digest_words(output, 43, root.object_set_digest)?;
    put_object_ref_words(output, 47, root.launch_authority)?;
    output[49] = root.launch_operation.raw();
    put_object_ref_words(output, 50, root.start_permit)?;
    put_digest_words(output, 52, root.root_input_digest)?;
    output[56] = root.resident_pages;
    output[57] = root.resident_attachments;
    put_digest_words(output, 58, root.materialization_digest)?;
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
    let population = match mapping.initial_population {
        InitialMappingPopulation::FullyMapped => 0,
        InitialMappingPopulation::DownwardStack { committed_size } => {
            output[41] = committed_size;
            1
        }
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
        ExecutionSubject::User(_) => Err(BootMaterializerError::InvalidContext),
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

fn put_object_ref_words(
    output: &mut [u64],
    start: usize,
    object: ObjectRef,
) -> Result<(), BootMaterializerError> {
    let words = output
        .get_mut(start..start + 2)
        .ok_or(BootMaterializerError::CapacityExceeded)?;
    words[0] = object.kind as u64;
    words[1] = pack_identity(object.slot, object.generation);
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
    bundle_digest: [u8; 32],
    objects: &[Option<BootMemoryObjectRecord>; OBJECTS],
    root_receipts: &[Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    root_count: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(OBJECT_REGISTRY_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
    hasher.update(&(object_count as u32).to_le_bytes());
    hasher.update(&root_count.to_le_bytes());
    hasher.update(&next_mapping_id.to_le_bytes());
    hasher.update(&next_security_scope_id.to_le_bytes());
    for record in objects.iter().take(object_count).flatten() {
        hash_record(&mut hasher, *record);
    }
    for receipt in root_receipts.iter().take(root_count as usize).flatten() {
        hasher.update(&receipt.root_index.to_le_bytes());
        hasher.update(&receipt.role.raw().to_le_bytes());
        hasher.update(&receipt.security_scope.raw().to_le_bytes());
        hasher.update(&receipt.first_object_slot.to_le_bytes());
        hasher.update(&receipt.object_count.to_le_bytes());
        hasher.update(&receipt.object_set_digest);
    }
    *hasher.finalize().as_bytes()
}

fn hash_materializer_provenance<const OBJECTS: usize, const PAGES: usize>(
    hasher: &mut blake3::Hasher,
    materializer: &BootRootMaterializer<OBJECTS, PAGES>,
) {
    hasher.update(&materializer.generation.raw().to_le_bytes());
    hasher.update(&materializer.blueprint.bundle_digest);
    hasher.update(&materializer.source_boot_attempt.to_le_bytes());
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
    hash_object_ref(hasher, draft.permit());
    hasher.update(&draft.address_space().slot.to_le_bytes());
    hasher.update(&draft.address_space().generation.to_le_bytes());
    hasher.update(&draft.lifecycle_epoch().raw().to_le_bytes());
    hash_context(hasher, draft.context());
}

fn hash_object_registry_receipt(hasher: &mut blake3::Hasher, receipt: BootObjectRegistryReceipt) {
    hasher.update(&receipt.generation.raw().to_le_bytes());
    hasher.update(&receipt.bundle_digest);
    hasher.update(&receipt.object_count.to_le_bytes());
    hasher.update(&receipt.root_count.to_le_bytes());
    hasher.update(&receipt.next_object_slot.to_le_bytes());
    hasher.update(&receipt.object_slot_generation_high_water.to_le_bytes());
    hasher.update(&receipt.next_mapping_id.to_le_bytes());
    hasher.update(&receipt.next_security_scope_id.to_le_bytes());
    hasher.update(&receipt.registry_digest);
}

fn hash_start_fact(hasher: &mut blake3::Hasher, fact: StartFact) {
    hash_object_ref(hasher, fact.process);
    hash_object_ref(hasher, fact.thread);
    hasher.update(&fact.launch.raw().to_le_bytes());
    hasher.update(&fact.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(fact.initial_grant_digest.as_bytes());
    hasher.update(&fact.initial_layout_seal_digest);
    hasher.update(&fact.address_space.slot.to_le_bytes());
    hasher.update(&fact.address_space.generation.to_le_bytes());
    match fact.issuer {
        crate::lifecycle::PermitIssuer::Assembler { assembly } => {
            hasher.update(&[0]);
            hasher.update(&assembly.raw().to_le_bytes());
        }
        crate::lifecycle::PermitIssuer::BootServiceSet { generation } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
        }
    }
    hash_context(hasher, fact.context);
    hasher.update(&fact.abi_revision.to_le_bytes());
    hasher.update(&fact.start_commit_sequence.to_le_bytes());
}

fn hash_completion_record(hasher: &mut blake3::Hasher, completion: CompletionRecord) {
    let termination = completion.termination;
    hash_object_ref(hasher, termination.process);
    hasher.update(&termination.exit.raw().to_le_bytes());
    hasher.update(&[match termination.cause {
        TerminationCause::ExitDeclared => 0,
        TerminationCause::StartFailed => 1,
        TerminationCause::InitializationFailed => 2,
        TerminationCause::Fault => 3,
        TerminationCause::Killed => 4,
    }]);
    hasher.update(&[match termination.actor {
        TerminationActor::ProcessSelf => 0,
        TerminationActor::Kernel => 1,
        TerminationActor::AuthorizedController => 2,
    }]);
    hasher.update(&termination.status.to_le_bytes());
    hasher.update(&termination.lifecycle_epoch.raw().to_le_bytes());
    if let Some(address_space) = termination.address_space {
        hasher.update(&[1]);
        hasher.update(&address_space.slot.to_le_bytes());
        hasher.update(&address_space.generation.to_le_bytes());
    } else {
        hasher.update(&[0]);
    }
    if let Some(context) = termination.context {
        hasher.update(&[1]);
        hash_context(hasher, context);
    } else {
        hasher.update(&[0]);
    }
    hasher.update(&[termination.attachment_count]);
    for attachment in termination.attachments {
        if let Some(object) = attachment {
            hasher.update(&[1]);
            hash_object_ref(hasher, object);
        } else {
            hasher.update(&[0]);
        }
    }
    hash_object_ref(hasher, completion.finalized.process);
    hasher.update(&completion.finalized.exit.raw().to_le_bytes());
    hasher.update(&[completion.finalized.threads_released]);
    hasher.update(&(completion.finalized.handles_closed as u64).to_le_bytes());
    hasher.update(&[
        completion.handle_reclaimed as u8,
        completion.address_space_reclaimed as u8,
        completion.ipc_reclaimed as u8,
        completion.device_reclaimed as u8,
    ]);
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
    match record.initial_population {
        InitialMappingPopulation::FullyMapped => {
            hasher.update(&[0]);
        }
        InitialMappingPopulation::DownwardStack { committed_size } => {
            hasher.update(&[1]);
            hasher.update(&committed_size.to_le_bytes());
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

fn rollback_digest_seed(generation: BootGenerationId, bundle_digest: [u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MATERIALIZER_ROLLBACK_DIGEST_DOMAIN);
    hasher.update(&generation.raw().to_le_bytes());
    hasher.update(&bundle_digest);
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
    hasher.update(&context.workspace.raw().to_le_bytes());
    hasher.update(&context.package_instance.raw().to_le_bytes());
    hash_object_ref(hasher, context.process);
}

fn hash_charge_owner(hasher: &mut blake3::Hasher, owner: ChargeOwner) {
    hash_subject(hasher, owner.subject);
    hasher.update(&owner.workspace.raw().to_le_bytes());
    hasher.update(&owner.package_instance.raw().to_le_bytes());
}

fn hash_subject(hasher: &mut blake3::Hasher, subject: ExecutionSubject) {
    match subject {
        ExecutionSubject::User(user) => {
            hasher.update(&[0]);
            hasher.update(&user.raw().to_le_bytes());
        }
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
    }
}

fn hash_object_ref(hasher: &mut blake3::Hasher, object: ObjectRef) {
    hasher.update(&(object.kind as u16).to_le_bytes());
    hasher.update(&object.slot.to_le_bytes());
    hasher.update(&object.generation.to_le_bytes());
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

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().fold(0u8, |acc, byte| acc | *byte) == 0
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
