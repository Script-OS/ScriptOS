//! SYSTEM MM's bounded, owned boot registry.
//!
//! The import window is only a temporary transport. This module copies the shared verifier's
//! compact owned records into the final MM container without heap allocation, retaining a slice or
//! constructing the maximum registry on the bootstrap stack.

// Cargo feature unification must not select a wire revision without its local admission path.
const _: () = assert!(
    shared::boot_memory_import::BOOT_MEMORY_IMPORT_STREAM_REVISION
        == if cfg!(feature = "c4-memory-import") {
            6
        } else {
            5
        },
    "select c4-memory-import on the consumer crate, not only on shared"
);

use layout_core::{LayoutError, LayoutGenerator, PlacedRegion, RegionKind, VirtualLayoutRegistry};
#[cfg(feature = "c4-memory-import")]
use shared::resource_policy::MemoryPageLimits;
use shared::{
    boot_memory_import::{
        BootMemoryImportBulkWindowRecord, BootMemoryImportIdentity, BootMemoryImportObjectRecord,
        BootMemoryImportPageRecord, BootMemoryImportRootRecord, BootMemoryImportStreamHeader,
        BootMemoryImportStreamView,
    },
    kernel_abi::{
        BulkBufferProfileKey, DmaWindowProfileKey, HandleType, RawHandle, ReceivedCallerIdentity,
        ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind,
        VirtualLayoutReservationId,
    },
    memory_service::{MmDeviceLayoutSpec, MmSystemMemoryOperations, MmSystemMemoryRequestId},
    system_boot::{MM_LAYOUT_REGIONS_PER_ROOT, MM_RUNTIME_LAYOUT_MAX_RESERVATIONS},
};
#[cfg(feature = "c4-memory-import")]
use shared::memory_service::MmSystemMemoryRequest;

#[cfg(feature = "c4-memory-import")]
#[path = "mm_registry_anonymous.rs"]
mod anonymous;
#[cfg(feature = "c4-memory-import")]
pub use anonymous::{MmAnonymousMemoryObject, MmAnonymousOperation, MmAnonymousOperationState};
#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
#[path = "mm_registry_ordinary.rs"]
mod ordinary;
#[cfg(feature = "c4-memory-import")]
#[path = "mm_registry_source.rs"]
mod source;
#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
pub use ordinary::MmOrdinaryOperation;
#[cfg(feature = "c4-memory-import")]
pub use source::MmSourceFactoryOperation;

/// M1 SYSTEM MM policy: each independently mapped device window keeps one unmapped page on both
/// sides. Drivers cannot weaken this policy through the request payload.
pub const MM_DEVICE_LAYOUT_GUARD_BYTES: u64 = layout_core::PAGE_SIZE;
/// Ordinary bulk provider projections reserve the same permanent one-page isolation guards. The
/// invocation-lifetime MappingRecord covers only the middle data range.
pub const MM_BULK_BUFFER_LAYOUT_GUARD_BYTES: u64 = layout_core::PAGE_SIZE;

const MM_DEGRADED_LAYOUT_DOMAIN: &[u8] = b"ScriptOS/MMDeviceLayoutDegraded/v1\0";
const MM_DEGRADED_BULK_LAYOUT_DOMAIN: &[u8] = b"ScriptOS/MMBulkBufferLayoutDegraded/v1\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmBootRegistryError {
    CapacityExceeded,
    InvalidRecord,
    WrongPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmBootRegistryPhase {
    Vacant,
    Candidate,
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmRuntimeLayoutError {
    NotActive,
    CapacityExceeded,
    InvalidRequest,
    UnauthorizedCaller,
    StaleRequest,
    StaleReservation,
    WrongPhase,
}

/// Monotonic SYSTEM MM-local identity for one projection attempt. It is audit/correlation state,
/// not a caller-selected id and not a capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmLayoutOperationId(u64);

impl MmLayoutOperationId {
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Exact kernel-minted caller facts retained by SYSTEM MM for one driver layout lifecycle.
/// This is an authorization audit fact, not a capability and not caller-constructible input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSystemMemoryRequester {
    process: BootMemoryImportIdentity,
    boot_generation: u64,
    root_role: u64,
    workspace: u64,
    workspace_generation: u32,
    package_instance: u64,
    /// Zero for imported roots; otherwise the exact checked ordinary assembly.
    assembly_revision: u64,
}

#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MmOrdinaryLayoutTarget {
    assembly_revision: u64,
    package_instance: u64,
    workspace: u64,
    workspace_generation: u32,
    transferred: bool,
    checked_source: shared::caller_source::CallerSource,
    user: Option<u64>,
    entry:shared::startup_abi::EntryContractId,
}

/// Exact active-registry projection selected by one authenticated AcquireBulk request. It carries
/// no reservation, Buffer or mapping authority; SYSTEM MM must still choose provider placement
/// and present the complete tuple to MemoryControl.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmBulkBufferWindowTarget {
    requester: MmSystemMemoryRequester,
    owner_address_space: BootMemoryImportIdentity,
    owner: MmBulkBufferWindowOwner,
    provider: MmBulkProviderPlacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MmBulkBufferWindowOwner {
    Imported {
        mapping: BootMemoryImportObjectRecord,
        profile: BootMemoryImportBulkWindowRecord,
    },
    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    Ordinary {
        window: MmOrdinaryBulkWindow,
    },
}

#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MmOrdinaryBulkWindow {
    pub(super) policy: shared::boot_policy::MachineOrdinaryBulkWindowPolicyProfile,
    pub(super) provider: crate::mm_ordinary_input::CheckedBulkProvider,
    pub(super) mapping_id: u64,
    pub(super) gva: u64,
    pub(super) bytes: u64,
    pub(super) anonymous_source: Option<MmAnonymousBulkSource>,
}

/// Exact committed Preserve identity backing a consumed anonymous bulk publication.
/// This is kept inside the existing bulk target and does not create another registry.
#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MmAnonymousBulkSource {
    pub(super) requester: MmSystemMemoryRequester,
    pub(super) reservation: VirtualLayoutReservationId,
    pub(super) operation: MmLayoutOperationId,
    pub(super) object: MmAnonymousMemoryObject,
    pub(super) address_space: BootMemoryImportIdentity,
    pub(super) mapping_epoch: u32,
    pub(super) gva: u64,
    pub(super) length: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MmBulkProviderPlacement {
    layout_index: usize,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
    window_start: u64,
    window_end: u64,
}

impl MmBulkBufferWindowTarget {
    pub const fn requester(self) -> MmSystemMemoryRequester { self.requester }
    pub const fn owner_address_space(self) -> BootMemoryImportIdentity { self.owner_address_space }

    pub const fn owner_gva(self) -> u64 {
        match self.owner {
            MmBulkBufferWindowOwner::Imported { mapping, .. } => mapping.base,
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            MmBulkBufferWindowOwner::Ordinary { window, .. } => window.gva,
        }
    }

    pub const fn length(self) -> u64 {
        match self.owner {
            MmBulkBufferWindowOwner::Imported { mapping, .. } => mapping.size,
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            MmBulkBufferWindowOwner::Ordinary { window, .. } => window.bytes,
        }
    }

    pub const fn profile_key(self) -> u64 {
        match self.owner {
            MmBulkBufferWindowOwner::Imported { profile, .. } => profile.profile_key,
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            MmBulkBufferWindowOwner::Ordinary { window, .. } => window.policy.profile_key.raw(),
        }
    }

    pub const fn imported_profile(self) -> Option<BootMemoryImportBulkWindowRecord> {
        match self.owner {
            MmBulkBufferWindowOwner::Imported { profile, .. } => Some(profile),
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            MmBulkBufferWindowOwner::Ordinary { .. } => None,
        }
    }

    const fn provider_placement(self) -> MmBulkProviderPlacement { self.provider }

}

impl MmSystemMemoryRequester {
    pub const fn process(self) -> BootMemoryImportIdentity {
        self.process
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn root_role(self) -> u64 {
        self.root_role
    }

    pub const fn workspace(self) -> u64 {
        self.workspace
    }

    pub const fn workspace_generation(self) -> u32 {
        self.workspace_generation
    }

    pub const fn package_instance(self) -> u64 {
        self.package_instance
    }
}

/// Result of admitting or replaying one authenticated runtime layout request.
#[derive(Debug, PartialEq, Eq)]
pub enum MmRuntimeLayoutReserveDecision {
    Project(PreparedMmRuntimeLayoutProjection),
    Ready(MmRuntimeLayoutReservation),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MmRuntimeLayoutPurpose {
    Device(MmDeviceLayoutSpec),
    #[cfg(feature = "c4-memory-import")]
    Anonymous(MmAnonymousMemoryObject),
    BulkBuffer {
        target: MmBulkBufferWindowTarget,
        buffer: Option<RawHandle>,
    },
}

/// SYSTEM MM's complete local fact for one post-import runtime layout reservation.
///
/// Returning this value only reveals a registry fact. The opaque reservation id becomes usable by
/// a consumer only after the service has authenticated the request/target relationship and
/// completed the purpose-specific kernel projection transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmRuntimeLayoutReservation {
    id: VirtualLayoutReservationId,
    operation: MmLayoutOperationId,
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequestId,
    previous_request_high_water: u64,
    boot_generation: u64,
    request_address_space: BootMemoryImportIdentity,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
    region: PlacedRegion,
    purpose: MmRuntimeLayoutPurpose,
    entropy_quality: u32,
    entropy_binding_digest: [u8; 32],
}

impl MmRuntimeLayoutReservation {
    pub const fn id(self) -> VirtualLayoutReservationId {
        self.id
    }

    pub const fn operation(self) -> MmLayoutOperationId {
        self.operation
    }

    pub const fn requester(self) -> MmSystemMemoryRequester {
        self.requester
    }

    pub const fn request(self) -> MmSystemMemoryRequestId {
        self.request
    }

    pub const fn boot_generation(self) -> u64 {
        self.boot_generation
    }

    pub const fn address_space(self) -> BootMemoryImportIdentity {
        self.address_space
    }

    pub const fn layout_generation(self) -> u32 {
        self.layout_generation
    }

    pub const fn region(self) -> PlacedRegion {
        self.region
    }

    pub const fn request_address_space(self) -> BootMemoryImportIdentity {
        self.request_address_space
    }

    pub const fn device_spec(self) -> Option<MmDeviceLayoutSpec> {
        match self.purpose {
            MmRuntimeLayoutPurpose::Device(spec) => Some(spec),
            MmRuntimeLayoutPurpose::BulkBuffer { .. } => None,
            #[cfg(feature = "c4-memory-import")]
            MmRuntimeLayoutPurpose::Anonymous(_) => None,
        }
    }

    pub const fn device_writable(self) -> Option<bool> {
        match self.purpose {
            MmRuntimeLayoutPurpose::Device(spec) => Some(spec.writable()),
            MmRuntimeLayoutPurpose::BulkBuffer { .. } => None,
            #[cfg(feature = "c4-memory-import")]
            MmRuntimeLayoutPurpose::Anonymous(_) => None,
        }
    }

    pub const fn bulk_buffer_target(self) -> Option<MmBulkBufferWindowTarget> {
        match self.purpose {
            MmRuntimeLayoutPurpose::BulkBuffer { target, .. } => Some(target),
            MmRuntimeLayoutPurpose::Device(_) => None,
            #[cfg(feature = "c4-memory-import")]
            MmRuntimeLayoutPurpose::Anonymous(_) => None,
        }
    }

    pub const fn bulk_buffer_handle(self) -> Option<RawHandle> {
        match self.purpose {
            MmRuntimeLayoutPurpose::BulkBuffer { buffer, .. } => buffer,
            MmRuntimeLayoutPurpose::Device(_) => None,
            #[cfg(feature = "c4-memory-import")]
            MmRuntimeLayoutPurpose::Anonymous(_) => None,
        }
    }

    /// Zero means the reservation was deliberately placed in `DegradedNoEntropy` mode. It never
    /// claims ASLR unpredictability merely because the selected GVA varies across domains.
    pub const fn entropy_quality(self) -> u32 {
        self.entropy_quality
    }

    pub const fn entropy_binding_digest(self) -> [u8; 32] {
        self.entropy_binding_digest
    }
}

/// Linear local token retained while the caller projects the exact reservation through
/// MemoryControl. A definitive pre-mutation kernel failure may abort it; an ambiguous result must
/// retry/reconcile the same token.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a prepared MM layout projection must commit or abort after the kernel result"]
pub struct PreparedMmRuntimeLayoutProjection {
    record: MmRuntimeLayoutReservation,
}

impl PreparedMmRuntimeLayoutProjection {
    pub const fn record(&self) -> MmRuntimeLayoutReservation {
        self.record
    }
}

/// Linear local token created only after trusted MemoryControl observation proves that the kernel
/// projection reached `Released`. It has no abort edge: failed acknowledgements retry exactly.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a prepared MM layout release must commit after the kernel acknowledgement"]
pub struct PreparedMmRuntimeLayoutRelease {
    record: MmRuntimeLayoutReservation,
}

/// One authenticated request for a boot-resident DMA profile. The kernel remains the sole
/// authority for the pin, Buffer and original source grant; MM retains only request admission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MmPinnedDmaAdmission {
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequestId,
    profile_key: DmaWindowProfileKey,
    published: bool,
}

#[derive(Debug, PartialEq, Eq)]
#[must_use = "a pinned DMA admission must be committed only after kernel publication succeeds"]
pub struct PreparedMmPinnedDmaPublication {
    root_index: usize,
    slot_index: usize,
    admission: MmPinnedDmaAdmission,
    address_space: BootMemoryImportIdentity,
}

impl PreparedMmPinnedDmaPublication {
    pub const fn requester(&self) -> MmSystemMemoryRequester {
        self.admission.requester
    }

    pub const fn request(&self) -> MmSystemMemoryRequestId {
        self.admission.request
    }

    pub const fn profile_key(&self) -> DmaWindowProfileKey {
        self.admission.profile_key
    }

    pub const fn address_space(&self) -> BootMemoryImportIdentity {
        self.address_space
    }
}

impl PreparedMmRuntimeLayoutRelease {
    pub const fn record(&self) -> MmRuntimeLayoutReservation {
        self.record
    }
}

enum MmRuntimeLayoutSlot {
    Vacant {
        next_generation: u32,
    },
    Projecting(MmRuntimeLayoutReservation),
    Reserved(MmRuntimeLayoutReservation),
    ReleasePending(MmRuntimeLayoutReservation),
    // A cache Source has no AS placement. It shares this original business journal and ID
    // namespace with layout operations, but never manufactures a PlacedRegion or AS GVA.
    #[cfg(feature = "c4-memory-import")]
    Source(MmSourceFactoryOperation),
    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    Ordinary(ordinary::MmOrdinaryOperation),
    Retired,
}

impl MmRuntimeLayoutSlot {
    fn legacy_projection(&self) -> Option<Self> {
        Some(match self {
            Self::Vacant { next_generation } => Self::Vacant {
                next_generation: *next_generation,
            },
            Self::Projecting(record) => Self::Projecting(*record),
            Self::Reserved(record) => Self::Reserved(*record),
            Self::ReleasePending(record) => Self::ReleasePending(*record),
            #[cfg(feature = "c4-memory-import")]
            Self::Source(record) => Self::Source(*record),
            Self::Retired => Self::Retired,
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            Self::Ordinary(_) => return None,
        })
    }
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// SYSTEM MM's authority-owned layout index for one exact imported AddressSpace generation.
///
/// `layout-core` supplies only the bounded mechanism storage. The identities, approved window and
/// imported initial records remain facts of this SYSTEM MM container; a `PlacedRegion` returned by
/// observation is not a capability and cannot authorize a kernel projection.
pub struct MmAddressSpaceLayout {
    root_index: Option<u32>,
    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    ordinary_target: Option<MmOrdinaryLayoutTarget>,
    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    ordinary_bulk_windows: [Option<MmOrdinaryBulkWindow>; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    ordinary_memory_profile: Option<shared::boot_policy::MachineOrdinaryMemoryPolicyProfile>,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
    window_start: u64,
    window_end: u64,
    initial_region_count: usize,
    requester: Option<MmSystemMemoryRequester>,
    request_high_water: u64,
    retryable_abort: Option<MmRuntimeLayoutReservation>,
    pinned_dma: [Option<MmPinnedDmaAdmission>; shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS],
    regions: VirtualLayoutRegistry<MM_LAYOUT_REGIONS_PER_ROOT>,
    #[cfg(feature = "c4-memory-import")]
    memory_usage: MemoryPageLimits,
    #[cfg(feature = "c4-memory-import")]
    memory_limits: MemoryPageLimits,
    #[cfg(feature = "c4-memory-import")]
    initial_memory_usage: MemoryPageLimits,
    #[cfg(feature = "c4-memory-import")]
    lifecycle_epoch: Option<u64>,
}

impl MmAddressSpaceLayout {
    fn from_root(root: BootMemoryImportRootRecord) -> Self {
        Self {
            root_index: Some(root.root_index),
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            ordinary_target: None,
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            ordinary_bulk_windows: [None; shared::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES],
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            ordinary_memory_profile: None,
            address_space: root.address_space,
            layout_generation: root.layout_generation,
            window_start: root.layout_window_start,
            window_end: root.layout_window_end,
            initial_region_count: 0,
            requester: None,
            request_high_water: 0,
            retryable_abort: None,
            pinned_dma: [None; shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS],
            regions: VirtualLayoutRegistry::new(),
            #[cfg(feature = "c4-memory-import")]
            memory_usage: MemoryPageLimits {
                virtual_pages: 0,
                preserve_pages: 0,
                resident_pages: 0,
            },
            #[cfg(feature = "c4-memory-import")]
            memory_limits: root.memory_limits,
            #[cfg(feature = "c4-memory-import")]
            initial_memory_usage: MemoryPageLimits { virtual_pages: 0, preserve_pages: 0, resident_pages: 0 },
            #[cfg(feature = "c4-memory-import")]
            lifecycle_epoch: None,
        }
    }

    fn seed_initial(
        &mut self,
        object: BootMemoryImportObjectRecord,
    ) -> Result<(), MmBootRegistryError> {
        if Some(object.root_index) != self.root_index
            || object.address_space != self.address_space
            || object.mapping_generation != self.layout_generation
        {
            return Err(MmBootRegistryError::InvalidRecord);
        }
        self.regions
            .reserve_exact(
                region_kind(object),
                object.base,
                object.size,
                object.alignment,
                object.guard_low_size,
                object.guard_high_size,
                self.window_start,
                self.window_end,
            )
            .map_err(mm_layout_error)?;
        self.initial_region_count += 1;
        Ok(())
    }

    pub const fn root_index(&self) -> Option<u32> {
        self.root_index
    }

    pub const fn address_space(&self) -> BootMemoryImportIdentity {
        self.address_space
    }

    pub const fn layout_generation(&self) -> u32 {
        self.layout_generation
    }

    pub const fn window(&self) -> (u64, u64) {
        (self.window_start, self.window_end)
    }

    pub const fn initial_region_count(&self) -> usize {
        self.initial_region_count
    }

    pub fn regions(&self) -> impl Iterator<Item = PlacedRegion> + '_ {
        self.regions.regions()
    }
}

/// The final generation-local registry container owned by SYSTEM MM.
///
/// `stage` performs all fallible extraction before touching the initialized prefixes. Once the
/// phase reaches `Candidate`, ordinary Ready errors must retain these exact bytes and retry the
/// same Ready request; only the authorized process/generation teardown may destroy the container.
pub struct MmBootRegistry<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize> {
    phase: MmBootRegistryPhase,
    header: Option<BootMemoryImportStreamHeader>,
    roots: [Option<BootMemoryImportRootRecord>; ROOTS],
    objects: [Option<BootMemoryImportObjectRecord>; OBJECTS],
    pages: [Option<BootMemoryImportPageRecord>; PAGES],
    bulk_windows: [Option<BootMemoryImportBulkWindowRecord>; OBJECTS],
    layouts: [Option<MmAddressSpaceLayout>; MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
    runtime_layouts: [MmRuntimeLayoutSlot; MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
    #[cfg(feature = "c4-memory-import")]
    source_recovery_cursor: usize,
    last_runtime_releases: [Option<MmRuntimeLayoutReservation>; MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
    next_layout_operation: u64,
    #[cfg(feature = "c4-memory-import")]
    anonymous_operations:
        [Option<MmAnonymousOperation>; anonymous::MM_ANONYMOUS_OPERATION_CAPACITY],
    #[cfg(feature = "c4-memory-import")]
    next_memory_object_slot: u32,
    #[cfg(feature = "c4-memory-import")]
    next_mapping_id: u64,
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize>
    MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    pub const fn new() -> Self {
        Self {
            phase: MmBootRegistryPhase::Vacant,
            header: None,
            roots: [None; ROOTS],
            objects: [None; OBJECTS],
            pages: [None; PAGES],
            bulk_windows: [None; OBJECTS],
            layouts: [const { None }; MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
            runtime_layouts: [const { MmRuntimeLayoutSlot::fresh() };
                MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
            #[cfg(feature = "c4-memory-import")]
            source_recovery_cursor: 0,
            last_runtime_releases: [None; MM_RUNTIME_LAYOUT_MAX_RESERVATIONS],
            next_layout_operation: 1,
            #[cfg(feature = "c4-memory-import")]
            anonymous_operations: [None; anonymous::MM_ANONYMOUS_OPERATION_CAPACITY],
            #[cfg(feature = "c4-memory-import")]
            next_memory_object_slot: 0,
            #[cfg(feature = "c4-memory-import")]
            next_mapping_id: 0,
        }
    }

    /// Copy one fully verified import view into the final owned container.
    ///
    /// The first pass proves capacity, complete typed extraction and exact per-root layout rebuild.
    /// The second pass therefore has no error edge and publishes all three record prefixes plus the
    /// layout indexes together by changing `phase` last. No borrowed address from `view` is stored.
    pub fn stage(
        &mut self,
        view: BootMemoryImportStreamView<'_>,
    ) -> Result<(), MmBootRegistryError> {
        if self.phase != MmBootRegistryPhase::Vacant {
            return Err(MmBootRegistryError::WrongPhase);
        }
        let header = view.header();
        let root_count = header.root_count as usize;
        let object_count = header.object_count as usize;
        let page_count = header.resident_page_count as usize;
        let bulk_window_count = header.bulk_buffer_window_count as usize;
        if root_count > ROOTS
            || object_count > OBJECTS
            || page_count > PAGES
            || bulk_window_count > OBJECTS
        {
            return Err(MmBootRegistryError::CapacityExceeded);
        }

        #[cfg(feature = "c4-memory-import")]
        let memory_usage = validate_import_memory_usage(&view)?;

        for index in 0..root_count {
            view.root_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for index in 0..object_count {
            view.object_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for index in 0..page_count {
            view.page_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for index in 0..bulk_window_count {
            view.bulk_window_record(index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
        }
        for root_index in 0..root_count {
            let root = view
                .root_record(root_index)
                .ok_or(MmBootRegistryError::InvalidRecord)?;
            let mut layout = MmAddressSpaceLayout::from_root(root);
            for object_index in 0..object_count {
                let object = view
                    .object_record(object_index)
                    .ok_or(MmBootRegistryError::InvalidRecord)?;
                if object.root_index == root.root_index {
                    layout.seed_initial(object)?;
                }
            }
            if layout.initial_region_count != root.object_count as usize {
                return Err(MmBootRegistryError::InvalidRecord);
            }
        }

        for (index, slot) in self.roots.iter_mut().enumerate().take(root_count) {
            *slot = Some(
                view.root_record(index)
                    .expect("preflight fixed the complete root prefix"),
            );
        }
        for (index, slot) in self.objects.iter_mut().enumerate().take(object_count) {
            *slot = Some(
                view.object_record(index)
                    .expect("preflight fixed the complete object prefix"),
            );
        }
        for (index, slot) in self.pages.iter_mut().enumerate().take(page_count) {
            *slot = Some(
                view.page_record(index)
                    .expect("preflight fixed the complete page prefix"),
            );
        }
        for (index, slot) in self
            .bulk_windows
            .iter_mut()
            .enumerate()
            .take(bulk_window_count)
        {
            *slot = Some(
                view.bulk_window_record(index)
                    .expect("preflight fixed the complete bulk-window prefix"),
            );
        }
        for (root_index, slot) in self.layouts.iter_mut().enumerate().take(root_count) {
            let root = view
                .root_record(root_index)
                .expect("preflight fixed the complete root prefix");
            let mut layout = MmAddressSpaceLayout::from_root(root);
            for object_index in 0..object_count {
                let object = view
                    .object_record(object_index)
                    .expect("preflight fixed the complete object prefix");
                if object.root_index == root.root_index {
                    layout
                        .seed_initial(object)
                        .expect("preflight fixed the exact layout registry");
                }
            }
            #[cfg(feature = "c4-memory-import")]
            {
                layout.memory_usage = memory_usage[root_index];
            }
            *slot = Some(layout);
        }
        #[cfg(feature = "c4-memory-import")]
        {
            self.next_memory_object_slot = header.next_object_slot;
            self.next_mapping_id = header.next_mapping_id;
        }
        self.header = Some(header);
        self.phase = MmBootRegistryPhase::Candidate;
        Ok(())
    }

    /// Record the successful kernel handoff/Ready linearization. Re-observing the same success is
    /// exact-idempotent and does not copy or re-index the registry.
    pub fn mark_ready(&mut self) -> Result<(), MmBootRegistryError> {
        match self.phase {
            MmBootRegistryPhase::Candidate => {
                self.phase = MmBootRegistryPhase::Active;
                Ok(())
            }
            MmBootRegistryPhase::Active => Ok(()),
            MmBootRegistryPhase::Vacant => Err(MmBootRegistryError::WrongPhase),
        }
    }

    pub const fn phase(&self) -> MmBootRegistryPhase {
        self.phase
    }

    pub const fn header(&self) -> Option<BootMemoryImportStreamHeader> {
        self.header
    }

    pub fn root(&self, index: usize) -> Option<BootMemoryImportRootRecord> {
        self.header
            .filter(|header| index < header.root_count as usize)
            .and_then(|_| self.roots.get(index).copied().flatten())
    }

    pub fn object(&self, index: usize) -> Option<BootMemoryImportObjectRecord> {
        self.header
            .filter(|header| index < header.object_count as usize)
            .and_then(|_| self.objects.get(index).copied().flatten())
    }

    pub fn page(&self, index: usize) -> Option<BootMemoryImportPageRecord> {
        self.header
            .filter(|header| index < header.resident_page_count as usize)
            .and_then(|_| self.pages.get(index).copied().flatten())
    }

    pub fn bulk_window(&self, index: usize) -> Option<BootMemoryImportBulkWindowRecord> {
        self.header
            .filter(|header| index < header.bulk_buffer_window_count as usize)
            .and_then(|_| self.bulk_windows.get(index).copied().flatten())
    }

    pub fn layout(&self, layout_index: usize) -> Option<&MmAddressSpaceLayout> {
        self.header?;
        self.layouts.get(layout_index)?.as_ref()
    }

    /// Match the complete kernel-imported local roster before choosing M1 Ready or serving any
    /// request. The count distinguishes the two fixed rosters only after every role/index matches;
    /// this observation does not validate a request identity or mint authority.
    pub fn m1_local_system_contract(&self) -> Result<bool, MmBootRegistryError> {
        if self.phase == MmBootRegistryPhase::Vacant {
            return Err(MmBootRegistryError::WrongPhase);
        }
        let header = self.header.ok_or(MmBootRegistryError::WrongPhase)?;
        let system = match header.root_count {
            shared::boot_policy::M1_SYSTEM_ROOT_COUNT => true,
            shared::boot_policy::M1_NORMAL_ROOT_COUNT => false,
            _ => return Err(MmBootRegistryError::InvalidRecord),
        };
        for (index, client) in shared::system_boot::m1_mm_client_contract(system)
            .iter()
            .enumerate()
        {
            if self.root(index).is_none_or(|root| {
                root.root_index != index as u32 || root.role != client.root_role_id
            }) || !client.operations.is_supported()
            {
                return Err(MmBootRegistryError::InvalidRecord);
            }
        }
        Ok(system)
    }

    /// Check the current Receive caller against the generation's root-indexed operation contract
    /// before decoding payload or reserving any layout. The contract comes from the same machine
    /// projection as the import, never from the caller. No request high-water or layout is changed.
    pub fn authorize_system_memory_request(
        &self,
        envelope: ReceivedInvocationEnvelope,
        operations_by_root: &[MmSystemMemoryOperations],
    ) -> Result<(), MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        if !envelope.is_well_formed() {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        if !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let header = self.header.ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if operations_by_root.len() != header.root_count as usize
            || operations_by_root
                .iter()
                .any(|operations| !operations.is_supported())
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        let (layout_index, requester) = self.resolve_requester(envelope.origin)?;
        if requester.assembly_revision != 0 {
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            if matches!(envelope.operation,
                shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS
                | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
                | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS
                | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS)
            {
                if self.layouts[layout_index].as_ref().and_then(|layout| layout.ordinary_memory_profile).is_none() {
                    return Err(MmRuntimeLayoutError::UnauthorizedCaller);
                }
                shared::memory_service::MmSystemMemoryRequest::decode(envelope)
                    .map_err(|_| MmRuntimeLayoutError::InvalidRequest)?;
                return Ok(());
            }
            if envelope.operation == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW {
                let profile_key = match shared::memory_service::MmSystemMemoryRequest::decode(envelope)
                    .map_err(|_| MmRuntimeLayoutError::InvalidRequest)? {
                    shared::memory_service::MmSystemMemoryRequest::AcquireBulkBufferWindow { profile_key, .. } => profile_key,
                    _ => return Err(MmRuntimeLayoutError::InvalidRequest),
                };
                let local = self.m1_local_system_contract().map_err(|_| MmRuntimeLayoutError::WrongPhase)?;
                if !local {
                    // The original ordinary layout only authenticates the owner/profile here.
                    // MemoryControl independently rejoins its checked Source and exact peer seed.
                    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                    {
                        self.peer_bulk_owner(envelope.origin)?;
                        let layout = self.layouts[layout_index].as_ref().ok_or(MmRuntimeLayoutError::WrongPhase)?;
                        if layout.ordinary_bulk_windows.iter().flatten().any(|window| window.policy.profile_key == profile_key) {
                            return Ok(());
                        }
                    }
                    return Err(MmRuntimeLayoutError::UnauthorizedCaller);
                }
                return self.bulk_buffer_window_target(envelope.origin, profile_key).map(|_| ());
            }
            return if matches!(envelope.operation,
                shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                | shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT)
            {
                Ok(())
            } else {
                Err(MmRuntimeLayoutError::UnauthorizedCaller)
            };
        }
        let root_index = self.layouts[layout_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?
            .root_index.ok_or(MmRuntimeLayoutError::WrongPhase)? as usize;
        if !operations_by_root
            .get(root_index)
            .is_some_and(|operations| operations.contains(&envelope.operation))
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        Ok(())
    }

    /// Admit a pinned-DMA request against the same per-root request sequence as device, bulk and
    /// anonymous operations. One profile has one boot-resident Buffer object; exact retries still
    /// call MemoryControl to recover the original source handle and grant. A kernel outcome that
    /// MM cannot prove effect-free keeps this bounded admission pending until exact recovery or
    /// generation teardown, so no higher request can pass it.
    pub fn prepare_pinned_dma_window_publication(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        profile_key: DmaWindowProfileKey,
    ) -> Result<PreparedMmPinnedDmaPublication, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let layout = self.layouts[layout_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if layout.requester.is_some_and(|bound| bound != requester) {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        for (slot_index, admission) in layout.pinned_dma.iter().copied().enumerate() {
            let Some(admission) = admission else { continue };
            if admission.requester != requester {
                continue;
            }
            if admission.request == request {
                if admission.profile_key != profile_key {
                    return Err(MmRuntimeLayoutError::StaleRequest);
                }
                return Ok(PreparedMmPinnedDmaPublication {
                    root_index: layout_index,
                    slot_index,
                    admission,
                    address_space: layout.address_space,
                });
            }
            if admission.profile_key == profile_key && admission.published {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            if !admission.published {
                return Err(MmRuntimeLayoutError::WrongPhase);
            }
        }
        if self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            .any(|slot| {
                matches!(slot,
                MmRuntimeLayoutSlot::Projecting(record)
                    | MmRuntimeLayoutSlot::Reserved(record)
                    | MmRuntimeLayoutSlot::ReleasePending(record)
                    if record.requester == requester && record.request == request)
            })
            || self
                .last_runtime_releases
                .iter()
                .flatten()
                .any(|record| record.requester == requester && record.request == request)
            || layout
                .retryable_abort
                .is_some_and(|record| record.requester == requester && record.request == request)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        if self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            .any(|slot| {
                matches!(slot,
                MmRuntimeLayoutSlot::Projecting(record)
                    | MmRuntimeLayoutSlot::ReleasePending(record)
                    if record.requester == requester)
            })
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        #[cfg(feature = "c4-memory-import")]
        {
            if self.anonymous_operations.iter().flatten().any(|operation| {
                operation.requester() == requester
                    && (operation.request().request_id() == request
                        || operation
                            .release_request()
                            .is_some_and(|release| release.request_id() == request))
            }) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            self.require_no_pending_anonymous(requester)?;
        }
        if request.raw() <= layout.request_high_water {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        let slot_index = layout
            .pinned_dma
            .iter()
            .position(Option::is_none)
            .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
        let admission = MmPinnedDmaAdmission {
            requester,
            request,
            profile_key,
            published: false,
        };
        let address_space = layout.address_space;
        let layout = self.layouts[layout_index]
            .as_mut()
            .expect("the authenticated root layout must remain present");
        layout.requester = Some(requester);
        layout.request_high_water = request.raw();
        layout.retryable_abort = None;
        layout.pinned_dma[slot_index] = Some(admission);
        #[cfg(feature = "c4-memory-import")]
        self.retire_source_factory_terminals(requester, request, None);
        Ok(PreparedMmPinnedDmaPublication {
            root_index: layout_index,
            slot_index,
            admission,
            address_space,
        })
    }

    /// A successful op5 result only marks MM's request fact; it does not copy or reissue the
    /// kernel-owned Buffer/source grant. Published exact retries pass through op5 again.
    pub fn commit_pinned_dma_window_publication(
        &mut self,
        prepared: PreparedMmPinnedDmaPublication,
    ) {
        let layout = self.layouts[prepared.root_index]
            .as_mut()
            .expect("the admitted DMA root must remain present");
        assert_eq!(layout.address_space, prepared.address_space);
        let current = layout.pinned_dma[prepared.slot_index]
            .as_mut()
            .expect("the admitted DMA slot must remain occupied");
        assert_eq!(current.requester, prepared.admission.requester);
        assert_eq!(current.request, prepared.admission.request);
        assert_eq!(current.profile_key, prepared.admission.profile_key);
        current.published = true;
    }

    fn require_no_conflicting_pinned_dma(
        &self,
        layout_index: usize,
        requester: MmSystemMemoryRequester,
        request: MmSystemMemoryRequestId,
    ) -> Result<(), MmRuntimeLayoutError> {
        for admission in self.layouts[layout_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?
            .pinned_dma
            .iter()
            .flatten()
        {
            if admission.requester != requester {
                continue;
            }
            if admission.request == request {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            if !admission.published {
                return Err(MmRuntimeLayoutError::WrongPhase);
            }
        }
        Ok(())
    }

    /// Resolve one bulk profile exclusively from the authenticated caller root and its opaque
    /// machine profile key. The request cannot select either AddressSpace, owner object or
    /// provider root.
    pub fn bulk_buffer_window_target(
        &self,
        caller: ReceivedCallerIdentity,
        profile_key: BulkBufferProfileKey,
    ) -> Result<MmBulkBufferWindowTarget, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let owner_layout = self.layouts[layout_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        if owner_layout.ordinary_target.is_some() {
            let mut window = owner_layout.ordinary_bulk_windows.iter().copied().flatten()
                .find(|window| window.policy.profile_key == profile_key).ok_or(MmRuntimeLayoutError::InvalidRequest)?;
            if owner_layout.root_index.is_some()
                || window.bytes != u64::from(window.policy.page_count) * layout_core::PAGE_SIZE
                || (owner_layout.ordinary_target.is_some_and(|target|target.user.is_none())
                    && !self.m1_local_system_contract().map_err(|_| MmRuntimeLayoutError::WrongPhase)?) {
                return Err(MmRuntimeLayoutError::InvalidRequest);
            }
            match window.policy.backing {
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { .. } => {
                    if window.mapping_id == 0 || window.gva % layout_core::PAGE_SIZE != 0
                        || window.anonymous_source.is_some() {
                        return Err(MmRuntimeLayoutError::InvalidRequest);
                    }
                }
                shared::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous => {
                    let source = self.committed_anonymous_bulk_source(requester)?;
                    if source.address_space != owner_layout.address_space
                        || source.requester != requester || source.length != layout_core::PAGE_SIZE
                        || source.gva % layout_core::PAGE_SIZE != 0
                    {
                        return Err(MmRuntimeLayoutError::InvalidRequest);
                    }
                    window.mapping_id = source.object.mapping_id();
                    window.gva = source.gva;
                    window.bytes = source.length;
                    window.anonymous_source = Some(source);
                }
            }
            let provider_layout_index = match window.provider {
                crate::mm_ordinary_input::CheckedBulkProvider::Imported { source_slot, provider_root_index } => {
                    let provider_root_index = match provider_root_index {
                        Some(root_index) => root_index,
                        None if matches!(window.policy.backing,
                            shared::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { .. }) => {
                            let assembler_index = shared::boot_policy::M1_SYSTEM_ROOT_COUNT - 1;
                            self.bulk_windows.iter().copied().flatten()
                                .find(|profile| profile.owner_root_index == assembler_index
                                    && profile.endpoint_client_slot == source_slot)
                                .ok_or(MmRuntimeLayoutError::WrongPhase)?.provider_root_index
                        }
                        None => return Err(MmRuntimeLayoutError::WrongPhase),
                    };
                    let layout = self.layouts.get(provider_root_index as usize).and_then(Option::as_ref)
                        .ok_or(MmRuntimeLayoutError::WrongPhase)?;
                    if layout.root_index != Some(provider_root_index) {
                        return Err(MmRuntimeLayoutError::WrongPhase);
                    }
                    provider_root_index as usize
                }
                crate::mm_ordinary_input::CheckedBulkProvider::Local { entry } => {
                    let mut found=None;
                    for (index,layout) in self.layouts.iter().enumerate().filter_map(|(i,l)|l.as_ref().map(|l|(i,l))) {
                        if layout.ordinary_target.is_some_and(|target|target.transferred&&target.user.is_none()
                            &&target.workspace==requester.workspace&&target.workspace_generation==requester.workspace_generation
                            &&target.entry==entry) {
                            if found.replace(index).is_some(){return Err(MmRuntimeLayoutError::WrongPhase);}
                        }
                    }
                    found.ok_or(MmRuntimeLayoutError::WrongPhase)?
                }
                crate::mm_ordinary_input::CheckedBulkProvider::Ordinary { source, .. } => {
                    let mut found = None;
                    for (index, layout) in self.layouts.iter().enumerate().filter_map(|(index, layout)| layout.as_ref().map(|layout| (index, layout))) {
                        if layout.ordinary_target.is_some_and(|target| target.transferred && target.checked_source == source) {
                            if found.replace(index).is_some() { return Err(MmRuntimeLayoutError::WrongPhase); }
                        }
                    }
                    found.ok_or(MmRuntimeLayoutError::WrongPhase)?
                }
            };
            let provider = self.layouts[provider_layout_index].as_ref().ok_or(MmRuntimeLayoutError::WrongPhase)?;
            return Ok(MmBulkBufferWindowTarget { requester, owner_address_space: owner_layout.address_space,
                owner: MmBulkBufferWindowOwner::Ordinary { window }, provider: MmBulkProviderPlacement {
                    layout_index: provider_layout_index, address_space: provider.address_space,
                    layout_generation: provider.layout_generation, window_start: provider.window_start, window_end: provider.window_end,
                } });
        }
        let mut matched = None;
        for profile in self
            .bulk_windows
            .iter()
            .take(
                self.header
                    .ok_or(MmRuntimeLayoutError::NotActive)?
                    .bulk_buffer_window_count as usize,
            )
            .copied()
            .flatten()
        {
            if Some(profile.owner_root_index) != owner_layout.root_index
                || profile.profile_key != profile_key.raw()
            {
                continue;
            }
            if matched.replace(profile).is_some() {
                return Err(MmRuntimeLayoutError::WrongPhase);
            }
        }
        let profile = matched.ok_or(MmRuntimeLayoutError::InvalidRequest)?;
        let owner_mapping = self
            .objects
            .iter()
            .take(
                self.header
                    .ok_or(MmRuntimeLayoutError::NotActive)?
                    .object_count as usize,
            )
            .copied()
            .flatten()
            .find(|object| {
                object.root_index == profile.owner_root_index
                    && object.mapping_index == profile.owner_mapping_index
                    && object.mapping_id == profile.owner_mapping_id
                    && object.object == profile.owner_object
            })
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let provider_layout = self
            .layouts
            .get(profile.provider_root_index as usize)
            .and_then(Option::as_ref)
            .filter(|layout| {
                layout.address_space == profile.provider_address_space
                    && layout.layout_generation == profile.provider_layout_generation
                    && layout.window_start == profile.provider_layout_window_start
                    && layout.window_end == profile.provider_layout_window_end
            })
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let expected_length = u64::from(profile.page_count)
            .checked_mul(layout_core::PAGE_SIZE)
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if owner_mapping.address_space != owner_layout.address_space
            || owner_mapping.size != expected_length
            || provider_layout.root_index != Some(profile.provider_root_index)
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        Ok(MmBulkBufferWindowTarget {
            requester,
            owner_address_space: owner_layout.address_space,
            owner: MmBulkBufferWindowOwner::Imported { mapping: owner_mapping, profile },
            provider: MmBulkProviderPlacement { layout_index: profile.provider_root_index as usize,
                address_space: provider_layout.address_space, layout_generation: provider_layout.layout_generation,
                window_start: provider_layout.window_start, window_end: provider_layout.window_end },
        })
    }

    /// The local import carries every root layout but only local provider profiles. For a
    /// missing NORMAL profile, return the already authenticated owner identities so MM can ask
    /// MemoryControl to resolve its sealed peer profile without inventing a provider layout.
    #[cfg(feature = "c4-memory-import")]
    pub fn peer_bulk_owner(
        &self,
        caller: ReceivedCallerIdentity,
    ) -> Result<(BootMemoryImportIdentity, BootMemoryImportIdentity), MmRuntimeLayoutError> {
        if self.m1_local_system_contract().map_err(|_| MmRuntimeLayoutError::WrongPhase)? {
            return Err(MmRuntimeLayoutError::InvalidRequest);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let owner = self.layouts[layout_index]
            .as_ref()
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        Ok((requester.process(), owner.address_space))
    }

    /// Admit or recover one direct authenticated ReserveDeviceLayout request.
    ///
    /// Target AddressSpace identity is derived only from the kernel-minted caller facts. The
    /// caller supplies neither Process nor AddressSpace selectors. A new request first occupies
    /// both its per-root request high-water and a generation-wide reservation slot; publication to
    /// the driver still waits for [`Self::commit_device_layout_projection`].
    pub fn prepare_degraded_device_layout_reservation(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        spec: MmDeviceLayoutSpec,
    ) -> Result<MmRuntimeLayoutReserveDecision, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let header = self
            .header
            .expect("an Active registry always retains its import header");

        for slot in self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
        {
            let record = match slot {
                MmRuntimeLayoutSlot::Projecting(record)
                | MmRuntimeLayoutSlot::Reserved(record)
                | MmRuntimeLayoutSlot::ReleasePending(record) => record,
                MmRuntimeLayoutSlot::Vacant { .. } | MmRuntimeLayoutSlot::Retired => continue,
                #[cfg(feature = "c4-memory-import")]
                MmRuntimeLayoutSlot::Source(_) => continue,

                #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                MmRuntimeLayoutSlot::Ordinary(_) => continue,
            };
            if record.requester != requester || record.request != request {
                continue;
            }
            if !device_runtime_request_matches(record, spec) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            return match slot {
                MmRuntimeLayoutSlot::Projecting(_) => Ok(MmRuntimeLayoutReserveDecision::Project(
                    PreparedMmRuntimeLayoutProjection { record },
                )),
                MmRuntimeLayoutSlot::Reserved(_) => {
                    Ok(MmRuntimeLayoutReserveDecision::Ready(record))
                }
                MmRuntimeLayoutSlot::ReleasePending(_) => Err(MmRuntimeLayoutError::WrongPhase),
                MmRuntimeLayoutSlot::Vacant { .. } | MmRuntimeLayoutSlot::Retired => unreachable!(),
                #[cfg(feature = "c4-memory-import")]
                MmRuntimeLayoutSlot::Source(_) => unreachable!(),

                #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                MmRuntimeLayoutSlot::Ordinary(_) => unreachable!(),
            };
        }
        self.require_no_conflicting_pinned_dma(layout_index, requester, request)?;
        if self
            .last_runtime_releases
            .iter()
            .flatten()
            .any(|record| record.requester == requester && record.request == request)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        if self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            .any(|slot| {
                matches!(
                    slot,
                    MmRuntimeLayoutSlot::Projecting(record)
                        | MmRuntimeLayoutSlot::ReleasePending(record)
                        if record.requester == requester
                )
            })
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        #[cfg(feature = "c4-memory-import")]
        self.require_no_pending_anonymous(requester)?;
        if self.next_layout_operation == 0 {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }

        let layout = self.layouts[layout_index]
            .as_ref()
            .expect("the authenticated root layout must exist");
        if layout.requester.is_some_and(|bound| bound != requester) {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let aborted = layout.retryable_abort;
        if let Some(aborted) =
            aborted.filter(|aborted| aborted.requester == requester && aborted.request == request)
        {
            if !device_runtime_request_matches(aborted, spec) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
        } else if request.raw() <= layout.request_high_water {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }

        #[cfg(feature = "c4-memory-import")]
        let (slot_index, generation) = self.source_factory_available_slot(requester, request)?;
        #[cfg(not(feature = "c4-memory-import"))]
        let (slot_index, generation) = {
            let index = self
                .runtime_layouts
                .iter()
                .position(|slot| matches!(slot, MmRuntimeLayoutSlot::Vacant { .. }))
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            let MmRuntimeLayoutSlot::Vacant { next_generation } = self.runtime_layouts[index]
            else {
                unreachable!("the selected runtime layout slot must be vacant")
            };
            (index, next_generation)
        };
        #[cfg(feature = "c4-memory-import")]
        let memory_usage = self.preflight_runtime_virtual_charge(layout_index, spec.length())?;
        let layout = self.layouts[layout_index]
            .as_mut()
            .expect("the located AddressSpace layout must exist");
        let (mut rng, entropy_binding_digest) = degraded_layout_rng(
            header,
            requester,
            request,
            spec,
            layout.address_space,
            layout.layout_generation,
        );
        let region = layout
            .regions
            .place(
                RegionKind::Device,
                spec.length(),
                spec.alignment(),
                MM_DEVICE_LAYOUT_GUARD_BYTES,
                MM_DEVICE_LAYOUT_GUARD_BYTES,
                layout.window_start,
                layout.window_end,
                &mut rng,
            )
            .map_err(runtime_layout_error)?;
        let operation = MmLayoutOperationId(self.next_layout_operation);
        self.next_layout_operation = self.next_layout_operation.checked_add(1).unwrap_or(0);
        let record = MmRuntimeLayoutReservation {
            id: VirtualLayoutReservationId::new(slot_index as u32, generation)
                .expect("vacant runtime layout generations are never zero"),
            operation,
            requester,
            request,
            previous_request_high_water: layout.request_high_water,
            boot_generation: header.generation,
            request_address_space: layout.address_space,
            address_space: layout.address_space,
            layout_generation: layout.layout_generation,
            region,
            purpose: MmRuntimeLayoutPurpose::Device(spec),
            entropy_quality: 0,
            entropy_binding_digest,
        };
        layout.requester = Some(requester);
        layout.request_high_water = request.raw();
        layout.retryable_abort = None;
        #[cfg(feature = "c4-memory-import")]
        {
            layout.memory_usage = memory_usage;
        }
        #[cfg(feature = "c4-memory-import")]
        self.retire_source_factory_terminals(requester, request, None);
        self.runtime_layouts[slot_index] = MmRuntimeLayoutSlot::Projecting(record);
        Ok(MmRuntimeLayoutReserveDecision::Project(
            PreparedMmRuntimeLayoutProjection { record },
        ))
    }

    /// Admit or recover one ordinary bulk provider projection. The authenticated owner owns the
    /// request sequence, while the sealed profile fixes the distinct provider AddressSpace in
    /// which the Shared range and its permanent guards are reserved.
    pub fn prepare_degraded_bulk_buffer_window_reservation(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        profile_key: BulkBufferProfileKey,
    ) -> Result<MmRuntimeLayoutReserveDecision, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (owner_layout_index, requester) = self.resolve_requester(caller)?;
        let header = self
            .header
            .expect("an Active registry always retains its import header");

        for slot in self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
        {
            let record = match slot {
                MmRuntimeLayoutSlot::Projecting(record)
                | MmRuntimeLayoutSlot::Reserved(record)
                | MmRuntimeLayoutSlot::ReleasePending(record) => record,
                MmRuntimeLayoutSlot::Vacant { .. } | MmRuntimeLayoutSlot::Retired => continue,
                #[cfg(feature = "c4-memory-import")]
                MmRuntimeLayoutSlot::Source(_) => continue,

                #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                MmRuntimeLayoutSlot::Ordinary(_) => continue,
            };
            if record.requester != requester || record.request != request {
                continue;
            }
            if record
                .bulk_buffer_target()
                .is_none_or(|target| target.profile_key() != profile_key.raw())
            {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            let target = self.bulk_buffer_window_target(caller, profile_key)?;
            if !bulk_runtime_request_matches(record, target) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
            return match slot {
                MmRuntimeLayoutSlot::Projecting(_) => Ok(MmRuntimeLayoutReserveDecision::Project(
                    PreparedMmRuntimeLayoutProjection { record },
                )),
                MmRuntimeLayoutSlot::Reserved(_) if record.bulk_buffer_handle().is_some() => {
                    Ok(MmRuntimeLayoutReserveDecision::Ready(record))
                }
                MmRuntimeLayoutSlot::Reserved(_) | MmRuntimeLayoutSlot::ReleasePending(_) => {
                    Err(MmRuntimeLayoutError::WrongPhase)
                }
                MmRuntimeLayoutSlot::Vacant { .. } | MmRuntimeLayoutSlot::Retired => unreachable!(),
                #[cfg(feature = "c4-memory-import")]
                MmRuntimeLayoutSlot::Source(_) => unreachable!(),

                #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                MmRuntimeLayoutSlot::Ordinary(_) => unreachable!(),
            };
        }
        self.require_no_conflicting_pinned_dma(owner_layout_index, requester, request)?;
        if self
            .last_runtime_releases
            .iter()
            .flatten()
            .any(|record| record.requester == requester && record.request == request)
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        // Projecting blocks a concurrent duplicate; after publication the same slot retains the
        // consumed profile. Exact-key recovery above bypasses this check, while a definite abort
        // removes the slot and restores only its original request retry.
        if self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            .any(|slot| {
                let record = match slot {
                    MmRuntimeLayoutSlot::Projecting(record)
                    | MmRuntimeLayoutSlot::Reserved(record)
                    | MmRuntimeLayoutSlot::ReleasePending(record) => Some(record),
                    MmRuntimeLayoutSlot::Vacant { .. } | MmRuntimeLayoutSlot::Retired => None,
                    #[cfg(feature = "c4-memory-import")]
                    MmRuntimeLayoutSlot::Source(_) => None,

                    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                    MmRuntimeLayoutSlot::Ordinary(_) => None,
                };
                record.is_some_and(|record| {
                    record.requester == requester
                        && record
                            .bulk_buffer_target()
                            .is_some_and(|target| target.profile_key() == profile_key.raw())
                })
            })
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        if self
            .runtime_layouts
            .iter()
            .filter_map(MmRuntimeLayoutSlot::legacy_projection)
            .any(|slot| {
                matches!(
                    slot,
                    MmRuntimeLayoutSlot::Projecting(record)
                        | MmRuntimeLayoutSlot::ReleasePending(record)
                        if record.requester == requester
                )
            })
        {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        if self.next_layout_operation == 0 {
            return Err(MmRuntimeLayoutError::CapacityExceeded);
        }
        #[cfg(feature = "c4-memory-import")]
        self.require_no_pending_anonymous(requester)?;
        let target = self.bulk_buffer_window_target(caller, profile_key)?;
        if target.requester != requester {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }

        let owner_layout = self.layouts[owner_layout_index]
            .as_ref()
            .expect("the authenticated owner layout must exist");
        if owner_layout
            .requester
            .is_some_and(|bound| bound != requester)
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        let aborted = owner_layout.retryable_abort;
        if let Some(aborted) =
            aborted.filter(|aborted| aborted.requester == requester && aborted.request == request)
        {
            if !bulk_runtime_request_matches(aborted, target) {
                return Err(MmRuntimeLayoutError::StaleRequest);
            }
        } else if request.raw() <= owner_layout.request_high_water {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }

        #[cfg(feature = "c4-memory-import")]
        let (slot_index, generation) = self.source_factory_available_slot(requester, request)?;
        #[cfg(not(feature = "c4-memory-import"))]
        let (slot_index, generation) = {
            let index = self
                .runtime_layouts
                .iter()
                .position(|slot| matches!(slot, MmRuntimeLayoutSlot::Vacant { .. }))
                .ok_or(MmRuntimeLayoutError::CapacityExceeded)?;
            let MmRuntimeLayoutSlot::Vacant { next_generation } = self.runtime_layouts[index]
            else {
                unreachable!("the selected runtime layout slot must be vacant")
            };
            (index, next_generation)
        };
        let profile = target.provider_placement();
        let provider_layout_index = profile.layout_index;
        if provider_layout_index == owner_layout_index {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        #[cfg(feature = "c4-memory-import")]
        let memory_usage =
            self.preflight_runtime_virtual_charge(owner_layout_index, target.length())?;
        let (mut rng, entropy_binding_digest) = degraded_bulk_layout_rng(
            header,
            requester,
            request,
            target,
            profile.address_space,
            profile.layout_generation,
        );
        let provider_layout = self
            .layouts
            .get_mut(provider_layout_index)
            .and_then(Option::as_mut)
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        let region = provider_layout
            .regions
            .place(
                RegionKind::Shared,
                target.length(),
                layout_core::PAGE_SIZE,
                MM_BULK_BUFFER_LAYOUT_GUARD_BYTES,
                MM_BULK_BUFFER_LAYOUT_GUARD_BYTES,
                provider_layout.window_start,
                provider_layout.window_end,
                &mut rng,
            )
            .map_err(runtime_layout_error)?;
        let operation = MmLayoutOperationId(self.next_layout_operation);
        self.next_layout_operation = self.next_layout_operation.checked_add(1).unwrap_or(0);
        let previous_request_high_water = self.layouts[owner_layout_index]
            .as_ref()
            .expect("the authenticated owner layout must remain present")
            .request_high_water;
        let record = MmRuntimeLayoutReservation {
            id: VirtualLayoutReservationId::new(slot_index as u32, generation)
                .expect("vacant runtime layout generations are never zero"),
            operation,
            requester,
            request,
            previous_request_high_water,
            boot_generation: header.generation,
            request_address_space: target.owner_address_space,
            address_space: profile.address_space,
            layout_generation: profile.layout_generation,
            region,
            purpose: MmRuntimeLayoutPurpose::BulkBuffer {
                target,
                buffer: None,
            },
            entropy_quality: 0,
            entropy_binding_digest,
        };
        let owner_layout = self.layouts[owner_layout_index]
            .as_mut()
            .expect("the authenticated owner layout must remain present");
        owner_layout.requester = Some(requester);
        owner_layout.request_high_water = request.raw();
        owner_layout.retryable_abort = None;
        #[cfg(feature = "c4-memory-import")]
        {
            owner_layout.memory_usage = memory_usage;
        }
        #[cfg(feature = "c4-memory-import")]
        self.retire_source_factory_terminals(requester, request, None);
        self.runtime_layouts[slot_index] = MmRuntimeLayoutSlot::Projecting(record);
        Ok(MmRuntimeLayoutReserveDecision::Project(
            PreparedMmRuntimeLayoutProjection { record },
        ))
    }

    /// Publish one local reservation after the exact MemoryControl projection succeeded. This is
    /// infallible once preflight returned the linear token.
    pub fn commit_device_layout_projection(
        &mut self,
        prepared: PreparedMmRuntimeLayoutProjection,
    ) -> MmRuntimeLayoutReservation {
        assert!(matches!(
            prepared.record.purpose,
            MmRuntimeLayoutPurpose::Device(_)
        ));
        let slot = prepared.record.id.slot() as usize;
        assert!(matches!(
            self.runtime_layouts[slot],
            MmRuntimeLayoutSlot::Projecting(record) if record == prepared.record
        ));
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(prepared.record);
        prepared.record
    }

    /// Publish the one MM-local Buffer handle returned by a successful op6. The layout token
    /// already fixed every other field, so this state transition has no placement or allocator
    /// edge and cannot mint a replacement handle on replay.
    pub fn commit_bulk_buffer_window_publication(
        &mut self,
        prepared: PreparedMmRuntimeLayoutProjection,
        buffer: RawHandle,
        owner_gva: u64,
        length: u64,
    ) -> MmRuntimeLayoutReservation {
        assert!(matches!(
            buffer.decode(),
            Some(parts) if parts.kind == HandleType::Buffer
        ));
        let MmRuntimeLayoutPurpose::BulkBuffer {
            target,
            buffer: None,
        } = prepared.record.purpose
        else {
            panic!("bulk publication token has the wrong purpose or is already published");
        };
        assert_eq!((owner_gva, length), (target.owner_gva(), target.length()));
        let slot = prepared.record.id.slot() as usize;
        assert!(matches!(
            self.runtime_layouts[slot],
            MmRuntimeLayoutSlot::Projecting(record) if record == prepared.record
        ));
        let published = MmRuntimeLayoutReservation {
            purpose: MmRuntimeLayoutPurpose::BulkBuffer {
                target,
                buffer: Some(buffer),
            },
            ..prepared.record
        };
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Reserved(published);
        published
    }

    /// Abort only after the MemoryControl call definitively failed before projection mutation.
    pub fn abort_runtime_layout_projection(&mut self, prepared: PreparedMmRuntimeLayoutProjection) {
        #[cfg(feature = "c4-memory-import")]
        assert!(!matches!(
            prepared.record.purpose,
            MmRuntimeLayoutPurpose::Anonymous(_)
        ));
        let slot = prepared.record.id.slot() as usize;
        match self.runtime_layouts[slot] {
            MmRuntimeLayoutSlot::Projecting(record) if record == prepared.record => {}
            _ => panic!("runtime layout projection token is stale"),
        }
        self.release_runtime_region(prepared.record);
        let layout = self
            .layouts
            .iter_mut()
            .flatten()
            .find(|layout| layout.address_space == prepared.record.request_address_space)
            .expect("the aborted request must retain its authenticated root layout");
        assert_eq!(layout.requester, Some(prepared.record.requester));
        assert_eq!(layout.request_high_water, prepared.record.request.raw());
        layout.request_high_water = prepared.record.previous_request_high_water;
        layout.retryable_abort = Some(prepared.record);
        #[cfg(feature = "c4-memory-import")]
        {
            layout.memory_usage.virtual_pages -=
                prepared.record.region.size() / layout_core::PAGE_SIZE + 2;
        }
        self.runtime_layouts[slot] = MmRuntimeLayoutSlot::Vacant {
            next_generation: prepared.record.id.generation(),
        };
    }

    /// Enter the no-abort local release phase after trusted MemoryControl observation returned the
    /// exact kernel `Released` fact. `Ok(None)` is the exact-idempotent result for a release already
    /// committed locally.
    pub fn prepare_device_layout_release(
        &mut self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
    ) -> Result<Option<PreparedMmRuntimeLayoutRelease>, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let target_address_space = self.layouts[layout_index]
            .as_ref()
            .expect("the authenticated root layout must exist")
            .address_space;
        let slot_index = reservation.slot() as usize;
        if let Some(record) = self
            .last_runtime_releases
            .get(slot_index)
            .copied()
            .flatten()
            .filter(|record| record.id == reservation)
        {
            return if record.requester == requester
                && record.request == request
                && record.request_address_space == target_address_space
                && record.device_spec().is_some()
            {
                Ok(None)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        let slot = self
            .runtime_layouts
            .get(slot_index)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
            .ok_or(MmRuntimeLayoutError::StaleReservation)?;
        match slot {
            MmRuntimeLayoutSlot::Reserved(record)
                if record.id == reservation
                    && record.requester == requester
                    && record.request == request
                    && record.request_address_space == target_address_space
                    && record.device_spec().is_some() =>
            {
                self.runtime_layouts[slot_index] = MmRuntimeLayoutSlot::ReleasePending(record);
                Ok(Some(PreparedMmRuntimeLayoutRelease { record }))
            }
            MmRuntimeLayoutSlot::ReleasePending(record)
                if record.id == reservation
                    && record.requester == requester
                    && record.request == request
                    && record.request_address_space == target_address_space
                    && record.device_spec().is_some() =>
            {
                Ok(Some(PreparedMmRuntimeLayoutRelease { record }))
            }
            MmRuntimeLayoutSlot::Projecting(record)
                if record.id == reservation
                    && record.requester == requester
                    && record.request == request
                    && record.address_space == target_address_space =>
            {
                Err(MmRuntimeLayoutError::WrongPhase)
            }
            MmRuntimeLayoutSlot::Projecting(record)
            | MmRuntimeLayoutSlot::Reserved(record)
            | MmRuntimeLayoutSlot::ReleasePending(record)
                if record.id == reservation =>
            {
                Err(MmRuntimeLayoutError::StaleRequest)
            }
            MmRuntimeLayoutSlot::Vacant { .. }
            | MmRuntimeLayoutSlot::Projecting(_)
            | MmRuntimeLayoutSlot::Reserved(_)
            | MmRuntimeLayoutSlot::ReleasePending(_)
            | MmRuntimeLayoutSlot::Retired => Err(MmRuntimeLayoutError::StaleReservation),
            #[cfg(feature = "c4-memory-import")]
            MmRuntimeLayoutSlot::Source(_) => Err(MmRuntimeLayoutError::StaleReservation),

            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            MmRuntimeLayoutSlot::Ordinary(_) => Err(MmRuntimeLayoutError::StaleReservation),
        }
    }

    /// Complete local deletion after kernel release acknowledgement succeeded. The earlier release
    /// preflight proved that the exact region exists, so this half has no fallible edge.
    pub fn commit_runtime_layout_release_after_ack(
        &mut self,
        prepared: PreparedMmRuntimeLayoutRelease,
    ) {
        let slot = prepared.record.id.slot() as usize;
        assert!(matches!(
            self.runtime_layouts[slot],
            MmRuntimeLayoutSlot::ReleasePending(record) if record == prepared.record
        ));
        assert!(prepared.record.device_spec().is_some());
        self.release_runtime_region(prepared.record);
        #[cfg(feature = "c4-memory-import")]
        {
            let layout = self
                .layouts
                .iter_mut()
                .flatten()
                .find(|layout| layout.address_space == prepared.record.request_address_space)
                .expect("the released request retains its charge owner's layout");
            layout.memory_usage.virtual_pages -=
                prepared.record.region.size() / layout_core::PAGE_SIZE + 2;
        }
        self.last_runtime_releases[slot] = Some(prepared.record);
        self.runtime_layouts[slot] = if prepared.record.id.generation() == u32::MAX {
            MmRuntimeLayoutSlot::Retired
        } else {
            MmRuntimeLayoutSlot::Vacant {
                next_generation: prepared.record.id.generation() + 1,
            }
        };
    }

    #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
    pub(super) fn settle_anonymous_bulk_after_ack(
        &mut self,
        decommit: MmAnonymousOperation,
    ) -> Result<(), MmRuntimeLayoutError> {
        let MmSystemMemoryRequest::DecommitAnonymous { range, .. } = decommit.request() else {
            return Err(MmRuntimeLayoutError::WrongPhase);
        };
        if decommit.state() != MmAnonymousOperationState::Committed
            || decommit.rejection().is_some()
            || range.base_page() != 0
            || range.page_count() != 1
        {
            return Err(MmRuntimeLayoutError::StaleRequest);
        }
        let mut found = None;
        for (slot, state) in self.runtime_layouts.iter().enumerate() {
            let MmRuntimeLayoutSlot::Reserved(record) = state else { continue };
            let Some(target) = record.bulk_buffer_target() else { continue };
            let matches = target.requester == decommit.requester()
                && matches!(target.owner,
                    MmBulkBufferWindowOwner::Ordinary { window }
                        if window.anonymous_source.is_some_and(|source|
                                source.requester == decommit.requester()
                                    && source.reservation == decommit.reservation()
                                    && source.object == decommit.object()
                                    && source.address_space == decommit.address_space()
                                    && source.mapping_epoch == decommit.mapping_epoch()
                                    && source.gva == decommit.gva()
                                    && source.length == decommit.length())
                            && window.mapping_id == decommit.object().mapping_id()
                            && window.gva == decommit.gva()
                            && window.bytes == layout_core::PAGE_SIZE)
                && record.bulk_buffer_handle().is_some()
                && record.request_address_space == decommit.address_space()
                && record.region.size() == layout_core::PAGE_SIZE;
            if matches {
                if found.replace((slot, *record)).is_some() {
                    return Err(MmRuntimeLayoutError::WrongPhase);
                }
            }
        }
        let Some((slot, record)) = found else { return Ok(()) };
        self.release_runtime_region(record);
        let owner_layout = self.layouts.iter_mut().flatten()
            .find(|layout| layout.address_space == record.request_address_space)
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        owner_layout.memory_usage.virtual_pages -= record.region.size() / layout_core::PAGE_SIZE + 2;
        self.last_runtime_releases[slot] = Some(record);
        self.runtime_layouts[slot] = if record.id.generation() == u32::MAX {
            MmRuntimeLayoutSlot::Retired
        } else {
            MmRuntimeLayoutSlot::Vacant { next_generation: record.id.generation() + 1 }
        };
        Ok(())
    }

    pub fn runtime_layout_count(&self) -> usize {
        self.runtime_layouts
            .iter()
            .filter(|slot| match slot {
                MmRuntimeLayoutSlot::Projecting(_)
                | MmRuntimeLayoutSlot::Reserved(_)
                | MmRuntimeLayoutSlot::ReleasePending(_) => true,
                #[cfg(feature = "c4-memory-import")]
                MmRuntimeLayoutSlot::Source(_) => true,

                #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
                MmRuntimeLayoutSlot::Ordinary(_) => true,
                _ => false,
            })
            .count()
    }

    /// Resolve only a fully projected current reservation. Projecting and ReleasePending records
    /// stay private to their recovery paths and cannot be handed to a driver as usable facts.
    pub fn device_layout_reservation(
        &self,
        reservation: VirtualLayoutReservationId,
    ) -> Result<MmRuntimeLayoutReservation, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        match self
            .runtime_layouts
            .get(reservation.slot() as usize)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
        {
            Some(MmRuntimeLayoutSlot::Reserved(record))
                if record.id == reservation && record.device_spec().is_some() =>
            {
                Ok(record)
            }
            Some(MmRuntimeLayoutSlot::Projecting(record))
            | Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == reservation =>
            {
                Err(MmRuntimeLayoutError::WrongPhase)
            }
            Some(MmRuntimeLayoutSlot::Vacant { .. })
            | Some(MmRuntimeLayoutSlot::Projecting(_))
            | Some(MmRuntimeLayoutSlot::Reserved(_))
            | Some(MmRuntimeLayoutSlot::ReleasePending(_))
            | Some(MmRuntimeLayoutSlot::Retired)
            | None => Err(MmRuntimeLayoutError::StaleReservation),
            #[cfg(feature = "c4-memory-import")]
            Some(MmRuntimeLayoutSlot::Source(_)) => Err(MmRuntimeLayoutError::StaleReservation),
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            Some(MmRuntimeLayoutSlot::Ordinary(_)) => Err(MmRuntimeLayoutError::StaleReservation),
        }
    }

    /// Resolve the exact local fact needed to reconcile a Release request without changing the
    /// local phase. `Ok(None)` is the bounded tombstone proof that the same release already
    /// committed. In particular, this lookup never turns `Reserved` into `ReleasePending` before
    /// MemoryControl has proved the kernel projection is `Released`.
    pub fn runtime_layout_release_target(
        &self,
        caller: ReceivedCallerIdentity,
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
    ) -> Result<Option<MmRuntimeLayoutReservation>, MmRuntimeLayoutError> {
        if self.phase != MmBootRegistryPhase::Active {
            return Err(MmRuntimeLayoutError::NotActive);
        }
        let (layout_index, requester) = self.resolve_requester(caller)?;
        let target_address_space = self.layouts[layout_index]
            .as_ref()
            .expect("the authenticated root layout must exist")
            .address_space;
        let slot_index = reservation.slot() as usize;
        if let Some(record) = self
            .last_runtime_releases
            .get(slot_index)
            .copied()
            .flatten()
            .filter(|record| record.id == reservation)
        {
            return if record.requester == requester
                && record.request == request
                && record.request_address_space == target_address_space
                && record.device_spec().is_some()
            {
                Ok(None)
            } else {
                Err(MmRuntimeLayoutError::StaleRequest)
            };
        }
        match self
            .runtime_layouts
            .get(slot_index)
            .and_then(MmRuntimeLayoutSlot::legacy_projection)
        {
            Some(MmRuntimeLayoutSlot::Reserved(record))
            | Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == reservation
                    && record.requester == requester
                    && record.request == request
                    && record.request_address_space == target_address_space
                    && record.device_spec().is_some() =>
            {
                Ok(Some(record))
            }
            Some(MmRuntimeLayoutSlot::Projecting(record))
                if record.id == reservation
                    && record.requester == requester
                    && record.request == request
                    && record.request_address_space == target_address_space
                    && record.device_spec().is_some() =>
            {
                Err(MmRuntimeLayoutError::WrongPhase)
            }
            Some(MmRuntimeLayoutSlot::Projecting(record))
            | Some(MmRuntimeLayoutSlot::Reserved(record))
            | Some(MmRuntimeLayoutSlot::ReleasePending(record))
                if record.id == reservation =>
            {
                Err(MmRuntimeLayoutError::StaleRequest)
            }
            Some(MmRuntimeLayoutSlot::Vacant { .. })
            | Some(MmRuntimeLayoutSlot::Projecting(_))
            | Some(MmRuntimeLayoutSlot::Reserved(_))
            | Some(MmRuntimeLayoutSlot::ReleasePending(_))
            | Some(MmRuntimeLayoutSlot::Retired)
            | None => Err(MmRuntimeLayoutError::StaleReservation),
            #[cfg(feature = "c4-memory-import")]
            Some(MmRuntimeLayoutSlot::Source(_)) => Err(MmRuntimeLayoutError::StaleReservation),
            #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
            Some(MmRuntimeLayoutSlot::Ordinary(_)) => Err(MmRuntimeLayoutError::StaleReservation),
        }
    }

    /// Resolve one direct boot driver solely from kernel-minted Receive facts and the active import
    /// registry. Any mismatch fails closed; no request payload selector participates in this step.
    fn resolve_requester(
        &self,
        caller: ReceivedCallerIdentity,
    ) -> Result<(usize, MmSystemMemoryRequester), MmRuntimeLayoutError> {
        let header = self.header.ok_or(MmRuntimeLayoutError::NotActive)?;
        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        if caller.subject_kind == ReceivedSubjectKind::System {
            return self.resolve_ordinary_requester(caller);
        }
        if !caller.is_well_formed()
            || caller.subject_kind != ReceivedSubjectKind::BootRoot
            || caller.issuer_kind != ReceivedIssuerKind::BootServiceSet
            || caller.subject_primary != header.generation
            || caller.issuer_revision != header.generation
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }

        #[cfg(feature = "c4-memory-import")]
        if caller.workspace_id != header.memory_policy.system_workspace_id
            || caller.workspace_generation != header.memory_policy.workspace_generation
        {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }

        let mut matched_root = None;
        for (index, root) in self
            .roots
            .iter()
            .take(header.root_count as usize)
            .copied()
            .flatten()
            .enumerate()
        {
            if root.role != caller.subject_role {
                continue;
            }
            if matched_root.is_some() {
                return Err(MmRuntimeLayoutError::UnauthorizedCaller);
            }
            matched_root = Some((index, root));
        }
        let (layout_index, root) = matched_root.ok_or(MmRuntimeLayoutError::UnauthorizedCaller)?;

        let mut object_count = 0usize;
        for object in self
            .objects
            .iter()
            .take(header.object_count as usize)
            .copied()
            .flatten()
            .filter(|object| object.root_index == root.root_index)
        {
            object_count += 1;
            if object.workspace != caller.workspace_id
                || object.package_instance != caller.package_instance_id
            {
                return Err(MmRuntimeLayoutError::UnauthorizedCaller);
            }
        }
        if object_count != root.object_count as usize {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }

        let requester = MmSystemMemoryRequester {
            process: BootMemoryImportIdentity {
                slot: caller.process_slot,
                generation: caller.process_generation,
            },
            boot_generation: header.generation,
            root_role: root.role,
            workspace: caller.workspace_id,
            workspace_generation: caller.workspace_generation,
            package_instance: caller.package_instance_id,
            assembly_revision: 0,
        };
        let layout = self
            .layouts
            .get(layout_index)
            .and_then(Option::as_ref)
            .ok_or(MmRuntimeLayoutError::WrongPhase)?;
        if layout.root_index != Some(root.root_index) || layout.address_space != root.address_space {
            return Err(MmRuntimeLayoutError::WrongPhase);
        }
        if layout.requester.is_some_and(|bound| bound != requester) {
            return Err(MmRuntimeLayoutError::UnauthorizedCaller);
        }
        Ok((layout_index, requester))
    }

    fn release_runtime_region(&mut self, record: MmRuntimeLayoutReservation) {
        let layout = self
            .layouts
            .iter_mut()
            .flatten()
            .find(|layout| {
                layout.address_space == record.address_space
                    && layout.layout_generation == record.layout_generation
            })
            .expect("a live runtime reservation must retain its AddressSpace layout");
        layout
            .regions
            .release_exact(record.region)
            .expect("release preflight keeps the exact runtime region registered");
    }
}

fn device_runtime_request_matches(
    record: MmRuntimeLayoutReservation,
    spec: MmDeviceLayoutSpec,
) -> bool {
    record.device_spec() == Some(spec)
        && record.request_address_space == record.address_space
        && record.region.kind() == RegionKind::Device
        && record.region.size() == spec.length()
}

fn bulk_runtime_request_matches(
    record: MmRuntimeLayoutReservation,
    target: MmBulkBufferWindowTarget,
) -> bool {
    record.bulk_buffer_target() == Some(target)
        && record.request_address_space == target.owner_address_space
        && record.address_space == target.provider_placement().address_space
        && record.layout_generation == target.provider_placement().layout_generation
        && record.region.kind() == RegionKind::Shared
        && record.region.size() == target.length()
        && record.region.guard_low_size() == MM_BULK_BUFFER_LAYOUT_GUARD_BYTES
        && record.region.guard_high_size() == MM_BULK_BUFFER_LAYOUT_GUARD_BYTES
}

/// Produce the only runtime layout stream available before SYSTEM Entropy reaches CryptoReady.
/// Every input is public authority state, so the resulting variation is an audit/reproducibility
/// property only and always carries entropy quality zero.
fn degraded_layout_rng(
    header: BootMemoryImportStreamHeader,
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequestId,
    spec: MmDeviceLayoutSpec,
    address_space: BootMemoryImportIdentity,
    layout_generation: u32,
) -> (layout_core::LayoutRng, [u8; 32]) {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_DEGRADED_LAYOUT_DOMAIN);
    hasher.update(&header.generation.to_le_bytes());
    hasher.update(&header.bundle_digest);
    hasher.update(&header.registry_digest);
    hasher.update(&header.transfer_digest);
    hasher.update(&requester.process.slot.to_le_bytes());
    hasher.update(&requester.process.generation.to_le_bytes());
    hasher.update(&requester.root_role.to_le_bytes());
    hasher.update(&requester.workspace.to_le_bytes());
    hasher.update(&requester.package_instance.to_le_bytes());
    hasher.update(&request.raw().to_le_bytes());
    hasher.update(&spec.to_word().to_le_bytes());
    hasher.update(&address_space.slot.to_le_bytes());
    hasher.update(&address_space.generation.to_le_bytes());
    hasher.update(&layout_generation.to_le_bytes());
    let digest = *hasher.finalize().as_bytes();
    let seed = u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    (LayoutGenerator::deterministic(seed).rng(), digest)
}

/// Domain-separated deterministic placement for one exact bulk owner/profile/provider tuple.
/// Like the device path this is explicitly quality zero until approved SYSTEM Entropy exists.
fn degraded_bulk_layout_rng(
    header: BootMemoryImportStreamHeader,
    requester: MmSystemMemoryRequester,
    request: MmSystemMemoryRequestId,
    target: MmBulkBufferWindowTarget,
    provider_address_space: BootMemoryImportIdentity,
    provider_layout_generation: u32,
) -> (layout_core::LayoutRng, [u8; 32]) {
    let profile = target.provider_placement();
    let mut hasher = blake3::Hasher::new();
    hasher.update(MM_DEGRADED_BULK_LAYOUT_DOMAIN);
    hasher.update(&header.generation.to_le_bytes());
    hasher.update(&header.bundle_digest);
    hasher.update(&header.registry_digest);
    hasher.update(&header.transfer_digest);
    hasher.update(&requester.process.slot.to_le_bytes());
    hasher.update(&requester.process.generation.to_le_bytes());
    hasher.update(&requester.root_role.to_le_bytes());
    hasher.update(&requester.workspace.to_le_bytes());
    hasher.update(&requester.package_instance.to_le_bytes());
    hasher.update(&request.raw().to_le_bytes());
    hasher.update(&target.owner_address_space.slot.to_le_bytes());
    hasher.update(&target.owner_address_space.generation.to_le_bytes());
    match target.owner {
        MmBulkBufferWindowOwner::Imported { mapping: owner, profile } => {
            hasher.update(&owner.mapping_id.to_le_bytes());
            hasher.update(&owner.object.slot.to_le_bytes());
            hasher.update(&owner.object.generation.to_le_bytes());
            hasher.update(&owner.base.to_le_bytes());
            hasher.update(&owner.size.to_le_bytes());
            hasher.update(&profile.owner_root_index.to_le_bytes());
            hasher.update(&profile.profile_key.to_le_bytes());
            hasher.update(&profile.owner_mapping_index.to_le_bytes());
            hasher.update(&profile.endpoint_client_slot.to_le_bytes());
            hasher.update(&profile.page_count.to_le_bytes());
            hasher.update(&[profile.mode]);
            hasher.update(&profile.buffer_operation_budget.to_le_bytes());
            hasher.update(&profile.buffer_deadline_window_ticks.to_le_bytes());
            hasher.update(&profile.owner_mapping_id.to_le_bytes());
            hasher.update(&profile.owner_object.slot.to_le_bytes());
            hasher.update(&profile.owner_object.generation.to_le_bytes());
        }
        #[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
        MmBulkBufferWindowOwner::Ordinary { window, .. } => {
            hasher.update(b"ScriptOS ordinary bulk owner v1\0");
            hasher.update(&window.policy.policy_digest());
            match window.provider {
                crate::mm_ordinary_input::CheckedBulkProvider::Local{entry}=>{hasher.update(&[2]);hasher.update(&entry.bytes());}
                crate::mm_ordinary_input::CheckedBulkProvider::Imported { source_slot, provider_root_index } => {
                    hasher.update(&[0]);
                    hasher.update(&source_slot.to_le_bytes());
                    hasher.update(&provider_root_index.unwrap_or(u32::MAX).to_le_bytes());
                }
                crate::mm_ordinary_input::CheckedBulkProvider::Ordinary { source, provider_slot } => {
                    hasher.update(&[1]); hasher.update(&source.source_object_id); hasher.update(&source.instance.to_le_bytes()); hasher.update(&provider_slot.to_le_bytes());
                }
            }
            hasher.update(&window.mapping_id.to_le_bytes());
            hasher.update(&window.gva.to_le_bytes());
            hasher.update(&window.bytes.to_le_bytes());
        }
    }
    hasher.update(&(profile.layout_index as u64).to_le_bytes());
    hasher.update(&provider_address_space.slot.to_le_bytes());
    hasher.update(&provider_address_space.generation.to_le_bytes());
    hasher.update(&provider_layout_generation.to_le_bytes());
    hasher.update(&profile.window_start.to_le_bytes());
    hasher.update(&profile.window_end.to_le_bytes());
    let digest = *hasher.finalize().as_bytes();
    let seed = u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    (LayoutGenerator::deterministic(seed).rng(), digest)
}

fn mm_layout_error(error: LayoutError) -> MmBootRegistryError {
    match error {
        LayoutError::CapacityExhausted => MmBootRegistryError::CapacityExceeded,
        LayoutError::MalformedRange
        | LayoutError::Overlap
        | LayoutError::RegionNotFound
        | LayoutError::PlacementExhausted
        | LayoutError::EntropyStreamExhausted => MmBootRegistryError::InvalidRecord,
    }
}

fn runtime_layout_error(error: LayoutError) -> MmRuntimeLayoutError {
    match error {
        LayoutError::CapacityExhausted => MmRuntimeLayoutError::CapacityExceeded,
        LayoutError::MalformedRange => MmRuntimeLayoutError::InvalidRequest,
        LayoutError::Overlap | LayoutError::PlacementExhausted => {
            MmRuntimeLayoutError::CapacityExceeded
        }
        LayoutError::RegionNotFound | LayoutError::EntropyStreamExhausted => {
            MmRuntimeLayoutError::WrongPhase
        }
    }
}

fn region_kind(object: BootMemoryImportObjectRecord) -> RegionKind {
    if object.kind == 1 {
        RegionKind::Stack
    } else if object.permissions & 0b100 != 0 {
        RegionKind::Code
    } else if object.kind == 2 {
        RegionKind::Deps
    } else {
        RegionKind::PrivateData
    }
}

impl<const ROOTS: usize, const OBJECTS: usize, const PAGES: usize> Default
    for MmBootRegistry<ROOTS, OBJECTS, PAGES>
{
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "c4-memory-import")]
fn validate_import_memory_usage(
    view: &BootMemoryImportStreamView<'_>,
) -> Result<[MemoryPageLimits; shared::boot_bundle::MAX_BOOT_ROOTS], MmBootRegistryError> {
    let header = view.header();
    let mut workspace = MemoryPageLimits {
        virtual_pages: 0,
        preserve_pages: 0,
        resident_pages: 0,
    };
    let mut per_root = [workspace; shared::boot_bundle::MAX_BOOT_ROOTS];
    for index in 0..header.object_count as usize {
        let object = view
            .object_record(index)
            .ok_or(MmBootRegistryError::InvalidRecord)?;
        let root = &mut per_root[object.root_index as usize];
        let bytes = object
            .size
            .checked_add(object.guard_low_size)
            .and_then(|value| value.checked_add(object.guard_high_size))
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
        root.virtual_pages = root
            .virtual_pages
            .checked_add(bytes / layout_core::PAGE_SIZE)
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
        // The selected import schema has Private Anonymous/Stack kinds 0/1 and populations
        // FullyMapped=0, DownwardStack=1. Sealed image residency is not a Preserve promise.
        if object.kind <= 1 {
            let committed = if object.population == 0 {
                object.size
            } else {
                object.committed_size
            };
            root.preserve_pages = root
                .preserve_pages
                .checked_add(committed / layout_core::PAGE_SIZE)
                .ok_or(MmBootRegistryError::CapacityExceeded)?;
        }
    }
    for index in 0..header.resident_page_count as usize {
        let page = view
            .page_record(index)
            .ok_or(MmBootRegistryError::InvalidRecord)?;
        let root = &mut per_root[page.root_index as usize];
        root.resident_pages = root
            .resident_pages
            .checked_add(1)
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
    }
    for (index, usage) in per_root.iter().enumerate().take(header.root_count as usize) {
        let root = view
            .root_record(index)
            .ok_or(MmBootRegistryError::InvalidRecord)?;
        if !usage.fits_within(root.memory_limits) {
            return Err(MmBootRegistryError::CapacityExceeded);
        }
        workspace.virtual_pages = workspace
            .virtual_pages
            .checked_add(usage.virtual_pages)
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
        workspace.preserve_pages = workspace
            .preserve_pages
            .checked_add(usage.preserve_pages)
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
        workspace.resident_pages = workspace
            .resident_pages
            .checked_add(usage.resident_pages)
            .ok_or(MmBootRegistryError::CapacityExceeded)?;
    }
    if !workspace.fits_within(header.memory_policy.workspace_limits) {
        return Err(MmBootRegistryError::CapacityExceeded);
    }
    Ok(per_root)
}

pub type SystemMmBootRegistry = MmBootRegistry<
    { shared::boot_bundle::MAX_BOOT_ROOTS },
    { shared::system_boot::MM_BOOT_IMPORT_MAX_OBJECTS },
    { shared::system_boot::MM_BOOT_IMPORT_MAX_RESIDENT_PAGES },
>;

#[cfg(test)]
mod tests {
    extern crate std;

    use core::mem::size_of;
    use shared::kernel_abi::OperationId;

    use layout_core::PAGE_SIZE;
    #[cfg(feature = "c4-memory-import")]
    use shared::boot_memory_import::BootMemoryImportPolicy;
    use shared::{
        boot_memory_import::{
            compute_transfer_digest, expected_stream_words, BootMemoryImportIdentity,
            BootMemoryImportStreamView, BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
            BOOT_MEMORY_IMPORT_HEADER_WORDS, BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS,
            BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS, BOOT_MEMORY_IMPORT_STREAM_MAGIC,
            BOOT_MEMORY_IMPORT_STREAM_REVISION,
        },
        system_boot::MM_BOOT_IMPORT_MAX_BYTES,
    };

    use super::*;

    const ROOT_TAG: u64 = 1;
    const OBJECT_TAG: u64 = 2;
    const PAGE_TAG: u64 = 3;
    const BULK_TAG: u64 = 4;

    pub(super) fn driver_caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 8,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            subject_primary: 7,
            subject_role: 2,
            workspace_id: 3,
            workspace_generation: 1,
            package_instance_id: 4,
            issuer_revision: 7,
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn m1_complete_import_roster_selects_local_operations_and_rejects_old_indices() {
        use shared::system_boot::{m1_mm_client_contract, m1_mm_client_operations};
        let mut vacant = MmBootRegistry::<11, 11, 11>::new();
        assert_eq!(
            vacant.m1_local_system_contract(),
            Err(MmBootRegistryError::WrongPhase)
        );
        for system in [true, false] {
            let roles = m1_mm_client_contract(system)
                .iter()
                .map(|row| row.root_role_id)
                .collect::<std::vec::Vec<_>>();
            let words = local_roster_fixture(&roles);
            let view = BootMemoryImportStreamView::parse(&words).unwrap();
            let mut registry = MmBootRegistry::<11, 11, 11>::new();
            registry.stage(view).unwrap();
            assert_eq!(registry.m1_local_system_contract(), Ok(system));
            let operations = m1_mm_client_operations(system);
            let anonymous = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS;
            let assembler = ReceivedCallerIdentity {
                subject_role: 11,
                ..driver_caller()
            };
            assert_eq!(
                registry
                    .authorize_system_memory_request(mm_envelope(assembler, anonymous), operations),
                Err(MmRuntimeLayoutError::NotActive)
            );
            registry.mark_ready().unwrap();
            assert_eq!(registry.m1_local_system_contract(), Ok(system));
            assert_eq!(
                registry
                    .authorize_system_memory_request(mm_envelope(assembler, anonymous), operations),
                Ok(())
            );
            for forbidden in [
                shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
            ] {
                assert_eq!(
                    registry.authorize_system_memory_request(
                        mm_envelope(assembler, forbidden),
                        operations
                    ),
                    Err(MmRuntimeLayoutError::UnauthorizedCaller)
                );
            }
            for caller in [
                ReceivedCallerIdentity {
                    workspace_id: 4,
                    ..assembler
                },
                ReceivedCallerIdentity {
                    workspace_generation: 2,
                    ..assembler
                },
                ReceivedCallerIdentity {
                    subject_primary: 8,
                    issuer_revision: 8,
                    ..assembler
                },
                ReceivedCallerIdentity {
                    subject_role: 1,
                    ..assembler
                },
            ] {
                assert_eq!(
                    registry.authorize_system_memory_request(
                        mm_envelope(caller, anonymous),
                        operations
                    ),
                    Err(MmRuntimeLayoutError::UnauthorizedCaller)
                );
            }
            if !system {
                let old_block = ReceivedCallerIdentity {
                    subject_role: 4,
                    ..assembler
                };
                assert_eq!(registry.authorize_system_memory_request(mm_envelope(old_block,
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT), operations),
                    Err(MmRuntimeLayoutError::UnauthorizedCaller));
            }
            assert_eq!(registry.runtime_layout_count(), 0);
        }
        for roles in [
            &[1, 2, 3, 4][..],
            &[1, 2, 3, 4, 5, 6, 7, 8, 9][..],
            &shared::system_boot::C3_ROOT_ROLE_IDS[..],
            &shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[..],
            &[1, 2, 3, 4, 5, 6, 7, 11, 8][..],
        ] {
            let words = local_roster_fixture(roles);
            vacant
                .stage(BootMemoryImportStreamView::parse(&words).unwrap())
                .unwrap();
            assert_eq!(
                vacant.m1_local_system_contract(),
                Err(MmBootRegistryError::InvalidRecord)
            );
            vacant = MmBootRegistry::new();
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn source_factory_fixture() -> (MmBootRegistry<9, 9, 9>, ReceivedCallerIdentity) {
        let roles = shared::system_boot::m1_mm_client_contract(true)
            .iter()
            .map(|row| row.root_role_id)
            .collect::<std::vec::Vec<_>>();
        let words = local_roster_fixture(&roles);
        let mut registry = MmBootRegistry::<9, 9, 9>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&words).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        (
            registry,
            ReceivedCallerIdentity {
                subject_role: shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[7],
                ..driver_caller()
            },
        )
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn peer_source_import_reuses_only_a_bound_assembler_layout_and_charges_once() {
        use shared::memory_control_source::MemoryControlPeerSourceOffer;

        let roles = shared::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS;
        let words = local_roster_fixture(&roles);
        let mut registry = MmBootRegistry::<11, 11, 11>::new();
        registry.stage(BootMemoryImportStreamView::parse(&words).unwrap()).unwrap();
        registry.mark_ready().unwrap();
        let assembler = ReceivedCallerIdentity { subject_role: roles[shared::system_boot::ASSEMBLER_ROOT_INDEX], ..driver_caller() };
        let offer = MemoryControlPeerSourceOffer { sequence: 91, byte_length: 8193, root_index: shared::system_boot::ASSEMBLER_ROOT_INDEX as u32 };
        let initial_usage = registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage;

        // A peer offer cannot create the prior MM binding on its own.
        assert_eq!(registry.prepare_peer_source_import(offer), Err(MmRuntimeLayoutError::UnauthorizedCaller));
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, initial_usage);

        // Bind the imported Assembler root through the existing authenticated MM admission.
        let prepared = projection(registry.prepare_degraded_device_layout_reservation(assembler, request(3), spec(1, 12, false)).unwrap());
        registry.commit_device_layout_projection(prepared);
        let high_water = registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().request_high_water;
        let before = registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage;
        let operation = registry.prepare_peer_source_import(offer).unwrap();
        assert_eq!(operation.peer_sequence(), Some(91));
        assert!(operation.peer_import_request().is_some());
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().request_high_water, high_water);
        let charged = registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage;
        assert_eq!(charged.virtual_pages, before.virtual_pages + 3);
        assert_eq!(charged.resident_pages, before.resident_pages + 3);
        assert_eq!(registry.prepare_peer_source_import(offer), Ok(operation));
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, charged);

        assert_eq!(registry.prepare_peer_source_import(MemoryControlPeerSourceOffer { byte_length: 8194, ..offer }), Err(MmRuntimeLayoutError::StaleRequest));
        assert_eq!(registry.prepare_peer_source_import(MemoryControlPeerSourceOffer { root_index: 7, ..offer }), Err(MmRuntimeLayoutError::UnauthorizedCaller));
        assert_eq!(registry.prepare_peer_source_import(MemoryControlPeerSourceOffer { sequence: 92, root_index: 0, ..offer }), Err(MmRuntimeLayoutError::UnauthorizedCaller));

        // Journal-only exchange model: an unknown Import keeps the exact tuple and fee;
        // the authoritative physical result is deliberately supplied by this test closure.
        let first = operation.peer_import_request().unwrap();
        registry.progress_peer_source(|request| {
            assert_eq!(request, first);
            Err(runtime_native::trap::KernelCallError::Kernel(shared::kernel_abi::KernelStatus::WouldBlock))
        }).unwrap();
        assert_eq!(registry.prepare_peer_source_import(offer), Ok(operation));
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, charged);
        let identity = (1u64 << 32) | 9;
        registry.progress_peer_source(|request| {
            assert_eq!(request, first);
            Ok(runtime_native::trap::KernelCallSuccess { words: shared::memory_control_source::MemoryControlSourceObservation {
                source_identity: identity, state: shared::memory_service::MmSourceFactoryState::Building, source: None,
            }.words().unwrap() })
        }).unwrap();
        let building = registry.prepare_peer_source_import(offer).unwrap();
        assert_eq!(building.source_identity(), Some(identity));
        registry.progress_peer_source(|request| {
            assert_eq!(request, building.peer_import_request().unwrap());
            Err(runtime_native::trap::KernelCallError::Kernel(shared::kernel_abi::KernelStatus::AuditUnavailable))
        }).unwrap();
        assert_eq!(registry.prepare_peer_source_import(offer), Ok(building));
        registry.progress_peer_source(|request| {
            assert_eq!(request, building.peer_import_request().unwrap());
            Ok(runtime_native::trap::KernelCallSuccess { words: shared::memory_control_source::MemoryControlSourceObservation {
                source_identity: identity, state: shared::memory_service::MmSourceFactoryState::Closed, source: None,
            }.words().unwrap() })
        }).unwrap();
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, before);
        let closed = registry.prepare_peer_source_import(offer).unwrap();
        assert_eq!(closed.peer_sequence(), Some(91));
        assert_eq!(closed.phase(), Some(shared::memory_service::MmSourceFactoryState::Closed));
        assert!(closed.awaits_terminal_ack());
        let next_offer = MemoryControlPeerSourceOffer { sequence: 92, ..offer };
        let mut observes = 0;
        registry.progress_peer_source(|request| {
            assert_eq!(request, shared::memory_control_source::MemoryControlPeerSourceRequest::Observe);
            observes += 1;
            Ok(runtime_native::trap::KernelCallSuccess { words: next_offer.words().unwrap() })
        }).unwrap();
        assert_eq!(observes, 1, "a pending physical ACK must not start a second Import");
        assert_eq!(registry.prepare_peer_source_import(offer), Ok(closed));
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, before);
        registry.progress_pending_source(|request| {
            assert_eq!(request.action, shared::memory_control_source::MemoryControlSourceAction::Acknowledge);
            Ok(runtime_native::trap::KernelCallSuccess { words: shared::memory_control_source::MemoryControlSourceObservation {
                source_identity: identity, state: shared::memory_service::MmSourceFactoryState::Closed, source: None,
            }.words().unwrap() })
        }).unwrap();
        registry.progress_peer_source(|request| {
            assert_eq!(request, shared::memory_control_source::MemoryControlPeerSourceRequest::Observe);
            Ok(runtime_native::trap::KernelCallSuccess { words: [0; 3] })
        }).unwrap();
        assert_eq!(registry.layout(shared::system_boot::ASSEMBLER_ROOT_INDEX).unwrap().memory_usage, before);
    }

    // These fixtures verify the original MM business journal only. Observations supplied here
    // are not evidence of a live MemoryControl grant, HS release or actual IPC factory.
    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_factory_namespace_interleaves_with_anonymous_and_retains_unknown_begin() {
        use shared::memory_service::{
            MmAnonymousReservationSpec, MmSourceFactoryRequest as Source,
            MmSourceFactoryState as State, MmSystemMemoryRequest as Request,
        };
        let (mut registry, caller) = source_factory_fixture();
        let begin = Source::Begin {
            request: request(1),
            byte_length: 4097,
            binding: RawHandle::new(31, 1, HandleType::Buffer).unwrap(),
        };
        let first = registry.prepare_source_factory(caller, begin).unwrap();
        let first_virtual = first.virtual_operation();
        assert_eq!(first.operation(), first_virtual + 1);
        let usage = registry.layout(7).unwrap().memory_usage;
        let anon = Request::ReserveAnonymous {
            request: request(2),
            spec: MmAnonymousReservationSpec::new(1, 12).unwrap(),
        };
        assert_eq!(
            registry.prepare_anonymous_admission(caller, anon),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            registry.prepare_source_factory(caller, begin).unwrap(),
            first
        );
        let first = registry
            .observe_source_factory(first, 0, State::Unallocated)
            .unwrap();
        assert!(first.settled());
        assert_eq!(
            registry.layout(7).unwrap().memory_usage.virtual_pages,
            usage.virtual_pages - 2
        );
        assert_eq!(
            registry.layout(7).unwrap().memory_usage.resident_pages,
            usage.resident_pages - 2
        );
        let anon = registry.prepare_anonymous_admission(caller, anon).unwrap();
        assert_eq!(anon.operation().raw(), first.operation() + 1);
        // A non-layout Source journal entry never advances Kernel's layout-slot generation.
        assert!(
            matches!(registry.runtime_layouts[0], MmRuntimeLayoutSlot::Projecting(record) if record.id.generation()==1)
        );
        registry
            .commit_anonymous_admission_after_kernel_commit(anon, 11, 0)
            .unwrap();
        let second = registry
            .prepare_source_factory(
                caller,
                Source::Begin {
                    request: request(3),
                    byte_length: 4097,
                    binding: RawHandle::new(31, 1, HandleType::Buffer).unwrap(),
                },
            )
            .unwrap();
        assert_eq!(second.virtual_operation(), first.operation() + 2);
        assert_eq!(second.operation(), first.operation() + 3);
        assert_ne!(second.object(), first.object());
        assert_ne!(second.mapping_id(), first.mapping_id());
        assert_eq!(
            registry.prepare_source_factory(caller, begin),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_factory_terminal_requires_ack_and_exhaustion_is_effect_free() {
        use shared::memory_service::{
            MmSourceFactoryRequest as Source, MmSourceFactoryState as State,
        };
        let (mut registry, caller) = source_factory_fixture();
        let buffer = RawHandle::new(31, 1, HandleType::Buffer).unwrap();
        let begin = Source::Begin {
            request: request(1),
            byte_length: 4096,
            binding: buffer,
        };
        let first = registry.prepare_source_factory(caller, begin).unwrap();
        let first = registry
            .observe_source_factory(first, (1u64 << 32) | 7, State::Closed)
            .unwrap();
        let usage = registry.layout(7).unwrap().memory_usage;
        assert_eq!(
            registry
                .observe_source_factory(first, (1u64 << 32) | 7, State::Closed)
                .unwrap(),
            first
        );
        assert_eq!(registry.layout(7).unwrap().memory_usage, usage);
        let next_source = Source::Begin {
            request: request(2),
            byte_length: 4096,
            binding: buffer,
        };
        let next_anonymous = shared::memory_service::MmSystemMemoryRequest::ReserveAnonymous {
            request: request(2),
            spec: shared::memory_service::MmAnonymousReservationSpec::new(1, 12).unwrap(),
        };
        let before = (
            registry.next_layout_operation,
            registry.next_memory_object_slot,
            registry.next_mapping_id,
            registry.layout(7).unwrap().memory_usage,
            registry.layout(7).unwrap().request_high_water,
            registry.runtime_layout_count(),
        );
        assert!(first.awaits_terminal_ack());
        // A vacant original journal slot cannot prove that MM received the prior business ACK.
        assert!(registry
            .runtime_layouts
            .iter()
            .any(|slot| matches!(slot, MmRuntimeLayoutSlot::Vacant { .. })));
        assert_eq!(
            registry.prepare_source_factory(caller, next_source),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            registry.prepare_anonymous_admission(caller, next_anonymous),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            (
                registry.next_layout_operation,
                registry.next_memory_object_slot,
                registry.next_mapping_id,
                registry.layout(7).unwrap().memory_usage,
                registry.layout(7).unwrap().request_high_water,
                registry.runtime_layout_count()
            ),
            before
        );
        assert_eq!(
            registry.prepare_source_factory(caller, begin).unwrap(),
            first
        );
        assert!(
            matches!(registry.runtime_layouts[0], MmRuntimeLayoutSlot::Source(record) if record==first)
        );
        let first = registry.acknowledge_source_factory(first).unwrap();
        assert!(!first.awaits_terminal_ack());
        let next_operation = registry.next_layout_operation;
        registry.next_layout_operation = u64::MAX - 1;
        assert_eq!(
            registry.prepare_source_factory(caller, next_source),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
        assert!(registry
            .runtime_layouts
            .iter()
            .any(|slot| matches!(slot, MmRuntimeLayoutSlot::Source(record) if *record==first)));
        assert_eq!(
            (
                registry.next_memory_object_slot,
                registry.next_mapping_id,
                registry.layout(7).unwrap().memory_usage,
                registry.layout(7).unwrap().request_high_water,
                registry.runtime_layout_count()
            ),
            (before.1, before.2, before.3, before.4, before.5)
        );
        registry.next_layout_operation = next_operation;
        let second = registry
            .prepare_source_factory(caller, next_source)
            .unwrap();
        assert_eq!(
            registry.prepare_source_factory(caller, begin),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        let second = registry
            .observe_source_factory(second, 0, State::Unallocated)
            .unwrap();
        let source_count = registry.runtime_layout_count();
        let usage = registry.layout(7).unwrap().memory_usage;
        let object = registry.next_memory_object_slot;
        let mapping = registry.next_mapping_id;
        registry.next_layout_operation = u64::MAX - 1;
        assert_eq!(
            registry.prepare_source_factory(
                caller,
                Source::Begin {
                    request: request(3),
                    byte_length: 4096,
                    binding: buffer
                }
            ),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
        assert_eq!(
            (registry.next_memory_object_slot, registry.next_mapping_id),
            (object, mapping)
        );
        assert_eq!(registry.layout(7).unwrap().memory_usage, usage);
        assert_eq!(registry.runtime_layout_count(), source_count);
        assert!(registry
            .runtime_layouts
            .iter()
            .any(|slot| matches!(slot, MmRuntimeLayoutSlot::Source(record) if *record==second)));
        registry.next_layout_operation = 100;
        let third = registry
            .prepare_source_factory(
                caller,
                Source::Begin {
                    request: request(3),
                    byte_length: 4096,
                    binding: buffer,
                },
            )
            .unwrap();
        assert_eq!(third.virtual_operation(), 100);
        assert_eq!(third.operation(), 101);
        assert!(
            matches!(registry.runtime_layouts[0], MmRuntimeLayoutSlot::Source(record) if record.operation()==101)
        );
        assert_eq!(
            registry.observe_source_factory(second, 0, State::Unallocated),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.observe_source_factory(first, (1u64 << 32) | 7, State::Closed),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_provider_recovery_keeps_unknown_charges_and_requires_known_ack() {
        use runtime_native::trap::{KernelCallError, KernelCallSuccess};
        use shared::kernel_abi::KernelStatus;
        use shared::memory_control_source::{
            MemoryControlSourceAction as Action, MemoryControlSourceObservation,
        };
        use shared::memory_service::{
            MmSourceFactoryRequest as Source, MmSourceFactoryState as State, MmSystemMemoryReply,
        };
        let (mut registry, caller) = source_factory_fixture();
        let buffer = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        let reply = RawHandle::new(4, 1, HandleType::Reply).unwrap();
        let request = |n| MmSystemMemoryRequestId::new(n).unwrap();
        let begin = Source::Begin {
            request: request(1),
            byte_length: 4096,
            binding: buffer,
        };
        let first_operation = registry.next_layout_operation + 1;
        let initial_usage = registry.layout(7).unwrap().memory_usage;
        assert_eq!(
            registry.handle_source_factory(caller, begin, reply, |_| Err(KernelCallError::Kernel(
                KernelStatus::ResourceExhausted
            ))),
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        let charged = registry.layout(7).unwrap().memory_usage;
        assert_eq!(charged.resident_pages, initial_usage.resident_pages + 1);
        registry
            .progress_pending_source(|control| {
                assert_eq!(control.action, Action::Cancel);
                assert_eq!(control.reply, RawHandle::INVALID);
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            })
            .unwrap();
        assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
        // Finite callback fixture: only the typed exact negative result is a terminal.
        registry
            .progress_pending_source(|control| {
                assert_eq!(control.action, Action::Cancel);
                Ok(KernelCallSuccess {
                    words: MemoryControlSourceObservation {
                        source_identity: 0,
                        state: State::Unallocated,
                        source: None,
                    }
                    .words()
                    .unwrap(),
                })
            })
            .unwrap();
        assert_eq!(registry.layout(7).unwrap().memory_usage, initial_usage);
        assert_eq!(
            registry.handle_source_factory(caller, begin, reply, |_| panic!(
                "negative replay has no exchange"
            )),
            Ok(MmSystemMemoryReply::SourceFactory {
                operation: first_operation,
                state: State::Unallocated,
                source: None
            })
        );
        let second = Source::Begin {
            request: request(2),
            byte_length: 4096,
            binding: buffer,
        };
        let identity = 1u64 << 32 | 7;
        let response = registry
            .handle_source_factory(caller, second, reply, |control| {
                assert_eq!(control.action, Action::Begin);
                assert_eq!(control.buffer, buffer);
                Ok(KernelCallSuccess {
                    words: MemoryControlSourceObservation {
                        source_identity: identity,
                        state: State::Building,
                        source: None,
                    }
                    .words()
                    .unwrap(),
                })
            })
            .unwrap();
        let MmSystemMemoryReply::SourceFactory { operation, .. } = response else {
            panic!()
        };
        let charged = registry.layout(7).unwrap().memory_usage;
        let cancel = Source::Cancel {
            request: request(3),
            operation,
        };
        let mut attempts = 0;
        assert_eq!(
            registry.handle_source_factory(caller, cancel, reply, |control| {
                attempts += 1;
                if control.action == Action::Acknowledge {
                    return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                }
                assert_eq!(control.action, Action::Cancel);
                Ok(KernelCallSuccess {
                    words: [identity, State::Closed as u64, 0],
                })
            }),
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        );
        assert_eq!(attempts, 2);
        assert_eq!(registry.layout(7).unwrap().memory_usage, initial_usage);
        assert!(charged.resident_pages > initial_usage.resident_pages);
        assert_eq!(
            registry.prepare_source_factory(
                caller,
                Source::Begin {
                    request: request(4),
                    byte_length: 4096,
                    binding: buffer
                }
            ),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        registry
            .progress_pending_source(|control| {
                assert_eq!(control.action, Action::Acknowledge);
                assert_eq!(control.source_identity, identity);
                Ok(KernelCallSuccess {
                    words: [identity, State::Closed as u64, 0],
                })
            })
            .unwrap();
        registry
            .prepare_source_factory(
                caller,
                Source::Begin {
                    request: request(4),
                    byte_length: 4096,
                    binding: buffer,
                },
            )
            .unwrap();
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_background_queries_known_begin_write_and_sealed_until_ack() {
        use runtime_native::trap::{KernelCallError, KernelCallSuccess};
        use shared::kernel_abi::KernelStatus;
        use shared::memory_control_source::{
            MemoryControlSourceAction as Action, MemoryControlSourceObservation as Observation,
        };
        use shared::memory_service::{
            MmSourceFactoryRequest as Source, MmSourceFactoryState as State,
        };
        // Business journal fixture only. These typed responses do not establish actual death,
        // physical closure or MM authority; the original joint Native/Guest gate stays open.
        for last in [Action::Begin, Action::Write, Action::Seal] {
            let (mut registry, caller) = source_factory_fixture();
            let initial = registry.layout(7).unwrap().memory_usage;
            let buffer = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
            let reply = RawHandle::new(4, 1, HandleType::Reply).unwrap();
            let source = RawHandle::new(5, 1, HandleType::Source).unwrap();
            let identity = (1_u64 << 32) | 7;
            let request = |id| MmSystemMemoryRequestId::new(id).unwrap();
            let observation = |state, source| KernelCallSuccess {
                words: Observation {
                    source_identity: identity,
                    state,
                    source,
                }
                .words()
                .unwrap(),
            };
            let begun = registry
                .handle_source_factory(
                    caller,
                    Source::Begin {
                        request: request(1),
                        byte_length: 4096,
                        binding: buffer,
                    },
                    reply,
                    |control| {
                        assert_eq!(control.action, Action::Begin);
                        Ok(observation(State::Building, None))
                    },
                )
                .unwrap();
            let shared::memory_service::MmSystemMemoryReply::SourceFactory { operation, .. } =
                begun
            else {
                panic!()
            };
            if last != Action::Begin {
                registry
                    .handle_source_factory(
                        caller,
                        Source::Write {
                            request: request(2),
                            operation,
                            page_index: 0,
                            buffer_offset: 0,
                            buffer,
                        },
                        reply,
                        |_| Ok(observation(State::Building, None)),
                    )
                    .unwrap();
            }
            if last == Action::Seal {
                registry
                    .handle_source_factory(
                        caller,
                        Source::Seal {
                            request: request(3),
                            operation,
                        },
                        reply,
                        |_| Ok(observation(State::Sealed, Some(source))),
                    )
                    .unwrap();
            }
            let charged = registry.layout(7).unwrap().memory_usage;
            assert_eq!(charged.resident_pages, initial.resident_pages + 1);
            let allocation_ids = (
                registry.next_layout_operation,
                registry.next_memory_object_slot,
                registry.next_mapping_id,
            );
            let pending_sources = |registry: &MmBootRegistry<9, 9, 9>| {
                core::array::from_fn::<_, MM_RUNTIME_LAYOUT_MAX_RESERVATIONS, _>(|index| {
                    match registry.runtime_layouts[index] {
                        MmRuntimeLayoutSlot::Source(operation) => Some(operation),
                        _ => None,
                    }
                })
            };
            let journal = pending_sources(&registry);
            for status in [
                KernelStatus::AuditUnavailable,
                KernelStatus::WouldBlock,
                KernelStatus::WouldBlock,
            ] {
                registry
                    .progress_pending_source(|control| {
                        assert_eq!(control.action, Action::Query);
                        assert_eq!(
                            (
                                control.reply,
                                control.residency_operation,
                                control.source_identity
                            ),
                            (RawHandle::INVALID, operation, identity)
                        );
                        Err(KernelCallError::Kernel(status))
                    })
                    .unwrap();
                assert_eq!(pending_sources(&registry), journal);
                assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
                assert_eq!(
                    (
                        registry.next_layout_operation,
                        registry.next_memory_object_slot,
                        registry.next_mapping_id
                    ),
                    allocation_ids
                );
            }
            registry
                .progress_pending_source(|control| {
                    assert_eq!(control.action, Action::Query);
                    Ok(observation(State::Closing, None))
                })
                .unwrap();
            assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
            let closing = pending_sources(&registry);
            for _ in 0..3 {
                registry
                    .progress_pending_source(|control| {
                        assert_eq!(control.action, Action::Query);
                        assert_eq!(
                            (
                                control.reply,
                                control.residency_operation,
                                control.source_identity
                            ),
                            (RawHandle::INVALID, operation, identity)
                        );
                        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                    })
                    .unwrap();
                assert_eq!(pending_sources(&registry), closing);
                assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
                assert_eq!(
                    (
                        registry.next_layout_operation,
                        registry.next_memory_object_slot,
                        registry.next_mapping_id
                    ),
                    allocation_ids
                );
            }
            assert_eq!(
                registry.progress_pending_source(|control| {
                    assert_eq!(control.action, Action::Query);
                    Err(KernelCallError::Kernel(KernelStatus::WrongState))
                }),
                Err(KernelCallError::Kernel(KernelStatus::WrongState))
            );
            assert_eq!(pending_sources(&registry), closing);
            assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
            assert_eq!(
                (
                    registry.next_layout_operation,
                    registry.next_memory_object_slot,
                    registry.next_mapping_id
                ),
                allocation_ids
            );
            registry
                .progress_pending_source(|control| {
                    if control.action == Action::Acknowledge {
                        return Err(KernelCallError::Kernel(
                            shared::kernel_abi::KernelStatus::WouldBlock,
                        ));
                    }
                    assert_eq!(control.action, Action::Query);
                    Ok(observation(State::Closed, None))
                })
                .unwrap();
            assert_eq!(registry.layout(7).unwrap().memory_usage, initial);
            assert_eq!(
                registry.prepare_source_factory(
                    caller,
                    Source::Begin {
                        request: request(4),
                        byte_length: 4096,
                        binding: buffer
                    }
                ),
                Err(MmRuntimeLayoutError::WrongPhase)
            );
            registry
                .progress_pending_source(|control| {
                    assert_eq!(control.action, Action::Acknowledge);
                    assert_eq!(control.source_identity, identity);
                    Ok(observation(State::Closed, None))
                })
                .unwrap();
            registry
                .progress_pending_source(|_| panic!("known ACK is not replayed"))
                .unwrap();
            assert_eq!(registry.layout(7).unwrap().memory_usage, initial);
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn source_background_query_is_bounded_and_fair_when_old_source_is_live_or_unknown() {
        use runtime_native::trap::{KernelCallError, KernelCallSuccess};
        use shared::memory_control_source::{
            MemoryControlSourceAction as Action, MemoryControlSourceObservation as Observation,
        };
        use shared::memory_service::{
            MmSourceFactoryRequest as Source, MmSourceFactoryState as State, MmSystemMemoryReply,
        };
        let (mut registry, caller) = source_factory_fixture();
        let buffer = RawHandle::new(3, 1, HandleType::Buffer).unwrap();
        let reply = RawHandle::new(4, 1, HandleType::Reply).unwrap();
        let mut operations = std::vec::Vec::new();
        for request in 1..=2 {
            let response = registry
                .handle_source_factory(
                    caller,
                    Source::Begin {
                        request: MmSystemMemoryRequestId::new(request).unwrap(),
                        byte_length: 4096,
                        binding: buffer,
                    },
                    reply,
                    |_| {
                        Ok(KernelCallSuccess {
                            words: [(1_u64 << 32) | request, State::Building as u64, 0],
                        })
                    },
                )
                .unwrap();
            let MmSystemMemoryReply::SourceFactory { operation, .. } = response else {
                panic!()
            };
            operations.push(operation);
        }
        let charged = registry.layout(7).unwrap().memory_usage;
        for turn in 0..6 {
            let mut calls = 0;
            registry
                .progress_pending_source(|control| {
                    calls += 1;
                    assert_eq!(control.action, Action::Query);
                    assert_eq!(control.residency_operation, operations[turn % 2]);
                    if turn % 2 == 0 {
                        return Err(KernelCallError::Kernel(
                            shared::kernel_abi::KernelStatus::WouldBlock,
                        ));
                    }
                    Ok(KernelCallSuccess {
                        words: Observation {
                            source_identity: control.source_identity,
                            state: State::Building,
                            source: None,
                        }
                        .words()
                        .unwrap(),
                    })
                })
                .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(registry.layout(7).unwrap().memory_usage, charged);
        }
    }

    /// Expand the existing strict single-root import fixture into a complete local stream. Each
    /// root keeps one distinct object/page/address space and its own charge role; these test
    /// records carry no live kernel authority and use fixture budgets, not M1 resource evidence.
    #[cfg(feature = "c4-memory-import")]
    fn local_roster_fixture(roles: &[u64]) -> std::vec::Vec<u64> {
        let base = fixture();
        let view = BootMemoryImportStreamView::parse(&base).unwrap();
        let root_base = view.root_payload(0).unwrap();
        let object_base = view.object_payload(0).unwrap();
        let page_base = view.page_payload(0).unwrap();
        let count = roles.len();
        let mut words = std::vec![0; expected_stream_words(count, count, count, 0).unwrap()];
        words[..BOOT_MEMORY_IMPORT_HEADER_WORDS]
            .copy_from_slice(&base[..BOOT_MEMORY_IMPORT_HEADER_WORDS]);
        words[2] = words.len() as u64;
        words[3] = pack(count as u32, count as u32);
        words[4] = pack(count as u32, 0);
        words[11] = pack(32, 1);
        words[12] = count as u64 + 1;
        words[13] = count as u64 + 1;
        let mut offset = BOOT_MEMORY_IMPORT_HEADER_WORDS;
        for (index, role) in roles.iter().enumerate() {
            put_record_header(
                &mut words,
                offset,
                ROOT_TAG,
                index,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
            );
            let payload = &mut words[offset + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                ..offset
                    + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
            payload.copy_from_slice(root_base);
            payload[0] = index as u64;
            payload[1] = *role;
            payload[2] = pack(16 + index as u32, 1);
            payload[10] = index as u64 + 1;
            payload[11] = pack(index as u32, 1);
            offset +=
                BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        }
        for (index, role) in roles.iter().enumerate() {
            put_record_header(
                &mut words,
                offset,
                OBJECT_TAG,
                index,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
            );
            let payload = &mut words[offset + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                ..offset
                    + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
            payload.copy_from_slice(object_base);
            payload[1] = pack(index as u32, 0);
            payload[2] = pack(index as u32, 1);
            payload[3] = index as u64 + 1;
            payload[5] = index as u64 + 1;
            payload[9] = *role;
            payload[26] = payload[3];
            payload[28] = payload[2];
            payload[31] = payload[5];
            payload[35] = *role;
            payload[45] = pack(16 + index as u32, 1);
            offset +=
                BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        }
        for index in 0..count {
            put_record_header(
                &mut words,
                offset,
                PAGE_TAG,
                index,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            );
            let payload = &mut words[offset + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                ..offset
                    + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS];
            payload.copy_from_slice(page_base);
            payload[0] = pack(index as u32, 0);
            payload[5] = payload[0];
            payload[7] = pack(index as u32, 1);
            payload[8] += index as u64;
            payload[9] += index as u64;
            offset +=
                BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        }
        let digest = compute_transfer_digest(&words);
        put_digest(&mut words, 18, digest);
        words
    }

    fn request(raw: u64) -> MmSystemMemoryRequestId {
        MmSystemMemoryRequestId::new(raw).unwrap()
    }

    fn spec(page_count: u32, alignment_log2: u8, writable: bool) -> MmDeviceLayoutSpec {
        MmDeviceLayoutSpec::new(page_count, alignment_log2, writable).unwrap()
    }

    fn projection(decision: MmRuntimeLayoutReserveDecision) -> PreparedMmRuntimeLayoutProjection {
        match decision {
            MmRuntimeLayoutReserveDecision::Project(prepared) => prepared,
            MmRuntimeLayoutReserveDecision::Ready(_) => {
                panic!("expected an unpublished projection")
            }
        }
    }

    fn bulk_caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            subject_role: 3,
            ..driver_caller()
        }
    }

    #[test]
    fn pinned_dma_uses_the_root_request_sequence_without_a_virtual_reservation() {
        let caller = driver_caller();
        let profile = DmaWindowProfileKey::new(17).unwrap();
        let other_profile = DmaWindowProfileKey::new(18).unwrap();
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let device = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, request(2), spec(1, 12, false))
                .unwrap(),
        );
        registry.commit_device_layout_projection(device);
        let regions = registry.layout(0).unwrap().regions().count();
        let operation = registry.next_layout_operation;
        #[cfg(feature = "c4-memory-import")]
        let usage = registry.layout(0).unwrap().memory_usage;

        for stale in [request(1), request(2)] {
            assert_eq!(
                registry.prepare_pinned_dma_window_publication(caller, stale, profile),
                Err(MmRuntimeLayoutError::StaleRequest)
            );
        }
        let first = registry
            .prepare_pinned_dma_window_publication(caller, request(3), profile)
            .unwrap();
        assert_eq!(first.requester().process().slot, caller.process_slot);
        assert_eq!(
            first.address_space(),
            registry.layout(0).unwrap().address_space()
        );
        assert_eq!(first.request(), request(3));
        assert_eq!(first.profile_key(), profile);
        assert_eq!(registry.layout(0).unwrap().request_high_water, 3);
        assert_eq!(registry.layout(0).unwrap().regions().count(), regions);
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(registry.next_layout_operation, operation);
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(registry.layout(0).unwrap().memory_usage, usage);
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(caller, request(3), other_profile),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                caller,
                request(3),
                spec(1, 12, false)
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                caller,
                request(4),
                spec(1, 12, false)
            ),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(caller, request(4), other_profile),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        let retry = registry
            .prepare_pinned_dma_window_publication(caller, request(3), profile)
            .unwrap();
        assert_eq!(retry, first);
        // The first op5 result may be unknown; dropping its local token cannot release the key.
        drop(first);
        registry.commit_pinned_dma_window_publication(retry);
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(caller, request(4), profile),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        let newer_device = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, request(4), spec(1, 12, false))
                .unwrap(),
        );
        registry.commit_device_layout_projection(newer_device);
        assert_eq!(registry.layout(0).unwrap().request_high_water, 4);
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(caller, request(4), other_profile),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        let replay = registry
            .prepare_pinned_dma_window_publication(caller, request(3), profile)
            .unwrap();
        assert!(replay.admission.published);
    }

    #[test]
    fn pinned_dma_admission_is_bounded_and_caller_local() {
        let caller = driver_caller();
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let first_profile = DmaWindowProfileKey::new(1).unwrap();
        let pending = registry
            .prepare_pinned_dma_window_publication(caller, request(1), first_profile)
            .unwrap();
        let wrong_caller = ReceivedCallerIdentity {
            process_generation: caller.process_generation + 1,
            ..caller
        };
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(wrong_caller, request(1), first_profile),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(caller, request(2), first_profile),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        registry.commit_pinned_dma_window_publication(pending);
        for index in 1..shared::boot_root::MAX_ROOT_IMAGE_MAPPINGS {
            let profile = DmaWindowProfileKey::new(index as u64 + 1).unwrap();
            let admitted = registry
                .prepare_pinned_dma_window_publication(caller, request(index as u64 + 1), profile)
                .unwrap();
            registry.commit_pinned_dma_window_publication(admitted);
        }
        let previous_high_water = registry.layout(0).unwrap().request_high_water;
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(
                caller,
                request(previous_high_water + 1),
                DmaWindowProfileKey::new(previous_high_water + 1).unwrap(),
            ),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
        assert_eq!(
            registry.layout(0).unwrap().request_high_water,
            previous_high_water
        );
    }

    #[test]
    fn pinned_dma_and_bulk_keys_are_isolated_by_authenticated_root() {
        let mut registry = MmBootRegistry::<2, 2, 2>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let bulk_owner = ReceivedCallerIdentity {
            process_slot: 9,
            ..bulk_caller()
        };
        let other = driver_caller();
        let owner_dma = registry
            .prepare_pinned_dma_window_publication(
                bulk_owner,
                request(1),
                DmaWindowProfileKey::new(17).unwrap(),
            )
            .unwrap();
        assert_eq!(owner_dma.requester().process().slot, 9);
        assert_eq!(registry.layout(1).unwrap().request_high_water, 1);
        assert_eq!(registry.layout(0).unwrap().request_high_water, 0);
        assert_eq!(
            registry.prepare_degraded_bulk_buffer_window_reservation(
                bulk_owner,
                request(1),
                BulkBufferProfileKey::new(17).unwrap(),
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        let other_dma = registry
            .prepare_pinned_dma_window_publication(
                other,
                request(1),
                DmaWindowProfileKey::new(18).unwrap(),
            )
            .unwrap();
        registry.commit_pinned_dma_window_publication(other_dma);
        registry.commit_pinned_dma_window_publication(owner_dma);
        let bulk = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(
                    bulk_owner,
                    request(2),
                    BulkBufferProfileKey::new(17).unwrap(),
                )
                .unwrap(),
        );
        assert_eq!(bulk.record().requester().process().slot, 9);
        assert_eq!(registry.layout(1).unwrap().request_high_water, 2);
        assert_eq!(registry.layout(0).unwrap().request_high_water, 1);
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(
                bulk_owner,
                request(2),
                DmaWindowProfileKey::new(19).unwrap(),
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        registry.abort_runtime_layout_projection(bulk);
    }

    #[test]
    fn candidate_owns_records_and_activation_is_monotonic() {
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        {
            let words = fixture();
            let view = BootMemoryImportStreamView::parse(&words).unwrap();
            registry.stage(view).unwrap();
        }
        assert_eq!(registry.phase(), MmBootRegistryPhase::Candidate);
        assert_eq!(registry.header().unwrap().registry_digest, [0x22; 32]);
        assert_eq!(
            (
                registry.root(0).unwrap().layout_window_start,
                registry.root(0).unwrap().layout_window_end,
            ),
            (0x4000, 0x4000_0000)
        );
        assert_eq!(
            registry.root(0).unwrap().address_space,
            BootMemoryImportIdentity {
                slot: 3,
                generation: 1,
            }
        );
        assert_eq!(registry.object(0).unwrap().package_instance, 4);
        assert_eq!(registry.page(0).unwrap().content_digest, [0x73; 32]);
        let layout = registry.layout(0).unwrap();
        assert_eq!(layout.root_index(), Some(0));
        assert_eq!(
            layout.address_space(),
            registry.root(0).unwrap().address_space
        );
        assert_eq!(layout.layout_generation(), 1);
        assert_eq!(layout.window(), (0x4000, 0x4000_0000));
        assert_eq!(layout.initial_region_count(), 1);
        let initial = layout.regions().next().unwrap();
        assert_eq!(initial.kind(), RegionKind::PrivateData);
        assert_eq!((initial.start(), initial.size()), (0x4000, 4096));
        assert_eq!(
            registry.stage(BootMemoryImportStreamView::parse(&fixture()).unwrap()),
            Err(MmBootRegistryError::WrongPhase)
        );
        registry.mark_ready().unwrap();
        registry.mark_ready().unwrap();
        assert_eq!(registry.phase(), MmBootRegistryPhase::Active);
    }

    #[test]
    fn capacity_failure_is_effect_free_and_final_registry_is_not_a_stream_shadow() {
        let words = fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        let mut no_root_capacity = MmBootRegistry::<0, 1, 1>::new();
        assert_eq!(
            no_root_capacity.stage(view),
            Err(MmBootRegistryError::CapacityExceeded)
        );
        assert_eq!(no_root_capacity.phase(), MmBootRegistryPhase::Vacant);
        assert_eq!(no_root_capacity.header(), None);
        let registry_bytes = size_of::<SystemMmBootRegistry>();
        #[cfg(not(feature = "c4-memory-import"))]
        assert!(registry_bytes < MM_BOOT_IMPORT_MAX_BYTES);
        #[cfg(feature = "c4-memory-import")]
        {
            // Runtime request tombstones are new owned state, not a copy of the import stream.
            let journal_bytes = size_of::<
                [Option<MmAnonymousOperation>; anonymous::MM_ANONYMOUS_OPERATION_CAPACITY],
            >();
            assert!(registry_bytes - journal_bytes < MM_BOOT_IMPORT_MAX_BYTES);
            std::println!(
                "C4 MM registry: {registry_bytes} bytes, anonymous journal: {journal_bytes} bytes"
            );
        }
    }

    #[test]
    fn runtime_projection_abort_release_and_generation_reuse_are_atomic() {
        let caller = driver_caller();
        let first_request = request(1);
        let first_spec = spec(1, 12, true);
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        let words = fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        registry.stage(view).unwrap();
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(
                caller,
                first_request,
                DmaWindowProfileKey::new(17).unwrap(),
            ),
            Err(MmRuntimeLayoutError::NotActive)
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(caller, first_request, first_spec,),
            Err(MmRuntimeLayoutError::NotActive)
        );
        registry.mark_ready().unwrap();
        let wrong_generation = ReceivedCallerIdentity {
            subject_primary: 8,
            issuer_revision: 8,
            ..caller
        };
        assert_eq!(
            registry.prepare_pinned_dma_window_publication(
                wrong_generation,
                first_request,
                DmaWindowProfileKey::new(17).unwrap(),
            ),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                wrong_generation,
                first_request,
                first_spec,
            ),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );

        let first = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, first_request, first_spec)
                .unwrap(),
        );
        assert_eq!(
            first.record().requester().process(),
            BootMemoryImportIdentity {
                slot: caller.process_slot,
                generation: caller.process_generation,
            }
        );
        assert_eq!(first.record().request(), first_request);
        assert_eq!(
            first.record().id(),
            VirtualLayoutReservationId::new(0, 1).unwrap()
        );
        assert_eq!(first.record().operation().raw(), 1);
        assert_eq!(first.record().boot_generation(), 7);
        assert_eq!(first.record().entropy_quality(), 0);
        assert_ne!(first.record().entropy_binding_digest(), [0; 32]);
        let first_entropy_binding = first.record().entropy_binding_digest();
        assert_eq!(first.record().region().kind(), RegionKind::Device);
        assert_eq!(
            (
                first.record().region().guard_low_size(),
                first.record().region().guard_high_size(),
            ),
            (PAGE_SIZE, PAGE_SIZE)
        );
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(
            registry.device_layout_reservation(first.record().id()),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        registry.abort_runtime_layout_projection(first);
        assert_eq!(registry.runtime_layout_count(), 0);
        assert_eq!(registry.layout(0).unwrap().regions().count(), 1);

        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                caller,
                first_request,
                spec(2, 13, false),
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        let second = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, first_request, first_spec)
                .unwrap(),
        );
        assert_eq!(
            second.record().id(),
            VirtualLayoutReservationId::new(0, 1).unwrap()
        );
        assert_eq!(second.record().operation().raw(), 2);
        assert_eq!(second.record().entropy_quality(), 0);
        assert_eq!(
            second.record().entropy_binding_digest(),
            first_entropy_binding
        );
        let published = registry.commit_device_layout_projection(second);
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(
            registry.device_layout_reservation(published.id()),
            Ok(published)
        );
        assert_eq!(
            registry.runtime_layout_release_target(caller, first_request, published.id()),
            Ok(Some(published))
        );
        assert_eq!(
            registry
                .prepare_degraded_device_layout_reservation(caller, first_request, first_spec)
                .unwrap(),
            MmRuntimeLayoutReserveDecision::Ready(published)
        );

        let release = registry
            .prepare_device_layout_release(caller, first_request, published.id())
            .unwrap()
            .unwrap();
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(
            registry.runtime_layout_release_target(caller, first_request, published.id()),
            Ok(Some(published))
        );
        assert_eq!(
            registry.device_layout_reservation(published.id()),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        registry.commit_runtime_layout_release_after_ack(release);
        assert_eq!(registry.runtime_layout_count(), 0);
        assert_eq!(registry.layout(0).unwrap().regions().count(), 1);
        assert_eq!(
            registry.runtime_layout_release_target(caller, first_request, published.id()),
            Ok(None)
        );
        assert_eq!(
            registry.runtime_layout_release_target(caller, request(2), published.id()),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.prepare_device_layout_release(caller, first_request, published.id()),
            Ok(None)
        );
        assert_eq!(
            registry.prepare_device_layout_release(caller, request(2), published.id()),
            Err(MmRuntimeLayoutError::StaleRequest)
        );

        let next_request = request(2);
        let next = projection(
            registry
                .prepare_degraded_device_layout_reservation(
                    caller,
                    next_request,
                    spec(1, 12, false),
                )
                .unwrap(),
        );
        assert_eq!(
            next.record().id(),
            VirtualLayoutReservationId::new(0, 2).unwrap()
        );
        assert_eq!(next.record().operation().raw(), 3);
        assert_eq!(next.record().entropy_quality(), 0);
        assert_ne!(
            next.record().entropy_binding_digest(),
            first_entropy_binding
        );
        assert_eq!(
            registry.prepare_device_layout_release(caller, first_request, published.id()),
            Ok(None)
        );
        assert_eq!(
            registry.prepare_device_layout_release(
                caller,
                next_request,
                VirtualLayoutReservationId::new(1000, 1).unwrap(),
            ),
            Err(MmRuntimeLayoutError::StaleReservation)
        );
        registry.abort_runtime_layout_projection(next);
    }

    #[test]
    fn caller_identity_is_derived_from_the_active_boot_root_and_then_bound() {
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let caller = driver_caller();

        for forged in [
            ReceivedCallerIdentity {
                subject_primary: 8,
                issuer_revision: 8,
                ..caller
            },
            ReceivedCallerIdentity {
                workspace_id: 4,
                ..caller
            },
            ReceivedCallerIdentity {
                package_instance_id: 5,
                ..caller
            },
            ReceivedCallerIdentity {
                subject_kind: ReceivedSubjectKind::User,
                issuer_kind: ReceivedIssuerKind::Assembler,
                subject_primary: 9,
                subject_role: 0,
                issuer_revision: 9,
                ..caller
            },
        ] {
            assert_eq!(
                registry.prepare_degraded_device_layout_reservation(
                    forged,
                    request(1),
                    spec(1, 12, false),
                ),
                Err(MmRuntimeLayoutError::UnauthorizedCaller)
            );
        }

        let prepared = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, request(1), spec(1, 12, false))
                .unwrap(),
        );
        registry.commit_device_layout_projection(prepared);
        let other_process = ReceivedCallerIdentity {
            process_slot: caller.process_slot + 1,
            ..caller
        };
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                other_process,
                request(1),
                spec(1, 12, false),
            ),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
    }

    #[test]
    fn bulk_target_derives_both_address_spaces_from_the_sealed_registry() {
        let mut registry = MmBootRegistry::<2, 2, 2>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
            .unwrap();
        assert_eq!(registry.bulk_window(0).unwrap().profile_key, 18);
        assert_eq!(registry.bulk_window(1).unwrap().profile_key, 17);
        registry.mark_ready().unwrap();
        let caller = ReceivedCallerIdentity {
            subject_role: 3,
            ..driver_caller()
        };
        let target = registry
            .bulk_buffer_window_target(caller, BulkBufferProfileKey::new(17).unwrap())
            .unwrap();
        assert_eq!(
            target.owner_address_space(),
            BootMemoryImportIdentity {
                slot: 4,
                generation: 1
            }
        );
        assert_eq!(
            target.imported_profile().unwrap().owner_object,
            BootMemoryImportIdentity {
                slot: 1,
                generation: 1
            }
        );
        assert_eq!(
            target.imported_profile().unwrap().provider_address_space,
            BootMemoryImportIdentity {
                slot: 3,
                generation: 1
            }
        );
        assert_eq!(target.imported_profile().unwrap().endpoint_client_slot, 1);
        assert_eq!(target.requester().root_role(), 3);
        assert_eq!(
            registry.bulk_buffer_window_target(caller, BulkBufferProfileKey::new(18).unwrap(),),
            Err(MmRuntimeLayoutError::InvalidRequest)
        );
        assert_eq!(
            registry.bulk_buffer_window_target(
                ReceivedCallerIdentity {
                    workspace_id: 4,
                    ..caller
                },
                BulkBufferProfileKey::new(17).unwrap(),
            ),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
    }

    #[test]
    fn bulk_reservation_uses_provider_layout_and_replays_one_published_buffer() {
        let mut registry = MmBootRegistry::<2, 2, 2>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let caller = bulk_caller();
        let profile = BulkBufferProfileKey::new(17).unwrap();
        let independent_caller = driver_caller();
        let independent_profile = BulkBufferProfileKey::new(18).unwrap();
        let prepared = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(caller, request(1), profile)
                .unwrap(),
        );
        let record = prepared.record();
        assert_eq!(record.request_address_space().slot, 4);
        assert_eq!(record.address_space().slot, 3);
        assert_eq!(record.region().kind(), RegionKind::Shared);
        assert_eq!(record.region().size(), PAGE_SIZE);
        assert_eq!(
            (
                record.region().guard_low_size(),
                record.region().guard_high_size()
            ),
            (
                MM_BULK_BUFFER_LAYOUT_GUARD_BYTES,
                MM_BULK_BUFFER_LAYOUT_GUARD_BYTES
            )
        );
        assert_eq!(record.bulk_buffer_target().unwrap().owner_gva(), 0x1_0000);
        assert_eq!(record.bulk_buffer_handle(), None);
        assert_eq!(record.device_spec(), None);

        let provider_region_count = registry.layout(0).unwrap().regions().count();
        let owner_region_count = registry.layout(1).unwrap().regions().count();
        let owner_request_high_water = registry.layout(1).unwrap().request_high_water;
        let next_layout_operation = registry.next_layout_operation;
        #[cfg(feature = "c4-memory-import")]
        let owner_memory_usage = registry.layout(1).unwrap().memory_usage;
        assert_eq!(
            registry.prepare_degraded_bulk_buffer_window_reservation(caller, request(2), profile,),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(
            registry.layout(0).unwrap().regions().count(),
            provider_region_count
        );
        assert_eq!(
            registry.layout(1).unwrap().regions().count(),
            owner_region_count
        );
        assert_eq!(
            registry.layout(1).unwrap().request_high_water,
            owner_request_high_water
        );
        assert_eq!(registry.next_layout_operation, next_layout_operation);
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(registry.layout(1).unwrap().memory_usage, owner_memory_usage);

        let replay = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(caller, request(1), profile)
                .unwrap(),
        );
        assert_eq!(replay.record(), record);
        assert_eq!(
            registry.prepare_degraded_bulk_buffer_window_reservation(
                caller,
                request(1),
                BulkBufferProfileKey::new(18).unwrap(),
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                caller,
                request(1),
                spec(1, 12, false),
            ),
            Err(MmRuntimeLayoutError::StaleRequest)
        );

        let buffer = RawHandle::new(7, 1, HandleType::Buffer).unwrap();
        let published = registry.commit_bulk_buffer_window_publication(
            replay,
            buffer,
            record.bulk_buffer_target().unwrap().owner_gva(),
            record.bulk_buffer_target().unwrap().length(),
        );
        assert_eq!(published.bulk_buffer_handle(), Some(buffer));
        assert_eq!(published.id(), record.id());
        assert_eq!(
            registry.prepare_degraded_bulk_buffer_window_reservation(caller, request(1), profile),
            Ok(MmRuntimeLayoutReserveDecision::Ready(published))
        );
        assert_eq!(
            registry.prepare_degraded_bulk_buffer_window_reservation(caller, request(2), profile,),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(
            registry.layout(0).unwrap().regions().count(),
            provider_region_count
        );
        assert_eq!(
            registry.layout(1).unwrap().regions().count(),
            owner_region_count
        );
        assert_eq!(
            registry.layout(1).unwrap().request_high_water,
            owner_request_high_water
        );
        assert_eq!(registry.next_layout_operation, next_layout_operation);
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(registry.layout(1).unwrap().memory_usage, owner_memory_usage);

        let independent = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(
                    independent_caller,
                    request(1),
                    independent_profile,
                )
                .unwrap(),
        );
        assert_eq!(independent.record().requester().root_role(), 2);
        assert_eq!(
            independent
                .record()
                .bulk_buffer_target()
                .unwrap()
                .profile_key(),
            18
        );
        assert_eq!(registry.runtime_layout_count(), 2);
        registry.abort_runtime_layout_projection(independent);
        assert_eq!(
            registry.device_layout_reservation(published.id()),
            Err(MmRuntimeLayoutError::StaleReservation)
        );
        assert_eq!(
            registry.runtime_layout_release_target(caller, request(1), published.id()),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
        assert_eq!(
            registry.prepare_device_layout_release(caller, request(1), published.id()),
            Err(MmRuntimeLayoutError::StaleRequest)
        );
    }

    #[test]
    fn definitive_bulk_projection_abort_restores_the_exact_owner_request() {
        let mut registry = MmBootRegistry::<2, 2, 2>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&bulk_fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let caller = bulk_caller();
        let profile = BulkBufferProfileKey::new(17).unwrap();
        let first = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(caller, request(1), profile)
                .unwrap(),
        );
        let first_record = first.record();
        registry.abort_runtime_layout_projection(first);
        assert_eq!(registry.runtime_layout_count(), 0);

        let retry = projection(
            registry
                .prepare_degraded_bulk_buffer_window_reservation(caller, request(1), profile)
                .unwrap(),
        );
        assert_eq!(retry.record().id(), first_record.id());
        assert_eq!(retry.record().region(), first_record.region());
        assert_eq!(
            retry.record().request_address_space(),
            first_record.request_address_space()
        );
        assert_eq!(retry.record().address_space(), first_record.address_space());
    }

    #[test]
    fn runtime_reservation_budget_is_generation_wide() {
        let caller = driver_caller();
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        for expected_slot in 0..MM_RUNTIME_LAYOUT_MAX_RESERVATIONS {
            let prepared = projection(
                registry
                    .prepare_degraded_device_layout_reservation(
                        caller,
                        request(expected_slot as u64 + 1),
                        spec(1, 12, false),
                    )
                    .unwrap(),
            );
            assert_eq!(prepared.record().id().slot(), expected_slot as u32);
            registry.commit_device_layout_projection(prepared);
        }
        assert_eq!(
            registry.runtime_layout_count(),
            MM_RUNTIME_LAYOUT_MAX_RESERVATIONS
        );
        assert_eq!(
            registry.prepare_degraded_device_layout_reservation(
                caller,
                request(MM_RUNTIME_LAYOUT_MAX_RESERVATIONS as u64 + 1),
                spec(1, 12, false),
            ),
            Err(MmRuntimeLayoutError::CapacityExceeded)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_stage_rejects_child_or_workspace_exhaustion_without_publishing_records() {
        let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        let root_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        for dimension in 0..3 {
            let mut child_words = fixture();
            child_words[root_start + 16 + dimension] = 0;
            let digest = compute_transfer_digest(&child_words);
            put_digest(&mut child_words, 18, digest);
            let mut registry = MmBootRegistry::<2, 2, 2>::new();
            assert_eq!(
                registry.stage(BootMemoryImportStreamView::parse(&child_words).unwrap()),
                Err(MmBootRegistryError::CapacityExceeded)
            );
            assert_eq!(registry.phase(), MmBootRegistryPhase::Vacant);
            assert_eq!(registry.header(), None);
            assert!(
                registry.root(0).is_none()
                    && registry.object(0).is_none()
                    && registry.page(0).is_none()
            );

            let mut workspace_words = bulk_fixture();
            // Each root's one page fits its own ceiling; two actual pages exceed the parent.
            workspace_words[31 + dimension] = 1;
            for root_index in 0..2 {
                workspace_words[root_start + root_index * root_words + 16 + dimension] = 1;
            }
            let digest = compute_transfer_digest(&workspace_words);
            put_digest(&mut workspace_words, 18, digest);
            assert_eq!(
                registry.stage(BootMemoryImportStreamView::parse(&workspace_words).unwrap()),
                Err(MmBootRegistryError::CapacityExceeded)
            );
            assert_eq!(registry.phase(), MmBootRegistryPhase::Vacant);
            assert_eq!(registry.header(), None);
            assert!(
                registry.root(0).is_none()
                    && registry.object(0).is_none()
                    && registry.page(0).is_none()
            );

            let valid = bulk_fixture();
            let view = BootMemoryImportStreamView::parse(&valid).unwrap();
            registry.stage(view).unwrap();
            assert_eq!(
                registry.header().unwrap().memory_policy,
                view.header().memory_policy
            );
            for index in 0..2 {
                assert_eq!(
                    registry.root(index).unwrap().memory_limits,
                    view.root_record(index).unwrap().memory_limits
                );
            }
            assert_eq!(registry.phase(), MmBootRegistryPhase::Candidate);
        }
    }

    pub(super) fn fixture() -> std::vec::Vec<u64> {
        let logical_words = expected_stream_words(1, 1, 1, 0).unwrap();
        let mut words = std::vec![0u64; logical_words];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = BOOT_MEMORY_IMPORT_STREAM_REVISION as u64;
        words[2] = logical_words as u64;
        words[3] = pack(1, 1);
        words[4] = pack(1, 0);
        words[5] = 7;
        words[6] = 9;
        put_digest(&mut words, 7, [0x11; 32]);
        words[11] = pack(1, 1);
        words[12] = 2;
        words[13] = 2;
        put_digest(&mut words, 14, [0x22; 32]);
        #[cfg(feature = "c4-memory-import")]
        BootMemoryImportPolicy {
            machine_policy_epoch: 1,
            system_workspace_id: 3,
            workspace_generation: 1,
            boot_service_set_policy_digest: [0x23; 32],
            workspace_limits: shared::resource_policy::MemoryPageLimits {
                virtual_pages: 262_140,
                preserve_pages: 262_140,
                resident_pages: 262_140,
            },
            reserves: shared::boot_policy::MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 1,
                pager_pages: 1,
                reclaim_pages: 1,
            },
        }
        .encode(&mut words[24..38])
        .unwrap();

        let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS;
        put_record_header(
            &mut words,
            root_start,
            ROOT_TAG,
            0,
            BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
        );
        let root = &mut words[root_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..root_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
        root[1] = 2;
        root[2] = pack(3, 1);
        root[3] = 1;
        root[4] = 0x4000;
        root[5] = 0x4000_0000;
        put_digest(root, 6, [0x61; 32]);
        root[10] = 1;
        root[11] = pack(0, 1);
        put_digest(root, 12, [0x62; 32]);
        #[cfg(feature = "c4-memory-import")]
        {
            root[16] = 262_140;
            root[17] = 262_140;
            root[18] = 262_140;
        }

        let object_start = root_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            object_start,
            OBJECT_TAG,
            0,
            BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
        );
        let object = &mut words[object_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..object_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        object[0] = 7;
        object[2] = pack(0, 1);
        object[3] = 1;
        object[4] = 1;
        object[5] = 1;
        object[6] = 3;
        put_charge_owner(object, 7);
        object[12] = 0b11 << 16;
        object[13] = 1;
        object[14] = 0x4000;
        object[15] = 4096;
        object[16] = 4096;
        object[26] = 1;
        object[27] = 1;
        object[28] = pack(0, 1);
        object[31] = 1;
        object[32] = 3;
        put_charge_owner(object, 33);
        object[38] = 0b11;
        object[39] = 0x4000;
        object[40] = 4096;
        object[42] = 4096;
        object[45] = pack(3, 1);

        let page_start = object_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            page_start,
            PAGE_TAG,
            0,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
        );
        let page = &mut words[page_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..];
        page[2] = 0x4000;
        page[3] = 7;
        page[4] = 9;
        page[7] = pack(0, 1);
        page[8] = 71;
        page[9] = 72;
        put_digest(page, 10, [0x73; 32]);
        page[14] = 1;

        let transfer = compute_transfer_digest(&words);
        put_digest(&mut words, 18, transfer);
        words
    }

    /// Actual encoded import: another AS and MM both use 0x8000; MM owns 512 fully mapped pages.
    fn heap_fixture(heap_pages: usize) -> std::vec::Vec<u64> {
        let baseline = fixture();
        let view = BootMemoryImportStreamView::parse(&baseline).unwrap();
        let root_template = view.root_payload(0).unwrap().to_vec();
        let object_template = view.object_payload(0).unwrap().to_vec();
        let page_template = view.page_payload(0).unwrap().to_vec();
        let rw = BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        let ow = BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        let pw = BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        let size = expected_stream_words(2, 2, heap_pages + 1, 0).unwrap();
        let mut words = std::vec![0u64; size];
        words[..BOOT_MEMORY_IMPORT_HEADER_WORDS]
            .copy_from_slice(&baseline[..BOOT_MEMORY_IMPORT_HEADER_WORDS]);
        words[2] = size as u64;
        words[3] = pack(2, 2);
        words[4] = pack((heap_pages + 1) as u32, 0);
        words[11] = pack(2, 1);
        words[12] = 3;
        words[13] = 3;
        for index in 0..2 {
            let start = BOOT_MEMORY_IMPORT_HEADER_WORDS + index * rw;
            put_record_header(
                &mut words,
                start,
                ROOT_TAG,
                index,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
            );
            let root = &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + rw];
            root.copy_from_slice(&root_template);
            root[0] = pack(index as u32, 0);
            root[1] = index as u64 + 1;
            root[2] = pack(index as u32 + 3, 1);
            root[10] = index as u64 + 1;
            root[11] = pack(index as u32, 1);
            let start = BOOT_MEMORY_IMPORT_HEADER_WORDS + 2 * rw + index * ow;
            put_record_header(
                &mut words,
                start,
                OBJECT_TAG,
                index,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
            );
            let object = &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + ow];
            object.copy_from_slice(&object_template);
            let bytes = if index == 0 {
                4096
            } else {
                heap_pages as u64 * 4096
            };
            object[1] = pack(index as u32, 0);
            object[2] = pack(index as u32, 1);
            object[3] = index as u64 + 1;
            object[5] = index as u64 + 1;
            object[9] = index as u64 + 1;
            object[35] = index as u64 + 1;
            object[13] = bytes / 4096;
            object[14] = 0x8000;
            object[15] = bytes;
            object[16] = if index == 1 { 32768 } else { 4096 };
            object[26] = index as u64 + 1;
            object[28] = pack(index as u32, 1);
            object[31] = index as u64 + 1;
            object[39] = 0x8000;
            object[40] = bytes;
            object[42] = object[16];
            object[45] = pack(index as u32 + 3, 1);
        }
        for ordinal in 0..=heap_pages {
            let start = BOOT_MEMORY_IMPORT_HEADER_WORDS + 2 * rw + 2 * ow + ordinal * pw;
            put_record_header(
                &mut words,
                start,
                PAGE_TAG,
                ordinal,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            );
            let page = &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + pw];
            page.copy_from_slice(&page_template);
            let root = u32::from(ordinal != 0);
            let index = ordinal.saturating_sub(1);
            page[0] = pack(root, 0);
            page[1] = index as u64;
            page[2] = 0x8000 + index as u64 * 4096;
            page[5] = pack(root, 0);
            page[6] = index as u64;
            page[7] = pack(ordinal as u32, 1);
            page[8] = 71 + ordinal as u64 * 2;
            page[9] = 72 + ordinal as u64 * 2;
        }
        let digest = compute_transfer_digest(&words);
        put_digest(&mut words, 18, digest);
        words
    }

    #[test]
    fn mm_boot_wired_heap_requires_the_actual_scoped_fully_mapped_codec_import() {
        let approve = |words: &[u64]| {
            let view = BootMemoryImportStreamView::parse(words).unwrap();
            let mut registry = MmBootRegistry::<2, 2, 513>::new();
            registry.stage(view).unwrap();
            crate::mm_core::approve_boot_wired_heap(&registry, 0x8000, None)
        };
        let valid = heap_fixture(512);
        assert_eq!(approve(&valid), Ok(7));
        assert!(approve(&heap_fixture(256)).is_err());
        let object = BOOT_MEMORY_IMPORT_HEADER_WORDS
            + 2 * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS)
            + (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS)
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        for mutation in [0, 1] {
            let mut wrong = valid.clone();
            if mutation == 0 {
                wrong[object + 12] = 1 << 16;
                wrong[object + 38] = 1;
            } else {
                wrong[object + 16] = 4096;
                wrong[object + 42] = 4096;
            }
            let digest = compute_transfer_digest(&wrong);
            put_digest(&mut wrong, 18, digest);
            assert!(approve(&wrong).is_err());
        }
        let mut wrong = valid.clone();
        wrong[object + 41] = 2 * 1024 * 1024;
        let digest = compute_transfer_digest(&wrong);
        put_digest(&mut wrong, 18, digest);
        assert!(BootMemoryImportStreamView::parse(&wrong).is_err());
        #[cfg(feature = "c4-memory-import")]
        {
            let source = packaging::qemu_virt_m1_c3::m1_system_native_source_selection();
            let check = |words: &[u64]| {
                let view = BootMemoryImportStreamView::parse(words).unwrap();
                let mut registry = MmBootRegistry::<2, 2, 513>::new();
                registry.stage(view).unwrap();
                crate::mm_core::approve_boot_wired_heap(&registry, 0x8000, Some(source))
            };
            // Selection is the independent pre-ELF machine input; adapt the encoded bootstrap policy
            // and charge owners together, then parse/stage before testing the actual Entry gate.
            let mut matched = valid.clone();
            matched[25] = source.workspace();
            matched[26] = source.workspace_generation() as u64;
            let rw = BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
            let ow =
                BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
            for index in 0..2 {
                let object = BOOT_MEMORY_IMPORT_HEADER_WORDS
                    + 2 * rw
                    + index * ow
                    + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
                for field in [6, 10, 32, 36] {
                    matched[object + field] = source.workspace();
                }
            }
            let digest = compute_transfer_digest(&matched);
            put_digest(&mut matched, 18, digest);
            assert_eq!(check(&matched), Ok(7));
            let mut drift = matched.clone();
            drift[26] += 1;
            let digest = compute_transfer_digest(&drift);
            put_digest(&mut drift, 18, digest);
            assert!(check(&drift).is_err());
            assert!(check(&valid).is_err());
        }
        #[cfg(feature = "c4-memory-import")]
        {
            let mut wrong = valid.clone();
            let root = BOOT_MEMORY_IMPORT_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
            wrong[root + 18] = 511;
            let digest = compute_transfer_digest(&wrong);
            put_digest(&mut wrong, 18, digest);
            let view = BootMemoryImportStreamView::parse(&wrong).unwrap();
            assert_eq!(
                MmBootRegistry::<2, 2, 513>::new().stage(view),
                Err(MmBootRegistryError::CapacityExceeded)
            );
        }
    }

    pub(super) fn bulk_fixture() -> std::vec::Vec<u64> {
        let baseline = fixture();
        let baseline_view = BootMemoryImportStreamView::parse(&baseline).unwrap();
        let mut root_template = [0u64; BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
        root_template.copy_from_slice(baseline_view.root_payload(0).unwrap());
        let mut object_template = [0u64; BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        object_template.copy_from_slice(baseline_view.object_payload(0).unwrap());
        let mut page_template = [0u64; BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS];
        page_template.copy_from_slice(baseline_view.page_payload(0).unwrap());

        let logical_words = expected_stream_words(2, 2, 2, 2).unwrap();
        let mut words = std::vec![0u64; logical_words];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = BOOT_MEMORY_IMPORT_STREAM_REVISION as u64;
        words[2] = logical_words as u64;
        words[3] = pack(2, 2);
        words[4] = pack(2, 2);
        words[5] = 7;
        words[6] = 9;
        put_digest(&mut words, 7, [0x11; 32]);
        words[11] = pack(2, 1);
        words[12] = 3;
        words[13] = 3;
        put_digest(&mut words, 14, [0x22; 32]);
        #[cfg(feature = "c4-memory-import")]
        BootMemoryImportPolicy {
            machine_policy_epoch: 1,
            system_workspace_id: 3,
            workspace_generation: 1,
            boot_service_set_policy_digest: [0x23; 32],
            workspace_limits: shared::resource_policy::MemoryPageLimits {
                virtual_pages: 262_140,
                preserve_pages: 262_140,
                resident_pages: 262_140,
            },
            reserves: shared::boot_policy::MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 1,
                pager_pages: 1,
                reclaim_pages: 1,
            },
        }
        .encode(&mut words[24..38])
        .unwrap();

        let root_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        for index in 0..2 {
            let start = BOOT_MEMORY_IMPORT_HEADER_WORDS + index * root_words;
            put_record_header(
                &mut words,
                start,
                ROOT_TAG,
                index,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
            );
            let root =
                &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + root_words];
            root.copy_from_slice(&root_template);
            if index == 1 {
                root[0] = pack(1, 0);
                root[1] = 3;
                root[2] = pack(4, 1);
                root[4] = 0x1_0000;
                root[5] = 0x4000_0000;
                put_digest(root, 6, [0x63; 32]);
                root[10] = 2;
                root[11] = pack(1, 1);
                put_digest(root, 12, [0x64; 32]);
                #[cfg(feature = "c4-memory-import")]
                {
                    root[16] = 4;
                    root[17] = 4;
                    root[18] = 4;
                }
            }
        }

        let object_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        let objects_start = BOOT_MEMORY_IMPORT_HEADER_WORDS + 2 * root_words;
        for index in 0..2 {
            let start = objects_start + index * object_words;
            put_record_header(
                &mut words,
                start,
                OBJECT_TAG,
                index,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
            );
            let object =
                &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + object_words];
            object.copy_from_slice(&object_template);
            if index == 1 {
                object[1] = pack(1, 0);
                object[2] = pack(1, 1);
                object[3] = 2;
                object[5] = 2;
                object[9] = 3;
                object[14] = 0x1_0000;
                object[26] = 2;
                object[28] = pack(1, 1);
                object[31] = 2;
                object[35] = 3;
                object[39] = 0x1_0000;
                object[45] = pack(4, 1);
            }
        }

        let page_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        let pages_start = objects_start + 2 * object_words;
        for index in 0..2 {
            let start = pages_start + index * page_words;
            put_record_header(
                &mut words,
                start,
                PAGE_TAG,
                index,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            );
            let page =
                &mut words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + page_words];
            page.copy_from_slice(&page_template);
            if index == 1 {
                page[0] = pack(1, 0);
                page[2] = 0x1_0000;
                page[5] = pack(1, 0);
                page[7] = pack(1, 1);
                page[8] = 73;
                page[9] = 74;
                put_digest(page, 10, [0x75; 32]);
            }
        }

        let bulk_start = pages_start + 2 * page_words;
        let mut provider_root_zero_profile = [0u64; BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS];
        provider_root_zero_profile[0] = pack(0, 1);
        provider_root_zero_profile[1] = 18;
        provider_root_zero_profile[2] = pack(0, 1);
        provider_root_zero_profile[3] = 1 | (1 << 32);
        provider_root_zero_profile[4] = 8;
        provider_root_zero_profile[5] = 100;
        provider_root_zero_profile[6] = 1;
        provider_root_zero_profile[7] = pack(0, 1);
        provider_root_zero_profile[8] = pack(4, 1);
        provider_root_zero_profile[9] = 1;
        provider_root_zero_profile[10] = 0x1_0000;
        provider_root_zero_profile[11] = 0x4000_0000;
        put_digest(&mut provider_root_zero_profile, 12, [0x82; 32]);

        let mut provider_root_one_profile = [0u64; BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS];
        provider_root_one_profile[0] = pack(1, 0);
        provider_root_one_profile[1] = 17;
        provider_root_one_profile[2] = pack(0, 1);
        provider_root_one_profile[3] = 1 | (1 << 32);
        provider_root_one_profile[4] = 8;
        provider_root_one_profile[5] = 100;
        provider_root_one_profile[6] = 2;
        provider_root_one_profile[7] = pack(1, 1);
        provider_root_one_profile[8] = pack(3, 1);
        provider_root_one_profile[9] = 1;
        provider_root_one_profile[10] = 0x4000;
        provider_root_one_profile[11] = 0x4000_0000;
        put_digest(&mut provider_root_one_profile, 12, [0x81; 32]);

        for (index, profile) in [provider_root_zero_profile, provider_root_one_profile]
            .into_iter()
            .enumerate()
        {
            let start = bulk_start
                + index
                    * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                        + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS);
            put_record_header(
                &mut words,
                start,
                BULK_TAG,
                index,
                BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
            );
            words[start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                ..start
                    + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS]
                .copy_from_slice(&profile);
        }

        let transfer = compute_transfer_digest(&words);
        put_digest(&mut words, 18, transfer);
        words
    }

    fn put_record_header(
        words: &mut [u64],
        start: usize,
        tag: u64,
        ordinal: usize,
        payload_words: usize,
    ) {
        words[start] = tag;
        words[start + 1] = ordinal as u64;
        words[start + 2] = payload_words as u64;
    }

    fn put_charge_owner(words: &mut [u64], start: usize) {
        words[start] = 2;
        words[start + 1] = 7;
        words[start + 2] = 2;
        words[start + 3] = 3;
        words[start + 4] = 4;
    }

    fn put_digest(words: &mut [u64], start: usize, digest: [u8; 32]) {
        for (index, chunk) in digest.chunks_exact(8).enumerate() {
            words[start + index] = u64::from_le_bytes(chunk.try_into().unwrap());
        }
    }

    const fn pack(low: u32, high: u32) -> u64 {
        low as u64 | ((high as u64) << 32)
    }

    // Synthetic Receive facts: only the live kernel Endpoint can establish their provenance.
    fn mm_envelope(
        caller: ReceivedCallerIdentity,
        operation: shared::kernel_abi::OperationId,
    ) -> shared::kernel_abi::ReceivedInvocationEnvelope {
        shared::kernel_abi::ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation,
            inline_count: 0,
            descriptor_word_count: 0,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: shared::kernel_abi::AbsoluteDeadline::new(100, 7),
            call_slot: 9,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller,
            current_sender: caller,
            inline_words: [0; shared::kernel_abi::MAX_INLINE_WORDS as usize],
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    #[test]
    fn system_memory_gate_rejects_disallowed_operations_without_reservation_mutation() {
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let caller = driver_caller();
        let acquire_bulk =
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW;
        let allowed = [MmSystemMemoryOperations::new(&[acquire_bulk]).unwrap()];

        assert_eq!(
            registry.authorize_system_memory_request(mm_envelope(caller, acquire_bulk), &allowed),
            Ok(())
        );

        for operation in [
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
        ] {
            assert_eq!(
                registry.authorize_system_memory_request(mm_envelope(caller, operation), &allowed),
                Err(MmRuntimeLayoutError::UnauthorizedCaller)
            );
        }
        assert_eq!(registry.runtime_layout_count(), 0);
        assert_eq!(registry.layout(0).unwrap().regions().count(), 1);
        assert_eq!(registry.layout(0).unwrap().request_high_water, 0);

        let reserve = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT;
        assert_eq!(
            registry.authorize_system_memory_request(
                mm_envelope(caller, reserve),
                &[MmSystemMemoryOperations::new(&[reserve]).unwrap()]
            ),
            Ok(())
        );
        let prepared = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, request(1), spec(1, 12, false))
                .unwrap(),
        );
        assert_eq!(registry.runtime_layout_count(), 1);
        assert_eq!(prepared.record().request(), request(1));
    }

    #[test]
    fn system_memory_gate_rejects_identity_drift_only_after_rebinding_both_subject_fields() {
        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let caller = driver_caller();
        let operation = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT;
        let allowed = [MmSystemMemoryOperations::new(&[operation]).unwrap()];

        let first = projection(
            registry
                .prepare_degraded_device_layout_reservation(caller, request(1), spec(1, 12, false))
                .unwrap(),
        );
        registry.abort_runtime_layout_projection(first);

        for drifted in [
            ReceivedCallerIdentity {
                process_generation: 2,
                ..caller
            },
            ReceivedCallerIdentity {
                subject_role: 3,
                ..caller
            },
            ReceivedCallerIdentity {
                workspace_id: 4,
                ..caller
            },
            ReceivedCallerIdentity {
                workspace_generation: 2,
                ..caller
            },
            ReceivedCallerIdentity {
                package_instance_id: 5,
                ..caller
            },
            ReceivedCallerIdentity {
                subject_primary: 8,
                issuer_revision: 8,
                ..caller
            },
            ReceivedCallerIdentity {
                subject_kind: ReceivedSubjectKind::User,
                issuer_kind: ReceivedIssuerKind::Assembler,
                subject_role: 0,
                ..caller
            },
        ] {
            assert!(mm_envelope(drifted, operation).is_well_formed());
            assert_eq!(
                registry.authorize_system_memory_request(mm_envelope(drifted, operation), &allowed),
                Err(MmRuntimeLayoutError::UnauthorizedCaller)
            );
        }

        let mut source_drift = mm_envelope(caller, operation);
        source_drift.current_sender = ReceivedCallerIdentity {
            process_slot: caller.process_slot + 1,
            ..caller
        };
        assert_eq!(
            registry.authorize_system_memory_request(source_drift, &allowed),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
    }

    #[test]
    fn system_memory_gate_validates_phase_envelope_and_per_root_policy_shape() {
        let caller = driver_caller();
        let operation = shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT;
        let allowed = [MmSystemMemoryOperations::new(&[operation]).unwrap()];
        let envelope = mm_envelope(caller, operation);
        let registry = MmBootRegistry::<1, 1, 1>::new();
        assert_eq!(
            registry.authorize_system_memory_request(envelope, &allowed),
            Err(MmRuntimeLayoutError::NotActive)
        );

        let mut registry = MmBootRegistry::<1, 1, 1>::new();
        registry
            .stage(BootMemoryImportStreamView::parse(&fixture()).unwrap())
            .unwrap();
        registry.mark_ready().unwrap();
        let one_way = shared::kernel_abi::ReceivedInvocationEnvelope {
            expects_reply: false,
            ..envelope
        };
        assert!(one_way.is_well_formed());
        assert_eq!(
            registry.authorize_system_memory_request(one_way, &allowed),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
        let mut malformed = envelope;
        malformed.endpoint_epoch = 0;
        assert_eq!(
            registry.authorize_system_memory_request(malformed, &allowed),
            Err(MmRuntimeLayoutError::InvalidRequest)
        );
        let mut delegated = envelope;
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert!(delegated.is_well_formed());
        assert_eq!(
            registry.authorize_system_memory_request(delegated, &allowed),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
        assert_eq!(
            registry.authorize_system_memory_request(envelope, &[MmSystemMemoryOperations::EMPTY]),
            Err(MmRuntimeLayoutError::UnauthorizedCaller)
        );
        assert_eq!(
            registry.authorize_system_memory_request(envelope, &[]),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        assert_eq!(
            registry
                .authorize_system_memory_request(envelope, &[MmSystemMemoryOperations::EMPTY; 2]),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
        // Noncanonical order and unknown operations cannot enter an owned roster value.
        assert!(MmSystemMemoryOperations::new(&[OperationId(2), operation]).is_none());
        assert!(MmSystemMemoryOperations::new(&[OperationId(99)]).is_none());
        #[cfg(not(feature = "c4-memory-import"))]
        assert_eq!(
            registry.authorize_system_memory_request(
                envelope,
                &[MmSystemMemoryOperations::new(&[OperationId(5)]).unwrap()]
            ),
            Err(MmRuntimeLayoutError::WrongPhase)
        );
    }
}
