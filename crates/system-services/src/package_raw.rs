//! Package's Native journal reader, using the original raw Endpoint and terminal custody path.
//! Catalog objects, winner records and the record-owned storage-mapping streams reuse the same
//! 64 KiB owner window and caller-owned scratch. Revision Refs are observed independently of
//! journal terminals, and a winner record's length comes from the first ReadObjectRange reply,
//! never from the catalog node.

use crate::{
    boot_invocation,
    package_catalog::{self, VerifiedCatalog},
    package_recovery::{Error, RecoveredJournal, MAX_HISTORY_RECORDS},
};
use alloc::vec::Vec;
use core::cell::RefCell;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::bootstrap_catalog::CatalogBinding;
use shared::build_provenance::{
    verify_build_provenance_attestation, BuildProvenanceError, BuildProvenanceView,
    TrustedProvenanceKey, BUILD_PROVENANCE_BYTES, MAX_TRUSTED_PROVENANCE_KEYS,
};
use shared::dependency_forest::MAX_NODES;
use shared::kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle};
use shared::package_object_storage::{self, ObjectVerifier, RootDescriptor, MAX_READ_BYTES};
use shared::package_publication::revision_ref_key;
use shared::package_record::{self, PackageRecord};
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreEndpointRequest as Request, RawStoreProviderStatus as Status, RawStoreRefObservation,
    RawStoreServiceReply, RawStoreSessionObservation, RAW_STORE_REF_OBSERVATION_BYTES,
    RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::startup_abi::{
    STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES,
};
use shared::system_boot::PACKAGE_RAW_READ_WINDOW_BYTES;

pub use crate::boot_invocation::RawCallError as ReadError;

/// Private object bytes acquired from the immutable winner admitted before Package Ready.
/// The query keeps that exact publication live and reads through RawStore's authenticated path.
/// This move-only producer input owns its allocation, not a Raw window or caller mapping.
pub struct VerifiedPackageObject {
    publication: shared::package_catalog_service::NodePublication,
    trust_epoch: u64,
    content: CheckedContent,
}

impl VerifiedPackageObject {
    pub(crate) fn publication(&self) -> shared::package_catalog_service::NodePublication {
        self.publication
    }

    pub(crate) fn trust_epoch(&self) -> u64 {
        self.trust_epoch
    }

    pub(crate) fn object_index(&self) -> u64 {
        self.content.index
    }

    pub(crate) fn kind(&self) -> shared::package_manifest::ObjectKind {
        self.content.kind
    }

    pub(crate) fn hash(&self) -> [u8; 32] {
        self.content.hash
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.content.bytes
    }
}

struct CheckedContent {
    index: u64,
    kind: shared::package_manifest::ObjectKind,
    hash: [u8; 32],
    bytes: Vec<u8>,
}

pub(crate) struct VerifiedPackageRead {
    pub(crate) total: u64,
    pub(crate) copied: usize,
    pub(crate) object: Option<VerifiedPackageObject>,
}

struct CheckedRecordRange {
    total: u64,
    copied: usize,
    content: Option<CheckedContent>,
}

/// Read the authenticated session, Head, complete history and its original publication indices.
/// The returned session is the original observation, not a reservation or a fresh mutation ID.
///
/// # Safety
/// The Package Entry must validate these actual initial ProcessSelf/Clock/raw Endpoint handles,
/// current role/generation and exclusive Package domain binding before calling. owner_page must
/// be the exact live page-aligned, 64 KiB Ordinary RW MM owner mapping for buffer, under the
/// sealed WriteTransferred/ReturnOnAnyTerminal contract. The sole caller owns it without aliases
/// or outstanding invocations, and performs no Package-domain writes during this recovery.
/// The calling stack is Ordinary so the public request descriptor can be snapshotted from it.
/// request_ticks comes from the sealed call policy, never a request payload. No Rust reference
/// to the owner page may span an invocation. On any error enter pre-Ready failure/D90 without
/// accessing or scrubbing the transferred window: terminal cleanup may not have proved return.
/// This verifies journal facts only; complete packages/current trust and Ready remain separate.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredJournal,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    // SAFETY: Entry supplies the exact sealed handles, owner mapping and exclusive lifetime above.
    unsafe {
        recover_with(
            history,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive raw owner page alive
                // across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn recover_with(
    history: &mut RecoveredJournal,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    history.invalidate();
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 || request_ticks == 0
    {
        return Err(Error::Source(ReadError::Body));
    }
    let call = RefCell::new(|request| {
        bootstrap_raw_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
            request,
            execute,
        )
    });
    let reply = call.borrow_mut()(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    // SAFETY: TakeResult plus both closes completed with successful original delivery. Copy the
    // session observation now; no reference to this page survives the next call.
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Source(ReadError::Body))?
    };
    // SAFETY: only the sealed original owner window is consumed after a successful raw return.
    let head = unsafe {
        read_ref(
            shared::package_publication::journal_head_key(),
            buffer,
            owner_page,
            &mut *call.borrow_mut(),
        )
    };
    history.recover(
        session.store_id(),
        session.anchor_generation(),
        head,
        MAX_HISTORY_RECORDS as u64,
        |id, output| {
            if output.is_empty() || output.len() > RAW_STORE_PAGE_BYTES {
                return Err(ReadError::Body);
            }
            let reply = call.borrow_mut()(Request::ReadObjectRange {
                object_id: words(id),
                object_offset: 0,
                requested_bytes: output.len() as u64,
                buffer_offset: 0,
                buffer,
            })?;
            require_success(reply)?;
            let [total, copied] = reply.inline_words();
            if copied > output.len() as u64 {
                return Err(ReadError::Body);
            }
            // SAFETY: successful original terminal delivery restored this owner mapping. The
            // bounded copy ends before the next invocation; core checks exact total/copy/raw ID.
            let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied as usize) };
            output[..bytes.len()].copy_from_slice(bytes);
            Ok((total, bytes.len()))
        },
        |key| {
            // SAFETY: the reader serializes all calls on the same exact returned owner window.
            unsafe { read_ref(key, buffer, owner_page, &mut *call.borrow_mut()) }
        },
    )?;
    Ok(session)
}

/// Observe one Ref through the same owner window as [`recover`]. `NotFound` is `Ok(None)`,
/// not a source failure. Kernel and other provider errors remain fail-stop.
pub(crate) unsafe fn read_revision_ref_with(
    key: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<([u8; 32], u64)>, Error<ReadError>> {
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 || request_ticks == 0
    {
        return Err(Error::Source(ReadError::Body));
    }
    let mut call = |request| {
        bootstrap_raw_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
            request,
            execute,
        )
    };
    unsafe { read_ref(key, buffer, owner_page, &mut call) }.map_err(Error::Source)
}

unsafe fn read_ref(
    key: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<Option<([u8; 32], u64)>, ReadError> {
    let reply = call(Request::ReadRef {
        ref_key: words(key),
        buffer_offset: 0,
        buffer,
    })?;
    if reply.status() == Status::NotFound {
        return Ok(None);
    }
    require_success(reply)?;
    // SAFETY: the caller guarantees the exact MM owner mapping; raw_call completed original
    // TakeResult and both closes before success. Failed/noncanonical replies never read the page.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_REF_OBSERVATION_BYTES) };
    let reference = RawStoreRefObservation::from_le_bytes(bytes.try_into().unwrap())
        .filter(|reference| reply.matches_ref_observation(*reference))
        .ok_or(ReadError::Body)?;
    Ok(Some((reference.object_id(), reference.ref_sequence())))
}

fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    match reply.status() {
        Status::Success => Ok(()),
        status => Err(ReadError::Provider(status)),
    }
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

/// Copy the catalog object named by `expected` through the 64 KiB owner window into `destination`.
/// `observed_store` is the authenticated session store. The reader does not parse catalog syntax
/// or journal publication; `destination` is not a verified catalog on error.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`recover`]. No Rust reference to the
/// owner page may span an invocation. Failed reads must not be treated as absence or Success.
#[cfg(target_os = "scriptos")]
pub unsafe fn read_catalog(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
) -> Result<usize, Error<ReadError>> {
    unsafe {
        read_catalog_with(
            expected,
            observed_store,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive raw owner page alive
                // across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn read_catalog_with(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error<ReadError>> {
    let length = expected.byte_length();
    if observed_store != expected.store_id() || (destination.len() as u64) < length {
        return Err(Error::Input);
    }
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 || request_ticks == 0
    {
        return Err(Error::Source(ReadError::Body));
    }
    let length = length as usize;
    let mut offset = 0usize;
    while offset < length {
        let chunk = core::cmp::min(PACKAGE_RAW_READ_WINDOW_BYTES, length - offset) as u64;
        let reply = bootstrap_raw_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
            Request::ReadObjectRange {
                object_id: words(expected.object_id()),
                object_offset: offset as u64,
                requested_bytes: chunk,
                buffer_offset: 0,
                buffer,
            },
            execute,
        )
        .map_err(Error::Source)?;
        require_success(reply).map_err(Error::Source)?;
        let [total, copied] = reply.inline_words();
        let next = (offset as u64)
            .checked_add(copied)
            .ok_or(Error::Source(ReadError::Body))?;
        if total != expected.byte_length()
            || copied == 0
            || copied > chunk
            || next > expected.byte_length()
        {
            return Err(Error::Source(ReadError::Body));
        }
        let copied = copied as usize;
        // SAFETY: TakeResult plus both closes completed with successful original delivery.
        // The bounded copy ends before the next invocation; no owner reference survives it.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        destination[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(&destination[..length]);
    if *hash.finalize().as_bytes() != expected.object_id() {
        return Err(Error::Identity);
    }
    Ok(length)
}

#[derive(Debug, PartialEq, Eq)]
pub enum CatalogBindError {
    Read(Error<ReadError>),
    Verify(package_catalog::Error),
}

/// Copy the winner record named `object_id` through the 64 KiB owner window into `destination`.
/// A catalog node carries the winner record ID but not its length, so the first reply's total is
/// the complete object length: it must be nonzero and at most [`package_record::MAX_BYTES`], and
/// `destination` must cover it. The copied bytes must then hash to `object_id` exactly as in
/// [`read_catalog`]. A missing object, a short copy or a hash mismatch is a source failure, never
/// absence and never an empty publication.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`recover`]. No Rust reference to the
/// owner page may span an invocation.
pub(crate) unsafe fn read_object_with(
    object_id: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error<ReadError>> {
    unsafe {
        read_object_budgeted_with(
            object_id,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            None,
            execute,
        )
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn read_object_budgeted_with(
    object_id: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    mut budget: Option<&mut ContentQueryBudget>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error<ReadError>> {
    if destination.len() < package_record::MAX_BYTES {
        return Err(Error::Input);
    }
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 || request_ticks == 0
    {
        return Err(Error::Source(ReadError::Body));
    }
    let mut offset = 0usize;
    let mut total = 0u64;
    while offset == 0 || offset < total as usize {
        // The complete length is unknown before the first reply, so the first request probes
        // one owner window. Later requests are bounded by the discovered length.
        let chunk = if offset == 0 {
            PACKAGE_RAW_READ_WINDOW_BYTES
        } else {
            core::cmp::min(PACKAGE_RAW_READ_WINDOW_BYTES, total as usize - offset)
        };
        let reply = raw_query_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
            Request::ReadObjectRange {
                object_id: words(object_id),
                object_offset: offset as u64,
                requested_bytes: chunk as u64,
                buffer_offset: 0,
                buffer,
            },
            budget.as_deref_mut(),
            execute,
        )
        .map_err(Error::Source)?;
        require_success(reply).map_err(Error::Source)?;
        let [reported, copied] = reply.inline_words();
        if offset == 0 {
            if reported == 0
                || reported > package_record::MAX_BYTES as u64
                || reported > destination.len() as u64
            {
                return Err(Error::Source(ReadError::Body));
            }
            total = reported;
        } else if reported != total {
            return Err(Error::Source(ReadError::Body));
        }
        let remaining = total
            .checked_sub(offset as u64)
            .ok_or(Error::Source(ReadError::Body))?;
        if copied == 0 || copied > chunk as u64 || copied > remaining {
            return Err(Error::Source(ReadError::Body));
        }
        let copied = copied as usize;
        // SAFETY: TakeResult plus both closes completed with successful original delivery.
        // The bounded copy ends before the next invocation; no owner reference survives it.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        destination[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
    }
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(&destination[..total as usize]);
    if *hash.finalize().as_bytes() != object_id {
        return Err(Error::Identity);
    }
    Ok(total as usize)
}

#[derive(Debug, PartialEq, Eq)]
pub enum WinnerRecordError {
    /// Raw source, custody, protocol or object-identity failure. Never absence.
    Read(Error<ReadError>),
    /// The copied winner object is not one canonical PackageRecord.
    Record(package_record::Error),
    /// The record manifest revision or a provenance payload revision differs from the bound
    /// catalog node or historical publication revision.
    Revision,
    /// One provenance payload fails the independent current trust policy.
    Provenance(BuildProvenanceError),
    /// The provenance slots are not strictly increasing in full 512-byte lexical order.
    AttestationOrder,
    /// One record-owned object or provenance mapping failed its streaming byte check.
    Storage(package_object_storage::Error),
    /// Complete immutable objects fail the shared Native content/profile admission.
    Profile(package_native_core::native_profile::Error),
    /// The complete object buffers cannot fit the caller's allocator budget.
    Capacity,
    /// A canonical service request names an absent component or an out-of-range offset.
    InvalidRange,
}

/// One provider query's actual Raw business-call count and absolute end. This is local
/// accounting, not a domain grant; only the authenticated provider range entry constructs it.
struct ContentQueryBudget {
    end: AbsoluteDeadline,
    remaining: u32,
    guard: Option<RawHandle>,
}

fn check_query_closure(record: &PackageRecord<'_>) -> Result<(), WinnerRecordError> {
    use shared::system_boot::{
        PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES, PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES,
    };
    let proof = record.provenance_mapping().byte_length();
    if proof > PACKAGE_CONTENT_QUERY_MAX_PROVENANCE_BYTES {
        return Err(WinnerRecordError::Capacity);
    }
    let mut total = proof;
    for index in 0..record.manifest().counts()[0] {
        let length = record
            .manifest()
            .object(index)
            .ok_or(WinnerRecordError::Record(package_record::Error::Mapping))?
            .byte_length;
        total = total
            .checked_add(length)
            .ok_or(WinnerRecordError::Capacity)?;
    }
    if total > PACKAGE_CONTENT_QUERY_MAX_CLOSURE_BYTES {
        return Err(WinnerRecordError::Capacity);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
/// Startup reads share Assembler's existing same-end admission wait. This does not change
/// the independent per-query business-call budget or replay any accepted Raw invocation.
fn bootstrap_raw_call(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let end = boot_invocation::deadline(clock, ticks, execute).map_err(ReadError::Kernel)?;
    boot_invocation::raw_call_with_admission_wait(
        process_self,
        clock,
        endpoint,
        end,
        ticks,
        shared::system_boot::PACKAGE_IDLE_SLEEP_TICKS,
        request,
        execute,
    )
}

fn raw_query_call(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    request: Request,
    budget: Option<&mut ContentQueryBudget>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    use shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS;

    let Some(budget) = budget else {
        return bootstrap_raw_call(process_self, clock, endpoint, ticks, request, execute);
    };
    if budget.remaining == 0 {
        return Err(ReadError::Capacity);
    }
    let now = execute(
        TrapCall::clock_now(clock).map_err(|s| ReadError::Kernel(KernelCallError::Kernel(s)))?,
    )
    .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
    .map_err(ReadError::Kernel)?;
    if now.clock_epoch() != budget.end.clock_epoch {
        return Err(ReadError::OuterDeadline(KernelStatus::ClockEpochMismatch));
    }
    if now.ticks() >= budget.end.ticks {
        return Err(ReadError::OuterDeadline(KernelStatus::DeadlineExceeded));
    }
    let mut end =
        now.checked_add_ticks(ticks)
            .ok_or(ReadError::Kernel(KernelCallError::Kernel(
                KernelStatus::ResourceExhausted,
            )))?;
    end.ticks = core::cmp::min(end.ticks, budget.end.ticks);

    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        if budget.remaining == 0 {
            return Err(ReadError::Capacity);
        }
        // Debit exactly when this request reaches Raw Endpoint Start. Failed descriptor or
        // Snapshot preparation has not consumed a provider business invocation.
        let mut exhausted = false;
        let mut counted_execute = |call: TrapCall| {
            let is_start = matches!(
                shared::kernel_abi::decode_request(call.call() as u64, call.words()),
                Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(cap))
                    if cap.target == endpoint && cap.control.operation() == request.operation()
            );
            if is_start {
                if budget.remaining == 0 {
                    exhausted = true;
                    return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted));
                }
                budget.remaining -= 1;
            }
            execute(call)
        };
        let result = match budget.guard {
            Some(guard) => boot_invocation::raw_call_with_deadline_guarded(
                process_self,
                clock,
                endpoint,
                end,
                ticks,
                request,
                guard,
                &mut counted_execute,
            ),
            None => boot_invocation::raw_call_with_deadline(
                process_self,
                clock,
                endpoint,
                end,
                ticks,
                request,
                &mut counted_execute,
            ),
        };
        drop(counted_execute);
        if exhausted {
            return Err(ReadError::Capacity);
        }
        match result {
            // This typed refusal proves no Invocation and successful descriptor Close. The
            // business invocation budget still counts the attempted Raw Start exactly once.
            Err(error @ ReadError::StartRefused(KernelStatus::WouldBlock)) => {
                if attempt + 1 == C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
                    return Err(error);
                }
                if budget.remaining == 0 {
                    return Err(ReadError::Capacity);
                }
                execute(TrapCall::yield_now())
                    .and_then(KernelCallSuccess::expect_empty)
                    .map_err(ReadError::Kernel)?;
                let now = execute(
                    TrapCall::clock_now(clock)
                        .map_err(|s| ReadError::Kernel(KernelCallError::Kernel(s)))?,
                )
                .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
                .map_err(ReadError::Kernel)?;
                if now.clock_epoch() != end.clock_epoch {
                    return Err(ReadError::OuterDeadline(KernelStatus::ClockEpochMismatch));
                }
                if now.ticks() >= end.ticks {
                    return Err(ReadError::OuterDeadline(KernelStatus::DeadlineExceeded));
                }
            }
            result => return result.map_err(Into::into),
        }
    }
    Err(ReadError::StartRefused(KernelStatus::WouldBlock))
}

/// Read one bounded component of the exact approved catalog publication. Only the provider
/// that authenticated Receive may call this. `policy_preimage` is the independent machine trust
/// selector, and `expected_store` is its bound catalog store. Request bytes provide neither.
/// The private output is not publishable until the full function succeeds.
///
/// # Safety
/// Same sealed Package handles, 64 KiB exclusive Raw owner mapping and scratch contract as
/// `verify_winner_records_with`. Output must be separate private storage, not the caller Buffer
/// or Raw owner window. No borrow of either transferred window survives an invocation.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn read_package_range_with(
    expected_store: [u8; 32],
    policy_preimage: &[u8],
    publication: shared::package_catalog_service::NodePublication,
    request: shared::package_catalog_service::Request,
    end: AbsoluteDeadline,
    guard: Option<RawHandle>,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    scratch: &mut [u8],
    output: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<VerifiedPackageRead, WinnerRecordError> {
    use shared::package_catalog_service::Request as PackageRequest;
    let (revision, requested) = match request {
        PackageRequest::ReadRecordRange {
            revision,
            requested_bytes,
            ..
        } => (revision, requested_bytes),
        PackageRequest::ReadContentRange {
            revision,
            requested_bytes,
            ..
        } => (revision, requested_bytes),
        PackageRequest::ReadProvenanceRange {
            revision,
            requested_bytes,
            ..
        } => (revision, requested_bytes),
        PackageRequest::AcquireSource { revision, .. } => (revision, 0),
        _ => return Err(WinnerRecordError::InvalidRange),
    };
    if revision != publication.revision
        || publication.winner_record_id == [0; 32]
        || publication.ref_sequence == 0
        || publication.ref_sequence == u64::MAX
        || expected_store == [0; 32]
        || !end.is_well_formed()
        || end.clock_epoch == 0
        || output.len() < requested as usize
        || scratch.len() < MAX_READ_BYTES
        || destination.len() < package_record::MAX_BYTES
        || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0
        || request_ticks == 0
    {
        return Err(WinnerRecordError::InvalidRange);
    }
    let (epoch, _, _) = decode_current_trust(policy_preimage)?;
    let mut budget = ContentQueryBudget {
        end,
        remaining: shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
        guard,
    };
    let session_request = Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    };
    let reply = raw_query_call(
        process_self,
        clock,
        raw_endpoint,
        request_ticks,
        session_request,
        Some(&mut budget),
        execute,
    )
    .map_err(|e| WinnerRecordError::Read(Error::Source(e)))?;
    require_success(reply).map_err(|e| WinnerRecordError::Read(Error::Source(e)))?;
    // SAFETY: exact successful terminal/custody return; this copy ends before the next call.
    let _session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|s| reply.matches_session_observation(*s) && s.store_id() == expected_store)
            .ok_or(WinnerRecordError::Read(Error::Source(ReadError::Body)))?
    };
    let check_ref = |budget: &mut ContentQueryBudget, execute: &mut _| {
        let mut call = |r| {
            raw_query_call(
                process_self,
                clock,
                raw_endpoint,
                request_ticks,
                r,
                Some(&mut *budget),
                execute,
            )
        };
        // SAFETY: serialized calls on the same exclusive returned owner window.
        let observed =
            unsafe { read_ref(revision_ref_key(revision), buffer, owner_page, &mut call) }
                .map_err(|e| WinnerRecordError::Read(Error::Source(e)))?;
        if observed != Some((publication.winner_record_id, publication.ref_sequence)) {
            return Err(WinnerRecordError::Read(Error::Source(ReadError::Body)));
        }
        Ok(())
    };
    check_ref(&mut budget, execute)?;
    // Ready is published only after every winner has passed complete Native/current-trust
    // admission. This exact publication remains bound to that boot catalog; query both Refs
    // around the read and let RawStore authenticate each object's first read (D140).
    let checked = unsafe {
        read_admitted_record_range_with(
            publication.winner_record_id,
            revision,
            request,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            scratch,
            output,
            &mut budget,
            execute,
        )
    }?;
    check_ref(&mut budget, execute)?;
    // Verify the same outer end after all business reads. Runtime still performs its late
    // Buffer Describe against this deadline before any caller mapping dereference.
    let now = execute(TrapCall::clock_now(clock).map_err(|s| {
        WinnerRecordError::Read(Error::Source(ReadError::Kernel(KernelCallError::Kernel(s))))
    })?)
    .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
    .map_err(|e| WinnerRecordError::Read(Error::Source(ReadError::Kernel(e))))?;
    if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
        let status = if now.clock_epoch() != end.clock_epoch {
            KernelStatus::ClockEpochMismatch
        } else {
            KernelStatus::DeadlineExceeded
        };
        return Err(WinnerRecordError::Read(Error::Source(
            ReadError::OuterDeadline(status),
        )));
    }
    // Publish the owned bytes only after the same winner Ref and outer deadline are checked
    // again. Only AcquireSource retains the complete selected object allocation.
    Ok(VerifiedPackageRead {
        total: checked.total,
        copied: checked.copied,
        object: checked.content.map(|content| VerifiedPackageObject {
            publication,
            trust_epoch: epoch,
            content,
        }),
    })
}

/// Read from the same immutable winner admitted before Package Ready. This is not an
/// admission path: the provider supplies the boot catalog's publication, never caller bytes.
#[allow(clippy::too_many_arguments)]
unsafe fn read_admitted_record_range_with(
    object_id: [u8; 32],
    revision: [u8; 32],
    request: shared::package_catalog_service::Request,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    scratch: &mut [u8],
    output: &mut [u8],
    budget: &mut ContentQueryBudget,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<CheckedRecordRange, WinnerRecordError> {
    use shared::package_catalog_service::Request as P;
    let length = unsafe {
        read_object_budgeted_with(
            object_id,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            Some(&mut *budget),
            execute,
        )
    }
    .map_err(WinnerRecordError::Read)?;
    let record = PackageRecord::parse(&destination[..length]).map_err(WinnerRecordError::Record)?;
    let manifest = record.manifest();
    if manifest.revision_digest() != revision {
        return Err(WinnerRecordError::Revision);
    }
    check_query_closure(&record)?;
    let (mapping, total, offset, requested) = match request {
        P::ReadRecordRange {
            record_offset,
            requested_bytes,
            ..
        } => (None, length as u64, record_offset, requested_bytes),
        P::ReadContentRange { object_index, .. } | P::AcquireSource { object_index, .. } => {
            let index =
                usize::try_from(object_index).map_err(|_| WinnerRecordError::InvalidRange)?;
            let object = manifest
                .object(index)
                .ok_or(WinnerRecordError::InvalidRange)?;
            let mapping = record
                .object_mapping(index)
                .ok_or(WinnerRecordError::InvalidRange)?;
            let (offset, requested) = match request {
                P::ReadContentRange {
                    content_offset,
                    requested_bytes,
                    ..
                } => (content_offset, requested_bytes),
                _ if object.byte_length != 0 && object.byte_length <= 1 << 20 => (0, 0),
                _ => return Err(WinnerRecordError::InvalidRange),
            };
            (Some(mapping), object.byte_length, offset, requested)
        }
        P::ReadProvenanceRange {
            provenance_offset,
            requested_bytes,
            ..
        } => {
            let mapping = record.provenance_mapping();
            (
                Some(mapping),
                mapping.byte_length(),
                provenance_offset,
                requested_bytes,
            )
        }
        _ => return Err(WinnerRecordError::InvalidRange),
    };
    let acquire = matches!(request, P::AcquireSource { .. });
    if offset >= total || requested == 0 && !acquire {
        return Err(WinnerRecordError::InvalidRange);
    }
    let copied = usize::try_from(requested.min(total - offset))
        .map_err(|_| WinnerRecordError::InvalidRange)?;
    if copied > output.len() {
        return Err(WinnerRecordError::InvalidRange);
    }
    let mut content = None;
    if let Some(mapping) = mapping {
        let mut owned = Vec::new();
        let bytes = if acquire {
            let length = usize::try_from(total).map_err(|_| WinnerRecordError::Capacity)?;
            owned
                .try_reserve_exact(length)
                .map_err(|_| WinnerRecordError::Capacity)?;
            owned.resize(length, 0);
            owned.as_mut_slice()
        } else {
            &mut output[..copied]
        };
        unsafe {
            read_admitted_mapping_range_with(
                &mapping,
                offset,
                bytes,
                scratch,
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                budget,
                execute,
            )
        }?;
        if let P::AcquireSource { object_index, .. } = request {
            let object = manifest
                .object(object_index as usize)
                .ok_or(WinnerRecordError::InvalidRange)?;
            content = Some(CheckedContent {
                index: object_index,
                kind: object.kind,
                hash: object.hash,
                bytes: owned,
            });
        }
    } else {
        let start = offset as usize;
        output[..copied].copy_from_slice(&destination[start..start + copied]);
    }
    Ok(CheckedRecordRange {
        total,
        copied,
        content,
    })
}

/// Follow the admitted mapping's index chain to the requested fragments. RawStore owns
/// first-read content authentication and liveness; this reader neither rehashes payloads nor
/// reads unrelated fragments. Every copy still checks its exact Raw object length and range.
#[allow(clippy::too_many_arguments)]
unsafe fn read_admitted_mapping_range_with(
    mapping: &RootDescriptor,
    offset: u64,
    output: &mut [u8],
    scratch: &mut [u8],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    budget: &mut ContentQueryBudget,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), WinnerRecordError> {
    use package_object_storage::{IndexPage, FRAGMENT_BYTES, INDEX_BYTES};
    let mut index_id = mapping.first_index();
    let mut first_fragment = 0;
    let mut copied = 0;
    while copied < output.len() {
        if index_id == [0; 32] {
            return Err(WinnerRecordError::Storage(
                package_object_storage::Error::Incomplete,
            ));
        }
        unsafe {
            fill_object_range_with(
                index_id,
                INDEX_BYTES as u64,
                0,
                &mut scratch[..INDEX_BYTES],
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                Some(&mut *budget),
                execute,
            )
        }
        .map_err(WinnerRecordError::Read)?;
        let index =
            IndexPage::parse(&scratch[..INDEX_BYTES]).map_err(WinnerRecordError::Storage)?;
        if index.first_fragment() != first_fragment {
            return Err(WinnerRecordError::Storage(
                package_object_storage::Error::Format,
            ));
        }
        for slot in 0..index.fragment_count() {
            let fragment_start = (first_fragment + slot as u64) * FRAGMENT_BYTES;
            let at = offset + copied as u64;
            if at >= fragment_start + FRAGMENT_BYTES {
                continue;
            }
            let fragment_bytes =
                FRAGMENT_BYTES.min(mapping.byte_length().saturating_sub(fragment_start));
            let within = at
                .checked_sub(fragment_start)
                .ok_or(WinnerRecordError::InvalidRange)?;
            let available = fragment_bytes
                .checked_sub(within)
                .filter(|n| *n != 0)
                .ok_or(WinnerRecordError::InvalidRange)?;
            let count = (output.len() - copied).min(available as usize);
            unsafe {
                fill_object_range_with(
                    index.fragment(slot).unwrap(),
                    fragment_bytes,
                    within,
                    &mut output[copied..copied + count],
                    process_self,
                    clock,
                    raw_endpoint,
                    buffer,
                    owner_page,
                    request_ticks,
                    Some(&mut *budget),
                    execute,
                )
            }
            .map_err(WinnerRecordError::Read)?;
            copied += count;
            if copied == output.len() {
                return Ok(());
            }
        }
        first_fragment += index.fragment_count() as u64;
        index_id = index.next_index();
    }
    Ok(())
}

/// Complete the recovered journal's persistent-success checks, including revisions outside the
/// current machine catalog. Published/Existing (and a published current Prepare) must have the
/// original candidate binding and complete winner closure. Pending/NotPublished are not success.
/// This checks immutable bytes/claims, not current trust or Native admission; a revoked old key
/// cannot erase an intact history, and no stored policy snapshot becomes a current trust input.
/// Failure revokes all recovered observations before the caller enters ReadyFailed/D90.
///
/// # Safety
/// Same sealed raw handles, exclusive owner window and scratch contract as `read_object_with`.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn verify_history_records_with(
    history: &mut RecoveredJournal,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    scratch: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), WinnerRecordError> {
    let result = (|| {
        if scratch.len() < MAX_READ_BYTES || destination.len() < package_record::MAX_BYTES {
            return Err(WinnerRecordError::Read(Error::Input));
        }
        let records = history
            .records()
            .ok_or(WinnerRecordError::Read(Error::NotRecovered))?;
        let head = history
            .head()
            .map_err(|_| WinnerRecordError::Read(Error::NotRecovered))?;
        for (position, bytes) in records.iter().enumerate() {
            let journal = shared::package_publication::JournalRecord::parse(bytes)
                .map_err(|error| WinnerRecordError::Read(Error::Journal(error)))?;
            let input = journal.input();
            let phase =
                if position == 0 && input.phase == shared::package_publication::Phase::Prepare {
                    head.ok_or(WinnerRecordError::Read(Error::NotRecovered))?
                        .observed_phase
                } else {
                    input.phase
                };
            let winner = match phase {
                shared::package_publication::Phase::Published => input.candidate_record,
                shared::package_publication::Phase::Existing => {
                    // Existing's candidate can differ from its immutable winner. Bind the exact
                    // original candidate metadata before checking the independently observed winner.
                    let length = unsafe {
                        read_object_with(
                            input.candidate_record,
                            process_self,
                            clock,
                            raw_endpoint,
                            buffer,
                            owner_page,
                            request_ticks,
                            destination,
                            execute,
                        )
                    }
                    .map_err(WinnerRecordError::Read)?;
                    if length as u64 != input.candidate_bytes {
                        return Err(WinnerRecordError::Read(Error::ObjectLength));
                    }
                    let candidate = PackageRecord::parse(&destination[..length])
                        .map_err(WinnerRecordError::Record)?;
                    if candidate.manifest().revision_digest() != input.package_revision {
                        return Err(WinnerRecordError::Revision);
                    }
                    input.observed_winner
                }
                _ => continue,
            };
            unsafe {
                verify_record_with(
                    winner,
                    input.package_revision,
                    (phase == shared::package_publication::Phase::Published)
                        .then_some(input.candidate_bytes),
                    None,
                    process_self,
                    clock,
                    raw_endpoint,
                    buffer,
                    owner_page,
                    request_ticks,
                    destination,
                    scratch,
                    execute,
                )
            }?;
        }
        Ok(())
    })();
    if result.is_err() {
        history.invalidate();
    }
    result
}

/// Parse every bound catalog winner record, require that node's PackageRevision, then stream-verify
/// every manifest object and the provenance blob against the record's own storage mappings.
/// `policy_preimage` comes from the machine
/// selector, never from a record, and the only expected object hashes are the parsed manifest
/// and provenance mapping claims themselves. Provenance slots are parsed as SOSPROV1 while their
/// fragment windows stream through the same walk, so the blob never reaches the heap and an
/// index page is never parsed as an attestation: unparseable, out-of-order, wrong-revision,
/// wrong-epoch, unknown-key or bad-signature evidence refuses Ready instead of passing a
/// stored-but-unknown blob. The key roster is decoded from the independent selector preimage;
/// no record policy snapshot supplies current trust. Manifest objects are retained only for this
/// record and passed to the shared complete Native ABI/profile/ELF verifier before success.
///
/// # Safety
/// Same sealed handles and exclusive 64 KiB owner mapping as [`read_object_with`]; `verified`
/// must borrow catalog bytes that stay live and unmodified for the whole check. `destination`
/// must cover [`package_record::MAX_BYTES`] and `scratch` at least [`MAX_READ_BYTES`]; neither
/// may alias `verified`'s bytes or the owner page.
pub(crate) unsafe fn verify_winner_records_with(
    policy_preimage: &[u8],
    verified: &VerifiedCatalog<'_>,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    scratch: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), WinnerRecordError> {
    let publications = verified.publications();
    if publications.is_empty() || policy_preimage.is_empty() || scratch.len() < MAX_READ_BYTES {
        return Err(WinnerRecordError::Read(Error::Input));
    }
    let (expected_epoch, trusted_keys, key_count) = decode_current_trust(policy_preimage)?;
    let trusted_keys = &trusted_keys[..key_count];
    for node in publications {
        unsafe {
            verify_record_with(
                node.winner_record_id,
                node.revision,
                None,
                Some((expected_epoch, trusted_keys)),
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                destination,
                scratch,
                execute,
            )
        }?;
    }
    Ok(())
}

fn decode_current_trust(
    policy_preimage: &[u8],
) -> Result<
    (
        u64,
        [TrustedProvenanceKey; MAX_TRUSTED_PROVENANCE_KEYS],
        usize,
    ),
    WinnerRecordError,
> {
    // The selector preimage is the independent current-trust input; the epoch and complete roster
    // are read from it here and never from the record under check.
    let Some(epoch_bytes) = policy_preimage.get(..8) else {
        return Err(WinnerRecordError::Read(Error::Input));
    };
    let expected_epoch = u64::from_le_bytes(epoch_bytes.try_into().unwrap());
    let Some(count_bytes) = policy_preimage.get(8..12) else {
        return Err(WinnerRecordError::Read(Error::Input));
    };
    let key_count = u32::from_le_bytes(count_bytes.try_into().unwrap()) as usize;
    let Some(reserved) = policy_preimage.get(12..STARTUP_PROVENANCE_TRUST_HEADER_BYTES) else {
        return Err(WinnerRecordError::Read(Error::Input));
    };
    if reserved != [0; 4]
        || !(1..=MAX_TRUSTED_PROVENANCE_KEYS).contains(&key_count)
        || policy_preimage.len()
            != STARTUP_PROVENANCE_TRUST_HEADER_BYTES
                + key_count * STARTUP_PROVENANCE_TRUST_KEY_BYTES
    {
        return Err(WinnerRecordError::Provenance(
            BuildProvenanceError::InvalidTrustRoster,
        ));
    }
    let roster = &policy_preimage[STARTUP_PROVENANCE_TRUST_HEADER_BYTES..];
    let decode_key = |row: &[u8]| {
        let key_id = row[..32].try_into().unwrap();
        let public_key = row[32..].try_into().unwrap();
        TrustedProvenanceKey::new(key_id, public_key).ok_or(WinnerRecordError::Provenance(
            BuildProvenanceError::InvalidTrustRoster,
        ))
    };
    let mut rows = roster.chunks_exact(STARTUP_PROVENANCE_TRUST_KEY_BYTES);
    let first_key = decode_key(rows.next().unwrap());
    let mut trusted_keys = [first_key?; MAX_TRUSTED_PROVENANCE_KEYS];
    for (index, row) in rows.enumerate() {
        trusted_keys[index + 1] = decode_key(row)?;
    }
    Ok((expected_epoch, trusted_keys, key_count))
}

/// Check immutable record/claim/closure integrity. Only an independent current trust input
/// enables current Native/provenance admission. Historical bytes never supply a trust roster.
#[allow(clippy::too_many_arguments)]
unsafe fn verify_record_with(
    object_id: [u8; 32],
    revision: [u8; 32],
    expected_length: Option<u64>,
    current_trust: Option<(u64, &[TrustedProvenanceKey])>,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    scratch: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), WinnerRecordError> {
    // SAFETY: the caller supplies the same sealed handles, owner mapping and scratch.
    let length = unsafe {
        read_object_budgeted_with(
            object_id,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            None,
            execute,
        )
    }
    .map_err(WinnerRecordError::Read)?;
    if expected_length.is_some_and(|expected| expected != length as u64) {
        return Err(WinnerRecordError::Read(Error::ObjectLength));
    }
    let record = PackageRecord::parse(&destination[..length]).map_err(WinnerRecordError::Record)?;
    if record.manifest().revision_digest() != revision {
        return Err(WinnerRecordError::Revision);
    }
    // Only now walk this record's own storage mappings: revision Ref observation and the
    // selector preimage are independent of a record, but a canonical record may still name
    // missing or hash-mismatched index pages and fragments.
    let manifest = record.manifest();
    let mut objects = Vec::new();
    if current_trust.is_some() {
        objects
            .try_reserve_exact(manifest.counts()[0])
            .map_err(|_| WinnerRecordError::Capacity)?;
    }
    for index in 0..manifest.counts()[0] {
        let object = manifest
            .object(index)
            .ok_or(WinnerRecordError::Record(package_record::Error::Mapping))?;
        let mapping = record
            .object_mapping(index)
            .ok_or(WinnerRecordError::Record(package_record::Error::Mapping))?;
        let length =
            usize::try_from(object.byte_length).map_err(|_| WinnerRecordError::Capacity)?;
        let mut bytes = Vec::new();
        if current_trust.is_some() {
            bytes
                .try_reserve_exact(length)
                .map_err(|_| WinnerRecordError::Capacity)?;
            bytes.resize(length, 0);
        }
        // SAFETY: same sealed handles, owner window and scratch as the record read above.
        unsafe {
            check_mapping_with(
                &mapping,
                object.byte_length,
                object.hash,
                scratch,
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                None,
                execute,
                &mut |offset, window| {
                    if let Some(offset) = offset.filter(|_| current_trust.is_some()) {
                        let start =
                            usize::try_from(offset).map_err(|_| WinnerRecordError::Capacity)?;
                        let end = start
                            .checked_add(window.len())
                            .ok_or(WinnerRecordError::Capacity)?;
                        bytes
                            .get_mut(start..end)
                            .ok_or(WinnerRecordError::Record(package_record::Error::Mapping))?
                            .copy_from_slice(window);
                    }
                    Ok(())
                },
            )
        }?;
        if current_trust.is_some() {
            objects.push(bytes);
        }
    }
    let provenance = record.provenance_mapping();
    let evidence_length = u64::from(record.attestation_count())
        .checked_mul(BUILD_PROVENANCE_BYTES as u64)
        .ok_or(WinnerRecordError::Record(package_record::Error::Mapping))?;
    if provenance.byte_length() != evidence_length {
        return Err(WinnerRecordError::Record(package_record::Error::Mapping));
    }
    // SAFETY: the provenance mapping is streamed through the same owner window and scratch;
    // `walk` only borrows the window bytes for the duration of each parsed 512-byte slot.
    let mut walk = match current_trust {
        Some((epoch, keys)) => {
            AttestationWalk::new(revision, epoch, record.attestation_count(), keys)
        }
        None => AttestationWalk::historical(revision, record.attestation_count()),
    };
    unsafe {
        check_mapping_with(
            &provenance,
            evidence_length,
            provenance.object_hash(),
            scratch,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            None,
            execute,
            &mut |at, bytes| walk.accept(at, bytes),
        )
    }?;
    if !walk.is_complete() {
        return Err(WinnerRecordError::Record(package_record::Error::Mapping));
    }
    if current_trust.is_some() {
        let mut borrowed = Vec::new();
        borrowed
            .try_reserve_exact(objects.len())
            .map_err(|_| WinnerRecordError::Capacity)?;
        borrowed.extend(objects.iter().map(Vec::as_slice));
        package_native_core::native_profile::check_package(manifest, &borrowed).map_err(
            |error| match error {
                package_native_core::native_profile::Error::Contents(
                    package_native_core::native_elf::Error::Allocation,
                ) => WinnerRecordError::Capacity,
                other => WinnerRecordError::Profile(other),
            },
        )?;
    }
    Ok(())
}

/// Verify one winner record's provenance blob against the independent current selector. Slots are
/// parsed and strictly verified from the same caller-owned scratch window the mapping walk filled,
/// and the index pages that carry fragment IDs are recognised by position, so neither an index
/// page nor an accumulated blob is ever treated as an attestation.
struct AttestationWalk<'a> {
    revision: [u8; 32],
    current_trust: Option<(u64, &'a [TrustedProvenanceKey])>,
    expected: u32,
    last: [u8; BUILD_PROVENANCE_BYTES],
    has_last: bool,
    parsed: u32,
}

impl<'a> AttestationWalk<'a> {
    fn new(
        revision: [u8; 32],
        epoch: u64,
        attestation_count: u32,
        trusted_keys: &'a [TrustedProvenanceKey],
    ) -> Self {
        Self {
            revision,
            current_trust: Some((epoch, trusted_keys)),
            expected: attestation_count,
            last: [0; BUILD_PROVENANCE_BYTES],
            has_last: false,
            parsed: 0,
        }
    }

    fn historical(revision: [u8; 32], attestation_count: u32) -> Self {
        Self {
            revision,
            current_trust: None,
            expected: attestation_count,
            last: [0; BUILD_PROVENANCE_BYTES],
            has_last: false,
            parsed: 0,
        }
    }

    /// Every slot the record declared was parsed as SOSPROV1.
    fn is_complete(&self) -> bool {
        self.parsed == self.expected
    }

    /// The original verifier identifies payload offsets; no second index/fragment walk exists.
    fn accept(&mut self, offset: Option<u64>, bytes: &[u8]) -> Result<(), WinnerRecordError> {
        let Some(offset) = offset else {
            return Ok(());
        };
        if offset != u64::from(self.parsed) * BUILD_PROVENANCE_BYTES as u64
            || bytes.is_empty()
            || bytes.len() % BUILD_PROVENANCE_BYTES != 0
        {
            return Err(WinnerRecordError::Record(package_record::Error::Mapping));
        }
        for slot in bytes.chunks_exact(BUILD_PROVENANCE_BYTES) {
            if let Some((epoch, keys)) = self.current_trust {
                verify_build_provenance_attestation(slot, self.revision, epoch, keys).map_err(
                    |error| match error {
                        BuildProvenanceError::PackageRevisionMismatch => {
                            WinnerRecordError::Revision
                        }
                        error => WinnerRecordError::Provenance(error),
                    },
                )?;
            } else {
                let view =
                    BuildProvenanceView::parse(slot).map_err(WinnerRecordError::Provenance)?;
                if view.payload().package_revision_digest != self.revision {
                    return Err(WinnerRecordError::Revision);
                }
            }
            if self.has_last && self.last.as_slice() >= slot {
                return Err(WinnerRecordError::AttestationOrder);
            }
            self.last.copy_from_slice(slot);
            self.has_last = true;
            self.parsed += 1;
        }
        Ok(())
    }
}

/// Stream one record-owned mapping through the same sealed raw view as [`read_object_with`].
/// The verifier's requests are never satisfied from the heap: every request is assembled by
/// [`fill_object_range_with`] into `scratch[..request.bytes]` and accepted with the raw reply's
/// total object length. A missing index or fragment, a short copy, a wrong total, a wrong
/// fragment hash or incomplete coverage is an error, never an empty or verified object.
/// `accept` observes the window only after [`ObjectVerifier`] accepts it, with `Some(offset)`
/// for payload and `None` for index pages. It may copy bytes into private storage but must not
/// retain or mutate the scratch window. Collected bytes remain untrusted until `finish` succeeds.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`read_object_with`].
#[allow(clippy::too_many_arguments)]
unsafe fn check_mapping_with(
    mapping: &RootDescriptor,
    expected_length: u64,
    expected_hash: [u8; 32],
    scratch: &mut [u8],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    mut budget: Option<&mut ContentQueryBudget>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    accept: &mut impl FnMut(Option<u64>, &[u8]) -> Result<(), WinnerRecordError>,
) -> Result<(), WinnerRecordError> {
    let mut verifier = ObjectVerifier::new(mapping, expected_length, expected_hash)
        .map_err(WinnerRecordError::Storage)?;
    while let Some(request) = verifier.next_read().map_err(WinnerRecordError::Storage)? {
        let destination = scratch
            .get_mut(..request.bytes)
            .ok_or(WinnerRecordError::Read(Error::Input))?;
        // SAFETY: the caller's scratch covers MAX_READ_BYTES ≥ request.bytes and is private to
        // this walk; the owner window contract is unchanged between requests.
        let total = unsafe {
            fill_object_range_with(
                request.object_id,
                request.object_bytes,
                request.offset,
                destination,
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                budget.as_deref_mut(),
                execute,
            )
        }
        .map_err(WinnerRecordError::Read)?;
        let offset = verifier
            .next_payload_offset()
            .map_err(WinnerRecordError::Storage)?;
        verifier
            .accept_read(total, destination)
            .map_err(WinnerRecordError::Storage)?;
        accept(offset, destination)?;
    }
    verifier.finish().map_err(WinnerRecordError::Storage)
}

/// Fill exactly `destination.len()` bytes of one raw object through the 64 KiB owner window in
/// at most 64 KiB copies, starting at `base_offset` inside that object. The first reply's `total` is the
/// object's complete length and must equal `object_bytes`; every window reply must deliver
/// exactly the bytes it was asked for, so a fragment cannot silently grow, shrink or shift
/// between windows. `NotFound`, a wrong total and any short or oversized copy are source
/// failures. Returns the first reply's total on success.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`read_object_with`]; no Rust reference
/// to `owner_page` may span an invocation.
#[allow(clippy::too_many_arguments)]
unsafe fn fill_object_range_with(
    object_id: [u8; 32],
    object_bytes: u64,
    base_offset: u64,
    destination: &mut [u8],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    mut budget: Option<&mut ContentQueryBudget>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<u64, Error<ReadError>> {
    let mut offset = 0usize;
    while offset == 0 || offset < destination.len() {
        let chunk =
            core::cmp::min(PACKAGE_RAW_READ_WINDOW_BYTES, destination.len() - offset) as u64;
        let reply = raw_query_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
            Request::ReadObjectRange {
                object_id: words(object_id),
                object_offset: base_offset + offset as u64,
                requested_bytes: chunk,
                buffer_offset: 0,
                buffer,
            },
            budget.as_deref_mut(),
            execute,
        )
        .map_err(Error::Source)?;
        require_success(reply).map_err(Error::Source)?;
        let [total, copied] = reply.inline_words();
        if total != object_bytes || copied != chunk {
            return Err(Error::Source(ReadError::Body));
        }
        let copied = copied as usize;
        // SAFETY: TakeResult plus both closes completed with successful original delivery. The
        // bounded copy ends before the next invocation; no owner reference survives it.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        destination[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
    }
    Ok(object_bytes)
}

/// Copy `expected` through the owner window, observe each forest revision Ref, and bind a
/// `VerifiedCatalog`. Journal terminals are not a publication condition.
pub(crate) unsafe fn bind_published_catalog_with<'a>(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &'a mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<VerifiedCatalog<'a>, CatalogBindError> {
    let n = unsafe {
        read_catalog_with(
            expected,
            observed_store,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            execute,
        )
    }
    .map_err(CatalogBindError::Read)?;
    let bytes = &destination[..n];
    let catalog = expected
        .check_catalog(observed_store, bytes)
        .map_err(|error| CatalogBindError::Verify(package_catalog::Error::Catalog(error)))?;
    let forest = catalog.forest();
    let mut observations = [([0u8; 32], None); MAX_NODES];
    for index in 0..forest.node_count() {
        let revision = forest.node(index).expect("parsed node").revision();
        let observed = unsafe {
            read_revision_ref_with(
                revision_ref_key(revision),
                process_self,
                clock,
                raw_endpoint,
                buffer,
                owner_page,
                request_ticks,
                execute,
            )
        }
        .map_err(CatalogBindError::Read)?;
        observations[index] = (revision, observed);
    }
    package_catalog::verify_published_catalog(expected, observed_store, bytes, |revision| {
        observations
            .iter()
            .find_map(|(key, observed)| (*key == revision).then_some(*observed).flatten())
    })
    .map_err(CatalogBindError::Verify)
}

#[cfg(test)]
#[path = "package_raw_tests.rs"]
pub(crate) mod tests;
