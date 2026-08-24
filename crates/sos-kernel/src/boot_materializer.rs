//! Kernel-private owner and linear-token journal of the single-generation
//! `BootRootMaterializer`.
//!
//! It first stores the exact lifecycle mapping-slot, resident-slot and VM leaf reservations for
//! every authenticated BootServiceSet root, then mints their MemoryObject/MappingId/SecurityScope
//! namespace. The journal is storage rather than authority: every slot is still owned by its
//! originating authority and can only be committed or returned by consuming the exact move-only
//! token. This module cannot yet create an InitialLayoutSeal, resident materialization receipt or
//! Ready fact; later phases must extend the same journal rather than add a parallel boot mapper.

use core::mem::MaybeUninit;

use shared::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::{RootImageMappingKind, MAX_ROOT_IMAGE_MAPPINGS, ROOT_PAGE_BYTES},
    kernel_abi::{HandleType, KernelStatus},
};

use crate::{
    boot_generation::{BootGenerationBlueprint, BootRootMaterializationSource},
    boot_generation_ledger::BootGenerationMaterialization,
    boot_layout::{BootMappingPlacement, BootRootLayoutPlan},
    capability::ObjectRef,
    fault::{
        BootResidentBackingReceipt, BootResidentClaims, BootResidentContentPolicy,
        BootResidentPageFact, BootResidentPageIdentity, MaterializingResidentPage,
        PreparedResidentInstall, PreparedResidentSlot, ResidentContentReceipt,
        ResidentPageAuthority, ScrubbedResidentReceipt,
    },
    lifecycle::{
        BootGenerationId, BoundExecutionContext, ChargeOwner, ExecutionSubject,
        InitialMappingPopulation, MappingId, MappingObjectBinding, MappingObjectKind,
        MappingRecord, MemoryObjectId, PageShareMode, PreparedInitialMapping, PreparedMappingSlot,
        ProcessHandleTableAccess, ProcessPublicationAccess, RootRoleId, SecurityScopeId,
        StartCommitAuthority, WorkspaceId,
    },
    vm,
};

const OBJECT_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootRootObjectSet v1\0";
const OBJECT_REGISTRY_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMemoryObjectRegistry v1\0";
const MATERIALIZER_ROLLBACK_DIGEST_DOMAIN: &[u8] = b"ScriptOS BootMaterializerRollback v1\0";

pub(crate) const MAX_BOOT_MEMORY_OBJECTS: usize = MAX_BOOT_ROOTS * MAX_ROOT_IMAGE_MAPPINGS;
pub(crate) const MAX_BOOT_RESIDENT_PAGES: usize = vm::PRODUCTION_VM_LEAF_ATTACHMENTS;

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
    AuthorityRejected(KernelStatus),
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
    pub(crate) const fn object_count(self) -> u32 {
        self.object_count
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

    pub(crate) const fn rollback_digest(self) -> [u8; 32] {
        self.rollback_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMaterializerPhase {
    CapacityOpen,
    CapacityFailed,
    ObjectRegistryOpen,
    ObjectsComplete,
    MappingsPrepared,
    BackingMaterializing,
    BackingsComplete,
    InstallPreparing,
    InstallPrepared,
    MaterializationFailed,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootMappingJournalPhase {
    Empty,
    CapacityReserved,
    RecordPrepared,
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
    ScrubReadyMaterializing,
    ScrubReadyVmBoundMaterializing,
    ScrubReadyLiveVmPrepared,
    ScrubReadyInstallPrepared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BootPageLocation {
    root_index: u32,
    mapping_index: u32,
    page_index: u32,
    gva: u64,
}

/// Single-generation owner of the pre-handoff MemoryObject namespace.
///
/// Root commits are canonical (`root_index` order, then `mapping_index` order), so local identity
/// allocation is deterministic without deriving an identity from either index. The registry is
/// not transferable yet; the typed MM handoff is a later state added only after resident/PTE and
/// lifecycle receipts are part of the same composite.
#[must_use = "a boot materializer must be transferred or explicitly rolled back"]
pub(crate) struct BootRootMaterializer<
    const OBJECTS: usize = MAX_BOOT_MEMORY_OBJECTS,
    const PAGES: usize = MAX_BOOT_RESIDENT_PAGES,
> {
    generation: BootGenerationId,
    blueprint: BootGenerationBlueprint,
    source_lease_epoch: u64,
    phase: BootMaterializerPhase,
    mapping_phases: [BootMappingJournalPhase; OBJECTS],
    mapping_tokens: [MaybeUninit<PreparedMappingSlot>; OBJECTS],
    prepared_mapping_tokens: [MaybeUninit<PreparedInitialMapping>; OBJECTS],
    mapping_records: [Option<MappingRecord>; OBJECTS],
    page_phases: [BootPageJournalPhase; PAGES],
    page_locations: [Option<BootPageLocation>; PAGES],
    resident_tokens: [MaybeUninit<PreparedResidentSlot>; PAGES],
    acquired_backing_tokens: [MaybeUninit<BootResidentBackingReceipt>; PAGES],
    leaf_tokens: [MaybeUninit<vm::PreparedLeafReservation>; PAGES],
    materializing_tokens: [MaybeUninit<MaterializingResidentPage>; PAGES],
    prepared_page_maps: [MaybeUninit<vm::PreparedPageMap>; PAGES],
    resident_install_tokens: [MaybeUninit<PreparedResidentInstall>; PAGES],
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
    rollback_digest_state: [u8; 32],
    root_layout_digests: [Option<[u8; 32]>; MAX_BOOT_ROOTS],
    objects: [Option<BootMemoryObjectRecord>; OBJECTS],
    root_scopes: [Option<SecurityScopeId>; MAX_BOOT_ROOTS],
    root_receipts: [Option<BootRootObjectReceipt>; MAX_BOOT_ROOTS],
    object_count: usize,
    next_root_index: u32,
    next_mapping_id: u64,
    next_security_scope_id: u64,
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
        let source_lease_epoch = transaction
            .source_lease()
            .map_err(|_| BootMaterializerError::WrongTransaction)?
            .source_lease_epoch();
        validate_blueprint_capacity::<OBJECTS, PAGES>(generation, blueprint)?;
        let rollback_digest_state = rollback_digest_seed(generation, blueprint.bundle_digest);

        let this = out.as_mut_ptr();
        // SAFETY: every field is written exactly once and no reference to `Self` is formed until
        // all writes complete. Validation above is effect-free, so the error path leaves `out`
        // uninitialized rather than partially live.
        unsafe {
            core::ptr::addr_of_mut!((*this).generation).write(generation);
            core::ptr::addr_of_mut!((*this).blueprint).write(blueprint);
            core::ptr::addr_of_mut!((*this).source_lease_epoch).write(source_lease_epoch);
            core::ptr::addr_of_mut!((*this).phase).write(BootMaterializerPhase::CapacityOpen);
            core::ptr::addr_of_mut!((*this).mapping_phases)
                .write([BootMappingJournalPhase::Empty; OBJECTS]);
            core::ptr::addr_of_mut!((*this).mapping_tokens)
                .write([const { MaybeUninit::uninit() }; OBJECTS]);
            core::ptr::addr_of_mut!((*this).prepared_mapping_tokens)
                .write([const { MaybeUninit::uninit() }; OBJECTS]);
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
            core::ptr::addr_of_mut!((*this).resident_install_tokens)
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
            core::ptr::addr_of_mut!((*this).rollback_digest_state).write(rollback_digest_state);
            core::ptr::addr_of_mut!((*this).root_layout_digests).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).objects).write([None; OBJECTS]);
            core::ptr::addr_of_mut!((*this).root_scopes).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).root_receipts).write([None; MAX_BOOT_ROOTS]);
            core::ptr::addr_of_mut!((*this).object_count).write(0);
            core::ptr::addr_of_mut!((*this).next_root_index).write(0);
            core::ptr::addr_of_mut!((*this).next_mapping_id).write(1);
            core::ptr::addr_of_mut!((*this).next_security_scope_id).write(1);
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
        if transaction.generation() != self.generation
            || transaction.blueprint() != self.blueprint
            || transaction
                .source_lease()
                .map_err(|_| BootMaterializerError::WrongTransaction)?
                .source_lease_epoch()
                != self.source_lease_epoch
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
        context: BoundExecutionContext,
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
        &self,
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
        Ok(BootObjectRegistryReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            object_count: self.object_count as u32,
            root_count: self.blueprint.root_count,
            next_object_slot: self.object_count as u32,
            object_slot_generation_high_water: 1,
            next_mapping_id: self.next_mapping_id,
            next_security_scope_id: self.next_security_scope_id,
            registry_digest,
        })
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
            self.prepared_mapping_tokens[index].write(prepared);
            self.mapping_records[index] = Some(record);
            self.mapping_phases[index] = BootMappingJournalPhase::RecordPrepared;
        }
        self.phase = BootMaterializerPhase::MappingsPrepared;
        Ok(())
    }

    /// Acquire and bind one canonical backing page. The gateway receipt is journaled before page
    /// authority validation, so even an adversarial GPA alias or stale receipt still has an exact
    /// unbound-backing abort path instead of being dropped as an unowned external effect.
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
        if matches!(self.phase, BootMaterializerPhase::Retired) {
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
                | BootPageJournalPhase::InstallPrepared => {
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
                }
                BootMappingJournalPhase::Empty => {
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
        self.root_scopes = [None; MAX_BOOT_ROOTS];
        self.root_receipts = [None; MAX_BOOT_ROOTS];
        self.root_layout_digests = [None; MAX_BOOT_ROOTS];
        self.phase = BootMaterializerPhase::Retired;
        Ok(BootMaterializerRollbackReceipt {
            generation: self.generation,
            bundle_digest: self.blueprint.bundle_digest,
            released_objects: self.rollback_released_objects,
            released_mappings: self.rollback_released_mappings,
            released_pages: self.rollback_released_pages,
            rollback_digest: self.rollback_digest_state,
        })
    }

    pub(crate) fn record(
        &self,
        root_index: u32,
        mapping_index: u32,
    ) -> Option<BootMemoryObjectRecord> {
        self.objects
            .iter()
            .flatten()
            .copied()
            .find(|record| record.root_index == root_index && record.mapping_index == mapping_index)
    }

    fn require_transaction(
        &self,
        transaction: &BootGenerationMaterialization<'_, '_>,
    ) -> Result<(), BootMaterializerError> {
        if transaction.generation() != self.generation
            || transaction.blueprint() != self.blueprint
            || transaction
                .source_lease()
                .map_err(|_| BootMaterializerError::WrongTransaction)?
                .source_lease_epoch()
                != self.source_lease_epoch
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
        self.objects[..self.object_count]
            .iter()
            .position(|record| {
                record.is_some_and(|record| {
                    record.root_index == location.root_index
                        && record.mapping_index == location.mapping_index
                })
            })
            .ok_or(BootMaterializerError::WrongPhase)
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

fn validate_blueprint_capacity<const OBJECTS: usize, const PAGES: usize>(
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
        code_sealed: object.kind == MappingObjectKind::SealedPackage,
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
