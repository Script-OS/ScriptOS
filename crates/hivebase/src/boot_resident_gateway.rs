//! HiveBase side of the formal boot resident gateway.
//!
//! This module is a bounded operation journal inside the existing boot-workspace composite owner.
//! The boot journal owns no frame, G-stage root, source lease or policy. Its byte effects are delegated to that
//! owner's already-live private aperture, while this ledger supplies the exact generational state,
//! idempotency and tombstones required by the `SBH1::ResidentExchange` wire.
//! The same exclusive production storage also retains the H3 workspace quota/backing journal;
//! that separate parent account holds its physical leases directly in the unique FrameLedger.

#![allow(dead_code)]

use core::mem::MaybeUninit;
#[cfg(target_arch = "riscv64")]
use core::{cell::UnsafeCell, ptr::NonNull};

use shared::boot_bundle::{
    boot_object_digest, BootBundleView, BootObjectKind, BootObjectRecord, MAX_BOOT_ROOTS,
};
use shared::boot_memory_import::{
    expected_stream_words, BootMemoryImportTransferHasher, BOOT_MEMORY_IMPORT_HEADER_WORDS,
    BOOT_MEMORY_IMPORT_STREAM_FLAGS, BOOT_MEMORY_IMPORT_STREAM_MAGIC,
    BOOT_MEMORY_IMPORT_STREAM_REVISION,
};
use shared::boot_private_handoff::{
    BOOT_PRIVATE_RESIDENT_ARENA_BASE, BOOT_PRIVATE_RESIDENT_PAGE_BYTES,
    BOOT_PRIVATE_RESIDENT_PAGE_SLOTS,
};
use shared::boot_resident_gateway::{
    boot_resident_gateway_content_digest, boot_resident_gateway_scratch_digest,
    boot_resident_gateway_success_receipt_digest, BootResidentGatewayPage,
    BootResidentGatewayParts, ResidentGatewayContentPolicy, ResidentGatewayOperation,
    ResidentGatewayOwner, ResidentGatewayPageKind, ResidentGatewayStatus,
    BOOT_RESIDENT_GATEWAY_PAGE_BYTES,
};
use shared::boot_root::{
    RootImageMapping, RootImageMappingKind, RootImagePlanView, MAX_ROOT_IMAGE_MAPPINGS,
    ROOT_PAGE_BYTES,
};
use shared::device_gateway::{DmaBackingPinId, WorkspaceResourceIdentity};

use crate::device::{
    DeviceAuthorityError, DmaBackingPage, DmaBackingPinBackend, DMA_BACKING_PAGE_LIMIT,
};

const CONTENT_DIGEST_WORD_START: usize = 18;
const CONTENT_DIGEST_WORD_END: usize = 22;

const FAILURE_WRONG_BINDING: u64 = 1;
const FAILURE_SLOT_OUT_OF_RANGE: u64 = 2;
const FAILURE_STALE_GENERATION: u64 = 3;
const FAILURE_GENERATION_GAP: u64 = 4;
const FAILURE_WRONG_STATE: u64 = 5;
const FAILURE_IDENTITY_MISMATCH: u64 = 6;
const FAILURE_TARGET_MISMATCH: u64 = 7;
const FAILURE_SOURCE_INVALID: u64 = 8;
const FAILURE_SCRATCH_INVALID: u64 = 9;
const FAILURE_AGGREGATE_INVALID: u64 = 10;
const FAILURE_OPERATION_RETIRED: u64 = 11;
const FAILURE_REJECTION_BUDGET: u64 = 12;
const FAILURE_OPERATION_CONFLICT: u64 = 13;
const FAILURE_OPERATION_STALE: u64 = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootResidentGatewayFatal {
    DataPlaneInvariant,
    LedgerInvariant,
    RejectionBudgetExhausted,
}

/// The only byte effects the ledger may request from its enclosing composite owner. Implementors
/// must validate the live typed backing before mutating and must never expose a physical address or borrowed
/// resident slice to this state machine.
pub(crate) trait BootResidentDataPlane {
    fn zero_resident_page(&mut self, slot: usize) -> Result<(), BootResidentGatewayFatal>;

    fn write_resident_page(
        &mut self,
        slot: usize,
        page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayFatal>;

    fn read_resident_word(&self, slot: usize, word: usize)
        -> Result<u64, BootResidentGatewayFatal>;

    fn read_scratch_page(
        &self,
        page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
    ) -> Result<(), BootResidentGatewayFatal>;

    fn scrub_scratch_page(&mut self) -> Result<(), BootResidentGatewayFatal>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootResidentGatewayBinding {
    boot_generation: u64,
    source_lease_epoch: u64,
    bundle_digest: [u8; 32],
    resource_workspace: WorkspaceResourceIdentity,
}

impl BootResidentGatewayBinding {
    pub(crate) const fn new(
        boot_generation: u64,
        source_lease_epoch: u64,
        bundle_digest: [u8; 32],
        resource_workspace: WorkspaceResourceIdentity,
    ) -> Option<Self> {
        if boot_generation == 0 || source_lease_epoch == 0 || digest_is_zero(&bundle_digest) {
            None
        } else {
            Some(Self {
                boot_generation,
                source_lease_epoch,
                bundle_digest,
                resource_workspace,
            })
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct BootResidentGatewaySource<'a> {
    bundle_digest: [u8; 32],
    bytes: &'a [u8],
}

impl<'a> BootResidentGatewaySource<'a> {
    /// Production constructor for the one sealed materialization source. The digest and the
    /// exact byte count come from the same live Bound lease the caller has already matched
    /// against its receipt, so the aperture bytes are bound to that lease instead of being
    /// re-hashed here.
    pub(crate) fn from_bound_lease(
        bundle_digest: [u8; 32],
        bundle_bytes: u64,
        bytes: &'a [u8],
    ) -> Option<Self> {
        if digest_is_zero(&bundle_digest) || bytes.is_empty() || bytes.len() as u64 != bundle_bytes
        {
            None
        } else {
            Some(Self {
                bundle_digest,
                bytes,
            })
        }
    }

    /// Unbound fixture constructor: labels arbitrary bytes with an arbitrary non-zero digest so
    /// digest/length disagreement stays expressible in tests.
    #[cfg(test)]
    pub(crate) const fn new(bundle_digest: [u8; 32], bytes: &'a [u8]) -> Option<Self> {
        if digest_is_zero(&bundle_digest) || bytes.is_empty() {
            None
        } else {
            Some(Self {
                bundle_digest,
                bytes,
            })
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OperationKey {
    id: u64,
    request_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AcquireOperationRecord {
    key: OperationKey,
    /// Packed trap-authenticated HiveBase workspace for Semantic, zero for Transport.
    resource_workspace: u64,
}

impl AcquireOperationRecord {
    const EMPTY: Self = Self {
        key: OperationKey::EMPTY,
        resource_workspace: 0,
    };
}

impl OperationKey {
    const EMPTY: Self = Self {
        id: 0,
        request_digest: [0; 32],
    };

    const fn new(id: u64, request_digest: [u8; 32]) -> Self {
        Self { id, request_digest }
    }

    const fn is_present(self) -> bool {
        self.id != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ContentOperationRecord {
    key: OperationKey,
    content_digest: [u8; 32],
    seal_epoch: u64,
}

impl ContentOperationRecord {
    const EMPTY: Self = Self {
        key: OperationKey::EMPTY,
        content_digest: [0; 32],
        seal_epoch: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ErrorOperationRecord {
    key: OperationKey,
    status: ResidentGatewayStatus,
    reason: u64,
}

impl ErrorOperationRecord {
    const EMPTY: Self = Self {
        key: OperationKey::EMPTY,
        status: ResidentGatewayStatus::Failed,
        reason: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResidentSlotIdentity {
    Empty,
    Semantic {
        workspace: u64,
        root_index: u32,
        mapping_index: u32,
        page_index: u32,
    },
    Transport {
        address_space_slot: u32,
        address_space_generation: u32,
        page_index: u32,
        source_bytes: u32,
        byte_offset: u64,
        binding_digest: [u8; 32],
    },
}

impl ResidentSlotIdentity {
    fn from_acquire(request: BootResidentGatewayParts) -> Self {
        match request.page_kind {
            ResidentGatewayPageKind::Semantic => Self::Semantic {
                workspace: request.workspace,
                root_index: request.root_index,
                mapping_index: request.mapping_index,
                page_index: request.page_index,
            },
            ResidentGatewayPageKind::Transport => Self::Transport {
                address_space_slot: request.address_space_slot,
                address_space_generation: request.address_space_generation,
                page_index: request.page_index,
                source_bytes: request.source_bytes,
                byte_offset: request.byte_offset,
                binding_digest: request.binding_digest,
            },
        }
    }

    fn matches_page_request(self, request: BootResidentGatewayParts) -> bool {
        match (self, request.page_kind) {
            (
                Self::Semantic {
                    workspace,
                    root_index,
                    mapping_index,
                    page_index,
                },
                ResidentGatewayPageKind::Semantic,
            ) => {
                request.workspace == workspace
                    && request.root_index == root_index
                    && request.mapping_index == mapping_index
                    && request.page_index == page_index
            }
            (
                Self::Transport {
                    address_space_slot,
                    address_space_generation,
                    page_index,
                    source_bytes,
                    byte_offset,
                    binding_digest,
                },
                ResidentGatewayPageKind::Transport,
            ) => {
                request.address_space_slot == address_space_slot
                    && request.address_space_generation == address_space_generation
                    && request.page_index == page_index
                    && request.binding_digest == binding_digest
                    && (request.operation != ResidentGatewayOperation::Initialize
                        || request.source_bytes == source_bytes
                            && request.byte_offset == byte_offset)
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResidentSlotState {
    Vacant,
    BackingLive,
    ContentLive,
    Scrubbed,
    Aborted,
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResidentDmaPinState {
    Unpinned,
    Prepared(DmaBackingPinId),
    Live(DmaBackingPinId),
}

#[derive(Clone, Copy)]
struct ResidentSlotRecord {
    state: ResidentSlotState,
    generation: u32,
    identity: ResidentSlotIdentity,
    acquire: AcquireOperationRecord,
    content: ContentOperationRecord,
    terminal: OperationKey,
    error: ErrorOperationRecord,
    dma_pin: ResidentDmaPinState,
}

impl ResidentSlotRecord {
    const fn vacant() -> Self {
        Self {
            state: ResidentSlotState::Vacant,
            generation: 1,
            identity: ResidentSlotIdentity::Empty,
            acquire: AcquireOperationRecord::EMPTY,
            content: ContentOperationRecord::EMPTY,
            terminal: OperationKey::EMPTY,
            error: ErrorOperationRecord::EMPTY,
            dma_pin: ResidentDmaPinState::Unpinned,
        }
    }

    fn is_live_transport(&self) -> bool {
        matches!(self.state, ResidentSlotState::BackingLive | ResidentSlotState::ContentLive)
            && matches!(self.identity, ResidentSlotIdentity::Transport { .. })
    }

    fn response_record(self, operation_id: u64) -> Option<StoredResponse> {
        if self.acquire.key.id == operation_id {
            return Some(StoredResponse::Acquire(self.acquire));
        }
        if self.content.key.id == operation_id {
            return Some(StoredResponse::Content(self.content));
        }
        if self.terminal.id == operation_id {
            return Some(StoredResponse::Release(self.terminal));
        }
        if self.error.key.id == operation_id {
            return Some(StoredResponse::Error(self.error));
        }
        None
    }
}

#[derive(Clone, Copy)]
struct SealOperationRecord {
    key: OperationKey,
    binding_digest: [u8; 32],
    page_count: u32,
    transfer_digest: [u8; 32],
    seal_epoch: u64,
}

impl SealOperationRecord {
    const EMPTY: Self = Self {
        key: OperationKey::EMPTY,
        binding_digest: [0; 32],
        page_count: 0,
        transfer_digest: [0; 32],
        seal_epoch: 0,
    };
}

#[derive(Clone, Copy)]
enum StoredResponse {
    Acquire(AcquireOperationRecord),
    Content(ContentOperationRecord),
    Seal(SealOperationRecord),
    Release(OperationKey),
    Error(ErrorOperationRecord),
}

impl StoredResponse {
    const fn key(self) -> OperationKey {
        match self {
            Self::Acquire(record) => record.key,
            Self::Release(key) => key,
            Self::Content(record) => record.key,
            Self::Seal(record) => record.key,
            Self::Error(record) => record.key,
        }
    }
}

/// Copyable plan facts inside the existing ledger, never a source lease or borrowed pointer.
/// The image declaration is retained only after its actual bytes and packing were checked.
struct ValidatedRootImage {
    mappings: [Option<RootImageMapping>; MAX_ROOT_IMAGE_MAPPINGS],
    image_object_index: u32,
    expected_image_bytes: u64,
    image: Option<BootObjectRecord>,
}

pub(crate) struct BootResidentOperationLedger<const SLOTS: usize> {
    last_operation_id: u64,
    slots: [ResidentSlotRecord; SLOTS],
    seal: SealOperationRecord,
    global_error: ErrorOperationRecord,
    // Production retains one immutable Bound source for this ledger's entire materialization.
    // Address/length only prevent mixing byte borrows; the enclosing owner supplies authority.
    semantic_source: Option<(BootResidentGatewayBinding, usize, usize)>,
    root_images: [Option<ValidatedRootImage>; MAX_BOOT_ROOTS],
}

impl<const SLOTS: usize> BootResidentOperationLedger<SLOTS> {
    #[cfg(test)]
    const fn for_test() -> Self {
        Self {
            last_operation_id: 0,
            slots: [ResidentSlotRecord::vacant(); SLOTS],
            seal: SealOperationRecord::EMPTY,
            global_error: ErrorOperationRecord::EMPTY,
            semantic_source: None,
            root_images: [const { None }; MAX_BOOT_ROOTS],
        }
    }

    fn validate_memory_admission(
        &self,
        binding: crate::workspace_memory::WorkspaceMemoryBinding,
        mut usage: crate::workspace_memory::WorkspaceMemoryUsage,
    ) -> Result<crate::workspace_memory::WorkspaceMemoryUsage, BootResidentGatewayFatal> {
        let mut semantic_pages = 0u64;
        for slot in &self.slots {
            if slot.state == ResidentSlotState::BackingLive {
                return Err(BootResidentGatewayFatal::LedgerInvariant);
            }
            if slot.state != ResidentSlotState::ContentLive {
                continue;
            }
            match slot.identity {
                ResidentSlotIdentity::Semantic { workspace, .. } => {
                    if workspace != binding.logical_workspace_id
                        || slot.acquire.resource_workspace != binding.physical_workspace.packed()
                    {
                        return Err(BootResidentGatewayFatal::LedgerInvariant);
                    }
                    semantic_pages += 1;
                }
                ResidentSlotIdentity::Transport { .. } => {}
                ResidentSlotIdentity::Empty => {
                    return Err(BootResidentGatewayFatal::LedgerInvariant)
                }
            }
        }
        if semantic_pages != usage.resident_pages {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        // The import stream deliberately does not describe its own temporary transport pages.
        // Charge those exact live pages to the HS parent independently of semantic child records.
        let transport = self.live_transport_pages();
        usage.virtual_pages = usage
            .virtual_pages
            .checked_add(transport)
            .ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
        usage.resident_pages = usage
            .resident_pages
            .checked_add(transport)
            .ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
        if usage.virtual_pages > binding.limits.virtual_pages
            || usage.resident_pages > binding.limits.resident_pages
        {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        Ok(usage)
    }

    fn live_transport_pages(&self) -> u64 {
        self.slots
            .iter()
            .filter(|slot| slot.is_live_transport())
            .count() as u64
    }

    /// Bind the parent from the same live semantic and transport records that were admitted.
    /// Keeping validation and binding together prevents a caller from dropping transport usage
    /// while the later exact scrub still refunds those pages.
    fn bind_workspace_memory<const OPS: usize, const EXTENTS: usize>(
        &self,
        frames: &mut crate::frame_ledger::FrameLedger,
        memory: &mut crate::workspace_memory::WorkspaceMemoryJournal<OPS, EXTENTS>,
        binding: crate::workspace_memory::WorkspaceMemoryBinding,
        usage: crate::workspace_memory::WorkspaceMemoryUsage,
    ) -> Result<(), BootResidentGatewayFatal> {
        let usage = self.validate_memory_admission(binding, usage)?;
        memory
            .bind(frames, binding, usage)
            .map_err(|_| BootResidentGatewayFatal::LedgerInvariant)
    }

    fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: the unpublished static storage is claimed once. Every field and slot is written
        // exactly once before the exclusive lease is returned to the composite owner.
        unsafe {
            core::ptr::addr_of_mut!((*this).last_operation_id).write(0);
            core::ptr::addr_of_mut!((*this).seal).write(SealOperationRecord::EMPTY);
            core::ptr::addr_of_mut!((*this).global_error).write(ErrorOperationRecord::EMPTY);
            core::ptr::addr_of_mut!((*this).semantic_source).write(None);
            let roots = core::ptr::addr_of_mut!((*this).root_images)
                .cast::<Option<ValidatedRootImage>>();
            for index in 0..MAX_BOOT_ROOTS {
                roots.add(index).write(None);
            }
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<ResidentSlotRecord>();
            for index in 0..SLOTS {
                slots.add(index).write(ResidentSlotRecord::vacant());
            }
        }
    }

    pub(crate) fn exchange<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        binding: BootResidentGatewayBinding,
        source: Option<BootResidentGatewaySource<'_>>,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        if request.owner != ResidentGatewayOwner::SoS
            || request.status != ResidentGatewayStatus::Request
            || digest_is_zero(&request_digest)
        {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        // Frozen retains the exact binding and resident ledger, but no source. Check this
        // before replay so an old Acquire/Initialize/Seal cannot regain authority after close.
        if source.is_none()
            && !matches!(
                request.operation,
                ResidentGatewayOperation::Scrub | ResidentGatewayOperation::AbortAcquire
            )
        {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        // A replay may not reuse a warm projection under another binding or byte borrow.
        // Frozen has no source and still retains this exact binding for its release operations.
        if let Some((expected, address, length)) = self.semantic_source {
            let reason = if binding != expected {
                Some(FAILURE_WRONG_BINDING)
            } else if source.is_some_and(|source| {
                source.bundle_digest != expected.bundle_digest
                    || source.bytes.as_ptr() as usize != address
                    || source.bytes.len() != length
            }) {
                Some(FAILURE_SOURCE_INVALID)
            } else {
                None
            };
            if let Some(reason) = reason {
                return encode_error_response(
                    request,
                    request_digest,
                    ResidentGatewayStatus::InvalidRequest,
                    reason,
                );
            }
        }
        // All stored records are at or below this original operation high-water mark.
        // Only a replay/stale request needs a historical lookup across the ledger.
        if request.operation_id <= self.last_operation_id {
            if let Some(record) = self.find_operation(request.operation_id) {
                return if record.key().request_digest == request_digest {
                    encode_stored_response(request, request_digest, record)
                } else {
                    encode_error_response(
                        request,
                        request_digest,
                        ResidentGatewayStatus::Conflict,
                        FAILURE_OPERATION_CONFLICT,
                    )
                };
            }
            return encode_error_response(
                request,
                request_digest,
                ResidentGatewayStatus::Stale,
                FAILURE_OPERATION_STALE,
            );
        }
        if self.last_operation_id == u64::MAX {
            return encode_error_response(
                request,
                request_digest,
                ResidentGatewayStatus::ResourceExhausted,
                FAILURE_OPERATION_RETIRED,
            );
        }
        if request.boot_generation != binding.boot_generation
            || request.source_lease_epoch != binding.source_lease_epoch
            || source.is_some_and(|source| source.bundle_digest != binding.bundle_digest)
        {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_WRONG_BINDING,
            );
        }
        match request.operation {
            ResidentGatewayOperation::Acquire => {
                self.acquire(request, request_digest, binding, data)
            }
            ResidentGatewayOperation::Initialize => {
                let source = source.ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
                self.initialize(request, request_digest, binding, source, data)
            }
            ResidentGatewayOperation::Seal => self.seal(request, request_digest, binding, data),
            ResidentGatewayOperation::Scrub => self.release(
                request,
                request_digest,
                ResidentSlotState::ContentLive,
                ResidentSlotState::Scrubbed,
                data,
            ),
            ResidentGatewayOperation::AbortAcquire => self.release(
                request,
                request_digest,
                ResidentSlotState::BackingLive,
                ResidentSlotState::Aborted,
                data,
            ),
        }
    }

    fn find_operation(&self, operation_id: u64) -> Option<StoredResponse> {
        if self.seal.key.id == operation_id {
            return Some(StoredResponse::Seal(self.seal));
        }
        if self.global_error.key.id == operation_id {
            return Some(StoredResponse::Error(self.global_error));
        }
        self.slots
            .iter()
            .find_map(|slot| slot.response_record(operation_id))
    }

    fn acquire<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        binding: BootResidentGatewayBinding,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        let slot_index = request.resident_slot as usize;
        if slot_index >= SLOTS {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::ResourceExhausted,
                FAILURE_SLOT_OUT_OF_RANGE,
            );
        }
        let slot = self.slots[slot_index];
        let expected_generation = match slot.state {
            ResidentSlotState::Vacant => Some(slot.generation),
            ResidentSlotState::Scrubbed | ResidentSlotState::Aborted => {
                slot.generation.checked_add(1)
            }
            ResidentSlotState::BackingLive | ResidentSlotState::ContentLive => None,
            ResidentSlotState::Retired => None,
        };
        let Some(expected_generation) = expected_generation else {
            let (status, reason) = if slot.state == ResidentSlotState::Retired {
                (
                    ResidentGatewayStatus::ResourceExhausted,
                    FAILURE_OPERATION_RETIRED,
                )
            } else if request.resident_generation <= slot.generation {
                (ResidentGatewayStatus::Stale, FAILURE_STALE_GENERATION)
            } else {
                (ResidentGatewayStatus::WrongState, FAILURE_WRONG_STATE)
            };
            return self.record_slot_error(slot_index, request, request_digest, status, reason);
        };
        if request.resident_generation != expected_generation {
            let (status, reason) = if request.resident_generation < expected_generation {
                (ResidentGatewayStatus::Stale, FAILURE_STALE_GENERATION)
            } else {
                (
                    ResidentGatewayStatus::InvalidRequest,
                    FAILURE_GENERATION_GAP,
                )
            };
            return self.record_slot_error(slot_index, request, request_digest, status, reason);
        }
        if let ResidentSlotIdentity::Transport {
            page_index,
            source_bytes,
            byte_offset,
            binding_digest,
            ..
        } = ResidentSlotIdentity::from_acquire(request)
        {
            let expected_offset = u64::from(page_index)
                .checked_mul(BOOT_PRIVATE_RESIDENT_PAGE_BYTES)
                .ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
            if byte_offset != expected_offset
                || source_bytes == 0
                || digest_is_zero(&binding_digest)
                || self.seal.key.is_present()
            {
                return self.record_slot_error(
                    slot_index,
                    request,
                    request_digest,
                    ResidentGatewayStatus::InvalidRequest,
                    FAILURE_IDENTITY_MISMATCH,
                );
            }
        }
        data.zero_resident_page(slot_index)?;
        let carried_error = if slot.state == ResidentSlotState::Vacant {
            slot.error
        } else {
            ErrorOperationRecord::EMPTY
        };
        self.slots[slot_index] = ResidentSlotRecord {
            state: ResidentSlotState::BackingLive,
            generation: request.resident_generation,
            identity: ResidentSlotIdentity::from_acquire(request),
            acquire: AcquireOperationRecord {
                key: OperationKey::new(request.operation_id, request_digest),
                resource_workspace: if request.page_kind == ResidentGatewayPageKind::Semantic {
                    binding.resource_workspace.packed()
                } else {
                    0
                },
            },
            content: ContentOperationRecord::EMPTY,
            terminal: OperationKey::EMPTY,
            error: carried_error,
            dma_pin: ResidentDmaPinState::Unpinned,
        };
        self.last_operation_id = request.operation_id;
        encode_success_response(
            request,
            request_digest,
            StoredResponse::Acquire(self.slots[slot_index].acquire),
        )
    }

    fn initialize<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        binding: BootResidentGatewayBinding,
        source: BootResidentGatewaySource<'_>,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        let slot_index = request.resident_slot as usize;
        if slot_index >= SLOTS {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::ResourceExhausted,
                FAILURE_SLOT_OUT_OF_RANGE,
            );
        }
        let slot = self.slots[slot_index];
        if request.resident_generation < slot.generation {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::Stale,
                FAILURE_STALE_GENERATION,
            );
        }
        if slot.state != ResidentSlotState::BackingLive {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::WrongState,
                FAILURE_WRONG_STATE,
            );
        }
        if request.resident_generation != slot.generation
            || !slot.identity.matches_page_request(request)
        {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_IDENTITY_MISMATCH,
            );
        }
        if request.target_operation != slot.acquire.key.id {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_TARGET_MISMATCH,
            );
        }

        let page = match request.page_kind {
            ResidentGatewayPageKind::Semantic => {
                match self.semantic_page_bytes(request, binding, source) {
                    Ok(page) => page,
                    Err(()) => {
                        return self.record_slot_error(
                            slot_index,
                            request,
                            request_digest,
                            ResidentGatewayStatus::InvalidRequest,
                            FAILURE_SOURCE_INVALID,
                        )
                    }
                }
            }
            ResidentGatewayPageKind::Transport => {
                let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
                data.read_scratch_page(&mut page)?;
                let digest = boot_resident_gateway_scratch_digest(request.source_bytes, &page);
                data.scrub_scratch_page()?;
                if digest != Some(request.source_digest) {
                    return self.record_slot_error(
                        slot_index,
                        request,
                        request_digest,
                        ResidentGatewayStatus::InvalidRequest,
                        FAILURE_SCRATCH_INVALID,
                    );
                }
                page
            }
        };
        data.write_resident_page(slot_index, &page)?;
        let content_digest = boot_resident_gateway_content_digest(request, &page)
            .ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
        let seal_epoch = if matches!(
            request.content_policy,
            ResidentGatewayContentPolicy::CopySealed | ResidentGatewayContentPolicy::ImportBytes
        ) {
            request.operation_id
        } else {
            0
        };
        let content = ContentOperationRecord {
            key: OperationKey::new(request.operation_id, request_digest),
            content_digest,
            seal_epoch,
        };
        self.slots[slot_index].content = content;
        self.slots[slot_index].state = ResidentSlotState::ContentLive;
        self.last_operation_id = request.operation_id;
        encode_success_response(request, request_digest, StoredResponse::Content(content))
    }

    fn seal<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        binding: BootResidentGatewayBinding,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        if self.seal.key.is_present() {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::WrongState,
                FAILURE_WRONG_STATE,
            );
        }
        if !self.transport_window_matches(request, binding, data)? {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_AGGREGATE_INVALID,
            );
        }
        let record = SealOperationRecord {
            key: OperationKey::new(request.operation_id, request_digest),
            binding_digest: request.binding_digest,
            page_count: request.page_count,
            transfer_digest: request.transfer_digest,
            seal_epoch: request.operation_id,
        };
        self.seal = record;
        self.last_operation_id = request.operation_id;
        encode_success_response(request, request_digest, StoredResponse::Seal(record))
    }

    fn release<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        expected_state: ResidentSlotState,
        terminal_state: ResidentSlotState,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        let slot_index = request.resident_slot as usize;
        if slot_index >= SLOTS {
            return self.record_global_error(
                request,
                request_digest,
                ResidentGatewayStatus::ResourceExhausted,
                FAILURE_SLOT_OUT_OF_RANGE,
            );
        }
        let slot = self.slots[slot_index];
        if request.resident_generation < slot.generation {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::Stale,
                FAILURE_STALE_GENERATION,
            );
        }
        if slot.state != expected_state {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::WrongState,
                FAILURE_WRONG_STATE,
            );
        }
        if slot.dma_pin != ResidentDmaPinState::Unpinned {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::WrongState,
                FAILURE_WRONG_STATE,
            );
        }
        if request.resident_generation != slot.generation
            || !slot.identity.matches_page_request(request)
        {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_IDENTITY_MISMATCH,
            );
        }
        if request.target_operation != slot.acquire.key.id {
            return self.record_slot_error(
                slot_index,
                request,
                request_digest,
                ResidentGatewayStatus::InvalidRequest,
                FAILURE_TARGET_MISMATCH,
            );
        }
        data.zero_resident_page(slot_index)?;
        let terminal = OperationKey::new(request.operation_id, request_digest);
        self.slots[slot_index].terminal = terminal;
        self.slots[slot_index].state = if slot.generation == u32::MAX {
            ResidentSlotState::Retired
        } else {
            terminal_state
        };
        self.last_operation_id = request.operation_id;
        encode_success_response(request, request_digest, StoredResponse::Release(terminal))
    }

    fn dma_pin_slot(
        &self,
        workspace: WorkspaceResourceIdentity,
        page: DmaBackingPage,
    ) -> Result<usize, DeviceAuthorityError> {
        let offset = page
            .gpa()
            .checked_sub(BOOT_PRIVATE_RESIDENT_ARENA_BASE)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if offset % BOOT_PRIVATE_RESIDENT_PAGE_BYTES != 0 {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let slot_index = usize::try_from(offset / BOOT_PRIVATE_RESIDENT_PAGE_BYTES)
            .map_err(|_| DeviceAuthorityError::InvalidSpec)?;
        let slot = self
            .slots
            .get(slot_index)
            .ok_or(DeviceAuthorityError::InvalidSpec)?;
        if slot.state != ResidentSlotState::ContentLive
            || !matches!(slot.identity, ResidentSlotIdentity::Semantic { .. })
            || slot.acquire.resource_workspace != workspace.packed()
            || slot.acquire.key.id != page.backing_operation()
        {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        Ok(slot_index)
    }

    fn prepare_dma_pin(
        &mut self,
        pin: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        pages: &[DmaBackingPage],
    ) -> Result<(), DeviceAuthorityError> {
        if pages.is_empty() {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        let mut slots = [usize::MAX; DMA_BACKING_PAGE_LIMIT];
        if pages.len() > slots.len() {
            return Err(DeviceAuthorityError::InvalidSpec);
        }
        for (index, page) in pages.iter().copied().enumerate() {
            let slot_index = self.dma_pin_slot(workspace, page)?;
            if slots[..index].contains(&slot_index)
                || self.slots[slot_index].dma_pin != ResidentDmaPinState::Unpinned
            {
                return Err(DeviceAuthorityError::AlreadyLeased);
            }
            slots[index] = slot_index;
        }
        for slot_index in slots[..pages.len()].iter().copied() {
            self.slots[slot_index].dma_pin = ResidentDmaPinState::Prepared(pin);
        }
        Ok(())
    }

    fn commit_dma_pin(&mut self, pin: DmaBackingPinId) {
        let mut found = false;
        for slot in &mut self.slots {
            if slot.dma_pin == ResidentDmaPinState::Prepared(pin) {
                slot.dma_pin = ResidentDmaPinState::Live(pin);
                found = true;
            }
        }
        assert!(
            found,
            "committed DMA pin must own at least one prepared resident page"
        );
    }

    fn abort_dma_pin(&mut self, pin: DmaBackingPinId) {
        let mut found = false;
        for slot in &mut self.slots {
            if slot.dma_pin == ResidentDmaPinState::Prepared(pin) {
                slot.dma_pin = ResidentDmaPinState::Unpinned;
                found = true;
            }
        }
        assert!(
            found,
            "aborted DMA pin must own at least one prepared resident page"
        );
    }

    fn preflight_dma_unpin(&self, pin: DmaBackingPinId) -> Result<(), DeviceAuthorityError> {
        if self
            .slots
            .iter()
            .any(|slot| slot.dma_pin == ResidentDmaPinState::Prepared(pin))
        {
            return Err(DeviceAuthorityError::WrongState);
        }
        if self
            .slots
            .iter()
            .any(|slot| slot.dma_pin == ResidentDmaPinState::Live(pin))
        {
            Ok(())
        } else {
            Err(DeviceAuthorityError::InvalidLease)
        }
    }

    fn commit_dma_unpin(&mut self, pin: DmaBackingPinId) {
        let mut found = false;
        for slot in &mut self.slots {
            if slot.dma_pin == ResidentDmaPinState::Live(pin) {
                slot.dma_pin = ResidentDmaPinState::Unpinned;
                found = true;
            }
        }
        assert!(
            found,
            "unpin commit must release at least one live resident page"
        );
    }

    fn transport_window_matches<D: BootResidentDataPlane>(
        &self,
        request: BootResidentGatewayParts,
        binding: BootResidentGatewayBinding,
        data: &D,
    ) -> Result<bool, BootResidentGatewayFatal> {
        let page_count = request.page_count as usize;
        if page_count == 0 || page_count > SLOTS {
            return Ok(false);
        }
        let Some(first_slot) = self.transport_slot(request.binding_digest, 0) else {
            return Ok(false);
        };
        let first_identity = self.slots[first_slot].identity;
        let ResidentSlotIdentity::Transport {
            address_space_slot,
            address_space_generation,
            ..
        } = first_identity
        else {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        };
        let magic = data.read_resident_word(first_slot, 0)?;
        let revision_flags = data.read_resident_word(first_slot, 1)?;
        let logical_words = data.read_resident_word(first_slot, 2)?;
        let Ok(logical_words) = usize::try_from(logical_words) else {
            return Ok(false);
        };
        if logical_words < BOOT_MEMORY_IMPORT_HEADER_WORDS {
            return Ok(false);
        }
        let packed_counts = data.read_resident_word(first_slot, 3)?;
        let packed_pages = data.read_resident_word(first_slot, 4)?;
        let root_count = packed_counts as u32 as usize;
        let object_count = (packed_counts >> 32) as u32 as usize;
        let resident_page_count = packed_pages as u32 as usize;
        let bulk_buffer_window_count = (packed_pages >> 32) as u32 as usize;
        let generation = data.read_resident_word(first_slot, 5)?;
        let source_lease_epoch = data.read_resident_word(first_slot, 6)?;
        let mut bundle_digest = [0u8; 32];
        for index in 0..4 {
            bundle_digest[index * 8..index * 8 + 8].copy_from_slice(
                &data
                    .read_resident_word(first_slot, 7 + index)?
                    .to_le_bytes(),
            );
        }
        let logical_bytes = match logical_words.checked_mul(core::mem::size_of::<u64>()) {
            Some(bytes) if bytes != 0 => bytes,
            _ => return Ok(false),
        };
        let expected_pages = match logical_bytes.checked_add(BOOT_RESIDENT_GATEWAY_PAGE_BYTES - 1) {
            Some(bytes) => bytes / BOOT_RESIDENT_GATEWAY_PAGE_BYTES,
            None => return Ok(false),
        };
        if magic != BOOT_MEMORY_IMPORT_STREAM_MAGIC
            || revision_flags as u32 != BOOT_MEMORY_IMPORT_STREAM_REVISION
            || (revision_flags >> 32) as u32 != BOOT_MEMORY_IMPORT_STREAM_FLAGS
            || expected_stream_words(
                root_count,
                object_count,
                resident_page_count,
                bulk_buffer_window_count,
            ) != Some(logical_words)
            || generation != binding.boot_generation
            || source_lease_epoch != binding.source_lease_epoch
            || bundle_digest != binding.bundle_digest
            || expected_pages != page_count
        {
            return Ok(false);
        }
        let mut matched_pages = 0usize;
        for slot in &self.slots {
            if !matches!(slot.state, ResidentSlotState::ContentLive) {
                continue;
            }
            let ResidentSlotIdentity::Transport {
                address_space_slot: found_slot,
                address_space_generation: found_generation,
                page_index,
                source_bytes,
                byte_offset,
                binding_digest,
            } = slot.identity
            else {
                continue;
            };
            if binding_digest != request.binding_digest {
                continue;
            }
            let page_index = page_index as usize;
            let start = match page_index.checked_mul(BOOT_RESIDENT_GATEWAY_PAGE_BYTES) {
                Some(start) => start,
                None => return Ok(false),
            };
            let expected_source = logical_bytes
                .saturating_sub(start)
                .min(BOOT_RESIDENT_GATEWAY_PAGE_BYTES);
            if page_index >= page_count
                || found_slot != address_space_slot
                || found_generation != address_space_generation
                || byte_offset != start as u64
                || source_bytes as usize != expected_source
            {
                return Ok(false);
            }
            matched_pages += 1;
        }
        if matched_pages != page_count {
            return Ok(false);
        }

        let mut transfer = BootMemoryImportTransferHasher::new();
        let mut embedded_digest = [0u8; 32];
        let words_per_page = BOOT_RESIDENT_GATEWAY_PAGE_BYTES / 8;
        for page_index in 0..page_count {
            // The immutable page's identity is resolved once, not once per 8-byte word.
            let Some(slot) = self.transport_slot(request.binding_digest, page_index as u32) else {
                return Ok(false);
            };
            let start = page_index * words_per_page;
            let end = logical_words.min(start + words_per_page);
            for word_index in start..end {
                let word = data.read_resident_word(slot, word_index - start)?;
                if (CONTENT_DIGEST_WORD_START..CONTENT_DIGEST_WORD_END).contains(&word_index) {
                    let offset = (word_index - CONTENT_DIGEST_WORD_START) * 8;
                    embedded_digest[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
                }
                transfer.update_word(word_index, word);
            }
        }
        Ok(embedded_digest == request.transfer_digest
            && transfer.finalize() == request.transfer_digest)
    }

    fn transport_slot(&self, binding_digest: [u8; 32], page_index: u32) -> Option<usize> {
        let mut found = None;
        for (slot_index, slot) in self.slots.iter().enumerate() {
            if slot.state != ResidentSlotState::ContentLive {
                continue;
            }
            if matches!(
                slot.identity,
                ResidentSlotIdentity::Transport {
                    binding_digest: digest,
                    page_index: index,
                    ..
                } if digest == binding_digest && index == page_index
            ) {
                if found.is_some() {
                    return None;
                }
                found = Some(slot_index);
            }
        }
        found
    }

    fn record_slot_error(
        &mut self,
        slot_index: usize,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        status: ResidentGatewayStatus,
        reason: u64,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        if self.slots[slot_index].error.key.is_present() {
            return Err(BootResidentGatewayFatal::RejectionBudgetExhausted);
        }
        let record = ErrorOperationRecord {
            key: OperationKey::new(request.operation_id, request_digest),
            status,
            reason,
        };
        self.slots[slot_index].error = record;
        self.last_operation_id = request.operation_id;
        encode_stored_response(request, request_digest, StoredResponse::Error(record))
    }

    fn record_global_error(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        status: ResidentGatewayStatus,
        reason: u64,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        if self.global_error.key.is_present() {
            return Err(BootResidentGatewayFatal::RejectionBudgetExhausted);
        }
        let record = ErrorOperationRecord {
            key: OperationKey::new(request.operation_id, request_digest),
            status,
            reason,
        };
        self.global_error = record;
        self.last_operation_id = request.operation_id;
        encode_stored_response(request, request_digest, StoredResponse::Error(record))
    }

    fn semantic_page_bytes(
        &mut self,
        request: BootResidentGatewayParts,
        binding: BootResidentGatewayBinding,
        source: BootResidentGatewaySource<'_>,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], ()> {
        // exchange checked the same immutable Bound source before replay or this fresh request.
        // Validate each actual plan once, then copy its canonical mappings into the original ledger.
        if source.bundle_digest != binding.bundle_digest
            || request.object_generation == 0
            || request.object_page_index != u64::from(request.page_index)
        {
            return Err(());
        }
        let root_image = self
            .root_images
            .get_mut(request.root_index as usize)
            .ok_or(())?;
        if root_image.is_none() {
            let bundle = BootBundleView::parse(source.bytes).map_err(|_| ())?;
            let root = bundle.root(request.root_index as usize).map_err(|_| ())?;
            let plan_object = bundle
                .object(root.root_image_plan_object as usize)
                .map_err(|_| ())?;
            let plan_bytes = bundle
                .object_bytes(root.root_image_plan_object as usize)
                .map_err(|_| ())?;
            if plan_object.kind != BootObjectKind::RootImagePlan
                || boot_object_digest(plan_object.kind, plan_bytes) != plan_object.digest
            {
                return Err(());
            }
            let plan = RootImagePlanView::parse(plan_bytes).map_err(|_| ())?;
            let mut mappings = [None; MAX_ROOT_IMAGE_MAPPINGS];
            for (index, mapping) in mappings
                .iter_mut()
                .take(plan.header().mapping_count as usize)
                .enumerate()
            {
                *mapping = Some(plan.mapping(index).map_err(|_| ())?);
            }
            *root_image = Some(ValidatedRootImage {
                mappings,
                image_object_index: plan.header().root_image_bytes_object,
                expected_image_bytes: plan.expected_image_bytes(),
                image: None,
            });
            self.semantic_source = Some((binding, source.bytes.as_ptr() as usize, source.bytes.len()));
        }
        let root_image = root_image.as_mut().ok_or(())?;
        let mapping = root_image
            .mappings
            .get(request.mapping_index as usize)
            .copied()
            .flatten()
            .ok_or(())?;
        let page_delta = u64::from(request.page_index)
            .checked_mul(ROOT_PAGE_BYTES)
            .ok_or(())?;
        if page_delta >= mapping.memory_bytes {
            return Err(());
        }
        let mut page = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        match (request.content_policy, mapping.kind) {
            (
                ResidentGatewayContentPolicy::ZeroPrivate,
                RootImageMappingKind::ZeroedPrivate | RootImageMappingKind::Stack,
            ) => Ok(page),
            (ResidentGatewayContentPolicy::CopyPrivate, RootImageMappingKind::PrivateImage)
            | (ResidentGatewayContentPolicy::CopySealed, RootImageMappingKind::SealedImage) => {
                if root_image.image.is_none() {
                    let bundle = BootBundleView::parse(source.bytes).map_err(|_| ())?;
                    let image_index = root_image.image_object_index as usize;
                    let image_object = bundle.object(image_index).map_err(|_| ())?;
                    let image_bytes = bundle.object_bytes(image_index).map_err(|_| ())?;
                    if image_object.kind != BootObjectKind::RootImageBytes
                        || boot_object_digest(image_object.kind, image_bytes) != image_object.digest
                        // The canonical parser fixed this index and exact packed byte count.
                        || image_object.bytes != root_image.expected_image_bytes
                    {
                        return Err(());
                    }
                    root_image.image = Some(image_object);
                }
                let image_object = root_image.image.ok_or(())?;
                if request.source_digest != image_object.digest {
                    return Err(());
                }
                let image_start = usize::try_from(image_object.offset).map_err(|_| ())?;
                let image_end = image_start
                    .checked_add(usize::try_from(image_object.bytes).map_err(|_| ())?)
                    .ok_or(())?;
                let image_bytes = source.bytes.get(image_start..image_end).ok_or(())?;
                let expected_offset = mapping.source_offset.checked_add(page_delta).ok_or(())?;
                let remaining = mapping.source_bytes.checked_sub(page_delta).ok_or(())?;
                let expected_bytes = remaining.min(ROOT_PAGE_BYTES);
                if expected_bytes == 0
                    || request.byte_offset != expected_offset
                    || u64::from(request.source_bytes) != expected_bytes
                {
                    return Err(());
                }
                let start = usize::try_from(expected_offset).map_err(|_| ())?;
                let end = start.checked_add(expected_bytes as usize).ok_or(())?;
                page[..expected_bytes as usize].copy_from_slice(image_bytes.get(start..end).ok_or(())?);
                Ok(page)
            }
            _ => Err(()),
        }
    }
}

fn encode_stored_response(
    request: BootResidentGatewayParts,
    request_digest: [u8; 32],
    record: StoredResponse,
) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
    match record {
        StoredResponse::Error(error) => {
            encode_error_response(request, request_digest, error.status, error.reason)
        }
        _ => encode_success_response(request, request_digest, record),
    }
}

fn encode_success_response(
    request: BootResidentGatewayParts,
    request_digest: [u8; 32],
    record: StoredResponse,
) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
    let mut response = request;
    response.owner = ResidentGatewayOwner::HiveBase;
    response.status = ResidentGatewayStatus::Success;
    response.correlation_digest = request_digest;
    response.failure_reason = 0;
    response.gpa = 0;
    response.resource_workspace = 0;
    response.seal_epoch = 0;
    response.content_digest = [0; 32];
    response.receipt_digest = [1; 32];
    match record {
        StoredResponse::Acquire(acquire) => {
            response.gpa = BOOT_PRIVATE_RESIDENT_ARENA_BASE
                .checked_add(u64::from(request.resident_slot) * BOOT_PRIVATE_RESIDENT_PAGE_BYTES)
                .ok_or(BootResidentGatewayFatal::LedgerInvariant)?;
            response.resource_workspace = acquire.resource_workspace;
        }
        StoredResponse::Content(content) => {
            response.content_digest = content.content_digest;
            response.seal_epoch = content.seal_epoch;
        }
        StoredResponse::Seal(seal) => response.seal_epoch = seal.seal_epoch,
        StoredResponse::Release(_) => {}
        StoredResponse::Error(_) => return Err(BootResidentGatewayFatal::LedgerInvariant),
    }
    response.receipt_digest = boot_resident_gateway_success_receipt_digest(response)
        .ok_or(BootResidentGatewayFatal::LedgerInvariant)?
        .bytes();
    BootResidentGatewayPage::new(response)
        .and_then(BootResidentGatewayPage::encode)
        .map_err(|_| BootResidentGatewayFatal::LedgerInvariant)
}

fn encode_error_response(
    request: BootResidentGatewayParts,
    request_digest: [u8; 32],
    status: ResidentGatewayStatus,
    reason: u64,
) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
    if status == ResidentGatewayStatus::Request
        || status == ResidentGatewayStatus::Success
        || reason == 0
    {
        return Err(BootResidentGatewayFatal::LedgerInvariant);
    }
    let mut response = request;
    response.owner = ResidentGatewayOwner::HiveBase;
    response.status = status;
    response.correlation_digest = request_digest;
    response.gpa = 0;
    response.resource_workspace = 0;
    response.seal_epoch = 0;
    response.failure_reason = reason;
    response.content_digest = [0; 32];
    response.receipt_digest = [0; 32];
    BootResidentGatewayPage::new(response)
        .and_then(BootResidentGatewayPage::encode)
        .map_err(|_| BootResidentGatewayFatal::LedgerInvariant)
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0usize;
    while index < digest.len() {
        if digest[index] != 0 {
            return false;
        }
        index += 1;
    }
    true
}

impl<const SLOTS: usize> DmaBackingPinBackend for BootResidentOperationLedger<SLOTS> {
    fn prepare_pin(
        &mut self,
        pin: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        pages: &[DmaBackingPage],
    ) -> Result<(), DeviceAuthorityError> {
        self.prepare_dma_pin(pin, workspace, pages)
    }

    fn commit_pin(&mut self, pin: DmaBackingPinId) {
        self.commit_dma_pin(pin);
    }

    fn abort_pin(&mut self, pin: DmaBackingPinId) {
        self.abort_dma_pin(pin);
    }

    fn preflight_unpin(&self, pin: DmaBackingPinId) -> Result<(), DeviceAuthorityError> {
        self.preflight_dma_unpin(pin)
    }

    fn commit_unpin(&mut self, pin: DmaBackingPinId) {
        self.commit_dma_unpin(pin);
    }
}

pub(crate) type ProductionBootResidentOperationLedger =
    BootResidentOperationLedger<BOOT_PRIVATE_RESIDENT_PAGE_SLOTS>;

// Bounded HS metadata capacities, independent of policy ceilings and physical free capacity.
// They grant no memory and may reject admission before the machine has run out of frames.
pub(crate) type ProductionWorkspaceMemoryJournal =
    crate::workspace_memory::WorkspaceMemoryJournal<128, 64>;

#[cfg(target_arch = "riscv64")]
struct ProductionLedgerStorage {
    claimed: bool,
    workspace: Option<WorkspaceResourceIdentity>,
    ledger: MaybeUninit<ProductionBootResidentOperationLedger>,
    memory: MaybeUninit<ProductionWorkspaceMemoryJournal>,
    memory_admission: Option<(
        crate::workspace_memory::WorkspaceMemoryBinding,
        crate::workspace_memory::WorkspaceMemoryUsage,
    )>,
}

#[cfg(target_arch = "riscv64")]
impl ProductionLedgerStorage {
    const fn new() -> Self {
        Self {
            claimed: false,
            workspace: None,
            ledger: MaybeUninit::uninit(),
            memory: MaybeUninit::uninit(),
            memory_admission: None,
        }
    }
}

#[cfg(target_arch = "riscv64")]
struct ProductionLedgerCell(
    UnsafeCell<[ProductionLedgerStorage; shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len()]>,
);

#[cfg(target_arch = "riscv64")]
// SAFETY: the decision hart claims the storage once before formal entry; the returned move-only
// lease is then held exclusively by the installed boot-private composite owner.
unsafe impl Sync for ProductionLedgerCell {}

#[cfg(target_arch = "riscv64")]
static PRODUCTION_LEDGER: ProductionLedgerCell =
    ProductionLedgerCell(UnsafeCell::new(
        [const { ProductionLedgerStorage::new() };
            shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.len()],
    ));

#[cfg(target_arch = "riscv64")]
pub(crate) struct ProductionBootResidentLedgerLease {
    storage: NonNull<ProductionLedgerStorage>,
}

#[cfg(target_arch = "riscv64")]
impl ProductionBootResidentLedgerLease {
    pub(crate) fn claim(
        workspace: WorkspaceResourceIdentity,
        memory_admission: Option<(
            crate::workspace_memory::WorkspaceMemoryBinding,
            crate::workspace_memory::WorkspaceMemoryUsage,
        )>,
    ) -> Result<Self, BootResidentGatewayFatal> {
        if crate::context::this_hart() != crate::mp::init_hart_id() {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        if workspace.generation() != shared::boot_kernel::QEMU_VIRT_BOOT_WORKSPACE_GENERATION {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        let storage_index = workspace.slot() as usize;
        let Some(vmid) = shared::boot_kernel::QEMU_VIRT_BOOT_VMIDS.get(storage_index) else {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        };
        // The VMID table is the fixed machine profile paired with these local physical slots.
        if *vmid == 0 {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        if let Some((binding, _)) = memory_admission {
            if binding.physical_workspace != workspace {
                return Err(BootResidentGatewayFatal::LedgerInvariant);
            }
        }
        // SAFETY: decision-hart serialization protects each slot's one-shot claim. A claimed
        // slot is never reset or rekeyed within the kernel incarnation.
        let storage = unsafe { &mut (*PRODUCTION_LEDGER.0.get())[storage_index] };
        if storage.claimed {
            return Err(BootResidentGatewayFatal::LedgerInvariant);
        }
        BootResidentOperationLedger::init_in_place(&mut storage.ledger);
        ProductionWorkspaceMemoryJournal::init_in_place(&mut storage.memory);
        storage.workspace = Some(workspace);
        storage.memory_admission = memory_admission;
        storage.claimed = true;
        Ok(Self {
            storage: NonNull::from(storage),
        })
    }

    fn ledger_mut(&mut self) -> &mut ProductionBootResidentOperationLedger {
        // SAFETY: this move-only lease exclusively owns the initialized static storage.
        unsafe { self.storage.as_mut().ledger.assume_init_mut() }
    }

    fn ledger_ref(&self) -> &ProductionBootResidentOperationLedger {
        // SAFETY: shared access through that same lease cannot race its exclusive access.
        unsafe { self.storage.as_ref().ledger.assume_init_ref() }
    }

    /// Same protected root-profile observation retained before source closure. It allocates
    /// nothing and does not bind the runtime memory journal or grant any channel call.
    pub(crate) fn memory_admission_binding(
        &self,
    ) -> Option<crate::workspace_memory::WorkspaceMemoryBinding> {
        unsafe { self.storage.as_ref().memory_admission }.map(|(binding, _)| binding)
    }

    /// The last fallible step before source-close/Frozen. C3 has no memory admission and keeps
    /// the journal unbound. Initial root usage is backed by the existing arena, not new leases.
    pub(crate) fn prepare_memory_frozen(
        &mut self,
        bound: crate::platform::InventoryBoundReceipt,
    ) -> Result<(), BootResidentGatewayFatal> {
        let admission = unsafe { self.storage.as_ref().memory_admission };
        let Some((mut binding, usage)) = admission else {
            return Ok(());
        };
        binding.boot_generation = bound.boot_generation();
        // SAFETY: this lease exclusively owns both initialized fields; the physical ledger
        // closure cannot escape or reenter the serialized owner.
        let storage = unsafe { self.storage.as_mut() };
        crate::frames::with_workspace_ledger(|ledger| {
            unsafe { storage.ledger.assume_init_ref() }.bind_workspace_memory(
                ledger,
                unsafe { storage.memory.assume_init_mut() },
                binding,
                usage,
            )
        })
    }

    pub(crate) fn memory_mut(&mut self) -> &mut ProductionWorkspaceMemoryJournal {
        // SAFETY: same initialized, exclusive composite-owner storage. The enclosing owner
        // checks exact InventoryFrozen and trap provenance before runtime operation dispatch.
        unsafe { self.storage.as_mut().memory.assume_init_mut() }
    }

    pub(crate) fn memory_ref(&self) -> &ProductionWorkspaceMemoryJournal {
        // SAFETY: read-only projection from the same move-only initialized owner.
        unsafe { self.storage.as_ref().memory.assume_init_ref() }
    }

    pub(crate) fn exchange<D: BootResidentDataPlane>(
        &mut self,
        request: BootResidentGatewayParts,
        request_digest: [u8; 32],
        binding: BootResidentGatewayBinding,
        source: Option<BootResidentGatewaySource<'_>>,
        data: &mut D,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        // SAFETY: the move-only lease is stored only in the decision-hart composite owner.
        let slot_index = request.resident_slot as usize;
        let before = self.ledger_ref().slots.get(slot_index)
            .is_some_and(ResidentSlotRecord::is_live_transport);
        let response =
            self.ledger_mut()
                .exchange(request, request_digest, binding, source, data)?;
        let after = self.ledger_ref().slots.get(slot_index)
            .is_some_and(ResidentSlotRecord::is_live_transport);
        if before && !after {
            // An exchange can close only its addressed slot; replay leaves that slot closed.
            // Refund its original transport charge before publishing the response to SoS.
            self.memory_mut().release_boot_transport_pages(1);
        }
        Ok(response)
    }
}

#[cfg(target_arch = "riscv64")]
impl DmaBackingPinBackend for ProductionBootResidentLedgerLease {
    fn prepare_pin(
        &mut self,
        pin: DmaBackingPinId,
        workspace: WorkspaceResourceIdentity,
        pages: &[DmaBackingPage],
    ) -> Result<(), DeviceAuthorityError> {
        // SAFETY: this move-only lease is held only by the decision-hart composite owner.
        self.ledger_mut().prepare_pin(pin, workspace, pages)
    }

    fn commit_pin(&mut self, pin: DmaBackingPinId) {
        // SAFETY: same exclusive-lease proof as `prepare_pin`.
        self.ledger_mut().commit_pin(pin);
    }

    fn abort_pin(&mut self, pin: DmaBackingPinId) {
        // SAFETY: same exclusive-lease proof as `prepare_pin`.
        self.ledger_mut().abort_pin(pin);
    }

    fn preflight_unpin(&self, pin: DmaBackingPinId) -> Result<(), DeviceAuthorityError> {
        // SAFETY: immutable access through the same unique lease cannot race decision-hart use.
        self.ledger_ref().preflight_unpin(pin)
    }

    fn commit_unpin(&mut self, pin: DmaBackingPinId) {
        // SAFETY: same exclusive-lease proof as `prepare_pin`.
        self.ledger_mut().commit_unpin(pin);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec;

    use shared::boot_bundle::{
        boot_bundle_digest, BootObjectKind, BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC,
        BOOT_BUNDLE_VERSION, BOOT_OBJECT_ALIGNMENT, BOOT_OBJECT_RECORD_BYTES,
        BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    };
    use shared::boot_memory_import::compute_transfer_digest;
    use shared::boot_root::{
        ROOT_IMAGE_FLAG_WIRED_ONLY, ROOT_IMAGE_MAPPING_BYTES, ROOT_IMAGE_PLAN_HEADER_BYTES,
        ROOT_IMAGE_PLAN_MAGIC, ROOT_IMAGE_PLAN_VERSION, ROOT_LOADER_POLICY_REVISION,
        ROOT_STARTUP_ABI_REVISION,
    };
    use shared::kernel_abi::{ExecutionClass, TrapAbiClass};

    use super::*;

    struct FixtureDataPlane<const SLOTS: usize> {
        pages: [[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]; SLOTS],
        scratch: [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        scratch_scrubs: usize,
        resident_zeroes: [usize; SLOTS],
    }

    impl<const SLOTS: usize> FixtureDataPlane<SLOTS> {
        const fn new() -> Self {
            Self {
                pages: [[0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]; SLOTS],
                scratch: [0; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
                scratch_scrubs: 0,
                resident_zeroes: [0; SLOTS],
            }
        }
    }

    impl<const SLOTS: usize> BootResidentDataPlane for FixtureDataPlane<SLOTS> {
        fn zero_resident_page(&mut self, slot: usize) -> Result<(), BootResidentGatewayFatal> {
            let page = self
                .pages
                .get_mut(slot)
                .ok_or(BootResidentGatewayFatal::DataPlaneInvariant)?;
            page.fill(0);
            self.resident_zeroes[slot] += 1;
            Ok(())
        }

        fn write_resident_page(
            &mut self,
            slot: usize,
            page: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentGatewayFatal> {
            *self
                .pages
                .get_mut(slot)
                .ok_or(BootResidentGatewayFatal::DataPlaneInvariant)? = *page;
            Ok(())
        }

        fn read_resident_word(
            &self,
            slot: usize,
            word: usize,
        ) -> Result<u64, BootResidentGatewayFatal> {
            let start = word
                .checked_mul(8)
                .filter(|start| *start + 8 <= BOOT_RESIDENT_GATEWAY_PAGE_BYTES)
                .ok_or(BootResidentGatewayFatal::DataPlaneInvariant)?;
            let bytes = self
                .pages
                .get(slot)
                .and_then(|page| page.get(start..start + 8))
                .ok_or(BootResidentGatewayFatal::DataPlaneInvariant)?;
            Ok(u64::from_le_bytes(bytes.try_into().unwrap()))
        }

        fn read_scratch_page(
            &self,
            page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES],
        ) -> Result<(), BootResidentGatewayFatal> {
            *page = self.scratch;
            Ok(())
        }

        fn scrub_scratch_page(&mut self) -> Result<(), BootResidentGatewayFatal> {
            self.scratch.fill(0);
            self.scratch_scrubs += 1;
            Ok(())
        }
    }

    fn binding() -> BootResidentGatewayBinding {
        BootResidentGatewayBinding::new(
            7,
            9,
            [0x41; 32],
            WorkspaceResourceIdentity::new(3, 5).unwrap(),
        )
        .unwrap()
    }

    fn source() -> BootResidentGatewaySource<'static> {
        BootResidentGatewaySource::new([0x41; 32], &[1]).unwrap()
    }

    fn transport(
        operation: ResidentGatewayOperation,
        operation_id: u64,
    ) -> BootResidentGatewayParts {
        BootResidentGatewayParts {
            owner: ResidentGatewayOwner::SoS,
            operation,
            status: ResidentGatewayStatus::Request,
            page_kind: ResidentGatewayPageKind::Transport,
            content_policy: ResidentGatewayContentPolicy::None,
            operation_id,
            target_operation: 0,
            correlation_digest: [0; 32],
            boot_generation: 7,
            source_lease_epoch: 9,
            workspace: 0,
            resident_slot: 0,
            resident_generation: 1,
            root_index: 0,
            mapping_index: 0,
            page_index: 0,
            address_space_slot: 3,
            address_space_generation: 4,
            source_bytes: 4096,
            object_slot: 0,
            object_generation: 0,
            object_page_index: 0,
            byte_offset: 0,
            page_count: 0,
            gpa: 0,
            seal_epoch: 0,
            failure_reason: 0,
            binding_digest: [0x42; 32],
            source_digest: [0; 32],
            transfer_digest: [0; 32],
            content_digest: [0; 32],
            receipt_digest: [0; 32],
            resource_workspace: 0,
        }
    }

    fn semantic(
        operation: ResidentGatewayOperation,
        operation_id: u64,
    ) -> BootResidentGatewayParts {
        let mut request = transport(operation, operation_id);
        request.page_kind = ResidentGatewayPageKind::Semantic;
        request.workspace = 11;
        request.address_space_slot = 0;
        request.address_space_generation = 0;
        request.source_bytes = 0;
        request.binding_digest = [0; 32];
        request
    }

    fn encoded_request(
        parts: BootResidentGatewayParts,
    ) -> ([u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], [u8; 32]) {
        let bytes = BootResidentGatewayPage::new(parts)
            .unwrap()
            .encode()
            .unwrap();
        let page = BootResidentGatewayPage::parse_digest_verified(&bytes)
            .unwrap()
            .page();
        (bytes, page.message_digest())
    }

    fn response_parts(bytes: &[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES]) -> BootResidentGatewayParts {
        BootResidentGatewayPage::parse_digest_verified(bytes)
            .unwrap()
            .page()
            .parts()
    }

    fn run<const SLOTS: usize>(
        ledger: &mut BootResidentOperationLedger<SLOTS>,
        data: &mut FixtureDataPlane<SLOTS>,
        request: BootResidentGatewayParts,
    ) -> [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES] {
        let (_, digest) = encoded_request(request);
        ledger
            .exchange(request, digest, binding(), Some(source()), data)
            .unwrap()
    }

    fn run_with<const SLOTS: usize>(
        ledger: &mut BootResidentOperationLedger<SLOTS>,
        data: &mut FixtureDataPlane<SLOTS>,
        request: BootResidentGatewayParts,
        binding: BootResidentGatewayBinding,
        source: BootResidentGatewaySource<'_>,
    ) -> [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES] {
        let (_, digest) = encoded_request(request);
        ledger
            .exchange(request, digest, binding, Some(source), data)
            .unwrap()
    }

    fn run_without_source<const SLOTS: usize>(
        ledger: &mut BootResidentOperationLedger<SLOTS>,
        data: &mut FixtureDataPlane<SLOTS>,
        request: BootResidentGatewayParts,
        binding: BootResidentGatewayBinding,
    ) -> Result<[u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], BootResidentGatewayFatal> {
        let (_, digest) = encoded_request(request);
        ledger.exchange(request, digest, binding, None, data)
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn align_up(value: usize, alignment: usize) -> usize {
        (value + alignment - 1) & !(alignment - 1)
    }

    fn semantic_bundle() -> (std::vec::Vec<u8>, [u8; 32]) {
        let mut plan = vec![0u8; ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES];
        plan[0..8].copy_from_slice(&ROOT_IMAGE_PLAN_MAGIC);
        put_u16(&mut plan, 8, ROOT_IMAGE_PLAN_VERSION);
        put_u16(&mut plan, 10, ROOT_IMAGE_PLAN_HEADER_BYTES as u16);
        put_u32(&mut plan, 12, ROOT_IMAGE_FLAG_WIRED_ONLY);
        put_u16(&mut plan, 16, ROOT_IMAGE_MAPPING_BYTES as u16);
        put_u16(&mut plan, 18, ExecutionClass::NativeRv64Integer as u16);
        put_u32(&mut plan, 20, 1);
        put_u16(&mut plan, 24, TrapAbiClass::ScriptOsNative as u16);
        put_u16(&mut plan, 26, ROOT_STARTUP_ABI_REVISION);
        put_u32(&mut plan, 28, ROOT_LOADER_POLICY_REVISION);
        put_u32(&mut plan, 32, 3);
        put_u32(&mut plan, 36, 3);
        put_u32(&mut plan, 40, 0);
        put_u32(&mut plan, 44, 2);
        put_u32(&mut plan, 48, u32::MAX);
        put_u32(&mut plan, 52, 3);
        put_u64(&mut plan, 56, 2);
        put_u64(&mut plan, 64, 0x3ff0);
        plan[80..112].fill(0xA5);
        put_u32(&mut plan, 112, 1);
        put_u32(&mut plan, 116, u32::MAX);
        put_u32(
            &mut plan,
            124,
            shared::startup_abi::STARTUP_DATA_HEADER_BYTES as u32,
        );

        let code = ROOT_IMAGE_PLAN_HEADER_BYTES;
        put_u16(&mut plan, code, RootImageMappingKind::SealedImage as u16);
        put_u16(&mut plan, code + 2, 1 | 4);
        put_u64(&mut plan, code + 16, 0x2000);
        put_u64(&mut plan, code + 24, ROOT_PAGE_BYTES);
        put_u64(&mut plan, code + 40, 0x2000);

        let startup = code + ROOT_IMAGE_MAPPING_BYTES;
        put_u16(&mut plan, startup, RootImageMappingKind::SealedImage as u16);
        put_u16(&mut plan, startup + 2, 1);
        put_u32(&mut plan, startup + 4, 1);
        put_u64(&mut plan, startup + 16, ROOT_PAGE_BYTES);
        put_u64(&mut plan, startup + 24, ROOT_PAGE_BYTES);
        put_u64(&mut plan, startup + 32, 2 * ROOT_PAGE_BYTES);
        put_u64(&mut plan, startup + 40, ROOT_PAGE_BYTES);

        let stack = startup + ROOT_IMAGE_MAPPING_BYTES;
        put_u16(&mut plan, stack, RootImageMappingKind::Stack as u16);
        put_u16(&mut plan, stack + 2, 1 | 2);
        put_u32(&mut plan, stack + 4, 2);
        put_u64(&mut plan, stack + 8, ROOT_PAGE_BYTES);
        put_u64(&mut plan, stack + 16, 0x4000);
        put_u64(&mut plan, stack + 24, ROOT_PAGE_BYTES);
        put_u64(&mut plan, stack + 48, ROOT_PAGE_BYTES);
        put_u64(&mut plan, stack + 56, ROOT_PAGE_BYTES);

        let mut image = vec![0u8; 3 * ROOT_PAGE_BYTES as usize];
        for (index, byte) in image.iter_mut().take(0x2000).enumerate() {
            *byte = (index as u8).wrapping_mul(17).wrapping_add(3);
        }
        let payloads: [&[u8]; 6] = [&plan, b"e", b"h", &image, b"k", b"i"];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset;
        let payload_offset = align_up(
            objects_offset + kinds.len() * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let mut bundle = vec![0u8; payload_offset];
        let mut object_offset = payload_offset;
        for (index, payload) in payloads.iter().enumerate() {
            object_offset = align_up(object_offset, BOOT_OBJECT_ALIGNMENT);
            bundle.resize(object_offset, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bundle, record, kinds[index].raw());
            put_u64(&mut bundle, record + 8, object_offset as u64);
            put_u64(&mut bundle, record + 16, payload.len() as u64);
            let digest = boot_object_digest(kinds[index], payload);
            bundle[record + 24..record + 56].copy_from_slice(&digest);
            bundle.extend_from_slice(payload);
            object_offset += payload.len();
        }
        bundle.resize(align_up(bundle.len(), BOOT_OBJECT_ALIGNMENT), 0);
        bundle[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bundle, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bundle, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bundle.len();
        put_u64(&mut bundle, 16, bundle_len as u64);
        put_u64(&mut bundle, 24, 1);
        put_u32(&mut bundle, 32, 1);
        put_u32(&mut bundle, 36, 0);
        put_u32(&mut bundle, 40, kinds.len() as u32);
        put_u64(&mut bundle, 48, roots_offset as u64);
        put_u64(&mut bundle, 56, dependencies_offset as u64);
        put_u64(&mut bundle, 64, objects_offset as u64);
        put_u64(&mut bundle, 72, payload_offset as u64);
        put_u64(&mut bundle, 80, (bundle_len - payload_offset) as u64);
        put_u64(&mut bundle, roots_offset, 1);
        put_u32(&mut bundle, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bundle, roots_offset + 12, 1);
        put_u32(&mut bundle, roots_offset + 16, 0);
        put_u32(&mut bundle, roots_offset + 20, 1);
        put_u32(&mut bundle, roots_offset + 24, 2);
        let image_digest = boot_object_digest(BootObjectKind::RootImageBytes, &image);
        (bundle, image_digest)
    }

    fn one_page_stream() -> (std::vec::Vec<u64>, [u8; 32]) {
        let word_count = expected_stream_words(1, 1, 1, 0).unwrap();
        let mut words = vec![0u64; word_count];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = u64::from(BOOT_MEMORY_IMPORT_STREAM_REVISION);
        words[2] = word_count as u64;
        words[3] = 1 | (1u64 << 32);
        words[4] = 1;
        words[5] = binding().boot_generation;
        words[6] = binding().source_lease_epoch;
        for index in 0..4 {
            words[7 + index] = u64::from_le_bytes(
                binding().bundle_digest[index * 8..index * 8 + 8]
                    .try_into()
                    .unwrap(),
            );
        }
        let digest = compute_transfer_digest(&words);
        for index in 0..4 {
            words[CONTENT_DIGEST_WORD_START + index] =
                u64::from_le_bytes(digest[index * 8..index * 8 + 8].try_into().unwrap());
        }
        (words, digest)
    }

    fn load_words(page: &mut [u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES], words: &[u64]) {
        page.fill(0);
        for (index, word) in words.iter().copied().enumerate() {
            page[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
    }

    #[test]
    fn transport_lifecycle_is_exact_idempotent_and_reuse_stales_old_operations() {
        let mut ledger = BootResidentOperationLedger::<2>::for_test();
        let mut data = FixtureDataPlane::<2>::new();

        let (words, transfer_digest) = one_page_stream();
        let mut acquire = transport(ResidentGatewayOperation::Acquire, 1);
        acquire.source_bytes = (words.len() * 8) as u32;
        let acquire_response = run(&mut ledger, &mut data, acquire);
        assert_eq!(
            response_parts(&acquire_response).status,
            ResidentGatewayStatus::Success
        );
        assert_eq!(
            response_parts(&acquire_response).gpa,
            BOOT_PRIVATE_RESIDENT_ARENA_BASE
        );
        assert_eq!(response_parts(&acquire_response).resource_workspace, 0);
        assert_eq!(run(&mut ledger, &mut data, acquire), acquire_response);

        let mut conflict = acquire;
        conflict.address_space_slot += 1;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, conflict)).status,
            ResidentGatewayStatus::Conflict
        );

        load_words(&mut data.scratch, &words);
        let mut initialize = transport(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.content_policy = ResidentGatewayContentPolicy::ImportBytes;
        initialize.source_bytes = (words.len() * 8) as u32;
        initialize.source_digest =
            boot_resident_gateway_scratch_digest(initialize.source_bytes, &data.scratch).unwrap();
        let initialize_response = run(&mut ledger, &mut data, initialize);
        let initialize_parts = response_parts(&initialize_response);
        assert_eq!(initialize_parts.status, ResidentGatewayStatus::Success);
        assert_eq!(initialize_parts.seal_epoch, 2);
        assert_ne!(initialize_parts.content_digest, [0; 32]);
        assert!(data.scratch.iter().all(|byte| *byte == 0));
        assert_eq!(data.scratch_scrubs, 1);
        assert_eq!(run(&mut ledger, &mut data, initialize), initialize_response);
        assert_eq!(data.scratch_scrubs, 1);

        let mut seal = transport(ResidentGatewayOperation::Seal, 3);
        seal.resident_slot = 0;
        seal.resident_generation = 0;
        seal.page_index = 0;
        seal.address_space_slot = 0;
        seal.address_space_generation = 0;
        seal.source_bytes = 0;
        seal.page_count = 1;
        seal.transfer_digest = transfer_digest;
        let seal_response = run(&mut ledger, &mut data, seal);
        let sealed = response_parts(&seal_response);
        assert_eq!(sealed.status, ResidentGatewayStatus::Success, "{sealed:?}");
        assert_eq!(sealed.seal_epoch, 3);
        assert_eq!(run(&mut ledger, &mut data, seal), seal_response);

        let mut scrub = transport(ResidentGatewayOperation::Scrub, 4);
        scrub.target_operation = 1;
        scrub.source_bytes = 0;
        let scrub_response = run(&mut ledger, &mut data, scrub);
        assert_eq!(
            response_parts(&scrub_response).status,
            ResidentGatewayStatus::Success
        );
        assert!(data.pages[0].iter().all(|byte| *byte == 0));
        assert_eq!(run(&mut ledger, &mut data, initialize), initialize_response);

        let mut next = semantic(ResidentGatewayOperation::Acquire, 5);
        next.resident_generation = 2;
        let next_response = response_parts(&run(&mut ledger, &mut data, next));
        assert_eq!(next_response.status, ResidentGatewayStatus::Success);
        assert_eq!(
            next_response.resource_workspace,
            binding().resource_workspace.packed()
        );
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, initialize)).status,
            ResidentGatewayStatus::Stale
        );
    }

    #[test]
    fn invalid_scratch_is_scrubbed_and_backing_survives_one_corrected_operation() {
        let mut ledger = BootResidentOperationLedger::<1>::for_test();
        let mut data = FixtureDataPlane::<1>::new();
        let mut acquire = transport(ResidentGatewayOperation::Acquire, 1);
        acquire.source_bytes = 3;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, acquire)).status,
            ResidentGatewayStatus::Success
        );

        let mut expected = [0u8; BOOT_RESIDENT_GATEWAY_PAGE_BYTES];
        expected[..3].copy_from_slice(b"abc");
        data.scratch[..3].copy_from_slice(b"abd");
        let mut initialize = transport(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.content_policy = ResidentGatewayContentPolicy::ImportBytes;
        initialize.source_bytes = 3;
        initialize.source_digest =
            boot_resident_gateway_scratch_digest(initialize.source_bytes, &expected).unwrap();
        let rejected = run(&mut ledger, &mut data, initialize);
        assert_eq!(
            response_parts(&rejected).status,
            ResidentGatewayStatus::InvalidRequest
        );
        assert!(data.scratch.iter().all(|byte| *byte == 0));
        assert_eq!(run(&mut ledger, &mut data, initialize), rejected);

        data.scratch = expected;
        let mut corrected = initialize;
        corrected.operation_id = 3;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, corrected)).status,
            ResidentGatewayStatus::Success
        );
        assert_eq!(data.pages[0][..3], *b"abc");
        assert!(data.pages[0][3..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn abort_acquire_scrubs_and_preserves_terminal_retry_until_next_generation() {
        let mut ledger = BootResidentOperationLedger::<1>::for_test();
        let mut data = FixtureDataPlane::<1>::new();
        let acquire = semantic(ResidentGatewayOperation::Acquire, 1);
        run(&mut ledger, &mut data, acquire);
        data.pages[0][0] = 0x55;
        let mut abort = semantic(ResidentGatewayOperation::AbortAcquire, 2);
        abort.target_operation = 1;
        let response = run(&mut ledger, &mut data, abort);
        assert_eq!(
            response_parts(&response).status,
            ResidentGatewayStatus::Success
        );
        assert!(data.pages[0].iter().all(|byte| *byte == 0));
        assert_eq!(run(&mut ledger, &mut data, abort), response);
    }

    #[test]
    fn frozen_cleanup_preserves_release_guards_and_rejects_materialization_replay() {
        let mut ledger = BootResidentOperationLedger::<2>::for_test();
        let mut data = FixtureDataPlane::<2>::new();
        let (words, transfer_digest) = one_page_stream();
        let mut acquire = transport(ResidentGatewayOperation::Acquire, 1);
        acquire.source_bytes = (words.len() * 8) as u32;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, acquire)).status,
            ResidentGatewayStatus::Success
        );
        load_words(&mut data.scratch, &words);
        let mut initialize = transport(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.content_policy = ResidentGatewayContentPolicy::ImportBytes;
        initialize.source_bytes = acquire.source_bytes;
        initialize.source_digest =
            boot_resident_gateway_scratch_digest(initialize.source_bytes, &data.scratch).unwrap();
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, initialize)).status,
            ResidentGatewayStatus::Success
        );
        let mut seal = transport(ResidentGatewayOperation::Seal, 3);
        seal.resident_generation = 0;
        seal.address_space_slot = 0;
        seal.address_space_generation = 0;
        seal.source_bytes = 0;
        seal.page_count = 1;
        seal.transfer_digest = transfer_digest;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, seal)).status,
            ResidentGatewayStatus::Success
        );
        let mut uninitialized = semantic(ResidentGatewayOperation::Acquire, 4);
        uninitialized.resident_slot = 1;
        assert_eq!(
            response_parts(&run(&mut ledger, &mut data, uninitialized)).status,
            ResidentGatewayStatus::Success
        );
        data.pages[1].fill(0x55);

        // No source is supplied from here onward, including for successful-operation retries.
        let pages_before = data.pages;
        let scratch_before = data.scratch;
        let zeroes_before = data.resident_zeroes;
        for mut request in [acquire, initialize, seal] {
            assert_eq!(
                run_without_source(&mut ledger, &mut data, request, binding()),
                Err(BootResidentGatewayFatal::LedgerInvariant)
            );
            request.operation_id += 10;
            assert_eq!(
                run_without_source(&mut ledger, &mut data, request, binding()),
                Err(BootResidentGatewayFatal::LedgerInvariant)
            );
        }
        assert_eq!(ledger.last_operation_id, 4);
        assert_eq!(data.pages, pages_before);
        assert_eq!(data.scratch, scratch_before);
        assert_eq!(data.resident_zeroes, zeroes_before);

        let mut scrub = transport(ResidentGatewayOperation::Scrub, 5);
        scrub.source_bytes = 0;
        scrub.target_operation = 1;
        let mut wrong_generation = scrub;
        wrong_generation.resident_generation = 2;
        assert_eq!(
            response_parts(
                &run_without_source(&mut ledger, &mut data, wrong_generation, binding()).unwrap()
            )
            .status,
            ResidentGatewayStatus::InvalidRequest
        );
        let mut abort = semantic(ResidentGatewayOperation::AbortAcquire, 6);
        abort.resident_slot = 1;
        abort.target_operation = 4;
        let mut wrong_target = abort;
        wrong_target.target_operation = 1;
        assert_eq!(
            response_parts(
                &run_without_source(&mut ledger, &mut data, wrong_target, binding()).unwrap()
            )
            .status,
            ResidentGatewayStatus::InvalidRequest
        );
        let mut wrong_binding = scrub;
        wrong_binding.operation_id = 7;
        wrong_binding.source_lease_epoch += 1;
        assert_eq!(
            response_parts(
                &run_without_source(&mut ledger, &mut data, wrong_binding, binding()).unwrap()
            )
            .status,
            ResidentGatewayStatus::InvalidRequest
        );
        assert_eq!(data.pages, pages_before);
        assert_eq!(data.resident_zeroes, zeroes_before);

        scrub.operation_id = 8;
        abort.operation_id = 9;
        for request in [scrub, abort] {
            let response = run_without_source(&mut ledger, &mut data, request, binding()).unwrap();
            assert_eq!(
                response_parts(&response).status,
                ResidentGatewayStatus::Success
            );
            let zeroes = data.resident_zeroes;
            assert_eq!(
                run_without_source(&mut ledger, &mut data, request, binding()).unwrap(),
                response
            );
            assert_eq!(data.resident_zeroes, zeroes);
        }
        assert!(data.pages.iter().flatten().all(|byte| *byte == 0));
        assert_eq!(data.resident_zeroes, zeroes_before.map(|count| count + 1));
    }

    #[test]
    fn semantic_copy_and_zero_are_derived_from_the_authenticated_bundle() {
        let (bundle, image_digest) = semantic_bundle();
        let bundle_digest = boot_bundle_digest(&bundle);
        let binding = BootResidentGatewayBinding::new(
            7,
            9,
            bundle_digest,
            WorkspaceResourceIdentity::new(3, 5).unwrap(),
        )
        .unwrap();
        let source = BootResidentGatewaySource::from_bound_lease(
            bundle_digest,
            bundle.len() as u64,
            &bundle,
        )
        .unwrap();
        let mut ledger = BootResidentOperationLedger::<2>::for_test();
        let mut data = FixtureDataPlane::<2>::new();

        let acquire = semantic(ResidentGatewayOperation::Acquire, 1);
        assert_eq!(
            response_parts(&run_with(&mut ledger, &mut data, acquire, binding, source)).status,
            ResidentGatewayStatus::Success
        );
        let mut initialize = semantic(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.content_policy = ResidentGatewayContentPolicy::CopySealed;
        initialize.source_bytes = ROOT_PAGE_BYTES as u32;
        initialize.object_slot = 5;
        initialize.object_generation = 1;
        initialize.source_digest = image_digest;
        let response = response_parts(&run_with(
            &mut ledger,
            &mut data,
            initialize,
            binding,
            source,
        ));
        assert_eq!(response.status, ResidentGatewayStatus::Success);
        assert_eq!(response.seal_epoch, 2);
        let image = BootBundleView::parse(&bundle)
            .unwrap()
            .object_bytes(3)
            .unwrap();
        assert_eq!(&data.pages[0], &image[..ROOT_PAGE_BYTES as usize]);

        let mut zero_acquire = semantic(ResidentGatewayOperation::Acquire, 3);
        zero_acquire.resident_slot = 1;
        zero_acquire.mapping_index = 2;
        assert_eq!(
            response_parts(&run_with(
                &mut ledger,
                &mut data,
                zero_acquire,
                binding,
                source
            ))
            .status,
            ResidentGatewayStatus::Success
        );
        data.pages[1].fill(0x55);
        let mut zero = semantic(ResidentGatewayOperation::Initialize, 4);
        zero.resident_slot = 1;
        zero.mapping_index = 2;
        zero.target_operation = 3;
        zero.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        zero.object_slot = 6;
        zero.object_generation = 1;
        let zero_response =
            response_parts(&run_with(&mut ledger, &mut data, zero, binding, source));
        assert_eq!(zero_response.status, ResidentGatewayStatus::Success);
        assert_eq!(zero_response.seal_epoch, 0);
        assert!(data.pages[1].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn unbound_source_digest_is_rejected_without_writing_resident_content() {
        let (bundle, image_digest) = semantic_bundle();
        let bundle_digest = boot_bundle_digest(&bundle);
        let binding = BootResidentGatewayBinding::new(
            7,
            9,
            bundle_digest,
            WorkspaceResourceIdentity::new(3, 5).unwrap(),
        )
        .unwrap();
        let mut unbound_digest = bundle_digest;
        unbound_digest[0] ^= 0x01;
        let bound = BootResidentGatewaySource::new(bundle_digest, &bundle).unwrap();
        let unbound = BootResidentGatewaySource::new(unbound_digest, &bundle).unwrap();
        let mut ledger = BootResidentOperationLedger::<1>::for_test();
        let mut data = FixtureDataPlane::<1>::new();

        let acquire = semantic(ResidentGatewayOperation::Acquire, 1);
        assert_eq!(
            response_parts(&run_with(&mut ledger, &mut data, acquire, binding, bound)).status,
            ResidentGatewayStatus::Success
        );
        data.pages[0].fill(0x77);
        let mut initialize = semantic(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.content_policy = ResidentGatewayContentPolicy::CopySealed;
        initialize.source_bytes = ROOT_PAGE_BYTES as u32;
        initialize.object_generation = 1;
        initialize.source_digest = image_digest;
        let response = response_parts(&run_with(
            &mut ledger,
            &mut data,
            initialize,
            binding,
            unbound,
        ));
        assert_eq!(response.status, ResidentGatewayStatus::InvalidRequest);
        assert_eq!(response.failure_reason, FAILURE_WRONG_BINDING);
        assert!(data.pages[0].iter().all(|byte| *byte == 0x77));

        // The same request from the bound source still materializes, so the rejection came
        // from binding authority rather than from the requested page content.
        initialize.operation_id = 3;
        let response = response_parts(&run_with(
            &mut ledger,
            &mut data,
            initialize,
            binding,
            bound,
        ));
        assert_eq!(response.status, ResidentGatewayStatus::Success);
        let image = BootBundleView::parse(&bundle).unwrap();
        assert_eq!(
            &data.pages[0],
            &image.object_bytes(3).unwrap()[..ROOT_PAGE_BYTES as usize]
        );
    }

    #[test]
    fn bound_lease_source_rejects_a_length_that_disagrees_with_the_aperture() {
        let (bundle, _) = semantic_bundle();
        let bundle_digest = boot_bundle_digest(&bundle);
        let leased_bytes = bundle.len() as u64;
        assert!(
            BootResidentGatewaySource::from_bound_lease(bundle_digest, leased_bytes, &bundle)
                .is_some()
        );
        // A truncated aperture under the live lease digest is not the leased bundle.
        assert!(BootResidentGatewaySource::from_bound_lease(
            bundle_digest,
            leased_bytes,
            &bundle[..bundle.len() - 1],
        )
        .is_none());
        // The declared lease length is bound exactly, in both directions.
        for declared in [leased_bytes - 1, leased_bytes + 1] {
            assert!(
                BootResidentGatewaySource::from_bound_lease(bundle_digest, declared, &bundle)
                    .is_none()
            );
        }
        // An empty aperture or a zero digest never becomes a source authority.
        assert!(BootResidentGatewaySource::from_bound_lease(bundle_digest, 0, &[]).is_none());
        assert!(
            BootResidentGatewaySource::from_bound_lease([0; 32], leased_bytes, &bundle).is_none()
        );
    }

    #[test]
    fn semantic_initialize_rejects_object_digest_mismatch_inside_the_authenticated_bundle() {
        // The bundle digest stays authentic, so only the per-object recomputation over the
        // RootImagePlan/RootImageBytes bytes can reject these declarations.
        for object_index in [0usize, 3] {
            let (mut bundle, _) = semantic_bundle();
            let objects_offset = u64::from_le_bytes(bundle[64..72].try_into().unwrap()) as usize;
            bundle[objects_offset + object_index * BOOT_OBJECT_RECORD_BYTES + 24] ^= 0x01;
            let bundle_digest = boot_bundle_digest(&bundle);
            let binding = BootResidentGatewayBinding::new(
                7,
                9,
                bundle_digest,
                WorkspaceResourceIdentity::new(3, 5).unwrap(),
            )
            .unwrap();
            let source = BootResidentGatewaySource::new(bundle_digest, &bundle).unwrap();
            // The request carries the bundle's own RootImageBytes declaration, so the object
            // bytes remain the only disagreement the ledger can observe.
            let image_digest = BootBundleView::parse(&bundle)
                .unwrap()
                .object(3)
                .unwrap()
                .digest;
            let mut ledger = BootResidentOperationLedger::<1>::for_test();
            let mut data = FixtureDataPlane::<1>::new();

            let acquire = semantic(ResidentGatewayOperation::Acquire, 1);
            assert_eq!(
                response_parts(&run_with(&mut ledger, &mut data, acquire, binding, source)).status,
                ResidentGatewayStatus::Success
            );
            data.pages[0].fill(0x77);
            let mut initialize = semantic(ResidentGatewayOperation::Initialize, 2);
            initialize.target_operation = 1;
            initialize.content_policy = ResidentGatewayContentPolicy::CopySealed;
            initialize.source_bytes = ROOT_PAGE_BYTES as u32;
            initialize.object_generation = 1;
            initialize.source_digest = image_digest;
            let response = response_parts(&run_with(
                &mut ledger,
                &mut data,
                initialize,
                binding,
                source,
            ));
            assert_eq!(response.status, ResidentGatewayStatus::InvalidRequest);
            assert_eq!(response.failure_reason, FAILURE_SOURCE_INVALID);
            assert!(data.pages[0].iter().all(|byte| *byte == 0x77));
        }
    }

    #[test]
    fn dma_pin_binds_exact_live_backing_and_blocks_scrub_until_unpin() {
        let (bundle, _) = semantic_bundle();
        let bundle_digest = boot_bundle_digest(&bundle);
        let resource_workspace = WorkspaceResourceIdentity::new(3, 5).unwrap();
        let binding =
            BootResidentGatewayBinding::new(7, 9, bundle_digest, resource_workspace).unwrap();
        let source = BootResidentGatewaySource::new(bundle_digest, &bundle).unwrap();
        let mut ledger = BootResidentOperationLedger::<1>::for_test();
        let mut data = FixtureDataPlane::<1>::new();

        let mut acquire = semantic(ResidentGatewayOperation::Acquire, 1);
        acquire.mapping_index = 2;
        assert_eq!(
            response_parts(&run_with(&mut ledger, &mut data, acquire, binding, source)).status,
            ResidentGatewayStatus::Success
        );
        let mut initialize = semantic(ResidentGatewayOperation::Initialize, 2);
        initialize.target_operation = 1;
        initialize.mapping_index = 2;
        initialize.content_policy = ResidentGatewayContentPolicy::ZeroPrivate;
        initialize.object_slot = 6;
        initialize.object_generation = 1;
        assert_eq!(
            response_parts(&run_with(
                &mut ledger,
                &mut data,
                initialize,
                binding,
                source,
            ))
            .status,
            ResidentGatewayStatus::Success
        );

        let pin = DmaBackingPinId::new(0, 1).unwrap();
        let page = DmaBackingPage::new(BOOT_PRIVATE_RESIDENT_ARENA_BASE, 1).unwrap();
        assert_eq!(
            ledger.prepare_pin(
                pin,
                resource_workspace,
                &[DmaBackingPage::new(BOOT_PRIVATE_RESIDENT_ARENA_BASE, 99).unwrap()],
            ),
            Err(DeviceAuthorityError::InvalidSpec)
        );
        ledger
            .prepare_pin(pin, resource_workspace, &[page])
            .unwrap();
        ledger.commit_pin(pin);

        let mut scrub = semantic(ResidentGatewayOperation::Scrub, 3);
        scrub.target_operation = 1;
        scrub.mapping_index = 2;
        assert_eq!(
            response_parts(&run_without_source(&mut ledger, &mut data, scrub, binding).unwrap())
                .status,
            ResidentGatewayStatus::WrongState
        );
        ledger.preflight_unpin(pin).unwrap();
        ledger.commit_unpin(pin);

        scrub.operation_id = 4;
        assert_eq!(
            response_parts(&run_without_source(&mut ledger, &mut data, scrub, binding).unwrap())
                .status,
            ResidentGatewayStatus::Success
        );
        assert!(data.pages[0].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn workspace_memory_boot_projection_uses_protected_plans_and_actual_resident_facts() {
        use crate::workspace_memory::*;
        use shared::boot_policy::*;
        use shared::resource_policy::MemoryPageLimits;
        let (mut bytes, _) = semantic_bundle();
        let old = BootBundleView::parse(&bytes).unwrap();
        let header = old.header();
        let plan_digest = old.object(0).unwrap().digest;
        let objects = bytes[header.object_table_offset as usize
            ..header.object_table_offset as usize
                + header.object_count as usize * BOOT_OBJECT_RECORD_BYTES]
            .to_vec();
        let first = bytes
            [BOOT_BUNDLE_HEADER_BYTES..BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES]
            .to_vec();
        let object_offset = BOOT_BUNDLE_HEADER_BYTES + 2 * BOOT_ROOT_RECORD_BYTES;
        bytes[BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES..object_offset]
            .copy_from_slice(&first);
        put_u64(&mut bytes, BOOT_BUNDLE_HEADER_BYTES, 1);
        put_u64(
            &mut bytes,
            BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES,
            2,
        );
        put_u32(
            &mut bytes,
            BOOT_BUNDLE_HEADER_BYTES + BOOT_ROOT_RECORD_BYTES + 8,
            0,
        );
        bytes[object_offset..object_offset + objects.len()].copy_from_slice(&objects);
        put_u32(&mut bytes, 32, 2);
        put_u64(&mut bytes, 56, object_offset as u64);
        put_u64(&mut bytes, 64, object_offset as u64);
        BootBundleView::parse(&bytes).unwrap();
        let root = |id| MachineBootRootProfile {
            root_role_id: id,
            direct_dependency_mask: 0,
            pm_genesis: id == 1,
            memory_handoff_recipient: id == 2,
            root_image_plan_digest: plan_digest,
            execution_context_digest: [1; 32],
            initial_handle_plan_digest: [2; 32],
            root_image_bytes_digest: [3; 32],
            package_revision_digest: [4; 32],
            ready_contract_digest: [5; 32],
            entry_contract: shared::startup_abi::EntryContractId::new([1; 16]).unwrap(),
            execution_class: ExecutionClass::NativeRv64Integer,
            kernel_abi_revision: 1,
            trap_abi_class: TrapAbiClass::ScriptOsNative,
            startup_abi_revision: 1,
            loader_policy_revision: 1,
            system_workspace_id: 7,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
            grant_policy_revision: 1,
            initial_handle_count: 0,
            launch_timeout_ticks: 1,
            layout_window_start: 0x4000_0000,
            layout_window_end: 0x8000_0000,
            max_stack_random_padding: 0x100,
            initial_handles: &[],
            driver_dma_windows: &[],
            bulk_buffer_windows: &[],
        };
        let roots = [root(1), root(2)];
        let limits = MemoryPageLimits {
            virtual_pages: 18,
            preserve_pages: 8,
            resident_pages: 14,
        };
        let children = [
            MachineBootRootMemoryPolicy {
                root_role_id: 1,
                limits,
            },
            MachineBootRootMemoryPolicy {
                root_role_id: 2,
                limits,
            },
        ];
        let memory = BootServiceSetMemoryPolicyProfile {
            workspace: limits,
            reserves: MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 2,
                pager_pages: 3,
                reclaim_pages: 4,
            },
            roots: &children,
        };
        let profile =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &memory).unwrap();
        let physical = WorkspaceResourceIdentity::new(0, 1).unwrap();
        let (binding, usage) = boot_memory_admission(11, profile, &bytes, physical)
            .unwrap()
            .unwrap();
        assert_eq!(
            usage,
            WorkspaceMemoryUsage {
                virtual_pages: 18,
                preserve_pages: 8,
                resident_pages: 14
            }
        );
        assert_eq!(binding.logical_workspace_id, 7);
        assert_eq!(binding.physical_workspace, physical);
        assert_eq!(binding.boot_generation, 0); // InventoryBound must supply this, never the source caller.
        assert_eq!(
            binding.boot_service_set_policy_digest,
            profile.policy_digest()
        );
        assert_eq!(binding.reserves, memory.reserves);
        assert_eq!(
            boot_memory_admission(
                11,
                BootServiceSetPolicyProfile::new(&roots).unwrap(),
                b"unused C3 input",
                physical
            ),
            Ok(None)
        );
        let mut narrow_children = children;
        narrow_children[0].limits.preserve_pages = 3;
        let narrow = BootServiceSetMemoryPolicyProfile {
            roots: &narrow_children,
            ..memory
        };
        let narrow_profile =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&roots, &narrow).unwrap();
        assert_eq!(
            boot_memory_admission(11, narrow_profile, &bytes, physical),
            Err(WorkspaceMemoryError::InvalidBinding)
        );
        let mut wrong_roots = roots;
        wrong_roots[0].root_image_plan_digest = [9; 32];
        let wrong =
            BootServiceSetPolicyProfile::new_with_runtime_memory(&wrong_roots, &memory).unwrap();
        assert_eq!(
            boot_memory_admission(11, wrong, &bytes, physical),
            Err(WorkspaceMemoryError::InvalidBinding)
        );
        let mut ledger = BootResidentOperationLedger::<16>::for_test();
        assert!(ledger.validate_memory_admission(binding, usage).is_err());
        for (i, slot) in ledger.slots.iter_mut().take(14).enumerate() {
            slot.state = ResidentSlotState::ContentLive;
            slot.identity = ResidentSlotIdentity::Semantic {
                workspace: 7,
                root_index: (i / 7) as u32,
                mapping_index: 0,
                page_index: (i % 7) as u32,
            };
            slot.acquire.resource_workspace = physical.packed();
        }
        assert_eq!(
            ledger.validate_memory_admission(binding, usage).unwrap(),
            usage
        );
        ledger.slots[14].identity = ResidentSlotIdentity::Transport {
            address_space_slot: 1,
            address_space_generation: 1,
            page_index: 0,
            source_bytes: 8,
            byte_offset: 0,
            binding_digest: [8; 32],
        };
        ledger.slots[14].state = ResidentSlotState::ContentLive;
        assert!(ledger.validate_memory_admission(binding, usage).is_err());
        let roomy = WorkspaceMemoryBinding {
            limits: MemoryPageLimits {
                virtual_pages: 19,
                resident_pages: 15,
                ..binding.limits
            },
            ..binding
        };
        let adjusted = ledger.validate_memory_admission(roomy, usage).unwrap();
        assert_eq!(
            adjusted,
            WorkspaceMemoryUsage {
                virtual_pages: 19,
                resident_pages: 15,
                ..usage
            }
        );
        let mut storage =
            MaybeUninit::<crate::workspace_memory::WorkspaceMemoryJournal<2, 1>>::uninit();
        let memory = crate::workspace_memory::WorkspaceMemoryJournal::init_in_place(&mut storage);
        let mut physical_ledger = crate::frame_ledger::FrameLedger::build(
            &[crate::frame_ledger::Interval::from_start_bytes(
                0x8000_0000,
                8 * crate::frame_ledger::FRAME_BYTES,
            )
            .unwrap()],
            &[],
        )
        .unwrap();
        let free = physical_ledger.stats().free;
        assert_eq!(
            ledger.bind_workspace_memory(
                &mut physical_ledger,
                memory,
                WorkspaceMemoryBinding {
                    boot_generation: 13,
                    ..binding
                },
                usage,
            ),
            Err(BootResidentGatewayFatal::LedgerInvariant)
        );
        assert_eq!(memory.usage(), WorkspaceMemoryUsage::default());
        assert_eq!(physical_ledger.stats().free, free);
        ledger
            .bind_workspace_memory(
                &mut physical_ledger,
                memory,
                WorkspaceMemoryBinding {
                    boot_generation: 13,
                    ..roomy
                },
                usage,
            )
            .unwrap();
        assert_eq!(memory.usage(), adjusted);
        let before = ledger.live_transport_pages();
        ledger.slots[14].state = ResidentSlotState::Scrubbed;
        let after = ledger.live_transport_pages();
        memory.release_boot_transport_pages(before - after);
        assert_eq!(memory.usage(), usage);
        let replay_before = ledger.live_transport_pages();
        memory.release_boot_transport_pages(replay_before - ledger.live_transport_pages());
        assert_eq!(memory.usage(), usage);
        assert_eq!(physical_ledger.stats().live_workspace_frames, 4); // Recovery leases retained.
        ledger.slots[14].state = ResidentSlotState::BackingLive;
        assert!(ledger.validate_memory_admission(roomy, usage).is_err());
        ledger.slots[14].state = ResidentSlotState::Scrubbed;
        ledger.slots[0].state = ResidentSlotState::BackingLive;
        assert!(ledger.validate_memory_admission(binding, usage).is_err());
        ledger.slots[0].state = ResidentSlotState::ContentLive;
        ledger.slots[0].acquire.resource_workspace =
            WorkspaceResourceIdentity::new(1, 1).unwrap().packed();
        assert!(ledger.validate_memory_admission(binding, usage).is_err());
    }
}
