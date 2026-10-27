//! Persistent raw-store root for the selected compiled boot contract.
//!
//! This target artifact proves the exact Native entry contract, acquires the two owner-local block
//! buffers from SYSTEM MM, then drives anchor, reserved-prefix, allocation, transaction,
//! current/base object, Ref and Receipt admission through the authorized block Endpoint and the
//! shared physical ledger through canonical write-set replay, final physical closure and the
//! two-Flush BootSession commit and linear in-memory promotion to the exact durable generation. It
//! deliberately publishes a typed boot failure until that owner is installed in the long-lived
//! service runtime; neither a durable anchor nor the authority-free promoted owner alone is mount
//! readiness.

#![cfg_attr(target_os = "scriptos", no_std)]
#![cfg_attr(target_os = "scriptos", no_main)]

#[cfg(all(target_os = "scriptos", not(target_endian = "little")))]
compile_error!("the ScriptOS raw-store root requires a little-endian target");
#[cfg(all(target_os = "scriptos", not(target_pointer_width = "64")))]
compile_error!("the ScriptOS raw-store root requires a 64-bit target");
#[cfg(all(
    target_os = "scriptos",
    feature = "m1-boot",
    not(feature = "c4-memory-import")
))]
compile_error!("the M1 raw-store root requires the current SYSTEM MM contract");

#[cfg(target_os = "scriptos")]
use core::hint::spin_loop;
#[cfg(target_os = "scriptos")]
use core::{cell::UnsafeCell, mem::MaybeUninit};
#[cfg(target_os = "scriptos")]
use runtime_native::{
    trap::{
        invoke, process_boot_context_from_call_success, BootMonotonicInstant,
        BufferLocalWindowObservation as RuntimeBufferObservation, ControlBufferSnapshot,
        EndpointReceiveDelivery, InvocationStartResult, InvocationTakeResultDelivery,
        IpcWaitResult, KernelCallError, KernelCallSuccess, TrapCall,
    },
    StartupContext, SyncCell,
};
#[cfg(target_os = "scriptos")]
use scriptos_system_services::{
    kernel_call_failure_status, retry_raw_store_block, retry_root_request, RawStoreBlockCallError,
    RawStoreBootstrapFailureStage, RawStoreRuntimeError,
};
#[cfg(any(target_os = "scriptos", test))]
use shared::raw_store_service::{
    allocation_tree_pages_for_capacity, audit_batch_physical_floor, audit_head_cas_physical_floor,
};
#[cfg(target_os = "scriptos")]
use shared::{
    block_service::{
        BlockEndpointRequest, BlockNamespaceReply, BlockServiceProtocolError,
        BlockServiceProviderStatus, BlockServiceReply, BLOCK_BUFFER_DESCRIPTOR_BYTES,
    },
    kernel_abi::{
        AbsoluteDeadline, BufferLocalWindowObservation, HandleType, InvocationResultEnvelope,
        KernelStatus, ProcessBootContextObservation, RawHandle, ReceivedInvocationEnvelope,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
    memory_service::{
        MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
        MmSystemMemoryRequest, MmSystemMemoryRequestId,
    },
    raw_store::{
        bind_selected_raw_store_transaction, select_newest_anchor, RawStoreAdmittedGeneration,
        RawStoreAllocationAuthoringPage, RawStoreAllocationClosureVerifier,
        RawStoreAuthorizedObjectPutClaimInsert, RawStoreAuthorizedObjectPutDeduplicated,
        RawStoreAuthorizedObjectPutNew, RawStoreDomainChargeClosure, RawStoreDomainChargeVerifier,
        RawStoreDomainId, RawStoreDurableGenerationPlan, RawStoreFormatError, RawStoreGeometry,
        RawStoreMergedObjectEntry, RawStoreMutationAdmission, RawStoreMutationIntent,
        RawStoreMutationTerminal, RawStoreObjectAuthoringPage, RawStoreObjectClosure,
        RawStoreObjectHeaderView, RawStoreObjectLookupVerifier, RawStoreObjectMergeVerifier,
        RawStoreObjectPutBeginAdmission, RawStoreObjectPutClaimMatch, RawStoreObjectPutIntent,
        RawStoreObjectPutNewRefCowLayout, RawStoreObjectPutObjectMatch,
        RawStoreObjectRangeVerifier, RawStoreObjectRecordVerifier, RawStoreObjectReferenceClosure,
        RawStoreObjectReferenceVerifier, RawStoreObjectReleaseClaimMatch,
        RawStoreObjectReleaseIntent, RawStorePhysicalPageLedger, RawStorePhysicalWriteSetVerifier,
        RawStoreReceiptAuthoringPage, RawStoreReceiptCowLayout, RawStoreReceiptCowPath,
        RawStoreRefAuthoringPage, RawStoreRefCasIntent, RawStoreRefCasMatch, RawStoreRefCowShape,
        RawStoreRefLeftBoundaryFact, RawStoreRefLookupVerifier, RawStoreReservedPrefixVerifier,
        RawStoreRootPair, RawStoreSegmentPageLedger, RawStoreSelectedTransaction,
        RawStoreTransactionOperation, RawStoreTreeClosure, RawStoreTreeClosureVerifier,
        RawStoreTreeKind, RawStoreWalkedObjectEntry, RawStoreWalkedReceiptEntry,
        RawStoreWalkedRefEntry, RAW_STORE_ANCHOR_A_OFFSET, RAW_STORE_ANCHOR_B_OFFSET,
        RAW_STORE_ARENA_OFFSET, RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES, RAW_STORE_PAGE_BYTES,
        RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES, RAW_STORE_REF_COW_MAX_AUTHORED_PAGES,
        RAW_STORE_RESERVED_PREFIX_OFFSET, RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES, RAW_STORE_TREE_PATH_MAX_PAGES,
    },
    raw_store_service::{
        RawStoreBoundBufferWindow, RawStoreCommitDisposition, RawStoreEndpointRequest,
        RawStoreObjectPutAbortResult, RawStoreObjectPutCommitAdmission,
        RawStoreObjectPutCommitTicket, RawStoreObjectPutStagingArena, RawStoreObjectPutStreamError,
        RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamTable, RawStoreProviderStatus,
        RawStoreRefObservation, RawStoreServiceReply, RawStoreSessionObservation,
        RAW_STORE_SERVICE_MAX_CHUNK_BYTES, RAW_STORE_SERVICE_OPERATIONS,
    },
    startup_abi::StartupEnvironment,
    system_boot::{
        raw_store_block_endpoint_handle, raw_store_boot_clock_handle, raw_store_failure_digest,
        raw_store_memory_endpoint_handle, raw_store_process_self_handle,
        raw_store_service_endpoint_handle, RAW_STORE_BLOCK_BUFFER_PAGE_COUNT,
        RAW_STORE_BLOCK_READ_PROFILE_KEY, RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
        RAW_STORE_ENTRY_CONTRACT_ID, RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES,
        RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES, RAW_STORE_MOUNT_MAX_SEGMENT_COUNT,
        RAW_STORE_RECEIVE_WINDOW_TICKS, RAW_STORE_REQUEST_WINDOW_TICKS,
    },
};

#[cfg(all(
    target_os = "scriptos",
    feature = "c4-memory-import",
    not(feature = "m1-boot")
))]
use shared::system_boot::{
    c4_raw_store_ready_contract_digest as runtime_ready_contract_digest,
    C4_RAW_STORE_BOOT_DOMAIN_BINDINGS as RUNTIME_DOMAIN_BINDINGS,
    C4_RAW_STORE_OBJECT_PUT_STAGING_PAGE_COUNT as RUNTIME_STAGING_PAGE_COUNT,
    C4_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT as RUNTIME_STAGING_SLOTS,
    C4_RAW_STORE_PROVIDER_DOMAINS as RUNTIME_PROVIDER_DOMAINS,
};
#[cfg(all(
    target_os = "scriptos",
    not(feature = "c4-memory-import"),
    not(feature = "m1-boot")
))]
use shared::system_boot::{
    raw_store_ready_contract_digest as runtime_ready_contract_digest,
    C3_RAW_STORE_BOOT_DOMAIN_BINDINGS as RUNTIME_DOMAIN_BINDINGS,
    C3_RAW_STORE_OBJECT_PUT_STAGING_SLOT_COUNT as RUNTIME_STAGING_SLOTS,
    C3_RAW_STORE_PROVIDER_DOMAINS as RUNTIME_PROVIDER_DOMAINS,
};

#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
mod machine_raw_store {
    include!(env!("SCRIPTOS_M1_RAW_STORE_PROFILE_RS"));
}

#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
const RUNTIME_STAGING_SLOTS: usize =
    shared::boot_policy::M1RawStoreRootBuildProfile::STAGING_SLOT_COUNT;
#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
const RUNTIME_STAGING_PAGE_COUNT: u32 =
    shared::boot_policy::M1RawStoreRootBuildProfile::STAGING_PAGE_COUNT;
#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
const RUNTIME_PROVIDER_DOMAINS: [RawStoreDomainId; RUNTIME_STAGING_SLOTS] =
    machine_raw_store::PROFILE.domains();
#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
const RUNTIME_ROOT_ROLE: u64 = machine_raw_store::PROFILE.root_role_id();
#[cfg(all(target_os = "scriptos", not(feature = "m1-boot")))]
const RUNTIME_ROOT_ROLE: u64 =
    shared::system_boot::C3_ROOT_ROLE_IDS[shared::system_boot::C3_RAW_STORE_ROOT_INDEX as usize];

#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
fn runtime_ready_contract_digest() -> [u8; 32] {
    shared::system_boot::m1_raw_store_ready_contract_digest(machine_raw_store::PROFILE)
}

// The same checked compile input remains inspectable in the original read-only ELF load.
#[cfg(all(target_os = "scriptos", feature = "m1-boot"))]
#[no_mangle]
#[link_section = ".scriptos.raw_store.profile"]
pub static __scriptos_m1_raw_store_build_profile: [u8;
    shared::boot_policy::M1RawStoreRootBuildProfile::ELF_METADATA_BYTES] =
    machine_raw_store::PROFILE.elf_metadata();

#[cfg(target_os = "scriptos")]
const PAGE_BYTES: usize = 4096;
#[cfg(target_os = "scriptos")]
const BLOCK_BUFFER_BYTES: usize = RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize * PAGE_BYTES;
#[cfg(target_os = "scriptos")]
const TRANSFER_SCRATCH_BYTES: usize = RAW_STORE_SERVICE_MAX_CHUNK_BYTES as usize;

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct RawStoreBlockBuffer(
    UnsafeCell<[[u8; PAGE_BYTES]; RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize]>,
);

#[cfg(target_os = "scriptos")]
// SAFETY: the root has one thread and does not expose either buffer before SYSTEM MM seals its
// exact provider projection.
unsafe impl Sync for RawStoreBlockBuffer {}

#[cfg(target_os = "scriptos")]
struct SingleThreadState<T>(UnsafeCell<T>);

#[cfg(target_os = "scriptos")]
#[repr(C, align(4096))]
struct PeerTransferWindow(UnsafeCell<[u8; TRANSFER_SCRATCH_BYTES]>);

#[cfg(target_os = "scriptos")]
unsafe impl Sync for PeerTransferWindow {}

#[cfg(target_os = "scriptos")]
// SAFETY: raw-store-v1.1 has one thread and never publishes references to mount-verifier state.
unsafe impl<T> Sync for SingleThreadState<T> {}

/// Owner-private metadata and path scratch reserved for the durable ObjectPut commit.
///
/// This is zero-file-byte Secret scratch, not a client Buffer or a disk structure. The paths must be
/// simultaneously live while a commit prepares Receipt, Object and claim trees. Between mutations,
/// the first two paths also provide private range-verification output, separate from the published
/// peer transfer window. Allocation authoring remains in the existing mount scratch.
#[cfg(target_os = "scriptos")]
struct RawStoreMutationScratch {
    receipt_object_paths: [[[u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES]; 2],
    claim_path: [[u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES],
    receipt_pages: [RawStoreReceiptAuthoringPage; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES],
    object_pages: [RawStoreObjectAuthoringPage; RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES],
    ref_pages: [RawStoreRefAuthoringPage; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES],
}

#[cfg(target_os = "scriptos")]
impl RawStoreMutationScratch {
    const fn new() -> Self {
        Self {
            receipt_object_paths: [[[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES]; 2],
            claim_path: [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES],
            receipt_pages: [RawStoreReceiptAuthoringPage::EMPTY;
                RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES],
            object_pages: [RawStoreObjectAuthoringPage::EMPTY;
                RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES],
            ref_pages: [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES],
        }
    }

    fn scrub(&mut self) {
        self.receipt_object_paths
            .fill([[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES]);
        self.claim_path.fill([0; RAW_STORE_PAGE_BYTES]);
        self.receipt_pages.fill(RawStoreReceiptAuthoringPage::EMPTY);
        self.object_pages.fill(RawStoreObjectAuthoringPage::EMPTY);
        self.ref_pages.fill(RawStoreRefAuthoringPage::EMPTY);
    }
}

/// The sole post-mount raw-store service state.
///
/// Construction consumes the promoted generation owner and binds it to the kernel-sealed boot
/// context, both block data-plane buffers and the exact staging/table pair. There is no state in
/// which Receive can observe only a subset of these facts. Dropping this value scrubs the segment
/// ledger, stream metadata, transfer scratch, mutation scratch and staging bytes through their
/// existing owners. Fatal ProcessExit does not unwind Rust: its frozen Secret mappings remain
/// subject to the kernel's original D90/D130 detach, scrub and reclaim ordering.
#[cfg(target_os = "scriptos")]
struct RawStoreServiceOwner<'ledger, 'staging, 'transfer, 'mutation> {
    boot_context: ProcessBootContextObservation,
    #[cfg(feature = "m1-boot")]
    ordinary_callers: Option<shared::raw_store_caller_bindings::CallerBindings<'static>>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    write_buffer: RawHandle,
    mounted: Option<RawStoreAdmittedGeneration<'ledger>>,
    staging: RawStoreObjectPutStagingArena<'staging, RUNTIME_STAGING_SLOTS>,
    streams: &'mutation mut RawStoreObjectPutStreamTable<RUNTIME_STAGING_SLOTS>,
    transfer_scratch: &'transfer mut [u8; TRANSFER_SCRATCH_BYTES],
    mutation_scratch: &'mutation mut RawStoreMutationScratch,
    verified_receipts: VerifiedObjectReceiptRing,
}

#[cfg(target_os = "scriptos")]
struct RuntimeStorageBudget {
    remaining: u32,
    own_guard: RawHandle,
    audit_floor: Option<u64>,
}

#[cfg(any(target_os = "scriptos", test))]
fn mutation_storage_start_budget(
    capacity: u64,
    read_pages: usize,
    cow_pages: usize,
) -> Option<u32> {
    let write_pages = cow_pages.checked_add(allocation_tree_pages_for_capacity(capacity)?)?;
    let segment_data_pages = shared::raw_store::RAW_STORE_SEGMENT_BYTES as usize
        / shared::raw_store::RAW_STORE_PAGE_BYTES
        - 1;
    let segment_headers = 1 + (write_pages + 1).div_ceil(segment_data_pages);
    read_pages
        .checked_add(write_pages)?
        .checked_add(segment_headers)?
        .checked_add(4)?
        .checked_mul(shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS as usize)
        .and_then(|starts| u32::try_from(starts).ok())
}

/// Render one contiguous transfer into the existing owner buffer. A discontinuous lookahead
/// remains private and is rendered again as the next transfer's first page.
#[cfg(any(target_os = "scriptos", test))]
fn render_contiguous_pages<E>(
    first: usize,
    total: usize,
    output: &mut [[u8; shared::raw_store::RAW_STORE_PAGE_BYTES]],
    mut render: impl FnMut(usize, &mut [u8; shared::raw_store::RAW_STORE_PAGE_BYTES]) -> Result<u64, E>,
) -> Result<(u64, usize), E> {
    let start = render(first, &mut output[0])?;
    let mut count = 1;
    while count < output.len() && first + count < total {
        let offset = render(first + count, &mut output[count])?;
        if offset != start + count as u64 * shared::raw_store::RAW_STORE_PAGE_BYTES as u64 {
            break;
        }
        count += 1;
    }
    Ok((start, count))
}

/// Session-local verified-object receipt: the full-object authentication
/// (two tree paths, header, every payload page) already completed in this
/// session for an immutable, content-addressed object. Objects never rewrite
/// pages after publication, so a later range read of the same object publishes
/// bytes already covered by that authentication.
#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VerifiedObjectReceipt {
    object_id: [u8; 32],
    header_offset: u64,
    payload_first_page: u64,
    payload_page_count: u32,
    total_object_bytes: u64,
}

/// Receipts retained per mounted session. One boot pass (package contents, then
/// assembler inputs) re-reads a working set far smaller than this ring.
#[cfg(any(target_os = "scriptos", test))]
const RUNTIME_VERIFIED_RECEIPTS: usize = 64;

/// Fixed-capacity ring of session-local receipts. A full ring overwrites the
/// oldest entry; every entry describes an immutable object, so no richer
/// eviction policy exists.
#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy)]
struct VerifiedObjectReceiptRing {
    entries: [Option<VerifiedObjectReceipt>; RUNTIME_VERIFIED_RECEIPTS],
    /// Next slot to overwrite; once the ring is full this is the oldest receipt.
    next_slot: usize,
    /// Populated slot count, saturating at the ring capacity.
    filled: usize,
}

#[cfg(any(target_os = "scriptos", test))]
impl VerifiedObjectReceiptRing {
    const fn new() -> Self {
        Self {
            entries: [None; RUNTIME_VERIFIED_RECEIPTS],
            next_slot: 0,
            filled: 0,
        }
    }

    /// Record one completed full-object authentication, overwriting the oldest
    /// receipt once the ring is full.
    fn record(&mut self, receipt: VerifiedObjectReceipt) {
        self.entries[self.next_slot] = Some(receipt);
        self.next_slot = (self.next_slot + 1) % RUNTIME_VERIFIED_RECEIPTS;
        self.filled = (self.filled + 1).min(RUNTIME_VERIFIED_RECEIPTS);
    }

    /// Hit only when every key field of the stored receipt matches this
    /// request's tree-authenticated lookup facts; any mismatch is a miss, so
    /// the caller falls back to the full verifier path.
    fn hit(
        &self,
        object_id: [u8; 32],
        header_offset: u64,
    ) -> Option<VerifiedObjectReceipt> {
        self.entries[..self.filled].iter().find_map(|entry| match *entry {
            Some(receipt)
                if receipt.object_id == object_id && receipt.header_offset == header_offset =>
            {
                Some(receipt)
            }
            _ => None,
        })
    }
}

/// Payload-page fetch window for one receipt-hit range read. The checks mirror
/// `RawStoreObjectRangeVerifier::new`, so a receipt hit cannot accept a request
/// the full-verifier path would reject.
#[cfg(any(target_os = "scriptos", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReceiptRangeWindow {
    /// Absolute offset of the first fetched payload page.
    first_page_offset: u64,
    /// Payload pages intersecting the requested range.
    page_count: u64,
    /// Bytes to publish: the requested range clamped to the object payload.
    copied_bytes: u64,
}

#[cfg(any(target_os = "scriptos", test))]
fn receipt_range_window(
    receipt: &VerifiedObjectReceipt,
    object_offset: u64,
    requested_bytes: u64,
) -> Option<ReceiptRangeWindow> {
    if requested_bytes == 0
        || requested_bytes > shared::raw_store::RAW_STORE_MAX_TRANSFER_BYTES
        || object_offset > receipt.total_object_bytes
    {
        return None;
    }
    let range_end = object_offset
        .checked_add(requested_bytes)?
        .min(receipt.total_object_bytes);
    let copied_bytes = range_end - object_offset;
    let page_bytes = shared::raw_store::RAW_STORE_PAGE_BYTES as u64;
    let first_page_index = object_offset / page_bytes;
    let page_count = if copied_bytes == 0 {
        0
    } else {
        (range_end - 1) / page_bytes - first_page_index + 1
    };
    let first_page_offset = receipt
        .payload_first_page
        .checked_add(first_page_index.checked_mul(page_bytes)?)?;
    Some(ReceiptRangeWindow {
        first_page_offset,
        page_count,
        copied_bytes,
    })
}

/// Map one fetched page from device byte coordinates into payload-relative
/// coordinates. `window_first_page_offset` is the absolute device offset of the
/// first fetched page and `payload_first_page` the absolute device offset of
/// payload page zero, so the difference is the page's payload-relative start.
#[cfg(any(target_os = "scriptos", test))]
const fn receipt_page_payload_offset(
    payload_first_page: u64,
    window_first_page_offset: u64,
    fetched_pages: u64,
    index: usize,
) -> u64 {
    window_first_page_offset
        + (fetched_pages + index as u64) * shared::raw_store::RAW_STORE_PAGE_BYTES as u64
        - payload_first_page
}

/// Stage the intersection of the requested payload window
/// `[object_offset, range_end)` with one whole page image starting at
/// `page_payload_start` (payload-relative). Appends the copied bytes at
/// `staged` in `output` and returns how many bytes were appended. The
/// intersection rule mirrors the range verifier's consume copy plan.
#[cfg(any(target_os = "scriptos", test))]
fn stage_page_slice(
    output: &mut [u8],
    staged: usize,
    object_offset: u64,
    range_end: u64,
    page_payload_start: u64,
    page: &[u8],
) -> usize {
    let page_end = page_payload_start + page.len() as u64;
    let copy_start = page_payload_start.max(object_offset);
    let copy_end = page_end.min(range_end);
    if copy_start >= copy_end {
        return 0;
    }
    let from = (copy_start - page_payload_start) as usize;
    let byte_count = (copy_end - copy_start) as usize;
    output[staged..staged + byte_count].copy_from_slice(&page[from..from + byte_count]);
    byte_count
}

#[cfg(target_os = "scriptos")]
impl<'ledger, 'staging, 'transfer, 'mutation>
    RawStoreServiceOwner<'ledger, 'staging, 'transfer, 'mutation>
{
    fn new(
        boot_context: ProcessBootContextObservation,
        geometry: RawStoreGeometry,
        read_buffer: RawHandle,
        write_buffer: RawHandle,
        mounted: RawStoreAdmittedGeneration<'ledger>,
        staging_pages: &'staging mut [[u8; PAGE_BYTES]],
        transfer_scratch: &'transfer mut [u8; TRANSFER_SCRATCH_BYTES],
        mutation_scratch: &'mutation mut RawStoreMutationScratch,
        stream_storage: &'mutation mut MaybeUninit<
            RawStoreObjectPutStreamTable<RUNTIME_STAGING_SLOTS>,
        >,
    ) -> Result<Self, RawStoreObjectPutStreamError> {
        mutation_scratch.scrub();
        let read = read_buffer
            .decode()
            .filter(|parts| parts.kind == HandleType::Buffer);
        let write = write_buffer
            .decode()
            .filter(|parts| parts.kind == HandleType::Buffer);
        let anchor = mounted.anchor();
        if boot_context.root_role() != RUNTIME_ROOT_ROLE
            || read.is_none()
            || write.is_none()
            || read_buffer == write_buffer
            || anchor.logical_block_bytes != geometry.logical_block_bytes()
            || anchor.committed_capacity_bytes > geometry.maximum_committed_capacity_bytes()
        {
            return Err(RawStoreObjectPutStreamError::InvalidPolicy);
        }
        let staging = RawStoreObjectPutStagingArena::<RUNTIME_STAGING_SLOTS>::new(staging_pages)?;
        let streams = RawStoreObjectPutStreamTable::<RUNTIME_STAGING_SLOTS>::new(
            mounted.physical_closure().store_id(),
            &RUNTIME_PROVIDER_DOMAINS,
        )?;
        let streams = stream_storage.write(streams);
        Ok(Self {
            boot_context,
            #[cfg(feature = "m1-boot")]
            ordinary_callers: None,
            geometry,
            read_buffer,
            write_buffer,
            mounted: Some(mounted),
            staging,
            streams,
            transfer_scratch,
            mutation_scratch,
            verified_receipts: VerifiedObjectReceiptRing::new(),
        })
    }

    fn mounted(&self) -> &RawStoreAdmittedGeneration<'ledger> {
        self.mounted.as_ref().unwrap_or_else(|| fail_after_ready())
    }

    /// The only caller/operation-to-domain projection allowed to the service Receive loop.
    /// Actual Reply provenance selects immutable machine caller rows; business payloads never do.
    fn authorize_request(
        &self,
        envelope: ReceivedInvocationEnvelope,
        _reply: RawHandle,
    ) -> Option<RawStoreDomainId> {
        #[cfg(feature = "m1-boot")]
        {
            if envelope.current_sender.subject_kind
                == shared::kernel_abi::ReceivedSubjectKind::System
            {
                let configured = self.ordinary_callers?;
                let mut bytes = [0; shared::caller_source::OBSERVATION_BYTES];
                let call = TrapCall::reply_describe_caller_source(
                    _reply,
                    bytes.as_mut_ptr() as u64,
                    envelope.deadline,
                )
                .ok()?;
                let observation = match unsafe { invoke(call) } {
                    Ok(result) if result.words == [bytes.len() as u64, 0, 0] => {
                        shared::caller_source::CallerSource::decode(&bytes)
                            .unwrap_or_else(|| fail_after_ready())
                    }
                    Err(KernelCallError::Kernel(_)) => return None,
                    _ => fail_after_ready(),
                };
                return configured.authorize_local(
                    machine_raw_store::PROFILE,
                    envelope,
                    observation,
                    self.boot_context.system_workspace(),
                );
            }
            return machine_raw_store::PROFILE.authorize_request(
                envelope,
                self.boot_context.boot_generation(),
                self.boot_context.system_workspace(),
            );
        }
        #[cfg(not(feature = "m1-boot"))]
        shared::raw_store_service::authorize_raw_store_boot_request(
            envelope,
            self.boot_context.boot_generation(),
            self.boot_context.system_workspace(),
            &RUNTIME_DOMAIN_BINDINGS,
        )
    }

    /// Reconstruct the public session projection only from the promoted owner and live device
    /// geometry. A malformed projection means the supposedly admitted owner drifted and is not a
    /// recoverable per-request failure.
    fn session_observation(&self) -> RawStoreSessionObservation {
        let mounted = self.mounted();
        let anchor = mounted.anchor();
        let physical = mounted.physical_closure();
        RawStoreSessionObservation::new(
            anchor.session_state,
            anchor.logical_block_bytes,
            anchor.store_id,
            self.geometry.live_capacity_bytes(),
            anchor.committed_capacity_bytes,
            anchor.charged_bytes,
            anchor.anchor_generation,
            anchor.session_sequence,
            anchor.clean_session_sequence,
            anchor.unclean_recovery_count,
            anchor.allocation_root_digest,
            anchor.object_root_digest,
            anchor.ref_root_digest,
            anchor.receipt_root_digest,
            physical.live_pages(),
            physical.charged_pages(),
            anchor
                .remaining_allocatable_bytes()
                .unwrap_or_else(|| fail_after_ready()),
        )
        .unwrap_or_else(|| fail_after_ready())
    }

    /// Resolve one business Ref against the exact current Ref closure. `NotFound` is the only
    /// ordinary lookup failure; authenticated-tree drift is mounted-store corruption and must
    /// fail-stop instead of being flattened into a client-visible miss.
    fn read_ref(
        &self,
        domain: RawStoreDomainId,
        ref_key: [u8; 32],
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreRefObservation, RawStoreProviderStatus> {
        let reference = self.lookup_ref(
            domain.raw(),
            ref_key,
            deadline,
            remaining_storage_invocations,
        )?;
        let verified = self
            .mounted()
            .ref_relation_closure()
            .bind_business_ref(domain, reference)
            .unwrap_or_else(|_| fail_after_ready());
        Ok(
            RawStoreRefObservation::new(verified.object_id(), verified.ref_sequence())
                .unwrap_or_else(|| fail_after_ready()),
        )
    }

    fn lookup_ref(
        &self,
        tree_domain: u64,
        ref_key: [u8; 32],
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreWalkedRefEntry, RawStoreProviderStatus> {
        let Some(tree) = self.mounted().current_ref_tree_closure() else {
            return Err(RawStoreProviderStatus::NotFound);
        };
        let mut lookup = match RawStoreRefLookupVerifier::new(
            tree,
            tree_domain,
            ref_key,
            self.mounted().anchor().committed_capacity_bytes,
        ) {
            Ok(lookup) => lookup,
            Err(RawStoreFormatError::TreeLookupNotFound) => {
                return Err(RawStoreProviderStatus::NotFound);
            }
            Err(_) => fail_after_ready(),
        };
        loop {
            let request = match lookup.next_request() {
                Ok(Some(request)) => request,
                Ok(None) | Err(_) => fail_after_ready(),
            };
            read_runtime_pages(
                self.geometry,
                self.read_buffer,
                request.offset(),
                1,
                deadline,
                remaining_storage_invocations,
            )?;
            // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
            // the verifier consumes the page before another block invocation can overwrite it.
            match lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
                Ok(Some(reference)) => return Ok(reference),
                Ok(None) => {}
                Err(RawStoreFormatError::TreeLookupNotFound) => {
                    return Err(RawStoreProviderStatus::NotFound);
                }
                Err(_) => fail_after_ready(),
            }
        }
    }

    /// Recompute one domain's logical charge from its authenticated claim range. The leaf page is
    /// copied into the otherwise idle write buffer before Object lookups reuse the read buffer;
    /// neither buffer escapes this serial owner method.
    fn domain_charged_bytes(
        &self,
        domain: RawStoreDomainId,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<u64, RawStoreProviderStatus> {
        match scan_domain_charge(
            self.mounted(),
            self.geometry,
            self.read_buffer,
            domain,
            deadline,
            remaining_storage_invocations,
        ) {
            Ok(charge) => Ok(charge.logical_charged_bytes()),
            Err(RawStoreRuntimeError::Provider(status)) => Err(status),
            Err(RawStoreRuntimeError::Fatal) => fail_after_ready(),
        }
    }

    fn lookup_object(
        &self,
        object_id: [u8; 32],
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreWalkedObjectEntry, RawStoreProviderStatus> {
        let tree = self
            .mounted()
            .current_object_tree_closure()
            .unwrap_or_else(|| fail_after_ready());
        let mut lookup = RawStoreObjectLookupVerifier::new(
            tree,
            object_id,
            self.mounted().anchor().committed_capacity_bytes,
        )
        .unwrap_or_else(|_| fail_after_ready());
        loop {
            let request = match lookup.next_request() {
                Ok(Some(request)) => request,
                Ok(None) | Err(_) => fail_after_ready(),
            };
            read_runtime_pages(
                self.geometry,
                self.read_buffer,
                request.offset(),
                1,
                deadline,
                remaining_storage_invocations,
            )?;
            // SAFETY: this sole thread consumes the exact terminally returned owner page before
            // issuing the next request.
            match lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
                Ok(Some(object)) => return Ok(object),
                Ok(None) => {}
                Err(_) => fail_after_ready(),
            }
        }
    }

    fn dispatch(
        &mut self,
        request: RawStoreEndpointRequest,
        domain: RawStoreDomainId,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        match request {
            RawStoreEndpointRequest::ProbeReady => {
                let _ = self.mounted();
                Ok(RawStoreServiceReply::probe_ready())
            }
            RawStoreEndpointRequest::DescribeSession { .. } => {
                let bound = bind_request_buffer(request, deadline)?;
                let observation = self.session_observation();
                publish_buffer_result(bound, &observation.to_le_bytes(), deadline)?;
                Ok(
                    RawStoreServiceReply::describe_session(observation.anchor_generation())
                        .unwrap_or_else(|| fail_after_ready()),
                )
            }
            RawStoreEndpointRequest::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                ..
            } => {
                let bound = bind_request_buffer(request, deadline)?;
                let (total_object_bytes, copied_bytes) = self.read_object_range(
                    domain,
                    words_to_id(object_id),
                    object_offset,
                    requested_bytes,
                    bound,
                    deadline,
                    remaining_storage_invocations,
                )?;
                Ok(
                    RawStoreServiceReply::read_object_range(total_object_bytes, copied_bytes)
                        .unwrap_or_else(|| fail_after_ready()),
                )
            }
            RawStoreEndpointRequest::ReadRef { ref_key, .. } => {
                let bound = bind_request_buffer(request, deadline)?;
                let observation = self.read_ref(
                    domain,
                    words_to_id(ref_key),
                    deadline,
                    remaining_storage_invocations,
                )?;
                publish_buffer_result(bound, &observation.to_le_bytes(), deadline)?;
                Ok(RawStoreServiceReply::read_ref(observation.ref_sequence())
                    .unwrap_or_else(|| fail_after_ready()))
            }
            RawStoreEndpointRequest::DescribeCapacity => {
                let charged =
                    self.domain_charged_bytes(domain, deadline, remaining_storage_invocations)?;
                Ok(RawStoreServiceReply::describe_capacity(
                    self.mounted().anchor().committed_capacity_bytes,
                    charged,
                )
                .unwrap_or_else(|| fail_after_ready()))
            }
            RawStoreEndpointRequest::DescribePhysicalHeadroom => {
                let anchor = self.mounted().anchor();
                let remaining = anchor
                    .remaining_allocatable_bytes()
                    .unwrap_or_else(|| fail_after_ready());
                Ok(RawStoreServiceReply::describe_physical_headroom(
                    anchor.committed_capacity_bytes,
                    remaining,
                )
                .unwrap_or_else(|| fail_after_ready()))
            }
            RawStoreEndpointRequest::BeginObjectPut { .. } => {
                self.begin_object_put(request, domain, deadline, remaining_storage_invocations)
            }
            RawStoreEndpointRequest::WriteObjectChunk {
                operation_id,
                object_offset,
                ..
            } => {
                let bound = bind_request_buffer(request, deadline)?;
                let streams = &mut self.streams;
                let staging = &mut self.staging;
                let observation =
                    with_buffer_snapshot(bound, self.transfer_scratch, deadline, |bytes| {
                        streams
                            .write_chunk(domain, operation_id, object_offset, bytes, staging)
                            .map_err(stream_provider_status)
                    })?;
                Ok(object_put_progress_reply(request.operation(), observation))
            }
            RawStoreEndpointRequest::AbortObjectPut { operation_id } => {
                let result = self
                    .streams
                    .abort(domain, operation_id, &mut self.staging)
                    .map_err(stream_provider_status)?;
                Ok(match result {
                    RawStoreObjectPutAbortResult::VolatileAborted => {
                        RawStoreServiceReply::object_put_aborted()
                    }
                    RawStoreObjectPutAbortResult::Durable {
                        anchor_generation,
                        disposition,
                    } => RawStoreServiceReply::object_put_abort_replay(
                        anchor_generation,
                        disposition,
                    )
                    .unwrap_or_else(|| fail_after_ready()),
                })
            }
            RawStoreEndpointRequest::CommitObjectPut { operation_id } => self.commit_object_put(
                domain,
                operation_id,
                deadline,
                remaining_storage_invocations,
            ),
            RawStoreEndpointRequest::CompareExchangeRef { .. } => {
                self.compare_exchange_ref(request, domain, deadline, remaining_storage_invocations)
            }
            RawStoreEndpointRequest::ReleaseObject { .. } => {
                self.release_object(request, domain, deadline, remaining_storage_invocations)
            }
        }
    }

    fn release_object(
        &mut self,
        request: RawStoreEndpointRequest,
        domain: RawStoreDomainId,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        let (mounted_slot, mutation_scratch) = (&mut self.mounted, &mut *self.mutation_scratch);
        mutation_scratch.scrub();
        let store_id = mounted_slot
            .as_ref()
            .unwrap_or_else(|| fail_after_ready())
            .physical_closure()
            .store_id();
        let intent = request
            .durable_object_release_intent(store_id, domain)
            .unwrap_or_else(|| fail_after_ready());
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let write_buffer = self.write_buffer;
        let admission = match walk_mutation_admission(
            mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
            geometry,
            read_buffer,
            intent.mutation_intent(),
            &mut mutation_scratch.receipt_object_paths[0],
            deadline,
            remaining_storage_invocations,
        ) {
            Ok(admission) => admission,
            Err(RawStoreRuntimeError::Provider(status)) => {
                mutation_scratch.scrub();
                return Err(status);
            }
            Err(RawStoreRuntimeError::Fatal) => {
                mutation_scratch.scrub();
                fail_after_ready()
            }
        };
        match admission {
            RawStoreMutationAdmission::Replay(receipt) => {
                let reply = RawStoreServiceReply::replay_object_release(
                    intent,
                    receipt,
                    mounted_slot
                        .as_ref()
                        .unwrap_or_else(|| fail_after_ready())
                        .anchor()
                        .committed_capacity_bytes,
                    mounted_slot
                        .as_ref()
                        .unwrap_or_else(|| fail_after_ready())
                        .anchor()
                        .anchor_generation,
                );
                mutation_scratch.scrub();
                match reply {
                    Some(reply) => Ok(reply),
                    None => fail_after_ready(),
                }
            }
            RawStoreMutationAdmission::Stale => {
                mutation_scratch.scrub();
                Err(RawStoreProviderStatus::StaleOperation)
            }
            RawStoreMutationAdmission::Fresh(receipt_path) => {
                let claim_match = match walk_object_release_claim(
                    mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                    geometry,
                    read_buffer,
                    intent,
                    &mut mutation_scratch.claim_path,
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(matched) => matched,
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        return Err(status);
                    }
                    Err(RawStoreRuntimeError::Fatal) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                let claim_path = match claim_match {
                    RawStoreObjectReleaseClaimMatch::Ready(path) => path,
                    RawStoreObjectReleaseClaimMatch::NotFound => {
                        let terminal = RawStoreMutationTerminal::NotFound;
                        let outcome = commit_terminal_failure(
                            mounted_slot,
                            geometry,
                            write_buffer,
                            receipt_path,
                            terminal,
                            deadline,
                            remaining_storage_invocations,
                            // SAFETY: this static scratch is private to the sole root thread.
                            unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                            &mut mutation_scratch.receipt_pages,
                        );
                        return self.finish_object_release_terminal(outcome);
                    }
                };
                let references = match scan_object_references(
                    mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                    geometry,
                    read_buffer,
                    domain,
                    intent.object_id(),
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(references) => references,
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        return Err(status);
                    }
                    Err(RawStoreRuntimeError::Fatal) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                if references.referenced() {
                    drop(claim_path);
                    let terminal = RawStoreMutationTerminal::Conflict;
                    let outcome = commit_terminal_failure(
                        mounted_slot,
                        geometry,
                        write_buffer,
                        receipt_path,
                        terminal,
                        deadline,
                        remaining_storage_invocations,
                        // SAFETY: this static scratch is private to the sole root thread.
                        unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                        &mut mutation_scratch.receipt_pages,
                    );
                    return self.finish_object_release_terminal(outcome);
                }
                let object = match lookup_current_object_exact(
                    mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                    geometry,
                    read_buffer,
                    intent.object_id(),
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(Some(object)) => object,
                    Ok(None) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        return Err(status);
                    }
                    Err(RawStoreRuntimeError::Fatal) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                let charge = match scan_domain_charge(
                    mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                    geometry,
                    read_buffer,
                    domain,
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(charge) => charge,
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        return Err(status);
                    }
                    Err(RawStoreRuntimeError::Fatal) => {
                        drop(claim_path);
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                let authorized = match claim_path.authorize(object, references, charge) {
                    Ok(authorized) => authorized,
                    Err(_) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                let derived_domain_charged_bytes = authorized.new_domain_charged_bytes();
                let ref_shape = match authorized.plan_shape() {
                    Ok(shape) => shape,
                    Err(_) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                let outcome = commit_ref_mutation(
                    mounted_slot,
                    geometry,
                    write_buffer,
                    receipt_path,
                    ref_shape,
                    RawStoreMutationTerminal::ObjectRelease {
                        domain_charged_bytes: derived_domain_charged_bytes,
                    },
                    RawStoreMutationTerminal::ObjectRelease {
                        domain_charged_bytes: derived_domain_charged_bytes,
                    },
                    deadline,
                    remaining_storage_invocations,
                    // SAFETY: this static scratch is private to the sole root thread.
                    unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                    &mut mutation_scratch.receipt_pages,
                    &mut mutation_scratch.ref_pages,
                    read_buffer,
                );
                self.finish_object_release_terminal(outcome)
            }
        }
    }

    fn finish_object_release_terminal(
        &mut self,
        outcome: RawStoreCommitOutcome<RawStoreMutationTerminal>,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        if self.mounted.is_none() {
            fail_after_ready();
        }
        self.mutation_scratch.scrub();
        match outcome {
            RawStoreCommitOutcome::Durable {
                generation,
                context:
                    RawStoreMutationTerminal::ObjectRelease {
                        domain_charged_bytes,
                    },
            } => Ok(
                RawStoreServiceReply::object_released(generation, domain_charged_bytes)
                    .unwrap_or_else(|| fail_after_ready()),
            ),
            RawStoreCommitOutcome::Durable {
                context: RawStoreMutationTerminal::NotFound,
                ..
            } => Err(RawStoreProviderStatus::NotFound),
            RawStoreCommitOutcome::Durable {
                context: RawStoreMutationTerminal::Conflict,
                ..
            } => Err(RawStoreProviderStatus::Conflict),
            RawStoreCommitOutcome::Provider { status, context }
                if matches!(
                    context,
                    RawStoreMutationTerminal::ObjectRelease { .. }
                        | RawStoreMutationTerminal::NotFound
                        | RawStoreMutationTerminal::Conflict
                ) =>
            {
                Err(status)
            }
            RawStoreCommitOutcome::Fatal => fail_after_ready(),
            RawStoreCommitOutcome::Durable { .. } => fail_after_ready(),
            RawStoreCommitOutcome::Provider { .. } => fail_after_ready(),
        }
    }

    fn compare_exchange_ref(
        &mut self,
        request: RawStoreEndpointRequest,
        domain: RawStoreDomainId,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        // These are disjoint owner fields: keeping both borrows local lets the authenticated
        // mounted view live while each path is filled in its dedicated mutation scratch.
        let (mounted_slot, mutation_scratch) = (&mut self.mounted, &mut *self.mutation_scratch);
        mutation_scratch.scrub();
        let store_id = mounted_slot
            .as_ref()
            .unwrap_or_else(|| fail_after_ready())
            .physical_closure()
            .store_id();
        let intent = request
            .durable_ref_cas_intent(store_id, domain)
            .unwrap_or_else(|| fail_after_ready());
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let admission = match walk_mutation_admission(
            mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
            geometry,
            read_buffer,
            intent.mutation_intent(),
            &mut mutation_scratch.receipt_object_paths[0],
            deadline,
            remaining_storage_invocations,
        ) {
            Ok(admission) => admission,
            Err(RawStoreRuntimeError::Provider(status)) => {
                mutation_scratch.scrub();
                return Err(status);
            }
            Err(RawStoreRuntimeError::Fatal) => {
                mutation_scratch.scrub();
                fail_after_ready()
            }
        };
        match admission {
            RawStoreMutationAdmission::Replay(receipt) => {
                let reply = RawStoreServiceReply::replay_ref_cas(
                    intent,
                    receipt,
                    mounted_slot
                        .as_ref()
                        .unwrap_or_else(|| fail_after_ready())
                        .anchor()
                        .anchor_generation,
                );
                mutation_scratch.scrub();
                match reply {
                    Some(reply) => Ok(reply),
                    None => fail_after_ready(),
                }
            }
            RawStoreMutationAdmission::Stale => {
                mutation_scratch.scrub();
                Err(RawStoreProviderStatus::StaleOperation)
            }
            RawStoreMutationAdmission::Fresh(receipt_path) => {
                let matched = match walk_ref_cas_match(
                    mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                    geometry,
                    read_buffer,
                    intent,
                    &mut mutation_scratch.claim_path,
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(matched) => matched,
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        return Err(status);
                    }
                    Err(RawStoreRuntimeError::Fatal) => {
                        drop(receipt_path);
                        mutation_scratch.scrub();
                        fail_after_ready()
                    }
                };
                match matched {
                    RawStoreRefCasMatch::NotFound => {
                        let terminal = RawStoreMutationTerminal::NotFound;
                        let outcome = commit_terminal_failure(
                            mounted_slot,
                            geometry,
                            self.write_buffer,
                            receipt_path,
                            terminal,
                            deadline,
                            remaining_storage_invocations,
                            // SAFETY: this static scratch is private to the sole root thread.
                            unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                            &mut mutation_scratch.receipt_pages,
                        );
                        self.finish_ref_cas_terminal(outcome)
                    }
                    RawStoreRefCasMatch::Conflict => {
                        let terminal = RawStoreMutationTerminal::Conflict;
                        let outcome = commit_terminal_failure(
                            mounted_slot,
                            geometry,
                            self.write_buffer,
                            receipt_path,
                            terminal,
                            deadline,
                            remaining_storage_invocations,
                            // SAFETY: this static scratch is private to the sole root thread.
                            unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                            &mut mutation_scratch.receipt_pages,
                        );
                        self.finish_ref_cas_terminal(outcome)
                    }
                    RawStoreRefCasMatch::Ready(path) => {
                        let desired = intent.desired_object_id();
                        let authorized = if desired == [0; 32] {
                            match path.authorize_desired(None, None) {
                                Ok(authorized) => authorized,
                                Err(_) => {
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    fail_after_ready()
                                }
                            }
                        } else {
                            let claim = match lookup_current_ref_exact(
                                mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                                geometry,
                                read_buffer,
                                intent.domain().claim_tree_domain_raw(),
                                desired,
                                deadline,
                                remaining_storage_invocations,
                            ) {
                                Ok(claim) => claim,
                                Err(RawStoreRuntimeError::Provider(status)) => {
                                    drop(path);
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    return Err(status);
                                }
                                Err(RawStoreRuntimeError::Fatal) => {
                                    drop(path);
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    fail_after_ready()
                                }
                            };
                            let Some(claim) = claim else {
                                drop(path);
                                let terminal = RawStoreMutationTerminal::NotFound;
                                let outcome = commit_terminal_failure(
                                    mounted_slot,
                                    geometry,
                                    self.write_buffer,
                                    receipt_path,
                                    terminal,
                                    deadline,
                                    remaining_storage_invocations,
                                    // SAFETY: this static scratch is private to the sole root
                                    // thread.
                                    unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                                    &mut mutation_scratch.receipt_pages,
                                );
                                return self.finish_ref_cas_terminal(outcome);
                            };
                            let object = match lookup_current_object_exact(
                                mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready()),
                                geometry,
                                read_buffer,
                                desired,
                                deadline,
                                remaining_storage_invocations,
                            ) {
                                Ok(object) => object,
                                Err(RawStoreRuntimeError::Provider(status)) => {
                                    drop(path);
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    return Err(status);
                                }
                                Err(RawStoreRuntimeError::Fatal) => {
                                    drop(path);
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    fail_after_ready()
                                }
                            };
                            let Some(object) = object else {
                                drop(path);
                                let terminal = RawStoreMutationTerminal::NotFound;
                                let outcome = commit_terminal_failure(
                                    mounted_slot,
                                    geometry,
                                    self.write_buffer,
                                    receipt_path,
                                    terminal,
                                    deadline,
                                    remaining_storage_invocations,
                                    // SAFETY: this static scratch is private to the sole root
                                    // thread.
                                    unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                                    &mut mutation_scratch.receipt_pages,
                                );
                                return self.finish_ref_cas_terminal(outcome);
                            };
                            match path.authorize_desired(Some(claim), Some(object)) {
                                Ok(authorized) => authorized,
                                Err(_) => {
                                    drop(receipt_path);
                                    mutation_scratch.scrub();
                                    fail_after_ready()
                                }
                            }
                        };
                        let ref_shape = match authorized.plan_shape() {
                            Ok(shape) => shape,
                            Err(_) => {
                                drop(receipt_path);
                                mutation_scratch.scrub();
                                fail_after_ready()
                            }
                        };
                        let result = commit_ref_mutation(
                            mounted_slot,
                            geometry,
                            self.write_buffer,
                            receipt_path,
                            ref_shape,
                            RawStoreMutationTerminal::RefCompareExchange,
                            RawStoreMutationTerminal::RefCompareExchange,
                            deadline,
                            remaining_storage_invocations,
                            // SAFETY: this static scratch is private to the sole root thread.
                            unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                            &mut mutation_scratch.receipt_pages,
                            &mut mutation_scratch.ref_pages,
                            read_buffer,
                        );
                        self.finish_ref_cas_terminal(result)
                    }
                }
            }
        }
    }

    fn finish_ref_cas_terminal(
        &mut self,
        outcome: RawStoreCommitOutcome<RawStoreMutationTerminal>,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        if self.mounted.is_none() {
            fail_after_ready();
        }
        self.mutation_scratch.scrub();
        match outcome {
            RawStoreCommitOutcome::Durable {
                generation,
                context: RawStoreMutationTerminal::RefCompareExchange,
            } => Ok(
                RawStoreServiceReply::ref_compared_exchange(generation, generation)
                    .unwrap_or_else(|| fail_after_ready()),
            ),
            RawStoreCommitOutcome::Durable {
                context: RawStoreMutationTerminal::NotFound,
                ..
            } => Err(RawStoreProviderStatus::NotFound),
            RawStoreCommitOutcome::Durable {
                context: RawStoreMutationTerminal::Conflict,
                ..
            } => Err(RawStoreProviderStatus::Conflict),
            RawStoreCommitOutcome::Durable { .. } => fail_after_ready(),
            RawStoreCommitOutcome::Provider { status, context } => {
                if !matches!(
                    context,
                    RawStoreMutationTerminal::RefCompareExchange
                        | RawStoreMutationTerminal::NotFound
                        | RawStoreMutationTerminal::Conflict
                ) {
                    fail_after_ready();
                }
                Err(status)
            }
            RawStoreCommitOutcome::Fatal => fail_after_ready(),
        }
    }

    fn commit_object_put(
        &mut self,
        domain: RawStoreDomainId,
        operation_id: u64,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        let intent = self
            .streams
            .intent_for_commit(domain, operation_id)
            .map_err(stream_provider_status)?;
        self.mutation_scratch.scrub();
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let mounted = self.mounted.as_ref().unwrap_or_else(|| fail_after_ready());
        let [receipt_scratch, object_scratch] = &mut self.mutation_scratch.receipt_object_paths;
        let admission = match walk_mutation_admission(
            mounted,
            geometry,
            read_buffer,
            intent.mutation_intent(),
            receipt_scratch,
            deadline,
            remaining_storage_invocations,
        ) {
            Ok(admission) => admission,
            Err(RawStoreRuntimeError::Provider(status)) => {
                self.mutation_scratch.scrub();
                return Err(status);
            }
            Err(RawStoreRuntimeError::Fatal) => {
                self.mutation_scratch.scrub();
                fail_after_ready()
            }
        };
        let prepared_result = self.streams.prepare_commit(
            intent,
            admission,
            mounted.anchor().anchor_generation,
            &mut self.staging,
        );
        let prepared = match prepared_result {
            Ok(prepared) => prepared,
            Err(error) => {
                self.mutation_scratch.scrub();
                return Err(stream_provider_status(error));
            }
        };
        match prepared {
            RawStoreObjectPutCommitAdmission::Replay(
                RawStoreObjectPutStreamObservation::Durable {
                    anchor_generation,
                    disposition,
                    ..
                },
            ) => {
                self.mutation_scratch.scrub();
                Ok(
                    RawStoreServiceReply::object_put_committed(anchor_generation, disposition)
                        .unwrap_or_else(|| fail_after_ready()),
                )
            }
            RawStoreObjectPutCommitAdmission::Replay(
                RawStoreObjectPutStreamObservation::Staging { .. },
            ) => {
                self.mutation_scratch.scrub();
                fail_after_ready()
            }
            RawStoreObjectPutCommitAdmission::Stale => {
                self.mutation_scratch.scrub();
                Err(RawStoreProviderStatus::StaleOperation)
            }
            RawStoreObjectPutCommitAdmission::Fresh(prepared) => {
                let (payload, receipt_path, ticket) = prepared.into_parts();
                let object_match = match walk_object_put_object(
                    mounted,
                    geometry,
                    read_buffer,
                    intent,
                    object_scratch,
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(matched) => matched,
                    Err(error) => {
                        drop(payload);
                        drop(receipt_path);
                        self.mutation_scratch.scrub();
                        match error {
                            RawStoreRuntimeError::Provider(status) => {
                                self.streams
                                    .resume_before_io(ticket)
                                    .unwrap_or_else(|_| fail_after_ready());
                                return Err(status);
                            }
                            RawStoreRuntimeError::Fatal => fail_after_ready(),
                        }
                    }
                };
                let claim_match = match walk_object_put_claim(
                    mounted,
                    geometry,
                    read_buffer,
                    intent,
                    &mut self.mutation_scratch.claim_path,
                    deadline,
                    remaining_storage_invocations,
                ) {
                    Ok(matched) => matched,
                    Err(error) => {
                        drop(object_match);
                        drop(payload);
                        drop(receipt_path);
                        self.mutation_scratch.scrub();
                        match error {
                            RawStoreRuntimeError::Provider(status) => {
                                self.streams
                                    .resume_before_io(ticket)
                                    .unwrap_or_else(|_| fail_after_ready());
                                return Err(status);
                            }
                            RawStoreRuntimeError::Fatal => fail_after_ready(),
                        }
                    }
                };
                let verification = match (object_match, claim_match) {
                    (
                        RawStoreObjectPutObjectMatch::Existing(object),
                        RawStoreObjectPutClaimMatch::AlreadyClaimed(claim),
                    ) => match verify_existing_object_record(
                        geometry,
                        read_buffer,
                        mounted.anchor().committed_capacity_bytes,
                        object,
                        deadline,
                        remaining_storage_invocations,
                    ) {
                        Ok(record) => {
                            let authorized = match payload.authorize_existing_claim(
                                mounted.ref_relation_closure(),
                                claim,
                                object,
                                record,
                            ) {
                                Ok(authorized) => authorized,
                                Err(_) => {
                                    drop(receipt_path);
                                    self.mutation_scratch.scrub();
                                    fail_after_ready()
                                }
                            };
                            let result = commit_existing_claim_fields(
                                &mut self.mounted,
                                self.geometry,
                                self.write_buffer,
                                receipt_path,
                                authorized,
                                ticket,
                                deadline,
                                remaining_storage_invocations,
                                // SAFETY: the static authoring scratch is private to this sole
                                // root thread and is disjoint from all owner mappings.
                                unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                                &mut self.mutation_scratch.receipt_pages,
                            );
                            return self.finish_object_put_commit(result);
                        }
                        Err(error) => {
                            drop(payload);
                            Err(error)
                        }
                    },
                    (
                        RawStoreObjectPutObjectMatch::Existing(object),
                        RawStoreObjectPutClaimMatch::Insert(claim_path),
                    ) => match verify_existing_object_record(
                        geometry,
                        read_buffer,
                        mounted.anchor().committed_capacity_bytes,
                        object,
                        deadline,
                        remaining_storage_invocations,
                    ) {
                        Ok(record) => {
                            let authorized =
                                match payload.authorize_claim_insert(claim_path, object, record) {
                                    Ok(authorized) => authorized,
                                    Err(_) => {
                                        drop(receipt_path);
                                        self.mutation_scratch.scrub();
                                        fail_after_ready()
                                    }
                                };
                            let result = commit_existing_claim_insert(
                                &mut self.mounted,
                                self.geometry,
                                self.write_buffer,
                                receipt_path,
                                authorized,
                                ticket,
                                read_buffer,
                                deadline,
                                remaining_storage_invocations,
                                // SAFETY: the static authoring scratch is private to this sole
                                // root thread and is disjoint from all owner mappings.
                                unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                                &mut self.mutation_scratch.receipt_pages,
                                &mut self.mutation_scratch.ref_pages,
                            );
                            return self.finish_object_put_commit(result);
                        }
                        Err(error) => {
                            drop(payload);
                            Err(error)
                        }
                    },
                    (
                        RawStoreObjectPutObjectMatch::Insert(object_path),
                        RawStoreObjectPutClaimMatch::Insert(claim_path),
                    ) => match payload.authorize_new(object_path, claim_path) {
                        Ok(authorized) => {
                            let result = commit_new_object_put(
                                &mut self.mounted,
                                self.geometry,
                                self.write_buffer,
                                receipt_path,
                                authorized,
                                ticket,
                                deadline,
                                remaining_storage_invocations,
                                // SAFETY: the static authoring scratch is private to this sole
                                // root thread and is disjoint from all owner mappings.
                                unsafe { &mut *ALLOCATION_AUTHORING.0.get() },
                                &mut self.mutation_scratch.receipt_pages,
                                &mut self.mutation_scratch.object_pages,
                                &mut self.mutation_scratch.ref_pages,
                            );
                            return self.finish_object_put_commit(result);
                        }
                        Err(_) => {
                            drop(receipt_path);
                            self.mutation_scratch.scrub();
                            fail_after_ready()
                        }
                    },
                    (
                        RawStoreObjectPutObjectMatch::Insert(object_path),
                        RawStoreObjectPutClaimMatch::AlreadyClaimed(claim),
                    ) => {
                        drop(object_path);
                        let _ = claim;
                        drop(payload);
                        Err(RawStoreRuntimeError::Fatal)
                    }
                };
                drop(receipt_path);
                self.mutation_scratch.scrub();
                match verification {
                    Ok(()) => {
                        self.streams
                            .resume_before_io(ticket)
                            .unwrap_or_else(|_| fail_after_ready());
                        Err(RawStoreProviderStatus::Unavailable)
                    }
                    Err(RawStoreRuntimeError::Provider(status)) => {
                        self.streams
                            .resume_before_io(ticket)
                            .unwrap_or_else(|_| fail_after_ready());
                        Err(status)
                    }
                    Err(RawStoreRuntimeError::Fatal) => fail_after_ready(),
                }
            }
        }
    }

    fn finish_object_put_commit(
        &mut self,
        outcome: RawStoreCommitOutcome<(RawStoreObjectPutCommitTicket, RawStoreCommitDisposition)>,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        self.mutation_scratch.scrub();
        match outcome {
            RawStoreCommitOutcome::Durable {
                generation,
                context: (ticket, disposition),
            } => {
                let observation = self
                    .streams
                    .finish_durable(ticket, generation, disposition, &mut self.staging)
                    .unwrap_or_else(|_| fail_after_ready());
                match observation {
                    RawStoreObjectPutStreamObservation::Durable {
                        anchor_generation,
                        disposition: actual,
                        ..
                    } if anchor_generation == generation && actual == disposition => Ok(
                        RawStoreServiceReply::object_put_committed(generation, disposition)
                            .unwrap_or_else(|| fail_after_ready()),
                    ),
                    _ => fail_after_ready(),
                }
            }
            RawStoreCommitOutcome::Provider {
                status,
                context: (ticket, _),
            } => {
                self.streams
                    .resume_before_io(ticket)
                    .unwrap_or_else(|_| fail_after_ready());
                Err(status)
            }
            RawStoreCommitOutcome::Fatal => fail_after_ready(),
        }
    }

    fn read_object_range(
        &mut self,
        domain: RawStoreDomainId,
        object_id: [u8; 32],
        object_offset: u64,
        requested_bytes: u64,
        bound: RawStoreBoundBufferWindow,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<(u64, u64), RawStoreProviderStatus> {
        let claim = self.lookup_ref(
            domain.claim_tree_domain_raw(),
            object_id,
            deadline,
            remaining_storage_invocations,
        )?;
        let object = self.lookup_object(object_id, deadline, remaining_storage_invocations)?;
        read_runtime_pages(
            self.geometry,
            self.read_buffer,
            object.header_offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: no write-side invocation is live. The header must remain stable while payload
        // reads reuse BLOCK_READ_BUFFER, so copy the complete authenticated page first.
        unsafe {
            (&mut (*BLOCK_WRITE_BUFFER.0.get())[0])
                .copy_from_slice(&(*BLOCK_READ_BUFFER.0.get())[0])
        };
        // SAFETY: BLOCK_WRITE_BUFFER remains unchanged until the range verifier is dropped.
        let header = RawStoreObjectHeaderView::parse(
            unsafe { &(*BLOCK_WRITE_BUFFER.0.get())[0] },
            self.mounted().anchor().committed_capacity_bytes,
        )
        .unwrap_or_else(|_| fail_after_ready());
        let output_bytes = usize::try_from(requested_bytes).unwrap_or_else(|_| fail_after_ready());
        // Session receipt fast path. The lookup_ref/lookup_object walks above remain the
        // per-request liveness and tree-authenticity checks; the receipt only exempts the
        // redundant full-object payload re-hash. A hit publishes payload bytes this session
        // already fully authenticated for the same immutable, content-addressed object record.
        if let Some(receipt) = self
            .verified_receipts
            .hit(object.object_id(), object.header_offset())
        {
            // Fail-safe: publish only while the freshly read header still describes exactly the
            // authenticated object; any disagreement falls back to the full verifier path.
            if header.payload_page_offset(0) == Some(receipt.payload_first_page)
                && header.payload_page_count() == receipt.payload_page_count
                && header.payload_bytes() == receipt.total_object_bytes
            {
                if let Some(window) =
                    receipt_range_window(&receipt, object_offset, requested_bytes)
                {
                    return self.publish_verified_receipt_range(
                        receipt,
                        window,
                        object_offset,
                        bound,
                        deadline,
                        remaining_storage_invocations,
                    );
                }
                // The verifier rejects exactly the same requests, so mirror its InvalidRequest
                // instead of re-walking every payload page to reach the same verdict.
                return Err(RawStoreProviderStatus::InvalidRequest);
            }
        }
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let mut remaining_pages = header.payload_page_count() as usize;
        let mut verifier = RawStoreObjectRangeVerifier::new(
            self.mounted().ref_relation_closure(),
            domain,
            claim,
            object,
            header,
            object_offset,
            requested_bytes,
            // The verifier scrubs its output on Drop. Keep that private output distinct from
            // TRANSFER_SCRATCH, which must retain the published peer bytes until ReplyCommit.
            &mut self
                .mutation_scratch
                .receipt_object_paths
                .as_flattened_mut()
                .as_flattened_mut()[..output_bytes],
        )
        .map_err(|error| match error {
            RawStoreFormatError::InvalidObjectPayload => RawStoreProviderStatus::InvalidRequest,
            _ => fail_after_ready(),
        })?;
        while let Some(page) = verifier.next_request() {
            let pages = remaining_pages.min(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize);
            read_runtime_pages(
                geometry,
                read_buffer,
                page.offset(),
                pages,
                deadline,
                remaining_storage_invocations,
            )?;
            for index in 0..pages {
                // SAFETY: the terminal range read returned this whole owner mapping. Every
                // original page digest and the full-object hash still pass before publication.
                verifier
                    .consume(
                        page.offset() + index as u64 * RAW_STORE_PAGE_BYTES as u64,
                        unsafe { &(*BLOCK_READ_BUFFER.0.get())[index] },
                    )
                    .unwrap_or_else(|_| fail_after_ready());
            }
            remaining_pages -= pages;
        }
        let result = {
            let verified = verifier.finish().unwrap_or_else(|_| fail_after_ready());
            let total = verified.total_object_bytes();
            let copied = verified.bytes().len() as u64;
            publish_buffer_result(bound, verified.bytes(), deadline)?;
            (total, copied)
        };
        drop(verifier);
        // The complete object authentication just succeeded; the object is immutable and
        // content-addressed, so later range reads of this exact record may publish from the
        // session receipt instead of re-hashing every payload page.
        self.verified_receipts.record(VerifiedObjectReceipt {
            object_id: object.object_id(),
            header_offset: object.header_offset(),
            payload_first_page: header
                .payload_page_offset(0)
                .unwrap_or_else(|| fail_after_ready()),
            payload_page_count: header.payload_page_count(),
            total_object_bytes: header.payload_bytes(),
        });
        Ok(result)
    }

    /// Receipt-hit publication: fetch only the payload pages intersecting the requested range
    /// into the owner-private range scratch and publish them. The full-object authentication
    /// already completed for this session; this request's tree lookups re-established liveness.
    fn publish_verified_receipt_range(
        &mut self,
        receipt: VerifiedObjectReceipt,
        window: ReceiptRangeWindow,
        object_offset: u64,
        bound: RawStoreBoundBufferWindow,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<(u64, u64), RawStoreProviderStatus> {
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let range_end = object_offset + window.copied_bytes;
        let copied = usize::try_from(window.copied_bytes).unwrap_or_else(|_| fail_after_ready());
        let staging = &mut self
            .mutation_scratch
            .receipt_object_paths
            .as_flattened_mut()
            .as_flattened_mut()[..copied];
        let mut staged_bytes = 0usize;
        let mut fetched_pages = 0u64;
        while fetched_pages < window.page_count {
            let pages = (window.page_count - fetched_pages)
                .min(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as u64)
                as usize;
            let batch_offset = window.first_page_offset + fetched_pages * RAW_STORE_PAGE_BYTES as u64;
            read_runtime_pages(
                geometry,
                read_buffer,
                batch_offset,
                pages,
                deadline,
                remaining_storage_invocations,
            )?;
            for index in 0..pages {
                // SAFETY: the terminal range read returned this whole owner mapping. Bytes are
                // staged before the next block invocation reuses the read buffer.
                let page = unsafe { &(*BLOCK_READ_BUFFER.0.get())[index] };
                // page_start-style device offsets must be mapped into payload coordinates
                // before slicing against the payload-relative request window; comparing the
                // two coordinate systems directly stages nothing (boot b2e3ddf8 regression).
                let page_payload_start = receipt_page_payload_offset(
                    receipt.payload_first_page,
                    window.first_page_offset,
                    fetched_pages,
                    index,
                );
                staged_bytes += stage_page_slice(
                    staging,
                    staged_bytes,
                    object_offset,
                    range_end,
                    page_payload_start,
                    page,
                );
            }
            fetched_pages += pages as u64;
        }
        publish_buffer_result(bound, staging, deadline)?;
        // Publication completed infallibly above; scrub the private staging copy with the same
        // hygiene the range verifier applies on Drop.
        staging.fill(0);
        Ok((receipt.total_object_bytes, window.copied_bytes))
    }

    fn begin_object_put(
        &mut self,
        request: RawStoreEndpointRequest,
        domain: RawStoreDomainId,
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &mut RuntimeStorageBudget,
    ) -> Result<RawStoreServiceReply, RawStoreProviderStatus> {
        // Keep the authority and transfer scratch as disjoint field borrows.  The verifier
        // retains the admitted-generation borrow while the path is filled; cloning or copying
        // the admitted owner would violate its single-owner lifetime contract.
        let (mounted_slot, transfer_scratch) = (&self.mounted, &mut self.transfer_scratch);
        let mounted = mounted_slot.as_ref().unwrap_or_else(|| fail_after_ready());
        let intent = request
            .durable_object_put_intent(mounted.anchor().store_id, domain)
            .ok_or(RawStoreProviderStatus::InvalidRequest)?;
        let geometry = self.geometry;
        let read_buffer = self.read_buffer;
        let path_bytes = RAW_STORE_TREE_PATH_MAX_PAGES
            .checked_mul(PAGE_BYTES)
            .unwrap_or_else(|| fail_after_ready());
        let path_scratch = transfer_path_scratch(&mut transfer_scratch[..path_bytes]);
        let mut verifier =
            match mounted.begin_mutation_admission(intent.mutation_intent(), path_scratch) {
                Ok(verifier) => verifier,
                Err(RawStoreFormatError::InvalidGeneration) => {
                    return Err(RawStoreProviderStatus::InvalidRequest)
                }
                Err(RawStoreFormatError::GenerationExhausted) => {
                    return Err(RawStoreProviderStatus::ResourceExhausted)
                }
                Err(_) => fail_after_ready(),
            };
        loop {
            let Some(page) = verifier
                .next_request()
                .unwrap_or_else(|_| fail_after_ready())
            else {
                break;
            };
            if let Err(error) = read_runtime_pages(
                geometry,
                read_buffer,
                page.offset(),
                1,
                deadline,
                remaining_storage_invocations,
            ) {
                drop(verifier);
                transfer_scratch[..path_bytes].fill(0);
                return Err(error);
            }
            // SAFETY: the verifier copies the exact authenticated path page into owner-private
            // transfer scratch before the block read mapping can be reused.
            match verifier.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
                Ok(()) => {}
                Err(RawStoreFormatError::GenerationExhausted) => {
                    drop(verifier);
                    transfer_scratch[..path_bytes].fill(0);
                    return Err(RawStoreProviderStatus::ResourceExhausted);
                }
                Err(_) => fail_after_ready(),
            }
        }
        let admission = verifier
            .finish_object_put_begin(intent)
            .unwrap_or_else(|_| fail_after_ready());
        let observation = match admission {
            RawStoreObjectPutBeginAdmission::Fresh(fresh) => self
                .streams
                .begin_fresh(fresh, &mut self.staging)
                .map_err(stream_provider_status)?,
            RawStoreObjectPutBeginAdmission::Replay(receipt) => self
                .streams
                .install_replay(
                    intent,
                    receipt,
                    mounted.anchor().anchor_generation,
                    &mut self.staging,
                )
                .map_err(stream_provider_status)?,
            RawStoreObjectPutBeginAdmission::Stale => {
                return Err(RawStoreProviderStatus::StaleOperation);
            }
        };
        Ok(object_put_progress_reply(request.operation(), observation))
    }
}

/// Descend the admitted Object tree for the exact immutable ObjectPut key.  Format drift is a
/// mounted-store integrity violation; only a terminal read that reports no device effect remains
/// an ordinary request failure.
#[cfg(target_os = "scriptos")]
fn walk_mutation_admission<'path>(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    intent: RawStoreMutationIntent,
    path: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreMutationAdmission<'path>, RawStoreRuntimeError> {
    let mut verifier = mounted
        .begin_mutation_admission(intent, path)
        .map_err(raw_store_mutation_admission_begin_error)?;
    loop {
        let Some(page) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            page.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the verifier consumes the page before another block invocation can overwrite it.
        verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .map_err(raw_store_mutation_admission_progress_error)?;
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

#[cfg(target_os = "scriptos")]
fn raw_store_mutation_admission_begin_error(error: RawStoreFormatError) -> RawStoreRuntimeError {
    match error {
        RawStoreFormatError::InvalidGeneration => {
            RawStoreRuntimeError::Provider(RawStoreProviderStatus::InvalidRequest)
        }
        RawStoreFormatError::GenerationExhausted => {
            RawStoreRuntimeError::Provider(RawStoreProviderStatus::ResourceExhausted)
        }
        _ => RawStoreRuntimeError::Fatal,
    }
}

#[cfg(target_os = "scriptos")]
fn raw_store_mutation_admission_progress_error(error: RawStoreFormatError) -> RawStoreRuntimeError {
    match error {
        RawStoreFormatError::GenerationExhausted => {
            RawStoreRuntimeError::Provider(RawStoreProviderStatus::ResourceExhausted)
        }
        // InvalidGeneration after a root-authenticated page is observed is durable Receipt drift,
        // not a caller-window error. The mounted root must fail closed.
        _ => RawStoreRuntimeError::Fatal,
    }
}

#[cfg(target_os = "scriptos")]
fn walk_ref_cas_match<'path>(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    intent: RawStoreRefCasIntent,
    path: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreRefCasMatch<'path>, RawStoreRuntimeError> {
    let mut verifier = mounted
        .begin_ref_cas_match(intent, path)
        .map_err(|_| RawStoreRuntimeError::Fatal)?;
    loop {
        let Some(page) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            page.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the verifier consumes the page before another block invocation can overwrite it.
        verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .map_err(|_| RawStoreRuntimeError::Fatal)?;
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

#[cfg(target_os = "scriptos")]
fn walk_object_release_claim<'path>(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    intent: RawStoreObjectReleaseIntent,
    path: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreObjectReleaseClaimMatch<'path>, RawStoreRuntimeError> {
    let mut verifier = mounted
        .begin_object_release_claim_match(intent, path)
        .map_err(|_| RawStoreRuntimeError::Fatal)?;
    loop {
        let Some(request) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the verifier consumes the page before another block invocation can reuse it.
        verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .map_err(|_| RawStoreRuntimeError::Fatal)?;
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

#[cfg(target_os = "scriptos")]
fn scan_object_references(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    domain: RawStoreDomainId,
    object_id: [u8; 32],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreObjectReferenceClosure, RawStoreRuntimeError> {
    let relation = mounted.ref_relation_closure();
    let mut verifier = RawStoreObjectReferenceVerifier::new(
        relation,
        domain,
        object_id,
        mounted.current_ref_tree_closure(),
    )
    .map_err(|_| RawStoreRuntimeError::Fatal)?;
    loop {
        let Some(request) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the verifier consumes the page before another block invocation can reuse it.
        verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .map_err(|_| RawStoreRuntimeError::Fatal)?;
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

#[cfg(target_os = "scriptos")]
fn scan_domain_charge(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    domain: RawStoreDomainId,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreDomainChargeClosure, RawStoreRuntimeError> {
    let relation = mounted.ref_relation_closure();
    let mut verifier =
        RawStoreDomainChargeVerifier::new(relation, domain, mounted.current_ref_tree_closure())
            .map_err(|_| RawStoreRuntimeError::Fatal)?;
    loop {
        let Some(request) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the owner has no live write-side invocation. Copy the complete authenticated
        // leaf before nested Object lookups reuse the read-buffer mapping.
        unsafe {
            (&mut (*BLOCK_WRITE_BUFFER.0.get())[0])
                .copy_from_slice(&(*BLOCK_READ_BUFFER.0.get())[0])
        };
        // SAFETY: BLOCK_WRITE_BUFFER remains unchanged while every claim in this leaf is paired.
        let leaf = verifier
            .consume(unsafe { &(*BLOCK_WRITE_BUFFER.0.get())[0] })
            .map_err(|_| RawStoreRuntimeError::Fatal)?;
        let Some(leaf) = leaf else {
            continue;
        };
        for index in 0..leaf.entry_count() {
            let claim = leaf.entry(index).ok_or(RawStoreRuntimeError::Fatal)?;
            let object = lookup_current_object_exact(
                mounted,
                geometry,
                read_buffer,
                claim.object_id(),
                deadline,
                remaining_storage_invocations,
            )?
            .ok_or(RawStoreRuntimeError::Fatal)?;
            verifier
                .observe_claim_object(claim, object)
                .map_err(|_| RawStoreRuntimeError::Fatal)?;
        }
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

/// Look up one exact current Ref entry without retaining a path.  A missing current tree or an
/// authenticated lower-bound miss is an ordinary absence; every other verifier failure means
/// that the mounted closure no longer describes the bytes being read.
#[cfg(target_os = "scriptos")]
fn lookup_current_ref_exact(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    tree_domain_id: u64,
    ref_key: [u8; 32],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<Option<RawStoreWalkedRefEntry>, RawStoreRuntimeError> {
    let relation = mounted.ref_relation_closure();
    let ref_root = relation.ref_root();
    let tree = match mounted.current_ref_tree_closure() {
        Some(tree) => {
            if ref_root == RawStoreRootPair::EMPTY
                || tree.root_offset() != ref_root.offset()
                || tree.root_digest() != ref_root.digest()
            {
                return Err(RawStoreRuntimeError::Fatal);
            }
            tree
        }
        None if ref_root == RawStoreRootPair::EMPTY => return Ok(None),
        None => return Err(RawStoreRuntimeError::Fatal),
    };
    let mut lookup = match RawStoreRefLookupVerifier::new(
        tree,
        tree_domain_id,
        ref_key,
        mounted.anchor().committed_capacity_bytes,
    ) {
        Ok(lookup) => lookup,
        Err(RawStoreFormatError::TreeLookupNotFound) => return Ok(None),
        Err(_) => return Err(RawStoreRuntimeError::Fatal),
    };
    loop {
        let request = match lookup.next_request() {
            Ok(Some(request)) => request,
            Ok(None) => return Err(RawStoreRuntimeError::Fatal),
            Err(_) => return Err(RawStoreRuntimeError::Fatal),
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the lookup consumes the page before another invocation can overwrite it.
        match lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
            Ok(Some(reference)) => return Ok(Some(reference)),
            Ok(None) => {}
            Err(RawStoreFormatError::TreeLookupNotFound) => return Ok(None),
            Err(_) => return Err(RawStoreRuntimeError::Fatal),
        }
    }
}

#[cfg(target_os = "scriptos")]
impl<'ledger, 'staging, 'transfer, 'mutation>
    RawStoreServiceOwner<'ledger, 'staging, 'transfer, 'mutation>
{
    /// Publish the completed owner and enter its sole serialized request loop. This returns only
    /// on Ready failure, dropping the owner in place before the entry declares bootstrap failure.
    /// No fallible initialization is permitted after the Ready edge.
    fn publish_ready_and_serve(mut self) -> KernelStatus {
        if let Err(status) = self.publish_ready() {
            return status;
        }
        self.serve()
    }

    // Ready hashing and invocation temporaries end before the serialized service loop.
    #[inline(never)]
    fn publish_ready(&self) -> Result<(), KernelStatus> {
        let ready = TrapCall::boot_root_ready(runtime_ready_contract_digest())?;
        unsafe { invoke(ready) }
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(kernel_call_failure_status)
    }

    fn serve(&mut self) -> ! {
        let mut expected_sequence = 0;
        loop {
            let wait_deadline = service_deadline(RAW_STORE_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready());
            let wait = TrapCall::wait_endpoint_request(
                raw_store_service_endpoint_handle(),
                expected_sequence,
                wait_deadline,
            )
            .unwrap_or_else(|_| fail_after_ready());
            match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_endpoint_call_success) {
                Ok(observation) => expected_sequence = observation.readiness_sequence(),
                Err(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(),
            }

            let receive_deadline = service_deadline(RAW_STORE_RECEIVE_WINDOW_TICKS)
                .unwrap_or_else(|_| fail_after_ready());
            let receive = TrapCall::endpoint_receive(
                raw_store_service_endpoint_handle(),
                RECEIVE_BYTES.get_ptr() as u64,
                RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
                receive_deadline,
            )
            .unwrap_or_else(|_| fail_after_ready());
            // SAFETY: the sole RawStore thread owns RECEIVE_BYTES through this synchronous
            // copyout and reads only the validated delivery prefix before the next Receive.
            let delivery = match unsafe { invoke(receive) }
                .and_then(EndpointReceiveDelivery::from_call_success)
            {
                Ok(delivery) => delivery,
                Err(KernelCallError::Kernel(
                    KernelStatus::WouldBlock
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => continue,
                Err(_) => fail_after_ready(),
            };
            let reply = delivery.reply().unwrap_or_else(|| fail_after_ready());
            // SAFETY: Receive copied this bounded envelope into the sole local scratch, which is
            // consumed before the next Receive can overwrite it.
            let bytes = &RECEIVE_BYTES.get()[..delivery.envelope_bytes()];
            let envelope =
                ReceivedInvocationEnvelope::decode(bytes).unwrap_or_else(|_| fail_after_ready());
            let operation = envelope.operation;

            let domain = match self.authorize_request(envelope, reply) {
                Some(domain) => domain,
                None => {
                    let result = RawStoreServiceReply::failure(
                        operation,
                        RawStoreProviderStatus::NotAuthorized,
                    )
                    .unwrap_or_else(|| fail_after_ready());
                    commit_raw_store_rejection(reply, result);
                    continue;
                }
            };

            let request = match RawStoreEndpointRequest::decode(envelope) {
                Ok(request) => request,
                Err(shared::raw_store_service::RawStoreServiceProtocolError::InvalidShape)
                    if RAW_STORE_SERVICE_OPERATIONS.contains(&operation) =>
                {
                    let result = RawStoreServiceReply::failure(
                        operation,
                        RawStoreProviderStatus::InvalidRequest,
                    )
                    .unwrap_or_else(|| fail_after_ready());
                    commit_raw_store_rejection(reply, result);
                    continue;
                }
                Err(_) => fail_after_ready(),
            };
            let remaining = match request {
                // ReadObjectRange fully authenticates each object once per session: two tree
                // paths, one header, and at most 64 payload pages, including pages outside the
                // requested 64 KiB range. Later reads of the same immutable object hit the
                // session receipt and read only the two tree lookups plus one header page, so
                // this budget keeps the first-read worst case. The parent Raw Start is already
                // accounted for.
                RawStoreEndpointRequest::ReadObjectRange { .. } => {
                    let pages = 2 * RAW_STORE_TREE_PATH_MAX_PAGES as u64
                        + 1
                        + shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
                            .div_ceil(RAW_STORE_PAGE_BYTES as u64)
                            .max(1);
                    u32::try_from(
                        pages * u64::from(shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS),
                    )
                    .unwrap_or_else(|_| fail_after_ready())
                }
                // Begin only walks the authenticated Receipt path before staging volatile data.
                RawStoreEndpointRequest::BeginObjectPut { .. } => {
                    u32::try_from(RAW_STORE_TREE_PATH_MAX_PAGES)
                        .unwrap_or_else(|_| fail_after_ready())
                        .checked_mul(shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS)
                        .unwrap_or_else(|| fail_after_ready())
                }
                // Commit can read three tree paths, one existing record (header plus every
                // payload page), and a Ref left-boundary path for an existing claim insert.
                // A new-object generation writes the record, three COW trees,
                // the complete Allocation tree, and activated segment headers. Its data pages
                // and transaction are allocated monotonically, so at most two segments are
                // activated even when the cursor begins at a segment boundary.
                RawStoreEndpointRequest::CommitObjectPut { .. } => {
                    let record_pages = 1
                        + (shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
                            / RAW_STORE_PAGE_BYTES as u64) as usize;
                    let read_pages = 4 * RAW_STORE_TREE_PATH_MAX_PAGES + record_pages;
                    let cow_pages = RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES
                        + RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES
                        + RAW_STORE_REF_COW_MAX_AUTHORED_PAGES
                        + record_pages;
                    mutation_storage_start_budget(
                        self.mounted().anchor().committed_capacity_bytes,
                        read_pages,
                        cow_pages,
                    )
                    .unwrap_or_else(|| fail_after_ready())
                }
                // CAS reads at most five tree paths. Its write set contains two COW trees,
                // Allocation pages and the same bounded segment activation; the four extra
                // operations are transaction, inactive anchor and two Flushes.
                RawStoreEndpointRequest::CompareExchangeRef { .. } => {
                    let read_pages = 5 * RAW_STORE_TREE_PATH_MAX_PAGES;
                    let cow_pages = RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES
                        + RAW_STORE_REF_COW_MAX_AUTHORED_PAGES;
                    mutation_storage_start_budget(
                        self.mounted().anchor().committed_capacity_bytes,
                        read_pages,
                        cow_pages,
                    )
                    .unwrap_or_else(|| fail_after_ready())
                }
                // ReadRef walks one Ref path. The parent Raw Start is already accounted for;
                // each path page permits only the shared finite Block retry allowance.
                RawStoreEndpointRequest::ReadRef { .. } => {
                    u32::try_from(RAW_STORE_TREE_PATH_MAX_PAGES)
                        .unwrap_or_else(|_| fail_after_ready())
                        .checked_mul(shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS)
                        .unwrap_or_else(|| fail_after_ready())
                }
                _ => shared::system_boot::RAW_STORE_REQUEST_MAX_STORAGE_INVOCATIONS
                    .checked_sub(1)
                    .unwrap_or_else(|| fail_after_ready()),
            };
            #[cfg(feature = "m1-boot")]
            let audit_floor = if domain
                == machine_raw_store::PROFILE
                    .boot_binding(shared::boot_policy::M1RawStoreCaller::SystemAudit)
                    .unwrap_or_else(|| fail_after_ready())
                    .domain
            {
                if matches!(request, RawStoreEndpointRequest::CommitObjectPut { .. }) {
                    // The proposed ObjectPut anchor must leave room for its Head CAS.
                    Some(
                        audit_head_cas_physical_floor(
                            self.mounted().anchor().committed_capacity_bytes,
                        )
                        .unwrap_or_else(|| fail_after_ready()),
                    )
                } else {
                    None
                }
            } else {
                // Non-Audit generations preserve the next complete Audit ObjectPut and CAS.
                Some(
                    audit_batch_physical_floor(self.mounted().anchor().committed_capacity_bytes)
                        .unwrap_or_else(|| fail_after_ready()),
                )
            };
            #[cfg(not(feature = "m1-boot"))]
            let audit_floor = None;
            let mut remaining_storage_invocations = RuntimeStorageBudget {
                remaining,
                own_guard: reply,
                audit_floor,
            };
            let result = match self.dispatch(
                request,
                domain,
                envelope.deadline,
                &mut remaining_storage_invocations,
            ) {
                Ok(result) => result,
                Err(status) => RawStoreServiceReply::failure(request.operation(), status)
                    .unwrap_or_else(|| fail_after_ready()),
            };
            commit_raw_store_reply(reply, result);
        }
    }
}

/// Look up one exact current Object entry without retaining a path.  The object tree's closed
/// range is authoritative for absence; no caller-provided generation or result enters this fact.
#[cfg(target_os = "scriptos")]
fn lookup_current_object_exact(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    object_id: [u8; 32],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<Option<RawStoreWalkedObjectEntry>, RawStoreRuntimeError> {
    let relation = mounted.ref_relation_closure();
    let object_root = relation.object_root();
    let tree = match mounted.current_object_tree_closure() {
        Some(tree) => {
            if object_root == RawStoreRootPair::EMPTY
                || tree.root_offset() != object_root.offset()
                || tree.root_digest() != object_root.digest()
            {
                return Err(RawStoreRuntimeError::Fatal);
            }
            tree
        }
        None if object_root == RawStoreRootPair::EMPTY => return Ok(None),
        None => return Err(RawStoreRuntimeError::Fatal),
    };
    let mut lookup = match RawStoreObjectLookupVerifier::new(
        tree,
        object_id,
        mounted.anchor().committed_capacity_bytes,
    ) {
        Ok(lookup) => lookup,
        Err(RawStoreFormatError::TreeLookupNotFound) => return Ok(None),
        Err(_) => return Err(RawStoreRuntimeError::Fatal),
    };
    loop {
        let request = match lookup.next_request() {
            Ok(Some(request)) => request,
            Ok(None) => return Err(RawStoreRuntimeError::Fatal),
            Err(_) => return Err(RawStoreRuntimeError::Fatal),
        };
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        )?;
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the lookup consumes the page before another invocation can overwrite it.
        match lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
            Ok(Some(object)) => return Ok(Some(object)),
            Ok(None) => {}
            Err(RawStoreFormatError::TreeLookupNotFound) => return Ok(None),
            Err(_) => return Err(RawStoreRuntimeError::Fatal),
        }
    }
}

/// Drive the shape's authenticated left-boundary verifier until it returns its first-key fact.
/// Empty/unchanged boundaries require no read at all; every requested page otherwise comes from
/// the verifier and is consumed before the shared read mapping is reused.
#[cfg(target_os = "scriptos")]
fn walk_ref_left_boundary(
    shape: &RawStoreRefCowShape<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<Option<RawStoreRefLeftBoundaryFact>, RawStoreRuntimeError> {
    let Some(mut verifier) = shape
        .begin_left_boundary_verification()
        .map_err(|_| RawStoreRuntimeError::Fatal)?
    else {
        return Ok(None);
    };
    let mut fact = None;
    loop {
        let Some(request) = verifier
            .next_request()
            .map_err(|_| RawStoreRuntimeError::Fatal)?
        else {
            break;
        };
        if let Err(error) = read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        ) {
            drop(verifier);
            return Err(error);
        }
        // SAFETY: the terminal block result restored this sole thread's exact owner mapping;
        // the verifier consumes the page before another invocation can overwrite it.
        match verifier.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] }) {
            Ok(Some(found)) => {
                if fact.replace(found).is_some() {
                    drop(verifier);
                    return Err(RawStoreRuntimeError::Fatal);
                }
            }
            Ok(None) => {}
            Err(_) => {
                drop(verifier);
                return Err(RawStoreRuntimeError::Fatal);
            }
        }
    }
    fact.ok_or(RawStoreRuntimeError::Fatal).map(Some)
}

#[cfg(target_os = "scriptos")]
fn walk_object_put_object<'path>(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    intent: RawStoreObjectPutIntent,
    path: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreObjectPutObjectMatch<'path>, RawStoreRuntimeError> {
    let mut verifier = match mounted.begin_object_put_object_match(intent, path) {
        Ok(verifier) => verifier,
        Err(_) => return Err(RawStoreRuntimeError::Fatal),
    };
    loop {
        let request = match verifier.next_request() {
            Ok(request) => request,
            Err(_) => {
                drop(verifier);
                return Err(RawStoreRuntimeError::Fatal);
            }
        };
        let Some(request) = request else {
            break;
        };
        if let Err(error) = read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        ) {
            drop(verifier);
            return Err(error);
        }
        // SAFETY: this single-threaded owner consumes the terminally returned page before the
        // next block invocation can reuse the exact read-buffer projection.
        if verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .is_err()
        {
            drop(verifier);
            return Err(RawStoreRuntimeError::Fatal);
        }
    }
    match verifier.finish() {
        Ok(matched) => Ok(matched),
        Err(_) => Err(RawStoreRuntimeError::Fatal),
    }
}

/// Descend the admitted Ref tree for the exact ObjectPut internal domain claim.
#[cfg(target_os = "scriptos")]
fn walk_object_put_claim<'path>(
    mounted: &RawStoreAdmittedGeneration<'_>,
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    intent: RawStoreObjectPutIntent,
    path: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreObjectPutClaimMatch<'path>, RawStoreRuntimeError> {
    let mut verifier = match mounted.begin_object_put_claim_match(intent, path) {
        Ok(verifier) => verifier,
        Err(_) => return Err(RawStoreRuntimeError::Fatal),
    };
    loop {
        let request = match verifier.next_request() {
            Ok(request) => request,
            Err(_) => {
                drop(verifier);
                return Err(RawStoreRuntimeError::Fatal);
            }
        };
        let Some(request) = request else {
            break;
        };
        if let Err(error) = read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            1,
            deadline,
            remaining_storage_invocations,
        ) {
            drop(verifier);
            return Err(error);
        }
        // SAFETY: this single-threaded owner consumes the terminally returned page before the
        // next block invocation can reuse the exact read-buffer projection.
        if verifier
            .consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })
            .is_err()
        {
            drop(verifier);
            return Err(RawStoreRuntimeError::Fatal);
        }
    }
    match verifier.finish() {
        Ok(matched) => Ok(matched),
        Err(_) => Err(RawStoreRuntimeError::Fatal),
    }
}

/// Verify the complete immutable record attached to an authenticated Object leaf.  The header
/// is copied to the write buffer because payload reads deliberately reuse the read buffer.
#[cfg(target_os = "scriptos")]
fn verify_existing_object_record(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    committed_capacity: u64,
    object: RawStoreWalkedObjectEntry,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<RawStoreObjectClosure, RawStoreRuntimeError> {
    read_runtime_pages_core(
        geometry,
        read_buffer,
        object.header_offset(),
        1,
        deadline,
        remaining_storage_invocations,
    )?;
    // SAFETY: no write-side block invocation is live.  The complete header must remain stable
    // while the following payload reads serially reuse the read-buffer mapping.
    unsafe {
        (&mut (*BLOCK_WRITE_BUFFER.0.get())[0]).copy_from_slice(&(*BLOCK_READ_BUFFER.0.get())[0])
    };
    // SAFETY: the owner keeps BLOCK_WRITE_BUFFER private and does not issue a write while this
    // verifier borrows the authenticated header.
    let header = RawStoreObjectHeaderView::parse(
        unsafe { &(*BLOCK_WRITE_BUFFER.0.get())[0] },
        committed_capacity,
    )
    .map_err(|_| RawStoreRuntimeError::Fatal)?;
    if header.self_offset() != object.header_offset()
        || header.page_digest() != object.header_digest()
        || header.object_id() != object.object_id()
        || header.payload_bytes() != object.payload_bytes()
        || header.record_pages() != object.record_pages()
    {
        return Err(RawStoreRuntimeError::Fatal);
    }
    let mut remaining_pages = header.payload_page_count() as usize;
    let mut verifier = RawStoreObjectRecordVerifier::new(header);
    while let Some(request) = verifier.next_request() {
        let pages = remaining_pages.min(RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize);
        read_runtime_pages_core(
            geometry,
            read_buffer,
            request.offset(),
            pages,
            deadline,
            remaining_storage_invocations,
        )?;
        for index in 0..pages {
            // SAFETY: this exact terminally returned range stays owned until every page is
            // consumed; no Rust page reference spans the next Block invocation.
            verifier
                .consume(
                    request.offset() + index as u64 * RAW_STORE_PAGE_BYTES as u64,
                    unsafe { &(*BLOCK_READ_BUFFER.0.get())[index] },
                )
                .map_err(|_| RawStoreRuntimeError::Fatal)?;
        }
        remaining_pages -= pages;
    }
    verifier.finish().map_err(|_| RawStoreRuntimeError::Fatal)
}

#[cfg(target_os = "scriptos")]
impl Drop for RawStoreServiceOwner<'_, '_, '_, '_> {
    fn drop(&mut self) {
        self.streams.scrub();
        self.transfer_scratch.fill(0);
        self.mutation_scratch.scrub();
    }
}

#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
fn commit_new_object_put<
    'ledger,
    'pages,
    'object_path,
    'claim_path,
    'receipt,
    'object_pages,
    'ref_pages,
>(
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    receipt_path: RawStoreReceiptCowPath<'receipt>,
    authorized: RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path>,
    ticket: RawStoreObjectPutCommitTicket,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    allocation: &'receipt mut [RawStoreAllocationAuthoringPage],
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
    object_pages: &'object_pages mut [RawStoreObjectAuthoringPage],
    ref_pages: &'ref_pages mut [RawStoreRefAuthoringPage],
) -> RawStoreCommitOutcome<(RawStoreObjectPutCommitTicket, RawStoreCommitDisposition)> {
    let Some(mounted) = mounted_slot.as_ref() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        drop(authorized);
        return RawStoreCommitOutcome::Fatal;
    };
    let (receipt, reference) = match prepare_new_object_put_layouts(
        mounted,
        receipt_path,
        authorized,
        receipt_pages,
        object_pages,
        ref_pages,
    ) {
        Ok(layouts) => layouts,
        Err(RawStoreRuntimeError::Provider(status)) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Provider {
                status,
                context: (ticket, RawStoreCommitDisposition::New),
            };
        }
        Err(RawStoreRuntimeError::Fatal) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    let Some(mounted) = mounted_slot.take() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        return RawStoreCommitOutcome::Fatal;
    };
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    let plan = match mounted.plan_object_put_new(receipt, reference, allocation) {
        Ok(v) => v,
        Err(failure) => {
            let error = failure.error();
            let mounted = failure.recover_before_device_effect();
            if mounted_slot.is_some() {
                drop(mounted);
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
            *mounted_slot = Some(mounted);
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return if error == RawStoreFormatError::InvalidAllocationCursor {
                RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context: (ticket, RawStoreCommitDisposition::New),
                }
            } else {
                RawStoreCommitOutcome::Fatal
            };
        }
    };
    let outcome = commit_runtime_generation_plan(
        geometry,
        write_buffer,
        plan,
        (ticket, RawStoreCommitDisposition::New),
        deadline,
        remaining_storage_invocations,
        mounted_slot,
        |plan| plan.recover_before_device_effect(),
        |plan, page| plan.promote_after_durable(page),
    );
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    outcome
}

#[cfg(target_os = "scriptos")]
// Release intermediate COW layouts before consuming the admitted owner into a durable plan.
#[inline(never)]
fn prepare_new_object_put_layouts<
    'ledger,
    'pages,
    'object_path,
    'claim_path,
    'receipt,
    'object_pages,
    'ref_pages,
>(
    mounted: &RawStoreAdmittedGeneration<'ledger>,
    receipt_path: RawStoreReceiptCowPath<'receipt>,
    authorized: RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path>,
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
    object_pages: &'object_pages mut [RawStoreObjectAuthoringPage],
    ref_pages: &'ref_pages mut [RawStoreRefAuthoringPage],
) -> Result<
    (
        RawStoreReceiptCowLayout<'receipt, 'receipt>,
        RawStoreObjectPutNewRefCowLayout<
            'pages,
            'object_path,
            'claim_path,
            'object_pages,
            'ref_pages,
        >,
    ),
    RawStoreRuntimeError,
> {
    let shape = match receipt_path.plan_terminal(RawStoreMutationTerminal::ObjectPutNew) {
        Ok(shape) => shape,
        Err(_) => {
            drop(authorized);
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    let receipt = match mounted.layout_receipt_cow(shape, receipt_pages) {
        Ok(v) => v,
        Err(RawStoreFormatError::InvalidAllocationCursor) => {
            drop(authorized);
            return Err(RawStoreRuntimeError::Provider(
                RawStoreProviderStatus::ResourceExhausted,
            ));
        }
        Err(_) => {
            drop(authorized);
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    let record = match mounted.layout_object_put_new_record(&receipt, authorized) {
        Ok(v) => v,
        Err(RawStoreFormatError::InvalidAllocationCursor) => {
            return Err(RawStoreRuntimeError::Provider(
                RawStoreProviderStatus::ResourceExhausted,
            ));
        }
        Err(_) => {
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    let object_shape = match record.plan_object_cow_shape() {
        Ok(v) => v,
        Err(_) => {
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    let object =
        match mounted.layout_object_put_new_object_cow(&receipt, object_shape, object_pages) {
            Ok(v) => v,
            Err(RawStoreFormatError::InvalidAllocationCursor) => {
                return Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted,
                ));
            }
            Err(_) => {
                return Err(RawStoreRuntimeError::Fatal);
            }
        };
    let ref_shape = match object.plan_ref_cow_shape() {
        Ok(v) => v,
        Err(_) => {
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    let reference = match mounted.layout_object_put_new_ref_cow(&receipt, ref_shape, ref_pages) {
        Ok(v) => v,
        Err(RawStoreFormatError::InvalidAllocationCursor) => {
            return Err(RawStoreRuntimeError::Provider(
                RawStoreProviderStatus::ResourceExhausted,
            ));
        }
        Err(_) => {
            return Err(RawStoreRuntimeError::Fatal);
        }
    };
    Ok((receipt, reference))
}

#[cfg(target_os = "scriptos")]
fn commit_existing_claim_fields<'ledger, 'pages, 'path, 'receipt>(
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    receipt_path: RawStoreReceiptCowPath<'path>,
    authorized: RawStoreAuthorizedObjectPutDeduplicated<'pages>,
    ticket: RawStoreObjectPutCommitTicket,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    allocation: &'receipt mut [RawStoreAllocationAuthoringPage],
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
) -> RawStoreCommitOutcome<(RawStoreObjectPutCommitTicket, RawStoreCommitDisposition)> {
    let shape = match receipt_path.plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated) {
        Ok(shape) => shape,
        Err(_) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            drop(authorized);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    let receipt = {
        let Some(mounted) = mounted_slot.as_ref() else {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            drop(authorized);
            return RawStoreCommitOutcome::Fatal;
        };
        match mounted.layout_receipt_cow(shape, receipt_pages) {
            Ok(receipt) => receipt,
            Err(RawStoreFormatError::InvalidAllocationCursor) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                drop(authorized);
                return RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context: (ticket, RawStoreCommitDisposition::Deduplicated),
                };
            }
            Err(_) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                drop(authorized);
                return RawStoreCommitOutcome::Fatal;
            }
        }
    };

    let Some(mounted) = mounted_slot.take() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        drop(authorized);
        return RawStoreCommitOutcome::Fatal;
    };
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    let plan = match mounted.plan_object_put_deduplicated(receipt, authorized, allocation) {
        Ok(plan) => plan,
        Err(failure) => {
            let error = failure.error();
            let mounted = failure.recover_before_device_effect();
            if mounted_slot.is_some() {
                drop(mounted);
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
            *mounted_slot = Some(mounted);
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            if error == RawStoreFormatError::InvalidAllocationCursor {
                return RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context: (ticket, RawStoreCommitDisposition::Deduplicated),
                };
            }
            return RawStoreCommitOutcome::Fatal;
        }
    };

    let outcome = commit_runtime_generation_plan(
        geometry,
        write_buffer,
        plan,
        (ticket, RawStoreCommitDisposition::Deduplicated),
        deadline,
        remaining_storage_invocations,
        mounted_slot,
        |plan| plan.recover_before_device_effect(),
        |plan, page| plan.promote_after_durable(page),
    );
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    outcome
}

#[cfg(target_os = "scriptos")]
fn commit_runtime_generation_plan<'ledger, P, C, R, M>(
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    plan: P,
    context: C,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    recover: R,
    promote: M,
) -> RawStoreCommitOutcome<C>
where
    P: RawStoreDurableGenerationPlan,
    R: FnOnce(P) -> RawStoreAdmittedGeneration<'ledger>,
    M: FnOnce(
        P,
        &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAdmittedGeneration<'ledger>, RawStoreFormatError>,
{
    match commit_generation_plan(
        geometry,
        write_buffer,
        &plan,
        CommitGenerationMode::Runtime {
            deadline,
            remaining_storage_invocations,
        },
    ) {
        Ok(()) => {}
        Err(RawStoreRuntimeError::Provider(status)) => {
            let mounted = recover(plan);
            if mounted_slot.is_some() {
                drop(mounted);
                return RawStoreCommitOutcome::Fatal;
            }
            *mounted_slot = Some(mounted);
            return RawStoreCommitOutcome::Provider { status, context };
        }
        Err(RawStoreRuntimeError::Fatal) => {
            drop(plan);
            return RawStoreCommitOutcome::Fatal;
        }
    }
    // SAFETY: both Flushes and all Write invocation cleanup succeeded. The sole owner can now
    // reuse its returned mapping as scratch; promotion reconstructs bytes from the plan itself.
    let mounted = match promote(plan, unsafe { &mut (*BLOCK_WRITE_BUFFER.0.get())[0] }) {
        Ok(v) => v,
        Err(_) => return RawStoreCommitOutcome::Fatal,
    };
    if mounted_slot.is_some() {
        drop(mounted);
        return RawStoreCommitOutcome::Fatal;
    }
    let generation = mounted.anchor().anchor_generation;
    *mounted_slot = Some(mounted);
    RawStoreCommitOutcome::Durable {
        generation,
        context,
    }
}

#[cfg(target_os = "scriptos")]
fn commit_terminal_failure<'ledger, 'path, 'receipt, 'allocation>(
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    receipt_path: RawStoreReceiptCowPath<'path>,
    terminal: RawStoreMutationTerminal,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    allocation: &'allocation mut [RawStoreAllocationAuthoringPage],
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
) -> RawStoreCommitOutcome<RawStoreMutationTerminal> {
    let shape = match receipt_path.plan_terminal(terminal) {
        Ok(shape) => shape,
        Err(_) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    let receipt = {
        let Some(mounted) = mounted_slot.as_ref() else {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        };
        match mounted.layout_receipt_cow(shape, receipt_pages) {
            Ok(receipt) => receipt,
            Err(RawStoreFormatError::InvalidAllocationCursor) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context: terminal,
                };
            }
            Err(_) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
        }
    };
    let Some(mounted) = mounted_slot.take() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        return RawStoreCommitOutcome::Fatal;
    };
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    let plan = match mounted.plan_terminal_failure(receipt, allocation) {
        Ok(plan) => plan,
        Err(failure) => {
            let error = failure.error();
            let mounted = failure.recover_before_device_effect();
            if mounted_slot.is_some() {
                drop(mounted);
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
            *mounted_slot = Some(mounted);
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return if error == RawStoreFormatError::InvalidAllocationCursor {
                RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context: terminal,
                }
            } else {
                RawStoreCommitOutcome::Fatal
            };
        }
    };
    let outcome = commit_runtime_generation_plan(
        geometry,
        write_buffer,
        plan,
        terminal,
        deadline,
        remaining_storage_invocations,
        mounted_slot,
        |plan| plan.recover_before_device_effect(),
        |plan, page| plan.promote_after_durable(page),
    );
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    outcome
}

#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
fn commit_ref_mutation<'ledger, 'path, 'receipt, 'ref_pages, C>(
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    receipt_path: RawStoreReceiptCowPath<'path>,
    ref_shape: RawStoreRefCowShape<'path>,
    terminal: RawStoreMutationTerminal,
    context: C,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    allocation: &'receipt mut [RawStoreAllocationAuthoringPage],
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
    ref_pages: &'ref_pages mut [RawStoreRefAuthoringPage],
    read_buffer: RawHandle,
) -> RawStoreCommitOutcome<C> {
    let shape = match receipt_path.plan_terminal(terminal) {
        Ok(shape) => shape,
        Err(_) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    let Some(mounted) = mounted_slot.as_ref() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        return RawStoreCommitOutcome::Fatal;
    };
    let receipt = match mounted.layout_receipt_cow(shape, receipt_pages) {
        Ok(v) => v,
        Err(RawStoreFormatError::InvalidAllocationCursor) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Provider {
                status: RawStoreProviderStatus::ResourceExhausted,
                context,
            };
        }
        Err(_) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    let left_boundary = match walk_ref_left_boundary(
        &ref_shape,
        geometry,
        read_buffer,
        deadline,
        remaining_storage_invocations,
    ) {
        Ok(fact) => fact,
        Err(RawStoreRuntimeError::Provider(status)) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Provider { status, context };
        }
        Err(RawStoreRuntimeError::Fatal) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            fail_after_ready()
        }
    };
    let reference =
        match mounted.layout_ref_cow_after_receipt(&receipt, ref_shape, left_boundary, ref_pages) {
            Ok(v) => v,
            Err(RawStoreFormatError::InvalidAllocationCursor) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context,
                };
            }
            Err(_) => {
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
        };
    let Some(mounted) = mounted_slot.take() else {
        allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
        return RawStoreCommitOutcome::Fatal;
    };
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    let plan = match mounted.plan_ref_mutation(receipt, reference, allocation) {
        Ok(v) => v,
        Err(failure) => {
            let error = failure.error();
            let mounted = failure.recover_before_device_effect();
            if mounted_slot.is_some() {
                drop(mounted);
                allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
                return RawStoreCommitOutcome::Fatal;
            }
            *mounted_slot = Some(mounted);
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return if error == RawStoreFormatError::InvalidAllocationCursor {
                RawStoreCommitOutcome::Provider {
                    status: RawStoreProviderStatus::ResourceExhausted,
                    context,
                }
            } else {
                RawStoreCommitOutcome::Fatal
            };
        }
    };
    let outcome = commit_runtime_generation_plan(
        geometry,
        write_buffer,
        plan,
        context,
        deadline,
        remaining_storage_invocations,
        mounted_slot,
        |plan| plan.recover_before_device_effect(),
        |plan, page| plan.promote_after_durable(page),
    );
    allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
    outcome
}

#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
fn commit_existing_claim_insert<'ledger, 'path, 'receipt, 'ref_pages>(
    mounted_slot: &mut Option<RawStoreAdmittedGeneration<'ledger>>,
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    receipt_path: RawStoreReceiptCowPath<'path>,
    authorized: RawStoreAuthorizedObjectPutClaimInsert<'path>,
    ticket: RawStoreObjectPutCommitTicket,
    read_buffer: RawHandle,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
    allocation: &'receipt mut [RawStoreAllocationAuthoringPage],
    receipt_pages: &'receipt mut [RawStoreReceiptAuthoringPage],
    ref_pages: &'ref_pages mut [RawStoreRefAuthoringPage],
) -> RawStoreCommitOutcome<(RawStoreObjectPutCommitTicket, RawStoreCommitDisposition)> {
    let ref_shape = match authorized.plan_shape() {
        Ok(shape) => shape,
        Err(_) => {
            allocation.fill(RawStoreAllocationAuthoringPage::EMPTY);
            return RawStoreCommitOutcome::Fatal;
        }
    };
    commit_ref_mutation(
        mounted_slot,
        geometry,
        write_buffer,
        receipt_path,
        ref_shape,
        RawStoreMutationTerminal::ObjectPutDeduplicated,
        (ticket, RawStoreCommitDisposition::Deduplicated),
        deadline,
        remaining_storage_invocations,
        allocation,
        receipt_pages,
        ref_pages,
        read_buffer,
    )
}

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.read"]
static BLOCK_READ_BUFFER: RawStoreBlockBuffer = RawStoreBlockBuffer(UnsafeCell::new(
    [[0; PAGE_BYTES]; RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize],
));

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.write"]
static BLOCK_WRITE_BUFFER: RawStoreBlockBuffer = RawStoreBlockBuffer(UnsafeCell::new(
    [[0; PAGE_BYTES]; RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize],
));

#[cfg(target_os = "scriptos")]
static RESULT_BYTES: SyncCell<[u8; INVOCATION_RESULT_ENVELOPE_MAX_BYTES]> =
    SyncCell::new([0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES]);

#[cfg(target_os = "scriptos")]
static RECEIVE_BYTES: SyncCell<[u8; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES]> =
    SyncCell::new([0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES]);

#[cfg(target_os = "scriptos")]
static CONTROL_BYTES: SyncCell<[u8; BLOCK_BUFFER_DESCRIPTOR_BYTES]> =
    SyncCell::new([0; BLOCK_BUFFER_DESCRIPTOR_BYTES]);

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.scratch"]
static TRANSFER_SCRATCH: PeerTransferWindow =
    PeerTransferWindow(UnsafeCell::new([0; TRANSFER_SCRATCH_BYTES]));

#[cfg(target_os = "scriptos")]
static TREE_WALKER: SingleThreadState<RawStoreTreeClosureVerifier> =
    SingleThreadState(UnsafeCell::new(RawStoreTreeClosureVerifier::new()));

#[cfg(target_os = "scriptos")]
static SECONDARY_TREE_WALKER: SingleThreadState<RawStoreTreeClosureVerifier> =
    SingleThreadState(UnsafeCell::new(RawStoreTreeClosureVerifier::new()));

#[cfg(target_os = "scriptos")]
static SEGMENT_LEDGER: SingleThreadState<
    [RawStoreSegmentPageLedger; RAW_STORE_MOUNT_MAX_SEGMENT_COUNT],
> = SingleThreadState(UnsafeCell::new(
    [RawStoreSegmentPageLedger::EMPTY; RAW_STORE_MOUNT_MAX_SEGMENT_COUNT],
));

#[cfg(target_os = "scriptos")]
static ALLOCATION_AUTHORING: SingleThreadState<
    [RawStoreAllocationAuthoringPage; RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES],
> = SingleThreadState(UnsafeCell::new(
    [RawStoreAllocationAuthoringPage::EMPTY; RAW_STORE_MOUNT_MAX_ALLOCATION_AUTHORING_PAGES],
));

#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.scratch"]
static MUTATION_SCRATCH: SingleThreadState<MaybeUninit<RawStoreMutationScratch>> =
    SingleThreadState(UnsafeCell::new(MaybeUninit::uninit()));

// Same sole service owner, with its bounded metadata stored in the existing Secret region.
// MaybeUninit is written once by successful owner construction; owner Drop scrubs the table.
#[cfg(target_os = "scriptos")]
#[link_section = ".scriptos.raw_store.scratch"]
static STREAM_STORAGE: SingleThreadState<
    MaybeUninit<RawStoreObjectPutStreamTable<RUNTIME_STAGING_SLOTS>>,
> = SingleThreadState(UnsafeCell::new(MaybeUninit::uninit()));

// Provider-private, wired payload storage. It shares the existing Secret scratch PT_LOAD but
// has exact linker bounds so the producer can verify the selected 256/576-page contract.
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
#[link_section = ".scriptos.raw_store.staging"]
static OBJECT_PUT_STAGING: SingleThreadState<
    [[u8; PAGE_BYTES]; RUNTIME_STAGING_PAGE_COUNT as usize],
> = SingleThreadState(UnsafeCell::new(
    [[0; PAGE_BYTES]; RUNTIME_STAGING_PAGE_COUNT as usize],
));

#[cfg(target_os = "scriptos")]
const _: () = assert!(
    core::mem::size_of::<RawStoreSegmentPageLedger>() == RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES
);

#[cfg(target_os = "scriptos")]
runtime_native::scriptos_native_entry!(raw_store_main);

#[cfg(target_os = "scriptos")]
fn raw_store_main(context: StartupContext<'static>) -> ! {
    let status = initialize_raw_store(context).publish_ready_and_serve();
    fail_before_ready(RawStoreBootstrapFailureStage::Ready, status)
}

#[cfg(target_os = "scriptos")]
// Mount/boot-session temporaries end before the long-lived request loop begins.
#[inline(never)]
fn initialize_raw_store(
    context: StartupContext<'static>,
) -> RawStoreServiceOwner<'static, 'static, 'static, 'static> {
    let data = context.data();
    let header = data.header();
    if header.entry_contract != RAW_STORE_ENTRY_CONTRACT_ID
        || header.argv_count != 0
        || header.environment != StartupEnvironment::NoEnvironment
        || (!cfg!(feature = "m1-boot") && data.require_absent_provisioning().is_err())
    {
        fail_before_ready(
            RawStoreBootstrapFailureStage::EntryContract,
            KernelStatus::AbiRevisionMismatch,
        );
    }
    #[cfg(feature = "m1-boot")]
    let ordinary_callers = match data.provisioning_region() {
        Ok(None) => None,
        Ok(Some(region))
            if region.kind == shared::startup_abi::STARTUP_PROVISIONING_KIND_SERVICE =>
        {
            Some(
                shared::raw_store_caller_bindings::CallerBindings::parse(region.bytes)
                    .unwrap_or_else(|| {
                        fail_before_ready(
                            RawStoreBootstrapFailureStage::EntryContract,
                            KernelStatus::InvalidDescriptor,
                        )
                    }),
            )
        }
        _ => fail_before_ready(
            RawStoreBootstrapFailureStage::EntryContract,
            KernelStatus::InvalidDescriptor,
        ),
    };
    let _ = now().unwrap_or_else(|error| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let boot_context = describe_boot_context();
    if boot_context.root_role() != RUNTIME_ROOT_ROLE {
        fail_before_ready(
            RawStoreBootstrapFailureStage::EntryContract,
            KernelStatus::OperationDenied,
        );
    }

    let read_request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: request_id(1),
        profile_key: RAW_STORE_BLOCK_READ_PROFILE_KEY,
    };
    let read_buffer = acquire_bulk_buffer(
        read_request,
        BLOCK_READ_BUFFER.0.get() as u64,
        RawStoreBootstrapFailureStage::ReadBuffer,
    );

    let write_request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: request_id(2),
        profile_key: RAW_STORE_BLOCK_WRITE_PROFILE_KEY,
    };
    let write_buffer = acquire_bulk_buffer(
        write_request,
        BLOCK_WRITE_BUFFER.0.get() as u64,
        RawStoreBootstrapFailureStage::WriteBuffer,
    );

    let namespace = describe_namespace();
    let capacity_blocks = namespace.normal_capacity_blocks().unwrap_or_else(|| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::BlockNamespace,
            block_provider_failure_status(namespace.status()),
        )
    });
    let logical_block_bytes = namespace.logical_block_bytes().unwrap_or_else(|| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::BlockNamespace,
            KernelStatus::AbiRevisionMismatch,
        )
    });
    let geometry = RawStoreGeometry::from_blocks(capacity_blocks, logical_block_bytes)
        .unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::BlockNamespace,
                KernelStatus::InvalidDescriptor,
            )
        });

    let admitted = verify_mount(geometry, read_buffer);
    let mounted = commit_boot_session(geometry, write_buffer, admitted);
    #[cfg(not(feature = "c4-memory-import"))]
    let staging_pages: &'static mut [[u8; PAGE_BYTES]] = &mut [];
    // SAFETY: the declared Secret range belongs only to this root; the arena retains its only
    // mutable borrow and scrubs it on construction and Drop. No client receives this mapping.
    #[cfg(feature = "c4-memory-import")]
    let staging_pages: &mut [[u8; PAGE_BYTES]] = unsafe { &mut *OBJECT_PUT_STAGING.0.get() };
    // SAFETY: this Secret scratch is private to the same sole root thread. The service owner keeps
    // the only mutable reference and scrubs it before releasing the owner.
    let transfer_scratch = unsafe { &mut *TRANSFER_SCRATCH.0.get() };
    // SAFETY: initialization is performed exactly once after entry validation and before any
    // mutation scratch access; the owner then retains the only mutable reference.
    let mutation_scratch = unsafe {
        let slot = &mut *MUTATION_SCRATCH.0.get();
        slot.write(RawStoreMutationScratch::new());
        slot.assume_init_mut()
    };
    let mut owner = RawStoreServiceOwner::new(
        boot_context,
        geometry,
        read_buffer,
        write_buffer,
        mounted,
        staging_pages,
        transfer_scratch,
        mutation_scratch,
        // SAFETY: entry runs once, and the service retains the sole initialized table borrow.
        unsafe { &mut *STREAM_STORAGE.0.get() },
    )
    .unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Ready,
            KernelStatus::InvalidDescriptor,
        )
    });
    #[cfg(feature = "m1-boot")]
    {
        owner.ordinary_callers = ordinary_callers;
    }
    owner
}

#[cfg(target_os = "scriptos")]
// Keep mount-local pages and verifier state out of the entry and durable-plan frames.
#[inline(never)]
fn verify_mount(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
) -> RawStoreAdmittedGeneration<'static> {
    let mut anchor_a = [0; RAW_STORE_PAGE_BYTES];
    read_page(
        geometry,
        read_buffer,
        RAW_STORE_ANCHOR_A_OFFSET,
        &mut anchor_a,
        RawStoreBootstrapFailureStage::AnchorRead,
    );
    let mut anchor_b = [0; RAW_STORE_PAGE_BYTES];
    read_page(
        geometry,
        read_buffer,
        RAW_STORE_ANCHOR_B_OFFSET,
        &mut anchor_b,
        RawStoreBootstrapFailureStage::AnchorRead,
    );
    let selection = select_newest_anchor(&anchor_a, &anchor_b, geometry).unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::AnchorSelection,
            KernelStatus::InvalidDescriptor,
        )
    });

    let mut reserved = RawStoreReservedPrefixVerifier::new();
    let mut offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
    while offset < RAW_STORE_ARENA_OFFSET {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            offset,
            RawStoreBootstrapFailureStage::ReservedPrefixRead,
        );
        // SAFETY: the successful terminal block reply returned WriteTransferred custody and the
        // exact owner mapping before this sole root thread observes the full page.
        let page = unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] };
        reserved.observe(offset, page).unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::ReservedPrefix,
                KernelStatus::InvalidDescriptor,
            )
        });
        offset = offset
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .unwrap_or_else(|| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::ReservedPrefix,
                    KernelStatus::ResourceExhausted,
                )
            });
    }
    reserved.finish().unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::ReservedPrefix,
            KernelStatus::InvalidDescriptor,
        )
    });

    if selection.anchor().committed_capacity_bytes > RAW_STORE_MOUNT_MAX_COMMITTED_CAPACITY_BYTES {
        fail_before_ready(
            RawStoreBootstrapFailureStage::MountScratch,
            KernelStatus::ResourceExhausted,
        );
    }
    let mut physical = verify_allocation_inventory(geometry, read_buffer, selection)
        .unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::AllocationClosure,
                KernelStatus::InvalidDescriptor,
            )
        });

    if selection.anchor().last_transaction_offset == 0 {
        physical.finish_formatter().unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::PhysicalClosure,
                KernelStatus::InvalidDescriptor,
            )
        })
    } else {
        let mut transaction_page = [0; RAW_STORE_PAGE_BYTES];
        read_page(
            geometry,
            read_buffer,
            selection.anchor().last_transaction_offset,
            &mut transaction_page,
            RawStoreBootstrapFailureStage::TransactionRead,
        );
        let selected_anchor_page = if selection.active_index() == 0 {
            &anchor_a[..]
        } else {
            &anchor_b[..]
        };
        let selected =
            bind_selected_raw_store_transaction(selection, selected_anchor_page, &transaction_page)
                .unwrap_or_else(|_| {
                    fail_before_ready(
                        RawStoreBootstrapFailureStage::TransactionBinding,
                        KernelStatus::InvalidDescriptor,
                    )
                });
        physical
            .observe_selected_transaction(selected)
            .unwrap_or_else(|_| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::TransactionBinding,
                    KernelStatus::InvalidDescriptor,
                )
            });
        let base_allocation = selected
            .transaction()
            .base_root(RawStoreTreeKind::Allocation);
        let current_allocation = selected
            .transaction()
            .proposed_root(RawStoreTreeKind::Allocation);
        if !base_allocation.is_empty() && base_allocation != current_allocation {
            verify_one_tree(
                geometry,
                read_buffer,
                RawStoreTreeKind::Allocation,
                base_allocation,
                selection.anchor().committed_capacity_bytes,
                &mut physical,
            )
            .unwrap_or_else(|_| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::TreeClosure,
                    KernelStatus::InvalidDescriptor,
                )
            });
        }
        let current_object_tree =
            verify_object_closure(geometry, read_buffer, selected, &mut physical).unwrap_or_else(
                |_| {
                    fail_before_ready(
                        RawStoreBootstrapFailureStage::ObjectClosure,
                        KernelStatus::InvalidDescriptor,
                    )
                },
            );
        verify_ref_relations(
            geometry,
            read_buffer,
            selected,
            current_object_tree,
            &mut physical,
        )
        .unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::RelationClosure,
                KernelStatus::InvalidDescriptor,
            )
        });
        verify_receipt_relation(geometry, read_buffer, selected, &mut physical).unwrap_or_else(
            |_| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::RelationClosure,
                    KernelStatus::InvalidDescriptor,
                )
            },
        );
        verify_physical_generation(geometry, read_buffer, selected, physical).unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::PhysicalClosure,
                KernelStatus::InvalidDescriptor,
            )
        })
    }
}

#[cfg(target_os = "scriptos")]
// Keep durable-plan construction and promotion out of the long-lived service entry frame.
#[inline(never)]
fn commit_boot_session(
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    admitted: RawStoreAdmittedGeneration<'static>,
) -> RawStoreAdmittedGeneration<'static> {
    // SAFETY: the admitted-generation owner still holds the only pre-Ready borrow of the segment
    // ledger. This distinct metadata scratch is likewise private to the sole root thread.
    let authoring = unsafe { &mut *ALLOCATION_AUTHORING.0.get() };
    let plan = admitted.plan_boot_session(authoring).unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::SessionPlan,
            KernelStatus::InvalidDescriptor,
        )
    });
    commit_generation_plan(
        geometry,
        write_buffer,
        &plan,
        CommitGenerationMode::Bootstrap,
    )
    .unwrap_or_else(|_| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::SessionPlan,
            KernelStatus::InvalidDescriptor,
        )
    });
    // SAFETY: the second Flush is complete and no Block invocation retains the owner buffer.
    plan.promote_after_durable(unsafe { &mut (*BLOCK_WRITE_BUFFER.0.get())[0] })
        .unwrap_or_else(|_| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::OwnerPromotion,
                KernelStatus::InvalidDescriptor,
            )
        })
}

#[cfg(target_os = "scriptos")]
fn describe_boot_context() -> shared::kernel_abi::ProcessBootContextObservation {
    let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let call = TrapCall::process_describe_boot_context(raw_store_process_self_handle(), deadline)
        .unwrap_or_else(|status| {
            fail_before_ready(RawStoreBootstrapFailureStage::EntryContract, status)
        });
    unsafe { invoke(call) }
        .and_then(process_boot_context_from_call_success)
        .unwrap_or_else(|error| {
            fail_before_ready(
                RawStoreBootstrapFailureStage::EntryContract,
                kernel_call_failure_status(error),
            )
        })
}

#[cfg(target_os = "scriptos")]
enum CommitGenerationMode<'budget> {
    Bootstrap,
    Runtime {
        deadline: AbsoluteDeadline,
        remaining_storage_invocations: &'budget mut RuntimeStorageBudget,
    },
}

#[cfg(target_os = "scriptos")]
enum RawStoreCommitOutcome<C> {
    Durable {
        generation: u64,
        context: C,
    },
    Provider {
        status: RawStoreProviderStatus,
        context: C,
    },
    Fatal,
}

#[cfg(target_os = "scriptos")]
// Rendering and device I/O finish before promotion reconstructs and verifies the closure.
#[inline(never)]
fn commit_generation_plan(
    geometry: RawStoreGeometry,
    write_buffer: RawHandle,
    plan: &impl RawStoreDurableGenerationPlan,
    mut mode: CommitGenerationMode<'_>,
) -> Result<(), RawStoreRuntimeError> {
    if let CommitGenerationMode::Runtime {
        remaining_storage_invocations,
        ..
    } = &mut mode
    {
        if let Some(floor) = remaining_storage_invocations.audit_floor {
            let remaining = plan
                .proposed_anchor()
                .remaining_allocatable_bytes()
                .ok_or(RawStoreRuntimeError::Fatal)?;
            if remaining < floor {
                return Err(RawStoreRuntimeError::Provider(
                    RawStoreProviderStatus::ResourceExhausted,
                ));
            }
        }
        let attempts_per_operation = usize::try_from(
            shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS,
        )
        .map_err(|_| RawStoreRuntimeError::Provider(RawStoreProviderStatus::ResourceExhausted))?;
        // The write set, transaction, inactive anchor, and two Flushes must fit
        // at four attempts each before the first page is rendered or transferred.
        let required_attempts = plan
            .write_set_page_count()
            .checked_add(4)
            .and_then(|pages| pages.checked_mul(attempts_per_operation))
            .ok_or(RawStoreRuntimeError::Provider(
                RawStoreProviderStatus::ResourceExhausted,
            ))?;
        let available_attempts =
            usize::try_from(remaining_storage_invocations.remaining).map_err(|_| {
                RawStoreRuntimeError::Provider(RawStoreProviderStatus::ResourceExhausted)
            })?;
        if available_attempts < required_attempts {
            return Err(RawStoreRuntimeError::Provider(
                RawStoreProviderStatus::ResourceExhausted,
            ));
        }
    }
    let mut write_effect = false;
    let mut ordinal = 0;
    while ordinal < plan.write_set_page_count() {
        // SAFETY: rendering borrows end before the existing Buffer is transferred to Block.
        // The transaction, both Flushes and inactive-anchor ordering below stay unchanged.
        let rendered = match &mode {
            CommitGenerationMode::Bootstrap => plan
                .render_write_set_page(ordinal, unsafe { &mut (*BLOCK_WRITE_BUFFER.0.get())[0] })
                .map(|page| (page.offset(), 1)),
            CommitGenerationMode::Runtime { .. } => render_contiguous_pages(
                ordinal,
                plan.write_set_page_count(),
                unsafe { &mut *BLOCK_WRITE_BUFFER.0.get() },
                |index, output| {
                    plan.render_write_set_page(index, output)
                        .map(|page| page.offset())
                },
            ),
        };
        let (offset, pages) = match rendered {
            Ok(range) => range,
            Err(_) => match &mut mode {
                CommitGenerationMode::Bootstrap => fail_before_ready(
                    RawStoreBootstrapFailureStage::SessionPlan,
                    KernelStatus::InvalidDescriptor,
                ),
                CommitGenerationMode::Runtime { .. } => return Err(RawStoreRuntimeError::Fatal),
            },
        };
        match &mut mode {
            CommitGenerationMode::Bootstrap => write_owner_buffer_page(
                geometry,
                write_buffer,
                offset,
                RawStoreBootstrapFailureStage::WriteSetWrite,
            ),
            CommitGenerationMode::Runtime {
                deadline,
                remaining_storage_invocations,
            } => {
                write_effect = write_runtime_pages(
                    geometry,
                    write_buffer,
                    offset,
                    pages,
                    *deadline,
                    write_effect,
                    *remaining_storage_invocations,
                )?;
            }
        }
        ordinal += pages;
    }

    // SAFETY: no write invocation is live; the transaction bytes remain unchanged until the
    // terminal collection and Close return the original WriteTransferred owner mapping.
    if plan
        .render_transaction_page(unsafe { &mut (*BLOCK_WRITE_BUFFER.0.get())[0] })
        .is_err()
    {
        match &mut mode {
            CommitGenerationMode::Bootstrap => fail_before_ready(
                RawStoreBootstrapFailureStage::SessionPlan,
                KernelStatus::InvalidDescriptor,
            ),
            CommitGenerationMode::Runtime { .. } => return Err(RawStoreRuntimeError::Fatal),
        }
    }
    match &mut mode {
        CommitGenerationMode::Bootstrap => write_owner_buffer_page(
            geometry,
            write_buffer,
            plan.transaction_offset(),
            RawStoreBootstrapFailureStage::TransactionWrite,
        ),
        CommitGenerationMode::Runtime {
            deadline,
            remaining_storage_invocations,
        } => {
            write_effect = write_runtime_pages(
                geometry,
                write_buffer,
                plan.transaction_offset(),
                1,
                *deadline,
                write_effect,
                *remaining_storage_invocations,
            )?;
        }
    }
    match &mut mode {
        CommitGenerationMode::Bootstrap => flush_block(RawStoreBootstrapFailureStage::DataFlush),
        CommitGenerationMode::Runtime {
            deadline,
            remaining_storage_invocations,
        } => flush_runtime_block(*deadline, *remaining_storage_invocations)?,
    }

    // SAFETY: the first Flush is terminal and successful. Only now may the sole root thread stage
    // the exact inactive anchor in the owner mapping.
    if plan
        .render_inactive_anchor_page(unsafe { &mut (*BLOCK_WRITE_BUFFER.0.get())[0] })
        .is_err()
    {
        match &mut mode {
            CommitGenerationMode::Bootstrap => fail_before_ready(
                RawStoreBootstrapFailureStage::SessionPlan,
                KernelStatus::InvalidDescriptor,
            ),
            CommitGenerationMode::Runtime { .. } => return Err(RawStoreRuntimeError::Fatal),
        }
    }
    match &mut mode {
        CommitGenerationMode::Bootstrap => write_owner_buffer_page(
            geometry,
            write_buffer,
            plan.inactive_anchor_offset(),
            RawStoreBootstrapFailureStage::AnchorWrite,
        ),
        CommitGenerationMode::Runtime {
            deadline,
            remaining_storage_invocations,
        } => {
            let _ = write_runtime_pages(
                geometry,
                write_buffer,
                plan.inactive_anchor_offset(),
                1,
                *deadline,
                write_effect,
                *remaining_storage_invocations,
            )?;
        }
    }
    match &mut mode {
        CommitGenerationMode::Bootstrap => flush_block(RawStoreBootstrapFailureStage::AnchorFlush),
        CommitGenerationMode::Runtime {
            deadline,
            remaining_storage_invocations,
        } => flush_runtime_block(*deadline, *remaining_storage_invocations)?,
    }
    Ok(())
}

#[cfg(target_os = "scriptos")]
fn write_runtime_pages(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    page_count: usize,
    deadline: AbsoluteDeadline,
    write_effect: bool,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<bool, RawStoreRuntimeError> {
    let (lba, block_count) = page_block_range(geometry, absolute_offset, page_count)
        .ok_or(RawStoreRuntimeError::Fatal)?;
    let request = BlockEndpointRequest::write(lba, block_count, 0, buffer)
        .ok_or(RawStoreRuntimeError::Fatal)?;
    let own_guard = remaining_storage_invocations.own_guard;
    retry_raw_store_block(
        request,
        deadline,
        write_effect,
        &mut remaining_storage_invocations.remaining,
        |request, deadline| call_block_once_with_guard(request, deadline, Some(own_guard)),
        yield_once,
    )
    .map(|()| true)
}

#[cfg(target_os = "scriptos")]
fn flush_runtime_block(
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<(), RawStoreRuntimeError> {
    // A durability boundary follows writes; even queue exhaustion requires stop and recovery.
    let own_guard = remaining_storage_invocations.own_guard;
    retry_raw_store_block(
        BlockEndpointRequest::Flush,
        deadline,
        true,
        &mut remaining_storage_invocations.remaining,
        |request, deadline| call_block_once_with_guard(request, deadline, Some(own_guard)),
        yield_once,
    )
}

#[cfg(target_os = "scriptos")]
fn verify_physical_generation(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    physical: RawStorePhysicalPageLedger<'static>,
) -> Result<RawStoreAdmittedGeneration<'static>, RawStoreFormatError> {
    let write_set = {
        let mut verifier = RawStorePhysicalWriteSetVerifier::new(&physical, selected)?;
        while let Some(request) = verifier.next_request()? {
            read_page_into_owner_buffer(
                geometry,
                read_buffer,
                request.offset(),
                RawStoreBootstrapFailureStage::WriteSetRead,
            );
            // SAFETY: the terminal block completion returned the exact owner mapping. The
            // verifier consumes this page before it can issue another request or reuse Buffer.
            verifier.consume(request, unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })?;
        }
        verifier.finish()?
    };
    physical.finish_generation(selected, write_set)
}

#[cfg(target_os = "scriptos")]
fn verify_one_tree(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    kind: RawStoreTreeKind,
    root: RawStoreRootPair,
    committed_capacity_bytes: u64,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<(), RawStoreFormatError> {
    // SAFETY: all mount verification is serial on the sole pre-Ready root thread.
    let walker = unsafe { &mut *TREE_WALKER.0.get() };
    walker.reset();
    let result = (|| {
        walker.begin(kind, root.offset(), root.digest(), committed_capacity_bytes)?;
        while let Some(request) = walker.next_request()? {
            read_page_into_owner_buffer(
                geometry,
                read_buffer,
                request.offset(),
                RawStoreBootstrapFailureStage::TreeRead,
            );
            // SAFETY: successful block completion returned the exact owner mapping.
            let walked = walker.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })?;
            physical.observe_tree_page(walked)?;
        }
        physical.close_tree(walker.finish()?)
    })();
    walker.reset();
    result
}

#[cfg(target_os = "scriptos")]
fn verify_object_closure(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<Option<RawStoreTreeClosure>, RawStoreFormatError> {
    let current_root = selected
        .transaction()
        .proposed_root(RawStoreTreeKind::Object);
    let base_root = selected.transaction().base_root(RawStoreTreeKind::Object);
    let same_root = !current_root.is_empty() && current_root == base_root;

    // SAFETY: both journals are private to the sole pre-Ready root thread and are reset on every
    // returning path. Distinct roots need two independently advancing DFS journals for the merge.
    let current_walker = unsafe { &mut *TREE_WALKER.0.get() };
    let base_walker = unsafe { &mut *SECONDARY_TREE_WALKER.0.get() };
    current_walker.reset();
    base_walker.reset();
    let result = verify_object_closure_with_walkers(
        geometry,
        read_buffer,
        selected,
        physical,
        current_root,
        base_root,
        same_root,
        current_walker,
        base_walker,
    );
    current_walker.reset();
    base_walker.reset();
    result
}

#[cfg(target_os = "scriptos")]
#[allow(clippy::too_many_arguments)]
fn verify_object_closure_with_walkers(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    physical: &mut RawStorePhysicalPageLedger<'_>,
    current_root: RawStoreRootPair,
    base_root: RawStoreRootPair,
    same_root: bool,
    current_walker: &mut RawStoreTreeClosureVerifier,
    base_walker: &mut RawStoreTreeClosureVerifier,
) -> Result<Option<RawStoreTreeClosure>, RawStoreFormatError> {
    let capacity = selected.anchor().committed_capacity_bytes;
    if !current_root.is_empty() {
        current_walker.begin(
            RawStoreTreeKind::Object,
            current_root.offset(),
            current_root.digest(),
            capacity,
        )?;
    }
    if !base_root.is_empty() && !same_root {
        base_walker.begin(
            RawStoreTreeKind::Object,
            base_root.offset(),
            base_root.digest(),
            capacity,
        )?;
    }

    let mut merge = RawStoreObjectMergeVerifier::new(selected);
    let mut current_closed = current_root.is_empty();
    let mut base_closed = base_root.is_empty();
    let mut current_remaining = 0usize;
    let mut current_closure = None;

    while !current_closed {
        if current_remaining == 0 {
            match advance_object_tree(
                geometry,
                read_buffer,
                current_walker,
                physical,
                &mut merge,
                true,
            )? {
                ObjectTreeAdvance::Leaf(entries) => current_remaining = entries,
                ObjectTreeAdvance::Closed(closure) => {
                    current_closure = Some(closure);
                    current_closed = true;
                    if same_root {
                        base_closed = true;
                    }
                    continue;
                }
            }
        }

        loop {
            while let Some(record) = merge.next_record()? {
                consume_merged_object_record(geometry, read_buffer, capacity, record, physical)?;
                current_remaining = current_remaining
                    .checked_sub(1)
                    .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
            }
            if current_remaining == 0 {
                break;
            }
            if base_closed || same_root {
                return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
            }
            match advance_object_tree(
                geometry,
                read_buffer,
                base_walker,
                physical,
                &mut merge,
                false,
            )? {
                ObjectTreeAdvance::Leaf(_) => {}
                ObjectTreeAdvance::Closed(_) => base_closed = true,
            }
        }
    }

    if !current_root.is_empty() {
        physical.close_current_object_records()?;
    }
    while !base_closed {
        match advance_object_tree(
            geometry,
            read_buffer,
            base_walker,
            physical,
            &mut merge,
            false,
        )? {
            ObjectTreeAdvance::Leaf(_) => {}
            ObjectTreeAdvance::Closed(_) => base_closed = true,
        }
    }
    let closure = merge.finish()?;
    physical.close_object_merge(closure)?;
    Ok(current_closure)
}

#[cfg(target_os = "scriptos")]
enum ObjectTreeAdvance {
    Leaf(usize),
    Closed(RawStoreTreeClosure),
}

#[cfg(target_os = "scriptos")]
fn advance_object_tree(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    walker: &mut RawStoreTreeClosureVerifier,
    physical: &mut RawStorePhysicalPageLedger<'_>,
    merge: &mut RawStoreObjectMergeVerifier,
    current: bool,
) -> Result<ObjectTreeAdvance, RawStoreFormatError> {
    while let Some(request) = walker.next_request()? {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            request.offset(),
            RawStoreBootstrapFailureStage::TreeRead,
        );
        // SAFETY: the block invocation returned custody. Both consumers copy/mutate all facts
        // needed from a leaf before any object-header read can reuse this owner mapping.
        let walked = walker.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })?;
        physical.observe_tree_page(walked)?;
        if walked.view().level() == 0 {
            let entries = walked.view().entry_count() as usize;
            if current {
                merge.observe_current_leaf(walked)?;
            } else {
                merge.observe_base_leaf(walked)?;
            }
            return Ok(ObjectTreeAdvance::Leaf(entries));
        }
    }
    let closure = walker.finish()?;
    physical.close_tree(closure)?;
    if current {
        merge.close_current(closure)?;
    } else {
        merge.close_base(closure)?;
    }
    Ok(ObjectTreeAdvance::Closed(closure))
}

#[cfg(target_os = "scriptos")]
fn consume_merged_object_record(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    committed_capacity_bytes: u64,
    merged: RawStoreMergedObjectEntry,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<(), RawStoreFormatError> {
    read_page_into_owner_buffer(
        geometry,
        read_buffer,
        merged.entry().header_offset(),
        RawStoreBootstrapFailureStage::ObjectHeaderRead,
    );
    // SAFETY: successful block completion returned custody and both ledger operations consume the
    // parsed header before the owner mapping is reused.
    let header = RawStoreObjectHeaderView::parse(
        unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] },
        committed_capacity_bytes,
    )?;
    physical.observe_current_object_record(merged.entry(), header)?;
    physical.observe_object_merge_record(merged, header)
}

#[cfg(target_os = "scriptos")]
fn verify_ref_relations(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    current_object_tree: Option<RawStoreTreeClosure>,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<(), RawStoreFormatError> {
    let current_root = selected.transaction().proposed_root(RawStoreTreeKind::Ref);
    let base_root = selected.transaction().base_root(RawStoreTreeKind::Ref);
    if !current_root.is_empty() {
        verify_current_ref_tree(
            geometry,
            read_buffer,
            selected.anchor().committed_capacity_bytes,
            current_root,
            current_object_tree,
            physical,
        )?;
    }
    if !base_root.is_empty() && base_root != current_root {
        verify_one_tree(
            geometry,
            read_buffer,
            RawStoreTreeKind::Ref,
            base_root,
            selected.anchor().committed_capacity_bytes,
            physical,
        )?;
    }
    Ok(())
}

#[cfg(target_os = "scriptos")]
fn verify_current_ref_tree(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    committed_capacity_bytes: u64,
    root: RawStoreRootPair,
    current_object_tree: Option<RawStoreTreeClosure>,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<(), RawStoreFormatError> {
    // SAFETY: this is the sole serial pre-Ready consumer of the primary journal.
    let walker = unsafe { &mut *TREE_WALKER.0.get() };
    walker.reset();
    let result = (|| {
        let object_tree =
            current_object_tree.ok_or(RawStoreFormatError::IncompletePhysicalPageClaims)?;
        walker.begin(
            RawStoreTreeKind::Ref,
            root.offset(),
            root.digest(),
            committed_capacity_bytes,
        )?;
        let mut page_copy = [0u8; RAW_STORE_PAGE_BYTES];
        while let Some(request) = walker.next_request()? {
            read_page(
                geometry,
                read_buffer,
                request.offset(),
                &mut page_copy,
                RawStoreBootstrapFailureStage::RelationRead,
            );
            let walked = walker.consume(&page_copy)?;
            physical.observe_tree_page(walked)?;
        }
        let tree = walker.finish()?;
        physical.close_tree(tree)?;

        walker.reset();
        walker.begin(
            RawStoreTreeKind::Ref,
            root.offset(),
            root.digest(),
            committed_capacity_bytes,
        )?;
        while let Some(request) = walker.next_request()? {
            read_page(
                geometry,
                read_buffer,
                request.offset(),
                &mut page_copy,
                RawStoreBootstrapFailureStage::RelationRead,
            );
            let walked = walker.consume(&page_copy)?;
            if walked.view().level() == 0 {
                for index in 0..walked.view().entry_count() as usize {
                    let reference = walked
                        .ref_entry(index)
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                    let object = lookup_current_object(
                        geometry,
                        read_buffer,
                        committed_capacity_bytes,
                        object_tree,
                        reference.object_id(),
                    )?;
                    let supporting_claim =
                        RawStoreDomainId::new(reference.domain_id()).map(|domain| {
                            lookup_current_ref(
                                geometry,
                                read_buffer,
                                committed_capacity_bytes,
                                tree,
                                domain.claim_tree_domain_raw(),
                                reference.object_id(),
                            )
                        });
                    physical.observe_current_ref_relation(
                        reference,
                        object,
                        supporting_claim.transpose()?,
                    )?;
                }
            }
        }
        if walker.finish()? != tree {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        physical.close_current_ref_bindings()
    })();
    walker.reset();
    result
}

#[cfg(target_os = "scriptos")]
fn lookup_current_ref(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    committed_capacity_bytes: u64,
    ref_tree: RawStoreTreeClosure,
    tree_domain_id: u64,
    ref_key: [u8; 32],
) -> Result<RawStoreWalkedRefEntry, RawStoreFormatError> {
    let mut lookup = RawStoreRefLookupVerifier::new(
        ref_tree,
        tree_domain_id,
        ref_key,
        committed_capacity_bytes,
    )?;
    let mut found = None;
    while let Some(request) = lookup.next_request()? {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            request.offset(),
            RawStoreBootstrapFailureStage::RelationRead,
        );
        // SAFETY: successful block completion returned custody and the lookup copies the exact
        // terminal entry before the mapping is reused.
        if let Some(reference) = lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })? {
            if found.replace(reference).is_some() {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
        }
    }
    found.ok_or(RawStoreFormatError::TreeLookupNotFound)
}

#[cfg(target_os = "scriptos")]
fn lookup_current_object(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    committed_capacity_bytes: u64,
    object_tree: RawStoreTreeClosure,
    object_id: [u8; 32],
) -> Result<RawStoreWalkedObjectEntry, RawStoreFormatError> {
    let mut lookup =
        RawStoreObjectLookupVerifier::new(object_tree, object_id, committed_capacity_bytes)?;
    let mut found = None;
    while let Some(request) = lookup.next_request()? {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            request.offset(),
            RawStoreBootstrapFailureStage::RelationRead,
        );
        // SAFETY: successful block completion returned custody and the lookup copies the exact
        // terminal entry before the mapping is reused.
        if let Some(object) = lookup.consume(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })? {
            if found.replace(object).is_some() {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
        }
    }
    found.ok_or(RawStoreFormatError::TreeLookupNotFound)
}

#[cfg(target_os = "scriptos")]
fn verify_receipt_relation(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<(), RawStoreFormatError> {
    let transaction = selected.transaction();
    let current_root = transaction.proposed_root(RawStoreTreeKind::Receipt);
    let base_root = transaction.base_root(RawStoreTreeKind::Receipt);
    let business = matches!(
        transaction.operation(),
        RawStoreTransactionOperation::ObjectPut
            | RawStoreTransactionOperation::RefCompareExchange
            | RawStoreTransactionOperation::ObjectRelease
    );
    if !base_root.is_empty() && base_root != current_root {
        // Receipt COW may share descendants across distinct roots. Walking the older root first
        // lets the physical ledger derive shared-page provenance without caller-supplied scope or
        // another persistent index.
        verify_one_tree(
            geometry,
            read_buffer,
            RawStoreTreeKind::Receipt,
            base_root,
            selected.anchor().committed_capacity_bytes,
            physical,
        )?;
    }
    let receipt = if current_root.is_empty() {
        None
    } else {
        verify_current_receipt_tree(geometry, read_buffer, selected, current_root, physical)?
    };
    if business {
        physical.observe_transaction_receipt(
            selected,
            receipt.ok_or(RawStoreFormatError::IncompletePhysicalPageClaims)?,
        )?;
    }
    Ok(())
}

#[cfg(target_os = "scriptos")]
fn verify_current_receipt_tree(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selected: RawStoreSelectedTransaction<'_>,
    root: RawStoreRootPair,
    physical: &mut RawStorePhysicalPageLedger<'_>,
) -> Result<Option<RawStoreWalkedReceiptEntry>, RawStoreFormatError> {
    // SAFETY: this is the sole serial pre-Ready consumer of the primary journal.
    let walker = unsafe { &mut *TREE_WALKER.0.get() };
    walker.reset();
    let result = (|| {
        walker.begin(
            RawStoreTreeKind::Receipt,
            root.offset(),
            root.digest(),
            selected.anchor().committed_capacity_bytes,
        )?;
        let transaction = selected.transaction();
        let mut matching = None;
        let mut page_copy = [0u8; RAW_STORE_PAGE_BYTES];
        while let Some(request) = walker.next_request()? {
            read_page(
                geometry,
                read_buffer,
                request.offset(),
                &mut page_copy,
                RawStoreBootstrapFailureStage::RelationRead,
            );
            let walked = walker.consume(&page_copy)?;
            physical.observe_tree_page(walked)?;
            if walked.view().level() == 0 {
                for index in 0..walked.view().entry_count() as usize {
                    let receipt = walked
                        .receipt_entry(index)
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                    if receipt.domain_id() == transaction.store_domain_id()
                        && receipt.operation_id() == transaction.operation_id()
                        && matching.replace(receipt).is_some()
                    {
                        return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
                    }
                }
            }
        }
        physical.close_tree(walker.finish()?)?;
        Ok(matching)
    })();
    walker.reset();
    result
}

#[cfg(target_os = "scriptos")]
fn verify_allocation_inventory(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selection: shared::raw_store::RawStoreAnchorSelection,
) -> Result<RawStorePhysicalPageLedger<'static>, RawStoreFormatError> {
    let anchor = selection.anchor();
    let segment_count = anchor
        .committed_capacity_bytes
        .checked_sub(RAW_STORE_ARENA_OFFSET)
        .and_then(|bytes| bytes.checked_div(RAW_STORE_SEGMENT_BYTES))
        .and_then(|count| usize::try_from(count).ok())
        .filter(|count| *count != 0 && *count <= RAW_STORE_MOUNT_MAX_SEGMENT_COUNT)
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;

    // SAFETY: this root has one thread, the verifier is pre-Ready, and the returned ledger owns
    // the exact prefix borrow until it is finished or dropped. No service request can re-enter it.
    let segment_scratch: &'static mut [RawStoreSegmentPageLedger] =
        unsafe { &mut (&mut *SEGMENT_LEDGER.0.get())[..segment_count] };
    // SAFETY: the same single-thread, pre-Ready rule gives the walker exclusive serial access.
    let walker = unsafe { &mut *TREE_WALKER.0.get() };
    walker.reset();
    let result =
        verify_allocation_with_scratch(geometry, read_buffer, selection, segment_scratch, walker);
    walker.reset();
    result
}

#[cfg(target_os = "scriptos")]
fn verify_allocation_with_scratch(
    geometry: RawStoreGeometry,
    read_buffer: RawHandle,
    selection: shared::raw_store::RawStoreAnchorSelection,
    segment_scratch: &'static mut [RawStoreSegmentPageLedger],
    walker: &mut RawStoreTreeClosureVerifier,
) -> Result<RawStorePhysicalPageLedger<'static>, RawStoreFormatError> {
    let anchor = selection.anchor();
    let mut allocation = RawStoreAllocationClosureVerifier::new(selection, segment_scratch)?;
    walker.begin(
        RawStoreTreeKind::Allocation,
        anchor.allocation_root_offset,
        anchor.allocation_root_digest,
        anchor.committed_capacity_bytes,
    )?;
    while let Some(request) = walker.next_request()? {
        read_page_into_owner_buffer(
            geometry,
            read_buffer,
            request.offset(),
            RawStoreBootstrapFailureStage::AllocationRead,
        );
        // SAFETY: successful read completion returned WriteTransferred custody. `walked` is
        // consumed before any segment-header read reuses the owner mapping.
        let page = unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] };
        let walked = walker.consume(page)?;
        allocation.observe_tree_page(walked)?;
        while let Some(header) = allocation.next_header_request() {
            read_page_into_owner_buffer(
                geometry,
                read_buffer,
                header.offset(),
                RawStoreBootstrapFailureStage::AllocationRead,
            );
            // SAFETY: this is the same closed block invocation/custody boundary as above.
            allocation.consume_header(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] })?;
        }
    }
    let tree = walker.finish()?;
    let (_, physical) = allocation.finish(tree)?;
    Ok(physical)
}

#[cfg(target_os = "scriptos")]
fn read_page(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
    stage: RawStoreBootstrapFailureStage,
) {
    read_page_into_owner_buffer(geometry, buffer, absolute_offset, stage);
    // SAFETY: the successful terminal block reply returned WriteTransferred custody and this
    // sole root thread copies the exact page before the Buffer can be borrowed again.
    output.copy_from_slice(unsafe { &(*BLOCK_READ_BUFFER.0.get())[0] });
}

#[cfg(target_os = "scriptos")]
fn read_page_into_owner_buffer(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    stage: RawStoreBootstrapFailureStage,
) {
    let (lba, block_count) = page_block_range(geometry, absolute_offset, 1)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::InvalidDescriptor));
    let request = BlockEndpointRequest::read(lba, block_count, 0, buffer)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::AbiRevisionMismatch));
    retry_root_request(
        || {
            let deadline =
                service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
                    fail_before_ready(
                        RawStoreBootstrapFailureStage::Clock,
                        kernel_call_failure_status(error),
                    )
                });
            let result = match call_block_once(request, deadline) {
                // This refusal has no Invocation or Block effect; the descriptor is closed.
                Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock)) => {
                    return Ok(None)
                }
                result => result.map_err(RawStoreBlockCallError::kernel_error),
            };
            match result {
                Ok(reply) if reply.status() == BlockServiceProviderStatus::Success => Ok(Some(())),
                Ok(reply)
                    if matches!(
                        reply.status(),
                        BlockServiceProviderStatus::QueueExhausted
                            | BlockServiceProviderStatus::Cancelled
                    ) =>
                {
                    Ok(None)
                }
                Ok(reply) => Err(block_provider_failure_status(reply.status())),
                Err(KernelCallError::Kernel(
                    KernelStatus::Cancelled
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => Ok(None),
                Err(error) => Err(kernel_call_failure_status(error)),
            }
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(stage, status));
}

/// Runtime read path for the promoted service owner.
///
/// Unlike bootstrap reads this function never reports a new Ready failure. Side-effect-free queue
/// pressure may retry at most four attempts within the caller's original absolute deadline. Typed cancellation or
/// an unavailable block provider remains an ordinary request failure; malformed transport or an
/// authenticated store invariant violation terminates the root.
#[cfg(target_os = "scriptos")]
fn read_runtime_pages(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    page_count: usize,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<(), RawStoreProviderStatus> {
    match read_runtime_pages_core(
        geometry,
        buffer,
        absolute_offset,
        page_count,
        deadline,
        remaining_storage_invocations,
    ) {
        Ok(()) => Ok(()),
        Err(RawStoreRuntimeError::Provider(status)) => Err(status),
        Err(RawStoreRuntimeError::Fatal) => fail_after_ready(),
    }
}

/// Runtime page read used while Commit still owns cross-verifier borrows.  It never enters the
/// no-unwind exit path: transport/format errors are returned as Fatal so the caller can first
/// drop every borrowed fact and scrub mutation scratch.  Only provider-visible cancellation and
/// unavailable outcomes remain ordinary request errors.
#[cfg(target_os = "scriptos")]
fn read_runtime_pages_core(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    page_count: usize,
    deadline: AbsoluteDeadline,
    remaining_storage_invocations: &mut RuntimeStorageBudget,
) -> Result<(), RawStoreRuntimeError> {
    let (lba, block_count) = page_block_range(geometry, absolute_offset, page_count)
        .ok_or(RawStoreRuntimeError::Fatal)?;
    let request = BlockEndpointRequest::read(lba, block_count, 0, buffer)
        .ok_or(RawStoreRuntimeError::Fatal)?;
    let own_guard = remaining_storage_invocations.own_guard;
    retry_raw_store_block(
        request,
        deadline,
        false,
        &mut remaining_storage_invocations.remaining,
        |request, deadline| call_block_once_with_guard(request, deadline, Some(own_guard)),
        yield_once,
    )
}

#[cfg(target_os = "scriptos")]
fn bind_request_buffer(
    request: RawStoreEndpointRequest,
    deadline: AbsoluteDeadline,
) -> Result<RawStoreBoundBufferWindow, RawStoreProviderStatus> {
    let buffer = match request {
        RawStoreEndpointRequest::DescribeSession { buffer, .. }
        | RawStoreEndpointRequest::ReadObjectRange { buffer, .. }
        | RawStoreEndpointRequest::ReadRef { buffer, .. }
        | RawStoreEndpointRequest::WriteObjectChunk { buffer, .. } => buffer,
        RawStoreEndpointRequest::DescribeCapacity
        | RawStoreEndpointRequest::DescribePhysicalHeadroom
        | RawStoreEndpointRequest::ProbeReady
        | RawStoreEndpointRequest::BeginObjectPut { .. }
        | RawStoreEndpointRequest::CommitObjectPut { .. }
        | RawStoreEndpointRequest::AbortObjectPut { .. }
        | RawStoreEndpointRequest::CompareExchangeRef { .. }
        | RawStoreEndpointRequest::ReleaseObject { .. } => {
            return Err(RawStoreProviderStatus::InvalidRequest);
        }
    };
    let observation = describe_runtime_buffer(buffer, deadline)?;
    request
        .bind_buffer_window(observation)
        .map_err(|_| RawStoreProviderStatus::InvalidRequest)
}

#[cfg(target_os = "scriptos")]
fn publish_buffer_result(
    bound: RawStoreBoundBufferWindow,
    bytes: &[u8],
    deadline: AbsoluteDeadline,
) -> Result<(), RawStoreProviderStatus> {
    if bytes.len() as u64 > bound.transfer_bytes() {
        fail_after_ready();
    }
    let fresh = describe_runtime_buffer(bound.buffer(), deadline)?;
    let bound = bound
        .revalidate(fresh)
        .unwrap_or_else(|_| fail_after_ready());
    // SAFETY: the bound fact proves this provider-local writable range is live and large enough.
    // The peer view may be the transfer scratch itself; an exact self-copy needs no memory access.
    if bytes.as_ptr() as u64 != bound.local_address() {
        unsafe {
            core::ptr::copy(
                bytes.as_ptr(),
                bound.local_address() as *mut u8,
                bytes.len(),
            )
        };
    }
    // No fallible service step may follow publication. Endpoint custody keeps the caller from
    // observing a partial copy; the reply commit is the next terminal IPC operation.
    Ok(())
}

#[cfg(target_os = "scriptos")]
fn with_buffer_snapshot<T>(
    bound: RawStoreBoundBufferWindow,
    scratch: &mut [u8],
    deadline: AbsoluteDeadline,
    consume: impl FnOnce(&[u8]) -> Result<T, RawStoreProviderStatus>,
) -> Result<T, RawStoreProviderStatus> {
    let byte_count = usize::try_from(bound.transfer_bytes()).unwrap_or_else(|_| fail_after_ready());
    if byte_count == 0 || byte_count > scratch.len() {
        fail_after_ready();
    }
    let fresh = describe_runtime_buffer(bound.buffer(), deadline)?;
    let bound = bound
        .revalidate(fresh)
        .unwrap_or_else(|_| fail_after_ready());
    // SAFETY: the bound fact proves this provider-local readable range remains live. The peer
    // view may be transfer scratch itself; an exact self-copy needs no memory access.
    if scratch.as_ptr() as u64 != bound.local_address() {
        unsafe {
            core::ptr::copy(
                bound.local_address() as *const u8,
                scratch.as_mut_ptr(),
                byte_count,
            )
        };
    }
    let final_observation = describe_runtime_buffer(bound.buffer(), deadline);
    let result = match final_observation {
        Ok(observation) => match bound.revalidate(observation) {
            Ok(_) => consume(&scratch[..byte_count]),
            Err(_) => fail_after_ready(),
        },
        Err(error) => Err(error),
    };
    scratch[..byte_count].fill(0);
    result
}

#[cfg(target_os = "scriptos")]
fn transfer_path_scratch(bytes: &mut [u8]) -> &mut [[u8; PAGE_BYTES]] {
    if bytes.len() != RAW_STORE_TREE_PATH_MAX_PAGES * PAGE_BYTES {
        fail_after_ready();
    }
    // SAFETY: `[u8; PAGE_BYTES]` has byte alignment, the source length is an exact multiple, and
    // the returned slice remains inside the uniquely borrowed transfer scratch.
    unsafe {
        core::slice::from_raw_parts_mut(
            bytes.as_mut_ptr().cast::<[u8; PAGE_BYTES]>(),
            RAW_STORE_TREE_PATH_MAX_PAGES,
        )
    }
}

#[cfg(target_os = "scriptos")]
fn object_put_progress_reply(
    operation: shared::kernel_abi::OperationId,
    observation: RawStoreObjectPutStreamObservation,
) -> RawStoreServiceReply {
    let (accepted_prefix_bytes, total_object_bytes) = match observation {
        RawStoreObjectPutStreamObservation::Staging {
            accepted_prefix_bytes,
            total_object_bytes,
        } => (accepted_prefix_bytes, total_object_bytes),
        RawStoreObjectPutStreamObservation::Durable {
            total_object_bytes, ..
        } => (total_object_bytes, total_object_bytes),
    };
    RawStoreServiceReply::object_put_progress(operation, accepted_prefix_bytes, total_object_bytes)
        .unwrap_or_else(|| fail_after_ready())
}

#[cfg(target_os = "scriptos")]
fn stream_provider_status(error: RawStoreObjectPutStreamError) -> RawStoreProviderStatus {
    match error {
        RawStoreObjectPutStreamError::Conflict
        | RawStoreObjectPutStreamError::WrongState
        | RawStoreObjectPutStreamError::RetryMismatch => RawStoreProviderStatus::Conflict,
        RawStoreObjectPutStreamError::NotFound => RawStoreProviderStatus::NotFound,
        RawStoreObjectPutStreamError::InvalidRange
        | RawStoreObjectPutStreamError::IncompletePayload
        | RawStoreObjectPutStreamError::InvalidPayload(_) => RawStoreProviderStatus::InvalidRequest,
        RawStoreObjectPutStreamError::TicketExhausted => RawStoreProviderStatus::ResourceExhausted,
        RawStoreObjectPutStreamError::InvalidPolicy
        | RawStoreObjectPutStreamError::InvalidArena
        | RawStoreObjectPutStreamError::DomainNotBound
        | RawStoreObjectPutStreamError::IntentMismatch
        | RawStoreObjectPutStreamError::StateDrift => fail_after_ready(),
    }
}

#[cfg(target_os = "scriptos")]
fn describe_runtime_buffer(
    buffer: RawHandle,
    deadline: AbsoluteDeadline,
) -> Result<BufferLocalWindowObservation, RawStoreProviderStatus> {
    let call = TrapCall::buffer_describe_local_window(buffer, deadline)
        .unwrap_or_else(|_| fail_after_ready());
    let result = unsafe { invoke(call) }.and_then(RuntimeBufferObservation::from_call_success);
    let result = if matches!(
        result,
        Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))
    ) {
        let peer = TrapCall::buffer_describe_peer_local_window(
            buffer,
            TRANSFER_SCRATCH.0.get() as u64,
            TRANSFER_SCRATCH_BYTES as u64,
            deadline,
        )
        .unwrap_or_else(|_| fail_after_ready());
        unsafe { invoke(peer) }.and_then(RuntimeBufferObservation::from_call_success)
    } else {
        result
    };
    match result {
        Ok(observation) => Ok(observation.get()),
        Err(KernelCallError::Kernel(
            KernelStatus::Cancelled
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch,
        )) => Err(RawStoreProviderStatus::Cancelled),
        Err(_) => fail_after_ready(),
    }
}

#[cfg(target_os = "scriptos")]
fn words_to_id(words: [u64; 4]) -> [u8; 32] {
    let mut id = [0; 32];
    for (index, word) in words.into_iter().enumerate() {
        id[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    id
}

#[cfg(target_os = "scriptos")]
fn write_owner_buffer_page(
    geometry: RawStoreGeometry,
    buffer: RawHandle,
    absolute_offset: u64,
    stage: RawStoreBootstrapFailureStage,
) {
    let (lba, block_count) = page_block_range(geometry, absolute_offset, 1)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::InvalidDescriptor));
    let request = BlockEndpointRequest::write(lba, block_count, 0, buffer)
        .unwrap_or_else(|| fail_before_ready(stage, KernelStatus::AbiRevisionMismatch));
    retry_root_request(
        || {
            let deadline =
                service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
                    fail_before_ready(
                        RawStoreBootstrapFailureStage::Clock,
                        kernel_call_failure_status(error),
                    )
                });
            let result = match call_block_once(request, deadline) {
                Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock)) => {
                    return Ok(None)
                }
                result => result.map_err(RawStoreBlockCallError::kernel_error),
            };
            match result {
                Ok(reply) if reply.status() == BlockServiceProviderStatus::Success => Ok(Some(())),
                Ok(reply)
                    if matches!(
                        reply.status(),
                        BlockServiceProviderStatus::QueueExhausted
                            | BlockServiceProviderStatus::Cancelled
                    ) =>
                {
                    Ok(None)
                }
                Ok(reply) => Err(block_provider_failure_status(reply.status())),
                Err(error) => Err(kernel_call_failure_status(error)),
            }
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(stage, status));
}

#[cfg(target_os = "scriptos")]
fn flush_block(stage: RawStoreBootstrapFailureStage) {
    retry_root_request(
        || {
            let deadline =
                service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
                    fail_before_ready(
                        RawStoreBootstrapFailureStage::Clock,
                        kernel_call_failure_status(error),
                    )
                });
            let result = match call_block_once(BlockEndpointRequest::Flush, deadline) {
                Err(RawStoreBlockCallError::StartRefused(KernelStatus::WouldBlock)) => {
                    return Ok(None)
                }
                result => result.map_err(RawStoreBlockCallError::kernel_error),
            };
            match result {
                Ok(reply) if reply.status() == BlockServiceProviderStatus::Success => Ok(Some(())),
                Ok(reply)
                    if matches!(
                        reply.status(),
                        BlockServiceProviderStatus::QueueExhausted
                            | BlockServiceProviderStatus::Cancelled
                    ) =>
                {
                    Ok(None)
                }
                Ok(reply) => Err(block_provider_failure_status(reply.status())),
                Err(error) => Err(kernel_call_failure_status(error)),
            }
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(stage, status));
}

#[cfg(any(target_os = "scriptos", test))]
fn page_block_range(
    geometry: shared::raw_store::RawStoreGeometry,
    absolute_offset: u64,
    page_count: usize,
) -> Option<(u64, u32)> {
    let block_bytes = u64::from(geometry.logical_block_bytes());
    let bytes = (page_count as u64).checked_mul(shared::raw_store::RAW_STORE_PAGE_BYTES as u64)?;
    let end = absolute_offset.checked_add(bytes)?;
    if absolute_offset % block_bytes != 0 || end > geometry.live_capacity_bytes() {
        return None;
    }
    let block_count = u32::try_from(bytes / block_bytes)
        .ok()
        .filter(|count| *count != 0)?;
    Some((absolute_offset / block_bytes, block_count))
}

#[cfg(target_os = "scriptos")]
fn request_id(raw: u64) -> MmSystemMemoryRequestId {
    MmSystemMemoryRequestId::new(raw).unwrap_or_else(|| runtime_native::entry_contract_failure())
}

#[cfg(target_os = "scriptos")]
fn acquire_bulk_buffer(
    request: MmSystemMemoryRequest,
    expected_gva: u64,
    stage: RawStoreBootstrapFailureStage,
) -> RawHandle {
    match call_mm_until_terminal(request, stage) {
        MmSystemMemoryReply::BulkBufferWindow {
            buffer,
            gva,
            length,
        } if gva == expected_gva && length == BLOCK_BUFFER_BYTES as u64 => buffer,
        MmSystemMemoryReply::Failed(status) => {
            fail_before_ready(stage, mm_provider_failure_status(status))
        }
        _ => fail_before_ready(stage, KernelStatus::AbiRevisionMismatch),
    }
}

#[cfg(target_os = "scriptos")]
fn call_mm_until_terminal(
    request: MmSystemMemoryRequest,
    stage: RawStoreBootstrapFailureStage,
) -> MmSystemMemoryReply {
    retry_root_request(
        || {
            let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|_| {
                fail_before_ready(
                    RawStoreBootstrapFailureStage::Clock,
                    KernelStatus::WrongState,
                )
            });
            match call_mm_once(request, deadline) {
                Ok(MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending))
                | Err(KernelCallError::Kernel(
                    KernelStatus::Cancelled
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch,
                )) => Ok(None),
                Ok(reply) => Ok(Some(reply)),
                Err(error) => Err(kernel_call_failure_status(error)),
            }
        },
        yield_once,
        KernelStatus::ResourceExhausted,
    )
    .unwrap_or_else(|status| fail_before_ready(stage, status))
}

#[cfg(target_os = "scriptos")]
fn call_mm_once(
    request: MmSystemMemoryRequest,
    deadline: AbsoluteDeadline,
) -> Result<MmSystemMemoryReply, KernelCallError> {
    let start = TrapCall::mm_system_memory_invoke_start(
        raw_store_memory_endpoint_handle(),
        request,
        RawHandle::INVALID,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    let invocation = unsafe { invoke(start) }
        .and_then(InvocationStartResult::from_call_success)?
        .invocation();
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match MmSystemMemoryReply::decode(request.operation(), envelope) {
            Ok(reply) => Ok(reply),
            Err(
                MmSystemMemoryProtocolError::Transport(status)
                | MmSystemMemoryProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    close_invocation_result(invocation, result)
}

#[cfg(target_os = "scriptos")]
fn describe_namespace() -> BlockNamespaceReply {
    let stage = RawStoreBootstrapFailureStage::BlockNamespace;
    let deadline = service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS).unwrap_or_else(|error| {
        fail_before_ready(
            RawStoreBootstrapFailureStage::Clock,
            kernel_call_failure_status(error),
        )
    });
    let (invocation, snapshot_close_error) =
        start_block_invocation(BlockEndpointRequest::DescribeNamespace, deadline, None)
            .map_err(RawStoreBlockCallError::kernel_error)
            .unwrap_or_else(|error| fail_before_ready(stage, kernel_call_failure_status(error)));
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match BlockNamespaceReply::decode(envelope) {
            Ok(reply) => Ok(reply),
            Err(
                BlockServiceProtocolError::Transport(status)
                | BlockServiceProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    finish_block_invocation(invocation, snapshot_close_error, result)
        .unwrap_or_else(|error| fail_before_ready(stage, kernel_call_failure_status(error)))
}

#[cfg(target_os = "scriptos")]
fn call_block_once(
    request: BlockEndpointRequest,
    deadline: AbsoluteDeadline,
) -> Result<BlockServiceReply, RawStoreBlockCallError> {
    call_block_once_with_guard(request, deadline, None)
}

#[cfg(target_os = "scriptos")]
fn call_block_once_with_guard(
    request: BlockEndpointRequest,
    deadline: AbsoluteDeadline,
    own_guard: Option<RawHandle>,
) -> Result<BlockServiceReply, RawStoreBlockCallError> {
    let (invocation, snapshot_close_error) = start_block_invocation(request, deadline, own_guard)?;
    let result = take_invocation_result(invocation, deadline).and_then(|envelope| {
        match BlockServiceReply::decode(envelope) {
            Ok(reply) => Ok(reply),
            Err(
                BlockServiceProtocolError::Transport(status)
                | BlockServiceProtocolError::Delivery(status),
            ) => Err(KernelCallError::Kernel(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }
    });
    finish_block_invocation(invocation, snapshot_close_error, result)
        .map_err(RawStoreBlockCallError::Kernel)
}

#[cfg(target_os = "scriptos")]
fn start_block_invocation(
    request: BlockEndpointRequest,
    deadline: AbsoluteDeadline,
    own_guard: Option<RawHandle>,
) -> Result<(RawHandle, Option<KernelCallError>), RawStoreBlockCallError> {
    let encoded = match own_guard {
        Some(guard) => request.encode_descriptor_with_guard(deadline, guard),
        None => request
            .encode_buffer_descriptor(deadline)
            .map(|bytes| (bytes, BLOCK_BUFFER_DESCRIPTOR_BYTES)),
    };
    let snapshot = match encoded {
        Some((bytes, len)) => Some(
            snapshot_control(&bytes[..len], deadline).map_err(RawStoreBlockCallError::Kernel)?,
        ),
        None if request.attachment_count() == 0 && own_guard.is_none() => None,
        None => {
            return Err(RawStoreBlockCallError::Kernel(KernelCallError::Kernel(
                KernelStatus::InvalidDescriptor,
            )))
        }
    };
    let descriptor = snapshot
        .map(ControlBufferSnapshot::handle)
        .unwrap_or(RawHandle::INVALID);
    let start = match own_guard {
        Some(guard) => TrapCall::block_service_invoke_start_guarded(
            raw_store_block_endpoint_handle(),
            request,
            descriptor,
            deadline,
            guard,
        ),
        None => TrapCall::block_service_invoke_start(
            raw_store_block_endpoint_handle(),
            request,
            descriptor,
            deadline,
        ),
    }
    .map_err(KernelCallError::Kernel);
    // SAFETY: the encoded descriptor is held by an immutable control Buffer snapshot while
    // this invocation acquires its Buffer borrow; no Rust slice spans the custody transfer.
    let result = start
        .map_err(RawStoreBlockCallError::Kernel)
        .and_then(|call| {
            unsafe { invoke(call) }.map_err(|error| match error {
                KernelCallError::Kernel(status) => RawStoreBlockCallError::StartRefused(status),
                error => RawStoreBlockCallError::Kernel(error),
            })
        })
        .and_then(|success| {
            InvocationStartResult::from_call_success(success)
                .map_err(RawStoreBlockCallError::Kernel)
        })
        .map(InvocationStartResult::invocation);
    let close_result = match snapshot {
        Some(snapshot) => close_snapshot(snapshot),
        None => Ok(()),
    };
    match (result, close_result) {
        (Ok(invocation), close_result) => Ok((invocation, close_result.err())),
        (Err(error), Ok(())) => Err(error),
        (Err(_), Err(_)) => Err(RawStoreBlockCallError::Kernel(
            KernelCallError::NonCanonicalSuccess,
        )),
    }
}

#[cfg(target_os = "scriptos")]
fn finish_block_invocation<T>(
    invocation: RawHandle,
    snapshot_close_error: Option<KernelCallError>,
    result: Result<T, KernelCallError>,
) -> Result<T, KernelCallError> {
    let result = close_invocation_result(invocation, result);
    match snapshot_close_error {
        // The descriptor snapshot is part of the same custody chain.  Report its close failure
        // after the invocation has been collected and closed, even if the operation already had
        // a provider or timeout error.
        Some(_error) => Err(KernelCallError::NonCanonicalSuccess),
        None => result,
    }
}

#[cfg(target_os = "scriptos")]
fn snapshot_control(
    bytes: &[u8],
    deadline: AbsoluteDeadline,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.len() != BLOCK_BUFFER_DESCRIPTOR_BYTES
        && bytes.len() != shared::kernel_abi::InvocationDescriptorHeader::BYTE_LEN
    {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the sole root thread snapshots this exact descriptor before scratch reuse.
    CONTROL_BYTES.get()[..bytes.len()].copy_from_slice(bytes);
    let call = TrapCall::snapshot_control_buffer(
        raw_store_process_self_handle(),
        CONTROL_BYTES.get_ptr() as u64,
        bytes.len() as u64,
        deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    // SAFETY: CONTROL_BYTES is initialized and private to this thread for the synchronous
    // copyin; only the immutable snapshot Buffer survives the trap.
    unsafe { invoke(call) }
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))
}

#[cfg(target_os = "scriptos")]
fn close_snapshot(snapshot: ControlBufferSnapshot) -> Result<(), KernelCallError> {
    let close =
        TrapCall::close_control_buffer(snapshot.handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(close) }.and_then(KernelCallSuccess::expect_empty)
}

#[cfg(target_os = "scriptos")]
fn close_invocation_result<T>(
    invocation: RawHandle,
    result: Result<T, KernelCallError>,
) -> Result<T, KernelCallError> {
    let close = TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel);
    let close_result = close
        .and_then(|call| unsafe { invoke(call) })
        .and_then(KernelCallSuccess::expect_empty);
    match close_result {
        // Close is part of invocation custody.  A failed close leaves the invocation's lifetime
        // uncertain, so it must dominate even an earlier provider or timeout error.
        Err(_error) => Err(KernelCallError::NonCanonicalSuccess),
        Ok(()) => result,
    }
}

#[cfg(target_os = "scriptos")]
fn take_invocation_result(
    invocation: RawHandle,
    initial_deadline: AbsoluteDeadline,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    // `initial_deadline` belongs to the caller's operation.  After the first timeout, this
    // routine cancels this same invocation and mints one cleanup/reap grace deadline solely for
    // waiting it to terminal and releasing it; it never extends the operation or authorizes a
    // second provider request.
    let mut deadline = initial_deadline;
    let mut cancelled = false;
    let mut cleanup_status = None;
    loop {
        let wait = match TrapCall::wait_invocation_terminal(invocation, 0, deadline) {
            Ok(wait) => wait,
            Err(_) if cleanup_status.is_some() => {
                // Once cancellation has started, inability to finish the cleanup wait is a
                // custody failure, not an ordinary provider cancellation.
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
        };
        match unsafe { invoke(wait) }.and_then(IpcWaitResult::from_invocation_call_success) {
            Ok(_) => break,
            Err(KernelCallError::Kernel(
                status @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch),
            )) => {
                if !cancelled {
                    let cancel = match TrapCall::invocation_cancel(invocation) {
                        Ok(cancel) => cancel,
                        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
                    };
                    match unsafe { invoke(cancel) }.and_then(KernelCallSuccess::expect_empty) {
                        Ok(())
                        | Err(KernelCallError::Kernel(
                            KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                        )) => {}
                        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
                    }
                    cancelled = true;
                    cleanup_status = Some(status);
                    // The operation deadline is never extended.  This one newly minted grace
                    // deadline exists only to reap this already-cancelled invocation and let the
                    // existing TakeResult/close path release its kernel resources.  Its provider
                    // envelope is never returned as a business result below.
                    deadline = invocation_cleanup_grace_deadline()
                        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                } else {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
            }
            Err(error) if cleanup_status.is_some() => {
                // The cancelled invocation must reach terminal before TakeResult.  Any other
                // outcome leaves its custody unresolved and is fatal to the local service.
                let _ = error;
                return Err(KernelCallError::NonCanonicalSuccess);
            }
            Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    let take = match TrapCall::invocation_take_result(
        invocation,
        RESULT_BYTES.get_ptr() as u64,
        INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64,
    ) {
        Ok(take) => take,
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    // SAFETY: RESULT_BYTES is the sole thread's live, writable scratch until copyout returns;
    // the successful delivery length bounds the envelope decoded below.
    let delivery =
        match unsafe { invoke(take) }.and_then(InvocationTakeResultDelivery::from_call_success) {
            Ok(delivery) => delivery,
            Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
        };
    // SAFETY: TakeResult copied this bounded prefix and the sole root thread consumes it before
    // another result delivery.
    let bytes = &RESULT_BYTES.get()[..delivery.envelope_bytes()];
    let envelope = InvocationResultEnvelope::decode(bytes)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if let Some(status) = cleanup_status {
        // A cancelled invocation's late provider reply, including QueueExhausted, is cleanup
        // evidence only.  Never expose it to the caller's business retry loop.
        return Err(KernelCallError::Kernel(status));
    }
    Ok(envelope)
}

#[cfg(target_os = "scriptos")]
fn mm_provider_failure_status(status: MmSystemMemoryProviderStatus) -> KernelStatus {
    match status {
        MmSystemMemoryProviderStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
        MmSystemMemoryProviderStatus::CapacityExceeded => KernelStatus::ResourceExhausted,
        MmSystemMemoryProviderStatus::Pending => KernelStatus::WouldBlock,
        MmSystemMemoryProviderStatus::StaleRequest
        | MmSystemMemoryProviderStatus::WrongPhase
        | MmSystemMemoryProviderStatus::Unavailable => KernelStatus::WrongState,
        MmSystemMemoryProviderStatus::Success => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn block_provider_failure_status(status: BlockServiceProviderStatus) -> KernelStatus {
    match status {
        BlockServiceProviderStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        BlockServiceProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
        BlockServiceProviderStatus::QueueExhausted => KernelStatus::ResourceExhausted,
        BlockServiceProviderStatus::Cancelled => KernelStatus::Cancelled,
        BlockServiceProviderStatus::DeviceError
        | BlockServiceProviderStatus::CompletionUnknown
        | BlockServiceProviderStatus::Unavailable => KernelStatus::WrongState,
        BlockServiceProviderStatus::Success => KernelStatus::AbiRevisionMismatch,
    }
}

#[cfg(target_os = "scriptos")]
fn now() -> Result<BootMonotonicInstant, KernelCallError> {
    let call =
        TrapCall::clock_now(raw_store_boot_clock_handle()).map_err(KernelCallError::Kernel)?;
    unsafe { invoke(call) }.and_then(BootMonotonicInstant::from_call_success)
}

#[cfg(target_os = "scriptos")]
fn service_deadline(relative_ticks: u64) -> Result<AbsoluteDeadline, KernelCallError> {
    now()?
        .checked_add_ticks(relative_ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

#[cfg(target_os = "scriptos")]
fn invocation_cleanup_grace_deadline() -> Result<AbsoluteDeadline, KernelCallError> {
    // This is a cleanup/reap window for one invocation after cancellation, never a new provider
    // operation deadline and never a budget for retrying its request.
    service_deadline(RAW_STORE_REQUEST_WINDOW_TICKS)
}

#[cfg(target_os = "scriptos")]
fn commit_raw_store_reply(reply: RawHandle, result: RawStoreServiceReply) {
    let call =
        TrapCall::raw_store_reply_commit(reply, result).unwrap_or_else(|_| fail_after_ready());
    finish_raw_store_reply(call);
}

#[cfg(target_os = "scriptos")]
fn commit_raw_store_rejection(reply: RawHandle, result: RawStoreServiceReply) {
    let call = TrapCall::raw_store_rejection_reply_commit(reply, result)
        .unwrap_or_else(|_| fail_after_ready());
    finish_raw_store_reply(call);
}

#[cfg(target_os = "scriptos")]
fn finish_raw_store_reply(call: TrapCall) {
    match unsafe { invoke(call) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => {}
        Err(_) => fail_after_ready(),
    }
}

#[cfg(target_os = "scriptos")]
fn yield_once() {
    match unsafe { invoke(TrapCall::yield_now()) }.and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {}
        Err(_) => {
            spin_loop();
            runtime_native::entry_contract_failure();
        }
    }
}

#[cfg(target_os = "scriptos")]
fn fail_before_ready(stage: RawStoreBootstrapFailureStage, status: KernelStatus) -> ! {
    let digest = raw_store_failure_digest(stage as u32, status as u32);
    if let Ok(call) = runtime_native::trap::TrapCall::boot_root_ready_failed(status as u32, digest)
    {
        let _ = unsafe { invoke(call) };
    }
    runtime_native::entry_contract_failure()
}

#[cfg(target_os = "scriptos")]
fn fail_after_ready() -> ! {
    let call = TrapCall::process_exit_declare(
        KernelStatus::WrongState as u32,
        RawStoreBootstrapFailureStage::RuntimeState as u32,
    );
    let _ = unsafe { invoke(call) };
    runtime_native::entry_contract_failure()
}

#[cfg(test)]
mod audit_floor_tests {
    use super::{
        allocation_tree_pages_for_capacity, audit_batch_physical_floor,
        audit_head_cas_physical_floor, mutation_storage_start_budget,
    };
    use shared::raw_store::{
        RAW_STORE_ARENA_OFFSET, RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES,
        RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES, RAW_STORE_PAGE_BYTES,
        RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES, RAW_STORE_REF_COW_MAX_AUTHORED_PAGES,
        RAW_STORE_SEGMENT_BYTES, RAW_STORE_TREE_PATH_MAX_PAGES,
    };

    #[test]
    fn contiguous_transfers_preserve_sparse_page_order_and_partial_tail() {
        let offsets = [0x2000, 0x3000, 0x5000, 0x6000, 0x7000];
        let mut buffer = [[0xaa; RAW_STORE_PAGE_BYTES]; 2];
        let mut disk = vec![0xaa; 0x9000];
        let mut requests = Vec::new();
        let mut ordinal = 0;
        while ordinal < offsets.len() {
            let (offset, count) = super::render_contiguous_pages(
                ordinal,
                offsets.len(),
                &mut buffer,
                |index, page| {
                    page.fill(index as u8 + 1);
                    Ok::<_, ()>(offsets[index])
                },
            )
            .unwrap();
            for (index, page) in buffer[..count].iter().enumerate() {
                let start = offset as usize + index * RAW_STORE_PAGE_BYTES;
                disk[start..start + RAW_STORE_PAGE_BYTES].copy_from_slice(page);
            }
            requests.push((offset, count));
            ordinal += count;
        }
        assert_eq!(requests, [(0x2000, 2), (0x5000, 2), (0x7000, 1)]);
        for (index, offset) in offsets.into_iter().enumerate() {
            assert!(
                disk[offset as usize..offset as usize + RAW_STORE_PAGE_BYTES]
                    .iter()
                    .all(|byte| *byte == index as u8 + 1)
            );
        }
        assert!(disk[0x4000..0x5000].iter().all(|byte| *byte == 0xaa));
        assert!(disk[0x8000..].iter().all(|byte| *byte == 0xaa));
    }

    #[test]
    fn multipage_transfer_uses_exact_namespace_blocks_and_capacity_end() {
        use shared::raw_store::RawStoreGeometry;
        let pages = shared::system_boot::RAW_STORE_BLOCK_BUFFER_PAGE_COUNT as usize;
        let bytes = pages as u64 * RAW_STORE_PAGE_BYTES as u64;
        let capacity =
            shared::raw_store::RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES;
        for block_bytes in [512, 1024, 2048, 4096] {
            let geometry =
                RawStoreGeometry::from_blocks(capacity / block_bytes, block_bytes as u32).unwrap();
            assert_eq!(
                super::page_block_range(geometry, capacity - bytes, pages),
                Some((
                    (capacity - bytes) / block_bytes,
                    (bytes / block_bytes) as u32
                ))
            );
            assert_eq!(
                super::page_block_range(
                    geometry,
                    capacity - bytes + RAW_STORE_PAGE_BYTES as u64,
                    pages
                ),
                None
            );
            assert_eq!(super::page_block_range(geometry, 0, 0), None);
        }
    }

    #[test]
    fn full_batch_floor_covers_two_generations_at_supported_segment_extremes() {
        let capacity = |segments| RAW_STORE_ARENA_OFFSET + segments * RAW_STORE_SEGMENT_BYTES;
        assert_eq!(
            audit_batch_physical_floor(capacity(63)),
            Some(160 * RAW_STORE_PAGE_BYTES as u64)
        );
        assert_eq!(
            audit_batch_physical_floor(capacity(1023)),
            Some(206 * RAW_STORE_PAGE_BYTES as u64)
        );
        assert_eq!(
            audit_head_cas_physical_floor(capacity(63)),
            Some(39 * RAW_STORE_PAGE_BYTES as u64)
        );
        assert_eq!(
            audit_head_cas_physical_floor(capacity(1023)),
            Some(62 * RAW_STORE_PAGE_BYTES as u64)
        );
        assert_eq!(audit_batch_physical_floor(capacity(63) - 1), None);
        assert_eq!(audit_head_cas_physical_floor(capacity(63) - 1), None);
    }

    #[test]
    fn mounted_allocation_tree_tightens_mutation_start_budget() {
        let capacity = |segments| RAW_STORE_ARENA_OFFSET + segments * RAW_STORE_SEGMENT_BYTES;
        let record_pages =
            1 + (RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES / RAW_STORE_PAGE_BYTES as u64) as usize;
        let commit_reads = 4 * RAW_STORE_TREE_PATH_MAX_PAGES + record_pages;
        let commit_cow = RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES
            + RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES
            + RAW_STORE_REF_COW_MAX_AUTHORED_PAGES
            + record_pages;
        let cas_reads = 5 * RAW_STORE_TREE_PATH_MAX_PAGES;
        let cas_cow =
            RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES + RAW_STORE_REF_COW_MAX_AUTHORED_PAGES;
        assert_eq!(allocation_tree_pages_for_capacity(capacity(63)), Some(3));
        assert_eq!(allocation_tree_pages_for_capacity(capacity(1023)), Some(26));
        assert_eq!(
            mutation_storage_start_budget(capacity(63), commit_reads, commit_cow),
            Some(888)
        );
        assert_eq!(
            mutation_storage_start_budget(capacity(63), cas_reads, cas_cow),
            Some(332)
        );
        assert_eq!(
            mutation_storage_start_budget(capacity(1023), commit_reads, commit_cow),
            Some(980)
        );
        assert_eq!(
            mutation_storage_start_budget(capacity(1023), cas_reads, cas_cow),
            Some(424)
        );
        assert_eq!(
            allocation_tree_pages_for_capacity(capacity(1023) + RAW_STORE_SEGMENT_BYTES),
            None
        );
    }
}

#[cfg(test)]
mod verified_receipt_tests {
    use super::{
        receipt_page_payload_offset, receipt_range_window, stage_page_slice, VerifiedObjectReceipt,
        VerifiedObjectReceiptRing, RUNTIME_VERIFIED_RECEIPTS,
    };

    const PAGE: usize = shared::raw_store::RAW_STORE_PAGE_BYTES;
    const P: u64 = PAGE as u64;

    fn receipt(
        payload_first_page: u64,
        payload_page_count: u32,
        payload_bytes: u64,
    ) -> VerifiedObjectReceipt {
        VerifiedObjectReceipt {
            object_id: [7; 32],
            header_offset: 0x40_0000,
            payload_first_page,
            payload_page_count,
            total_object_bytes: payload_bytes,
        }
    }

    fn ring_entry(ordinal: u64) -> VerifiedObjectReceipt {
        let mut object_id = [0; 32];
        object_id[0] = ordinal as u8;
        VerifiedObjectReceipt {
            object_id,
            header_offset: 0x10_0000 + ordinal * P,
            ..receipt(0x20_0000 + ordinal * P, 1, P)
        }
    }

    #[test]
    fn hit_requires_every_key_field_to_match() {
        let mut ring = VerifiedObjectReceiptRing::new();
        assert_eq!(ring.hit([7; 32], 0x40_0000), None);
        ring.record(receipt(0x80_0000, 16, 16 * P));
        assert_eq!(
            ring.hit([7; 32], 0x40_0000),
            Some(receipt(0x80_0000, 16, 16 * P))
        );
        // A different object id or header offset must fall back to full verification.
        assert_eq!(ring.hit([8; 32], 0x40_0000), None);
        assert_eq!(ring.hit([7; 32], 0x40_1000), None);
    }

    #[test]
    fn full_ring_overwrites_the_oldest_receipt() {
        let mut ring = VerifiedObjectReceiptRing::new();
        let capacity = RUNTIME_VERIFIED_RECEIPTS as u64;
        for ordinal in 0..capacity {
            ring.record(ring_entry(ordinal));
        }
        for ordinal in 0..capacity {
            assert!(
                ring.hit(ring_entry(ordinal).object_id, ring_entry(ordinal).header_offset)
                    .is_some()
            );
        }
        // The next two recordings overwrite the two oldest slots.
        for ordinal in capacity..capacity + 2 {
            ring.record(ring_entry(ordinal));
        }
        for ordinal in 0..capacity {
            let hit = ring.hit(ring_entry(ordinal).object_id, ring_entry(ordinal).header_offset);
            if ordinal < 2 {
                assert_eq!(hit, None, "receipt {ordinal} must have been overwritten");
            } else {
                assert!(hit.is_some(), "receipt {ordinal} must survive");
            }
        }
        assert!(ring
            .hit(ring_entry(capacity).object_id, ring_entry(capacity).header_offset)
            .is_some());
    }

    #[test]
    fn window_spans_exactly_the_requested_payload_pages() {
        // Six full payload pages beginning at page offset 0x30_0000.
        let entry = receipt(0x30_0000, 6, 6 * P);
        let window = receipt_range_window(&entry, 0, 6 * P).unwrap();
        assert_eq!(window.first_page_offset, 0x30_0000);
        assert_eq!(window.page_count, 6);
        assert_eq!(window.copied_bytes, 6 * P);
        // An unaligned window starting mid-page touches two pages.
        let window = receipt_range_window(&entry, P + 100, P).unwrap();
        assert_eq!(window.first_page_offset, 0x30_0000 + P);
        assert_eq!(window.page_count, 2);
        assert_eq!(window.copied_bytes, P);
        // The request clamps at the payload end: fewer bytes than requested.
        let window = receipt_range_window(&entry, 5 * P + 2048, 4 * P).unwrap();
        assert_eq!(window.first_page_offset, 0x30_0000 + 5 * P);
        assert_eq!(window.page_count, 1);
        assert_eq!(window.copied_bytes, 2048);
        // A request at the very end of the payload publishes zero bytes.
        let window = receipt_range_window(&entry, 6 * P, P).unwrap();
        assert_eq!(window.first_page_offset, 0x30_0000 + 6 * P);
        assert_eq!(window.page_count, 0);
        assert_eq!(window.copied_bytes, 0);
    }

    #[test]
    fn window_rejects_requests_the_full_verifier_rejects() {
        let entry = receipt(0x30_0000, 1, P);
        assert_eq!(receipt_range_window(&entry, 0, 0), None);
        assert_eq!(
            receipt_range_window(&entry, 0, shared::raw_store::RAW_STORE_MAX_TRANSFER_BYTES + 1),
            None
        );
        assert_eq!(receipt_range_window(&entry, P + 1, P), None);
    }

    /// Synthetic object layout used by the byte-assembly differential: six payload
    /// pages at a device offset far above every payload bound (as in a real store,
    /// where data pages start at RAW_STORE_ARENA_OFFSET), with a partial last page
    /// and position-dependent page bytes so any mis-slice is visible.
    struct SyntheticObject {
        disk: Vec<u8>,
        receipt: VerifiedObjectReceipt,
    }

    impl SyntheticObject {
        fn new() -> Self {
            let payload_first_page =
                shared::raw_store::RAW_STORE_ARENA_OFFSET + 7 * P;
            let payload_page_count = 6u32;
            let payload_bytes = 5 * P + 2048;
            let disk_len = payload_first_page as usize + payload_page_count as usize * PAGE;
            let mut disk = vec![0u8; disk_len];
            for page_index in 0..payload_page_count as usize {
                for (offset, byte) in disk
                    [payload_first_page as usize + page_index * PAGE..]
                    [..PAGE]
                    .iter_mut()
                    .enumerate()
                {
                    *byte = ((page_index as u32 * 31 + offset as u32) % 253) as u8;
                }
            }
            Self {
                disk,
                receipt: receipt(payload_first_page, payload_page_count, payload_bytes),
            }
        }

        /// The bytes a correct range reply must contain, cut directly from the
        /// device image at the object's payload window.
        fn expected_window(&self, object_offset: u64, copied_bytes: u64) -> Vec<u8> {
            let start = self.receipt.payload_first_page as usize + object_offset as usize;
            self.disk[start..start + copied_bytes as usize].to_vec()
        }

        /// Fast-path assembly composed exactly as `publish_verified_receipt_range`
        /// is: window computation, batched fetching by device offset, payload
        /// coordinate mapping and per-page staging through the shipped functions.
        fn fast_assembly(
            &self,
            object_offset: u64,
            requested_bytes: u64,
            batch_pages: usize,
        ) -> Vec<u8> {
            let window = receipt_range_window(&self.receipt, object_offset, requested_bytes)
                .expect("fast window must accept every differential request");
            let range_end = object_offset + window.copied_bytes;
            let mut output = vec![0u8; window.copied_bytes as usize];
            let mut staged = 0usize;
            let mut fetched_pages = 0u64;
            while fetched_pages < window.page_count {
                let pages = ((window.page_count - fetched_pages) as usize).min(batch_pages);
                let batch_offset =
                    window.first_page_offset + fetched_pages * P;
                for index in 0..pages {
                    let page_payload_start = receipt_page_payload_offset(
                        self.receipt.payload_first_page,
                        window.first_page_offset,
                        fetched_pages,
                        index,
                    );
                    let page =
                        &self.disk[batch_offset as usize + index * PAGE..][..PAGE];
                    staged += stage_page_slice(
                        &mut output,
                        staged,
                        object_offset,
                        range_end,
                        page_payload_start,
                        page,
                    );
                }
                fetched_pages += pages as u64;
            }
            assert_eq!(staged as u64, window.copied_bytes);
            output
        }

        /// Slow-path assembly transcribed from
        /// `shared::raw_store::RawStoreObjectRangeVerifier::consume` (the range
        /// verifier type has private fields and cannot be constructed outside the
        /// shared crate): payload-relative page starts, window intersection, and
        /// page-at-a-time consumption with an arbitrary read batching.
        fn slow_reference(
            &self,
            object_offset: u64,
            requested_bytes: u64,
            batch_pages: usize,
        ) -> Vec<u8> {
            let range_end = (object_offset + requested_bytes).min(self.receipt.total_object_bytes);
            let copied_bytes = (range_end - object_offset) as usize;
            let mut output = vec![0u8; copied_bytes];
            let mut staged = 0usize;
            let mut next_page = 0u64;
            let total_pages = u64::from(self.receipt.payload_page_count);
            while next_page < total_pages {
                let pages = ((total_pages - next_page) as usize).min(batch_pages);
                for index in 0..pages {
                    let page_start = (next_page + index as u64) * P;
                    let disk_page =
                        self.receipt.payload_first_page as usize + page_start as usize;
                    let page = &self.disk[disk_page..disk_page + PAGE];
                    let page_end = (page_start + P).min(self.receipt.total_object_bytes);
                    let copy_start = page_start.max(object_offset);
                    let copy_end = page_end.min(range_end);
                    if copy_start < copy_end {
                        let from = (copy_start - page_start) as usize;
                        let byte_count = (copy_end - copy_start) as usize;
                        output[staged..staged + byte_count]
                            .copy_from_slice(&page[from..from + byte_count]);
                        staged += byte_count;
                    }
                }
                next_page += pages as u64;
            }
            assert_eq!(staged, copied_bytes);
            output
        }

        /// The shipped b2e3ddf8 assembly: device page offsets compared directly
        /// against the payload-relative window. Kept as a negative control so this
        /// test keeps failing if the coordinate mix-up ever returns.
        fn buggy_assembly_staged_len(&self, object_offset: u64, requested_bytes: u64) -> usize {
            let window = receipt_range_window(&self.receipt, object_offset, requested_bytes)
                .expect("window must accept every differential request");
            let range_end = object_offset + window.copied_bytes;
            let mut staged = 0usize;
            for index in 0..window.page_count as usize {
                let page_start =
                    window.first_page_offset + index as u64 * P;
                let copy_start = page_start.max(object_offset);
                let copy_end = (page_start + P).min(range_end);
                if copy_start < copy_end {
                    staged += (copy_end - copy_start) as usize;
                }
            }
            staged
        }
    }

    #[test]
    fn fast_path_assembly_matches_slow_path_rule_byte_for_byte() {
        let object = SyntheticObject::new();
        let windows = [
            (0, 2 * P),              // aligned, multi-page
            (P + 100, P),            // unaligned, crosses two pages
            (P, 3 * P),              // crosses read-batch boundaries
            (4 * P + 2048, 2 * P),   // tail clamps at the payload end
            (object.receipt.total_object_bytes, P), // zero-copy end
        ];
        for (object_offset, requested_bytes) in windows {
            let expected = object.expected_window(
                object_offset,
                (object_offset + requested_bytes)
                    .min(object.receipt.total_object_bytes)
                    - object_offset,
            );
            // Slow-path rule with the service batching (16 pages).
            assert_eq!(
                object.slow_reference(object_offset, requested_bytes, 16),
                expected,
                "slow reference diverged for offset {object_offset}"
            );
            // Fast-path functions with several batchings must all match it.
            for batch_pages in [1usize, 2, 3, 16] {
                assert_eq!(
                    object.fast_assembly(object_offset, requested_bytes, batch_pages),
                    expected,
                    "fast assembly diverged for offset {object_offset}, batch {batch_pages}"
                );
            }
            // The b2e3ddf8 regression staged zero bytes for every far-from-zero
            // payload location; this assertion fails if that logic returns. (The
            // zero-copy end window expects no bytes, so the control agrees there.)
            if !expected.is_empty() {
                assert_ne!(
                    object.buggy_assembly_staged_len(object_offset, requested_bytes),
                    expected.len(),
                    "regression control must differ for offset {object_offset}"
                );
            }
        }
    }
}

#[cfg(not(target_os = "scriptos"))]
fn main() {}
