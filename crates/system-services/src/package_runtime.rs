//! Native Package bootstrap: MM owner window, journal recovery, catalog object bind, and
//! DescribeCatalog/ReadCatalogRange Receive. Entry reads the StartupData Package selector, then
//! verifies all successful journal records and their complete persistent closures, then the
//! catalog against independent revision Refs and current trust before Ready.

#[cfg(test)]
#[path = "package_runtime_tests.rs"]
pub(crate) mod tests;

use crate::boot_invocation;
use crate::package_catalog::{self, CallerPolicy, VerifiedCatalog};
use crate::package_raw::{self, ReadError};
use crate::package_recovery::Error;
use crate::package_recovery::RecoveredJournal;
use runtime_native::trap::{
    BufferLocalWindowObservation, EndpointReceiveDelivery, InvocationStartResult, KernelCallError,
    KernelCallSuccess, TrapCall,
};
use shared::bootstrap_catalog::CatalogBinding;
use shared::kernel_abi::{
    AbsoluteDeadline, KernelStatus, RawHandle, ReceivedInvocationEnvelope, BUFFER_RIGHT_READ,
    BUFFER_RIGHT_WRITE, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::package_catalog_service::{self as service, Status};
use shared::package_record;
use shared::raw_store_service::RawStoreSessionObservation;
use shared::startup_abi::{
    PackageBootProvisioning, StartupDataView, StartupEnvironment,
    STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES,
};
use shared::system_boot::*;

pub use crate::package_raw::{CatalogBindError, WinnerRecordError};

#[cfg(target_os = "scriptos")]
pub fn acquire_raw_window(expected_gva: u64) -> Result<RawHandle, KernelCallError> {
    acquire_with(expected_gva, &mut |call| {
        // SAFETY: the scoped helper owns its stack descriptors and receive storage;
        // owner-window calls use the Entry-bound exclusive pages.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    expected_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let handles = package_initial_handles();
    let end = boot_invocation::deadline(
        handles[PACKAGE_CLOCK_SLOT as usize],
        PACKAGE_CALL_DEADLINE_TICKS,
        execute,
    )?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: PACKAGE_RAW_READ_PROFILE_KEY,
    };
    let endpoint = handles[PACKAGE_MEMORY_CLIENT_SLOT as usize];
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start =
            TrapCall::mm_system_memory_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)?;
        let invocation = match execute(start) {
            // No Invocation or MM effect exists after this canonical Start refusal.
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                if attempt + 1 < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS =>
            {
                execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
                continue;
            }
            result => result
                .and_then(InvocationStartResult::from_call_success)?
                .invocation(),
        };
        let result = boot_invocation::take_terminal(
            invocation,
            end,
            handles[PACKAGE_CLOCK_SLOT as usize],
            PACKAGE_CALL_DEADLINE_TICKS,
            execute,
        );
        let close = TrapCall::close_invocation(invocation)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty);
        if close.is_err() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        let reply =
            MmSystemMemoryReply::decode(request.operation(), result?).map_err(
                |error| match error {
                    MmSystemMemoryProtocolError::Transport(status)
                    | MmSystemMemoryProtocolError::Delivery(status) => {
                        KernelCallError::Kernel(status)
                    }
                    _ => KernelCallError::NonCanonicalSuccess,
                },
            )?;
        match reply {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if expected_gva != 0
                && gva == expected_gva
                && length == PACKAGE_RAW_READ_WINDOW_BYTES as u64 =>
            {
                return Ok(buffer)
            }
            MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending)
                if attempt + 1 < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS =>
            {
                execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            }
            MmSystemMemoryReply::Failed(status) => {
                return Err(KernelCallError::Kernel(match status {
                    MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
                    MmSystemMemoryProviderStatus::Pending
                    | MmSystemMemoryProviderStatus::CapacityExceeded => {
                        KernelStatus::ResourceExhausted
                    }
                    _ => KernelStatus::WrongState,
                }))
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// # Safety
/// Entry must have checked the four sealed initial handles, own role and exclusive Package
/// domain. `owner_page` is the exact live 64 KiB Ordinary MM owner mapping for `buffer`.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredJournal,
    buffer: RawHandle,
    owner_page: *const u8,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    unsafe {
        recover_with(
            history,
            buffer,
            owner_page,
            PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            &mut |call| {
                // SAFETY: the scoped helper owns its stack descriptors and receive storage;
                // owner-window calls use the Entry-bound exclusive pages.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn recover_with(
    history: &mut RecoveredJournal,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    let handles = package_initial_handles();
    unsafe {
        package_raw::recover_with(
            history,
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_RAW_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            request_ticks,
            execute,
        )
    }
}

/// # Safety
/// Same sealed handles and exclusive 64 KiB owner mapping as [`recover`]. `destination` is
/// caller-owned; this does not allocate or retain a mapping across invocations.
#[cfg(target_os = "scriptos")]
pub unsafe fn read_catalog(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &mut [u8],
) -> Result<usize, Error<ReadError>> {
    unsafe {
        read_catalog_with(
            expected,
            observed_store,
            buffer,
            owner_page,
            PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            destination,
            &mut |call| {
                // SAFETY: the scoped helper owns its stack descriptors and receive storage;
                // owner-window calls use the Entry-bound exclusive pages.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn read_catalog_with(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error<ReadError>> {
    let handles = package_initial_handles();
    unsafe {
        package_raw::read_catalog_with(
            expected,
            observed_store,
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_RAW_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            request_ticks,
            destination,
            execute,
        )
    }
}

/// Copy the machine catalog through the 64 KiB owner window, observe each forest revision Ref,
/// and bind a `VerifiedCatalog`. Journal terminals are not a publication condition. A missing Ref
/// is Unpublished; a raw source failure is not absence.
///
/// # Safety
/// Same sealed handles and exclusive 64 KiB owner mapping as [`recover`]. `destination` is
/// caller-owned BSS/scratch and must outlive the returned catalog.
#[cfg(target_os = "scriptos")]
// Catalog construction scratch must return before the lifetime query verifier runs.
#[inline(never)]
pub unsafe fn bind_published_catalog<'a>(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &'a mut [u8],
) -> Result<VerifiedCatalog<'a>, CatalogBindError> {
    let handles = package_initial_handles();
    unsafe {
        package_raw::bind_published_catalog_with(
            expected,
            observed_store,
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_RAW_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            destination,
            &mut |call| {
                // SAFETY: the scoped helper owns its stack descriptors and receive storage;
                // owner-window calls use the Entry-bound exclusive pages.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

/// Write the sealed selector's provenance-trust preimage component: epoch `u64` LE, key count
/// `u32` LE, reserved `u32` zero, then the roster bytes. The selector already validated epoch,
/// count, key order and non-zero keys, so only the output capacity can fail. This is the
/// independent current-trust input; it is never derived from a stored record.
pub fn write_provenance_trust_preimage(
    selector: PackageBootProvisioning<'_>,
    output: &mut [u8],
) -> Option<usize> {
    let roster = selector.trust_roster();
    let length = STARTUP_PROVENANCE_TRUST_HEADER_BYTES + roster.len();
    let bytes = output.get_mut(..length)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(&selector.trust_policy_epoch().to_le_bytes());
    let count = roster.len() / STARTUP_PROVENANCE_TRUST_KEY_BYTES;
    bytes[8..12].copy_from_slice(&(count as u32).to_le_bytes());
    bytes[STARTUP_PROVENANCE_TRUST_HEADER_BYTES..].copy_from_slice(roster);
    Some(length)
}

/// Check every recovered historical success before Ready, not only catalog-selected revisions.
/// Historical storage integrity is separate from the catalog's current-trust admission.
///
/// # Safety
/// Same owner window and caller-owned scratch contract as `verify_winner_records`.
#[cfg(target_os = "scriptos")]
#[inline(never)]
pub unsafe fn verify_history_records(
    history: &mut RecoveredJournal,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &mut [u8],
    mapping_scratch: &mut [u8],
) -> Result<(), WinnerRecordError> {
    let handles = package_initial_handles();
    unsafe {
        package_raw::verify_history_records_with(
            history,
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_RAW_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            destination,
            mapping_scratch,
            &mut |call| {
                // SAFETY: the scoped helper owns its stack descriptors and receive storage;
                // owner-window calls use the Entry-bound exclusive pages.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

/// Recheck every bound catalog winner record against the sealed selector's current trust, its
/// bound node revision and its own object/provenance storage mappings. This runs after
/// [`bind_published_catalog`] and before Ready, including strict Ed25519 signatures and the shared
/// complete Native content/profile/ELF gate. A missing, mismatched or storage-damaged record fails boot
/// instead of passing an unverified catalog.
///
/// # Safety
/// Same sealed handles, exclusive 64 KiB owner mapping and caller-owned scratch contract as
/// [`bind_published_catalog`]; `destination` must cover
/// [`shared::package_record::MAX_BYTES`], `mapping_scratch` at least
/// [`shared::package_object_storage::MAX_READ_BYTES`], and both must outlive the call only.
#[cfg(target_os = "scriptos")]
#[inline(never)]
pub unsafe fn verify_winner_records(
    selector: PackageBootProvisioning<'_>,
    verified: &VerifiedCatalog<'_>,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &mut [u8],
    mapping_scratch: &mut [u8],
) -> Result<(), WinnerRecordError> {
    unsafe {
        verify_winner_records_with(
            selector,
            verified,
            buffer,
            owner_page,
            PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            destination,
            mapping_scratch,
            &mut |call| {
                // SAFETY: the scoped helper owns its stack descriptors and receive storage;
                // owner-window calls use the Entry-bound exclusive pages.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn verify_winner_records_with(
    selector: PackageBootProvisioning<'_>,
    verified: &VerifiedCatalog<'_>,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    destination: &mut [u8],
    mapping_scratch: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), WinnerRecordError> {
    let mut policy_preimage = [0u8; package_record::POLICY_MAX_BYTES];
    let Some(length) = write_provenance_trust_preimage(selector, &mut policy_preimage) else {
        // Unreachable: the typed selector already bounded the roster to the preimage capacity.
        return Err(WinnerRecordError::Read(Error::Input));
    };
    let handles = package_initial_handles();
    unsafe {
        package_raw::verify_winner_records_with(
            &policy_preimage[..length],
            verified,
            handles[PACKAGE_PROCESS_SELF_SLOT as usize],
            handles[PACKAGE_CLOCK_SLOT as usize],
            handles[PACKAGE_RAW_CLIENT_SLOT as usize],
            buffer,
            owner_page,
            request_ticks,
            destination,
            mapping_scratch,
            execute,
        )
    }
}

/// Entry gate: BootRoot identity then the Package typed selector. Presence of bytes is not
/// authority; the wrong kind or an absent region fails closed.
pub fn boot_selector(
    data: StartupDataView<'_>,
) -> Result<PackageBootProvisioning<'_>, KernelStatus> {
    if data.header().entry_contract != PACKAGE_ENTRY_CONTRACT_ID
        || data.header().argv_count != 0
        || data.header().environment != StartupEnvironment::NoEnvironment
    {
        return Err(KernelStatus::AbiRevisionMismatch);
    }
    data.package_boot_provisioning()
        .map_err(|_| KernelStatus::AbiRevisionMismatch)
}

/// Receive through Package's sealed provider. Native binds the catalog before Ready, so the
/// live path passes `Some`; `None` remains Unavailable for host scripts that have not bound.
///
/// # Safety
/// The Raw owner mapping is Package's live exclusive 64 KiB window, and both scratch spans
/// are caller-owned private heap allocations retained throughout this call. They must not alias
/// catalog or transferred caller storage; no owner-page Rust borrow spans an invocation.
#[cfg(all(target_os = "scriptos", feature = "c4-memory-import"))]
#[inline(never)]
pub unsafe fn receive_and_serve(
    policy: CallerPolicy,
    catalog: Option<(CatalogBinding, &VerifiedCatalog<'_>)>,
    selector: PackageBootProvisioning<'_>,
    raw_buffer: RawHandle,
    raw_page: *const u8,
    record_scratch: &mut [u8],
    mapping_scratch: &mut [u8],
    output: &mut [u8],
    query_memory: &mut impl FnMut(Option<(AbsoluteDeadline, RawHandle)>) -> Result<(), KernelCallError>,
    source_producer: &mut impl FnMut(
        &package_raw::VerifiedPackageObject,
        AbsoluteDeadline,
    ) -> Result<RawHandle, KernelCallError>,
) -> Result<(), KernelCallError> {
    let mut preimage = [0; package_record::POLICY_MAX_BYTES];
    let length = write_provenance_trust_preimage(selector, &mut preimage)
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let handles = package_initial_handles();
    // Keep the actual checked object allocation through late Buffer validation, copying and
    // Reply terminal handling. It is private producer custody, not a sealed cache capability.
    let mut verified_source = None;
    let mut query_bound = false;
    let mut source_created = false;
    let mut read = |publication, request, end, reply, output: &mut [u8], execute: &mut _| {
        let (expected, _) = catalog.ok_or(WinnerRecordError::InvalidRange)?;
        query_memory(Some((end, reply)))
            .map_err(|error| WinnerRecordError::Read(Error::Source(ReadError::Kernel(error))))?;
        query_bound = true;
        // SAFETY: the Entry owns exactly these private scratch spans and Raw window.
        let result = unsafe {
            package_raw::read_package_range_with(
                expected.store_id(),
                &preimage[..length],
                publication,
                request,
                end,
                Some(reply),
                handles[PACKAGE_PROCESS_SELF_SLOT as usize],
                handles[PACKAGE_CLOCK_SLOT as usize],
                handles[PACKAGE_RAW_CLIENT_SLOT as usize],
                raw_buffer,
                raw_page,
                PACKAGE_RAW_REQUEST_WINDOW_TICKS,
                record_scratch,
                mapping_scratch,
                output,
                execute,
            )
        };
        let checked = result?;
        verified_source = checked.object;
        let result = if matches!(request, service::Request::AcquireSource { .. }) {
            let object = verified_source
                .as_ref()
                .ok_or(WinnerRecordError::InvalidRange)?;
            let binding = source_content_binding(expected.store_id(), object).map_err(|error| {
                WinnerRecordError::Read(Error::Source(ReadError::Kernel(error)))
            })?;
            let source = source_producer(object, end).map_err(|error| {
                WinnerRecordError::Read(Error::Source(ReadError::Kernel(error)))
            })?;
            source_created = true;
            service::Reply::source(
                request,
                source,
                [binding.byte_length, binding.maximum_permissions],
            )
        } else {
            service::Reply::new(
                request,
                Status::Success,
                [checked.total, checked.copied as u64],
            )
        }
        .map_err(|_| WinnerRecordError::InvalidRange)?;
        Ok(result)
    };
    let result = receive_with(policy, catalog, output, &mut read, &mut |call| {
        // SAFETY: the scoped helper owns its stack descriptors and receive storage;
        // owner-window calls use the Entry-bound exclusive pages.
        unsafe { runtime_native::trap::invoke(call) }
    });
    finish_query_custody(verified_source, query_bound, source_created, query_memory, result)
}

pub(super) fn finish_query_custody(
    source: Option<package_raw::VerifiedPackageObject>,
    query_bound: bool,
    source_created: bool,
    query_memory: &mut impl FnMut(Option<(AbsoluteDeadline, RawHandle)>) -> Result<(), KernelCallError>,
    result: Result<(), KernelCallError>,
) -> Result<(), KernelCallError> {
    if source_created && result.is_err() {
        // The Entry immediately enters D90 on this error. Retain the exact checked allocation
        // and its live query guard while the Source Move Reply outcome remains unresolved.
        core::mem::forget(source);
        return result;
    }
    // The real Native GlobalAlloc must see this Drop inside the original quiescent query:
    // freeing the selected allocation must not start MM maintenance after clearing its guard.
    drop(source);
    if query_bound {
        query_memory(None)?;
    }
    result
}

fn receive_with<Execute, Read>(
    policy: CallerPolicy,
    catalog: Option<(CatalogBinding, &VerifiedCatalog<'_>)>,
    output: &mut [u8],
    read: &mut Read,
    execute: &mut Execute,
) -> Result<(), KernelCallError>
where
    Execute: FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    Read: FnMut(
        service::NodePublication,
        service::Request,
        shared::kernel_abi::AbsoluteDeadline,
        RawHandle,
        &mut [u8],
        &mut Execute,
    ) -> Result<service::Reply, WinnerRecordError>,
{
    let handles = package_initial_handles();
    let end = boot_invocation::deadline(
        handles[PACKAGE_CLOCK_SLOT as usize],
        PACKAGE_RECEIVE_WINDOW_TICKS,
        execute,
    )?;
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let receive = TrapCall::endpoint_receive(
        handles[PACKAGE_PROVIDER_SLOT as usize],
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)?;
    let delivery = match execute(receive).and_then(EndpointReceiveDelivery::from_call_success) {
        Ok(delivery) => delivery,
        Err(KernelCallError::Kernel(
            KernelStatus::WouldBlock
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch,
        )) => return Ok(()),
        Err(error) => return Err(error),
    };
    let reply = delivery
        .reply()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let envelope = ReceivedInvocationEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    // Caller authorization precedes catalog lookup and any Buffer operation or dereference.
    let request = match policy.authorize(envelope) {
        Ok(request) => request,
        Err(package_catalog::Error::NotAuthorized) => {
            return commit(reply, Status::NotAuthorized, [0, 0], execute)
        }
        Err(package_catalog::Error::Protocol(_)) => {
            return commit(reply, Status::InvalidRequest, [0, 0], execute)
        }
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let revision = match request {
        service::Request::ReadRecordRange { revision, .. }
        | service::Request::ReadContentRange { revision, .. }
        | service::Request::ReadProvenanceRange { revision, .. }
        | service::Request::AcquireSource { revision, .. } => Some(revision),
        _ => None,
    };
    let result = if let Some(revision) = revision {
        let Some((_, verified)) = catalog else {
            return commit(reply, Status::Unavailable, [0, 0], execute);
        };
        let Some(publication) = verified
            .publications()
            .iter()
            .find(|node| node.revision == revision)
        else {
            // The request cannot expand the independently bound catalog's scope. No Raw lookup.
            return commit(reply, Status::NotAuthorized, [0, 0], execute);
        };
        let (status, words) = match read(
            *publication,
            request,
            envelope.deadline,
            reply,
            output,
            execute,
        ) {
            Ok(result) => {
                if let Some(source) = result.source_handle() {
                    return commit_source(
                        reply,
                        source,
                        result.inline_words(),
                        envelope.deadline,
                        execute,
                    );
                }
                (result.status(), result.inline_words())
            }
            Err(
                WinnerRecordError::InvalidRange
                | WinnerRecordError::Read(Error::Source(ReadError::OuterDeadline(_))),
            ) => (Status::InvalidRequest, [0, 0]),
            Err(
                WinnerRecordError::Capacity
                | WinnerRecordError::Read(Error::Source(ReadError::Capacity)),
            ) => (Status::ResourceExhausted, [0, 0]),
            // Unknown transport/custody is fatal for the provider's own Raw window. A source
            // semantic failure may be reported, but never restores a lost owner mapping.
            Err(WinnerRecordError::Read(Error::Source(ReadError::Kernel(error)))) => {
                return Err(error)
            }
            Err(WinnerRecordError::Read(Error::Source(ReadError::Protocol(_)))) => {
                return Err(KernelCallError::NonCanonicalSuccess)
            }
            Err(_) => (Status::Unavailable, [0, 0]),
        };
        service::Reply::new(request, status, words)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?
    } else {
        package_catalog::reply_to_received_request(policy, envelope, catalog, output)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?
    };
    if result.status() == Status::Success {
        let describe = TrapCall::buffer_describe_local_window(request.buffer(), envelope.deadline)
            .map_err(KernelCallError::Kernel)?;
        let first = execute(describe).and_then(BufferLocalWindowObservation::from_call_success);
        let observed = if matches!(first, Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))) {
            let peer = TrapCall::buffer_describe_peer_local_window(
                request.buffer(), output.as_mut_ptr() as u64,
                service::WINDOW_BYTES as u64, envelope.deadline,
            ).map_err(KernelCallError::Kernel)?;
            execute(peer).and_then(BufferLocalWindowObservation::from_call_success)
        } else { first };
        let window =
            match observed {
                Ok(window) => window.get(),
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
                    return commit(reply, Status::NotAuthorized, [0, 0], execute)
                }
                Err(KernelCallError::Kernel(
                    KernelStatus::StaleHandle
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::Cancelled
                    | KernelStatus::StalePermit
                    | KernelStatus::AlreadyCompleted
                    | KernelStatus::ClockEpochMismatch
                    | KernelStatus::WrongState,
                )) => return commit(reply, Status::InvalidRequest, [0, 0], execute),
                Err(error) => return Err(error),
            };
        if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
            || request
                .buffer_offset()
                .checked_add(request.window_bytes())
                .is_none_or(|end| end > window.length())
        {
            return commit(reply, Status::InvalidRequest, [0, 0], execute);
        }
        let length = request.success_copy_bytes(result) as usize;
        if length == 0 || length > output.len() || length as u64 > request.window_bytes() {
            return commit(reply, Status::InvalidRequest, [0, 0], execute);
        }
        // SAFETY: the sealed bulk policy and successful Describe establish the live writable
        // mapping; canonical result length fits the request window checked above. Encoding
        // happened in local storage before Describe. The sole thread performs no intervening
        // trap, and both checked window endpoints are representable.
        unsafe {
            core::ptr::copy(
                output.as_ptr(),
                (window.gva() + request.buffer_offset()) as *mut u8,
                length,
            );
        }
    }
    commit(reply, result.status(), result.inline_words(), execute)
}

fn commit(
    reply: RawHandle,
    status: Status,
    words: [u64; 2],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let call = TrapCall::reply_commit(reply, status as u32, words, RawHandle::INVALID, 0)
        .map_err(KernelCallError::Kernel)?;
    match execute(call).and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(()),
        Err(error) => Err(error),
    }
}

fn commit_source(
    reply: RawHandle,
    source: RawHandle,
    words: [u64; 2],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    use runtime_native::trap::ControlBufferSnapshot;
    let bytes = shared::kernel_abi::encode_source_move_descriptor(source)
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let snapshot = TrapCall::snapshot_control_buffer(
        package_initial_handles()[PACKAGE_PROCESS_SELF_SLOT as usize],
        bytes.as_ptr() as u64,
        bytes.len() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)?;
    let descriptor = execute(snapshot)
        .and_then(|raw| ControlBufferSnapshot::from_call_success(raw, bytes.len() as u64))?
        .handle();
    let result = execute(
        TrapCall::reply_commit(reply, Status::Success as u32, words, descriptor, 1)
            .map_err(KernelCallError::Kernel)?,
    )
    .and_then(KernelCallSuccess::expect_empty);
    execute(TrapCall::close_control_buffer(descriptor).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    match result {
        Ok(()) => Ok(()),
        Err(
            error @ KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded
                | KernelStatus::Cancelled
                | KernelStatus::StaleHandle
                | KernelStatus::AlreadyCompleted,
            ),
        ) => {
            // A refused Reply restores the original Source Move escrow. Close only that
            // local reference; factory/cache retirement remains with its original MM owner.
            execute(TrapCall::close_source(source).map_err(KernelCallError::Kernel)?)
                .and_then(KernelCallSuccess::expect_empty)?;
            // The outer guard has ended. Entry's original D90 path drops the keeper and
            // drives physical retirement; clearing a local handle cannot refund those fees.
            Err(error)
        }
        Err(error) => Err(error),
    }
}

#[cfg(feature = "c4-memory-import")]
fn source_content_binding(
    store: [u8; 32],
    object: &package_raw::VerifiedPackageObject,
) -> Result<shared::sealed_object::ContentBinding, KernelCallError> {
    use shared::sealed_object::*;
    let content = ContentBinding {
        store_id: store,
        publication: object.publication(),
        trust_epoch: object.trust_epoch(),
        object_index: object.object_index(),
        kind: object.kind(),
        object_hash: object.hash(),
        byte_length: object.bytes().len() as u64,
        // This move-only input was created after the original complete current winner and
        // Native profile check. The caller supplies neither kind nor execution permission.
        maximum_permissions: if object.kind() == shared::package_manifest::ObjectKind::NativeElf {
            PERMISSION_READ_EXECUTE
        } else {
            PERMISSION_READ
        },
    };
    content.validate().map_err(KernelCallError::Kernel)?;
    Ok(content)
}

/// Construct the actual checked allocation through Package's sole MM stream and owned window.
/// Unknown calls retain that stream's pending Invocation and the original factory/keeper fees.
///
/// # Safety
/// The sole Package thread owns the exact acquired key-2 64 KiB window at `page`. No Rust
/// borrow of it spans a call. `heap` has the original live query Reply/deadline bound, retains
/// the selected allocation, and `execute` performs actual Native calls and memory effects.
#[cfg(feature = "c4-memory-import")]
#[inline(never)]
pub unsafe fn produce_source_with(
    heap: &mut runtime_native::heap::NativeHeap<'_>,
    store: [u8; 32],
    object: &package_raw::VerifiedPackageObject,
    buffer: RawHandle,
    page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    use runtime_native::trap::ControlBufferSnapshot;
    use shared::memory_service::{MmSourceFactoryRequest as Source, MmSourceFactoryState as State};
    let content = source_content_binding(store, object)?;
    if page.is_null()
        || page as usize % 4096 != 0
        || content.byte_length > shared::memory_service::MM_SOURCE_MAX_BYTES
    {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    let mut bytes = [0; shared::sealed_object::CONTENT_BINDING_BYTES];
    content
        .encode(&mut bytes)
        .map_err(KernelCallError::Kernel)?;
    let snapshot = execute(
        TrapCall::snapshot_control_buffer(
            package_initial_handles()[PACKAGE_PROCESS_SELF_SLOT as usize],
            bytes.as_ptr() as u64,
            bytes.len() as u64,
            end,
        )
        .map_err(KernelCallError::Kernel)?,
    )
    .and_then(|raw| ControlBufferSnapshot::from_call_success(raw, bytes.len() as u64))?
    .handle();
    let begin = heap
        .begin_source_factory(|request| Source::Begin {
            request,
            byte_length: content.byte_length,
            binding: snapshot,
        })
        .map_err(|error| crate::bootstrap_heap::DrivenHeapError::Heap(error).error());
    let result = begin.and_then(|()| unsafe {
        crate::bootstrap_heap::finish_pending_reporting(heap, execute)
            .map_err(|error| error.error())
    });
    // Close the binding only after a known terminal. Unknown custody retains the real handle
    // for the Entry's existing fatal/D90 path; it cannot create a second request stream.
    if heap.pending_request().is_none() {
        execute(TrapCall::close_control_buffer(snapshot).map_err(KernelCallError::Kernel)?)
            .and_then(KernelCallSuccess::expect_empty)?;
    }
    let MmSystemMemoryReply::SourceFactory {
        operation,
        state: State::Building,
        source: None,
    } = result?
    else {
        return Err(KernelCallError::NonCanonicalSuccess);
    };
    for index in 0..content.page_count() {
        let count = content.page_bytes(index).map_err(KernelCallError::Kernel)?;
        let start = index as usize * 4096;
        unsafe {
            page.write_bytes(0, 4096);
            core::ptr::copy_nonoverlapping(
                object.bytes()[start..start + count].as_ptr(),
                page,
                count,
            );
        }
        heap.begin_source_factory(|request| Source::Write {
            request,
            operation,
            page_index: index,
            buffer_offset: 0,
            buffer,
        })
        .map_err(|error| crate::bootstrap_heap::DrivenHeapError::Heap(error).error())?;
        let result = unsafe { crate::bootstrap_heap::finish_pending_reporting(heap, execute) }
            .map_err(|error| error.error())?;
        if result
            != (MmSystemMemoryReply::SourceFactory {
                operation,
                state: State::Building,
                source: None,
            })
        {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
    }
    heap.begin_source_factory(|request| Source::Seal { request, operation })
        .map_err(|error| crate::bootstrap_heap::DrivenHeapError::Heap(error).error())?;
    match unsafe { crate::bootstrap_heap::finish_pending_reporting(heap, execute) }
        .map_err(|error| error.error())?
    {
        MmSystemMemoryReply::SourceFactory {
            operation: actual,
            state: State::Sealed,
            source: Some(source),
        } if actual == operation => Ok(source),
        _ => Err(KernelCallError::NonCanonicalSuccess),
    }
}
