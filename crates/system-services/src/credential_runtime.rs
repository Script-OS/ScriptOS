//! Native Credential bootstrap clients. The exact secret/ordinary owner mappings are established
//! by Entry, the signed root plan and MM; a provider-local Describe cannot substitute for them.

use crate::{
    boot_invocation,
    credential_recovery::{RecoveredHistory, RecoveryError},
};
use core::cell::RefCell;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess,
    RawStoreInvocation, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, BulkBufferProfileKey, InvocationResultEnvelope, KernelStatus,
    PROCESS_CONTROL_BUFFER_MAX_BYTES, RawHandle,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::raw_store_service::{
    RAW_STORE_REF_OBSERVATION_BYTES, RAW_STORE_SESSION_OBSERVATION_BYTES,
    RawStoreEndpointRequest as RawRequest, RawStoreProviderStatus, RawStoreRefObservation,
    RawStoreServiceProtocolError, RawStoreServiceReply, RawStoreSessionObservation,
};
use shared::{credential_enrollment as journal, identity_service as identity, system_boot::*};
use zeroize::Zeroize;

const PAGE_BYTES: usize = 4096;

/// A failed MM request may still own its original reservation or pending Invocation. The
/// Credential provider must fail this operation and enter process teardown, retaining the MM
/// client; closing a transport handle alone does not prove that backing was reclaimed.
#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KdfError {
    Memory(runtime_native::memory::Error),
    Provider(MmSystemMemoryProviderStatus),
    Kdf(argon2::Error),
    Kernel(KernelCallError),
    RandomProtocol(shared::random_service::RandomServiceProtocolError),
    Entropy(shared::random_service::RandomProviderStatus),
}

/// Fill a local Secret salt from the actual Cryptographic RandomFill service using the
/// process's original serial MM client. A typed entropy refusal is cleaned up and returns no salt.
///
/// # Safety
/// `memory` is the sole Credential MM stream, already bound to this operation's authenticated
/// deadline. `handles` are the original Credential handles; slot 6 is its checked Entropy client.
/// `profile_key` approves that client and a one-page SystemSecret anonymous owner. The Ordinary
/// Identity page is exclusive, locally owned descriptor scratch. `salt` and the client reside in
/// wired Secret storage and have no aliases. Any MM, kernel or protocol error requires D90 with
/// this same client retained; a typed `Entropy` refusal has completed the backing cleanup.
/// No reference to the temporary salt page survives a trap.
#[cfg(all(feature = "c4-memory-import", target_os = "scriptos"))]
pub unsafe fn generate_salt(
    memory: &mut runtime_native::memory::AnonymousMemory,
    handles: [RawHandle; 7],
    profile_key: BulkBufferProfileKey,
    identity_page: *mut u8,
    salt: &mut [u8; shared::credential_record::SALT_BYTES],
) -> Result<(), KdfError> {
    unsafe { generate_salt_with(memory, handles, profile_key, identity_page, salt,
        &mut |call| runtime_native::trap::invoke(call)) }
}

#[cfg(feature = "c4-memory-import")]
unsafe fn generate_salt_with(
    memory: &mut runtime_native::memory::AnonymousMemory,
    handles: [RawHandle; 7],
    profile_key: BulkBufferProfileKey,
    identity_page: *mut u8,
    salt: &mut [u8; shared::credential_record::SALT_BYTES],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KdfError> {
    use shared::memory_service::{MmAnonymousPageRange, MmAnonymousReservationSpec};
    use shared::random_service::{RandomEndpointRequest, RandomProviderStatus, RandomQuality, RandomServiceReply};
    salt.zeroize();
    let result = (|| {
        let end = memory.outer_deadline().ok_or(KdfError::Memory(
            runtime_native::memory::Error::InvalidConfiguration))?;
        let request = MmSystemMemoryRequest::ReserveAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?,
            spec: MmAnonymousReservationSpec::new(1, 12).unwrap(),
        };
        let MmSystemMemoryReply::Reserved { reservation, gva } =
            (unsafe { kdf_memory_request(memory, request, identity_page, execute) })?
        else { unreachable!("AnonymousMemory checks exact reply kind") };
        let range = MmAnonymousPageRange::new(0, 1).unwrap();
        let request = MmSystemMemoryRequest::CommitAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation, range,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request: memory.next_request_id().map_err(KdfError::Memory)?, profile_key,
        };
        let MmSystemMemoryReply::BulkBufferWindow { buffer, gva: window_gva, length } =
            (unsafe { kdf_memory_request(memory, request, identity_page, execute) })?
        else { unreachable!("AnonymousMemory checks exact reply kind") };
        if window_gva != gva || length != PAGE_BYTES as u64 {
            return Err(KdfError::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        let random = RandomEndpointRequest::random_fill(salt.len() as u64,
            RandomQuality::Cryptographic, buffer).unwrap();
        let bytes = random.encode_buffer_descriptor(end).unwrap();
        let descriptor = unsafe { snapshot(&handles, &bytes, identity_page, end, execute) }
            .map_err(KdfError::Kernel)?;
        let start = TrapCall::random_service_invoke_start(handles[6], random, descriptor.handle(), end)
            .map_err(KernelCallError::Kernel).and_then(&mut *execute)
            .and_then(InvocationStartResult::from_call_success).map(|started| started.invocation());
        let closed = close_snapshot(descriptor, execute);
        let envelope = finish(&handles, start, closed, end, execute).map_err(KdfError::Kernel)?;
        let reply = RandomServiceReply::decode(random, envelope).map_err(KdfError::RandomProtocol)?;
        // Only the typed terminal restored this exact owner mapping. No page borrow crosses a
        // trap: copy the cryptographic prefix, erase the entire page, then end this local borrow.
        {
            let page = unsafe { core::slice::from_raw_parts_mut(gva as *mut u8, PAGE_BYTES) };
            if reply.status() == RandomProviderStatus::Success { salt.copy_from_slice(&page[..shared::credential_record::SALT_BYTES]); }
            page.zeroize();
        }
        TrapCall::close_control_buffer(buffer).map_err(KernelCallError::Kernel)
            .and_then(&mut *execute).and_then(KernelCallSuccess::expect_empty).map_err(KdfError::Kernel)?;
        let request = MmSystemMemoryRequest::DecommitAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation, range,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        let request = MmSystemMemoryRequest::ReleaseAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        if reply.status() == RandomProviderStatus::Success { Ok(()) }
        else { Err(KdfError::Entropy(reply.status())) }
    })();
    if result.is_err() { salt.zeroize(); }
    result
}

/// Derive a verifier using Credential's original serial MM client and a temporary 64 MiB
/// anonymous workspace. This neither creates a salt nor establishes CryptoReady.
///
/// # Safety
/// `memory` is the sole process-lifetime MM client, initialized with the Credential handles
/// and last_request=2 after `acquire_windows`, and bound to this authenticated operation's
/// deadline. Its approved anonymous class is SystemSecret. `identity_page` is the exclusive
/// Ordinary Identity owner page and has no outstanding transfer. Password, salt, verifier and
/// the client are wired SystemSecret storage outside the workspace. Password custody must
/// already have been received from the real Secret Move invocation and copied to locally owned
/// Secret storage before this call. No reference to its revocable provider window may cross
/// the MM traps below. No alias may access the local inputs
/// during this call. On any MM failure the provider must enter D90; it must not reuse the
/// workspace or construct another MM client. Success leaves only the verifier locally live.
#[cfg(all(feature = "c4-memory-import", target_os = "scriptos"))]
pub unsafe fn derive_verifier(
    memory: &mut runtime_native::memory::AnonymousMemory,
    identity_page: *mut u8,
    password: &mut [u8],
    salt: &[u8; shared::credential_record::SALT_BYTES],
    verifier: &mut [u8; shared::credential_record::VERIFIER_BYTES],
) -> Result<(), KdfError> {
    // SAFETY: supplied by this function's caller contract, including exact MM and page custody.
    unsafe {
        derive_verifier_with(memory, identity_page, password, salt, verifier, &mut |call| {
            runtime_native::trap::invoke(call)
        })
    }
}

#[cfg(feature = "c4-memory-import")]
unsafe fn derive_verifier_with(
    memory: &mut runtime_native::memory::AnonymousMemory,
    identity_page: *mut u8,
    password: &mut [u8],
    salt: &[u8; shared::credential_record::SALT_BYTES],
    verifier: &mut [u8; shared::credential_record::VERIFIER_BYTES],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KdfError> {
    use shared::memory_service::{MmAnonymousPageRange, MmAnonymousReservationSpec};
    const PAGE_COUNT: u32 = shared::credential_record::ARGON2_MEMORY_KIB / 4;
    // Argon2's fixed profile uses one 1024-byte Block for every KiB of memory.
    const _: [(); 1024] = [(); core::mem::size_of::<argon2::Block>()];
    verifier.zeroize();
    let result = (|| {
        if memory.outer_deadline().is_none() {
            return Err(KdfError::Memory(runtime_native::memory::Error::InvalidConfiguration));
        }
        let request = MmSystemMemoryRequest::ReserveAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?,
            spec: MmAnonymousReservationSpec::new(PAGE_COUNT, 12).unwrap(),
        };
        let MmSystemMemoryReply::Reserved { reservation, gva } =
            (unsafe { kdf_memory_request(memory, request, identity_page, execute) })?
        else { unreachable!("AnonymousMemory checks exact reply kind") };
        let range = MmAnonymousPageRange::new(0, u64::from(PAGE_COUNT)).unwrap();
        let request = MmSystemMemoryRequest::CommitAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation, range,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        // SAFETY: the real MM Commit completed for this exact approved Secret reservation.
        // The only workspace borrow ends before any Decommit trap can remove its backing.
        let derived = {
            let workspace = unsafe { core::slice::from_raw_parts_mut(
                gva as *mut argon2::Block,
                shared::credential_record::ARGON2_MEMORY_KIB as usize,
            ) };
            crate::credential_kdf::derive_verifier(password, salt, workspace, verifier)
        };
        let request = MmSystemMemoryRequest::DecommitAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation, range,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        let request = MmSystemMemoryRequest::ReleaseAnonymous {
            request: memory.next_request_id().map_err(KdfError::Memory)?, reservation,
        };
        unsafe { kdf_memory_request(memory, request, identity_page, execute) }?;
        derived.map_err(KdfError::Kdf)
    })();
    password.zeroize();
    if result.is_err() { verifier.zeroize(); }
    result
}

#[cfg(feature = "c4-memory-import")]
unsafe fn kdf_memory_request(
    memory: &mut runtime_native::memory::AnonymousMemory,
    request: MmSystemMemoryRequest,
    identity_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<MmSystemMemoryReply, KdfError> {
    use runtime_native::memory::Progress;
    use shared::kernel_abi::{decode_request, DecodedKernelRequest, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER};
    memory.begin(request).map_err(KdfError::Memory)?;
    loop {
        let progress = memory.poll_with(&mut |call| {
            // AnonymousMemory owns these public MM descriptor bytes. Snapshot's approved local
            // source must be Ordinary even though its encoder and this thread's stack are Secret.
            if let Ok(DecodedKernelRequest::CapInvoke(cap)) = decode_request(call.call() as u64, call.words()) {
                if cap.target.decode().is_some_and(|parts| parts.kind == shared::kernel_abi::HandleType::Process)
                    && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER {
                    let bytes = unsafe { core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8, cap.inline_words[1] as usize,
                    ) };
                    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), identity_page, bytes.len()) };
                    let result = TrapCall::snapshot_control_buffer(
                        cap.target, identity_page as u64, bytes.len() as u64, cap.deadline,
                    ).map_err(KernelCallError::Kernel).and_then(&mut *execute);
                    unsafe { core::slice::from_raw_parts_mut(identity_page, PAGE_BYTES) }.zeroize();
                    return result;
                }
            }
            execute(call)
        }).map_err(KdfError::Memory)?;
        if let Progress::Completed { reply, .. } = progress {
            return match reply {
                MmSystemMemoryReply::Failed(status) => Err(KdfError::Provider(status)),
                reply => Ok(reply),
            };
        }
    }
}

/// Report Credential readiness using its Ordinary Identity owner page as descriptor scratch.
///
/// # Safety
/// `identity_page` must be the exact mapped, exclusive, one-page Ordinary Identity owner window
/// supplied by Entry. It must remain writable and locally owned until this call returns, with no
/// outstanding invocation or alias that can access it. This call stages public descriptor bytes
/// there and zeroizes the full page before starting the Namespace invocation.
#[cfg(target_os = "scriptos")]
pub unsafe fn report_ready(
    handles: [RawHandle; 7],
    identity_page: *mut u8,
) -> Result<(), KernelCallError> {
    // SAFETY: guaranteed by this function's caller contract.
    unsafe {
        report_ready_with(handles, identity_page, &mut |call| {
            runtime_native::trap::invoke(call)
        })
    }
}

unsafe fn report_ready_with(
    handles: [RawHandle; 7],
    identity_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    use shared::namespace::{NamespaceStatus, ReportNodeReadyReply, ReportNodeReadyRequest};

    let end = boot_invocation::namespace_deadline(handles[1], execute)?;
    let request =
        ReportNodeReadyRequest::new(handles[1], end).ok_or(KernelCallError::NonCanonicalSuccess)?;
    let bytes = request.encode_descriptor();
    // SAFETY: delegated to the caller; this path copies public metadata only and zeroizes the
    // complete page on both Snapshot success and failure.
    let descriptor = unsafe { snapshot(&handles, &bytes, identity_page, end, execute)? };
    let start =
        TrapCall::namespace_report_node_ready_start(handles[1], request, descriptor.handle())
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(InvocationStartResult::from_call_success)
            .map(InvocationStartResult::invocation);
    let snapshot_close = close_snapshot(descriptor, execute);
    let envelope = finish(&handles, start, snapshot_close, end, execute)?;
    let reply = ReportNodeReadyReply::decode(&envelope)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if reply.status() != NamespaceStatus::Ok {
        return Err(KernelCallError::Kernel(KernelStatus::WrongState));
    }
    Ok(())
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Kernel(KernelCallError),
    RawProtocol(RawStoreServiceProtocolError),
    RawProvider(RawStoreProviderStatus),
    IdentityProtocol(identity::Error),
    IdentityProvider(identity::Status),
    Body,
}

fn deadline(
    handles: &[RawHandle; 7],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    boot_invocation::deadline(handles[2], CREDENTIAL_CALL_DEADLINE_TICKS, execute)
}

#[cfg(target_os = "scriptos")]
pub fn acquire_windows(
    handles: [RawHandle; 7],
    raw_gva: u64,
    identity_gva: u64,
) -> Result<[RawHandle; 2], KernelCallError> {
    acquire_with(handles, raw_gva, identity_gva, &mut |call| {
        // SAFETY: the bounded helper owns its stack descriptors and the Entry-bound
        // raw/identity windows throughout each synchronous call.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    handles: [RawHandle; 7],
    raw_gva: u64,
    identity_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<[RawHandle; 2], KernelCallError> {
    if !separate_pages(raw_gva, identity_gva) {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    let raw = acquire_one(
        &handles,
        1,
        CREDENTIAL_RAW_READ_PROFILE_KEY,
        raw_gva,
        execute,
    )?;
    let identity = acquire_one(
        &handles,
        2,
        CREDENTIAL_IDENTITY_PROFILE_KEY,
        identity_gva,
        execute,
    )?;
    if raw == identity {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok([raw, identity])
}

fn acquire_one(
    handles: &[RawHandle; 7],
    id: u64,
    key: BulkBufferProfileKey,
    expected_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let end = deadline(handles, execute)?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(id).ok_or(KernelCallError::NonCanonicalSuccess)?,
        profile_key: key,
    };
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start =
            TrapCall::mm_system_memory_invoke_start(handles[4], request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(InvocationStartResult::from_call_success)
                .map(|r| r.invocation());
        let envelope = finish(handles, start, Ok(()), end, execute)?;
        let reply =
            MmSystemMemoryReply::decode(request.operation(), envelope).map_err(|e| match e {
                MmSystemMemoryProtocolError::Transport(status)
                | MmSystemMemoryProtocolError::Delivery(status) => KernelCallError::Kernel(status),
                _ => KernelCallError::NonCanonicalSuccess,
            })?;
        match reply {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if gva == expected_gva && length == PAGE_BYTES as u64 => return Ok(buffer),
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
                }));
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// # Safety
/// Entry, ProcessSelf role and all seven initial handles must match the Credential contract.
/// history, its backing allocation and the calling stack are SystemSecret. raw_page is the exact
/// one-page RW SystemSecret MM owner mapping for raw_buffer; identity_page is the distinct Ordinary
/// owner mapping for identity_buffer. Both are exclusive WriteTransferred, ReturnOnAnyTerminal
/// windows of the sole thread, with no aliases or outstanding calls. No page reference may cross
/// an invocation. On any error caller must enter pre-Ready failure/D90 without touching either
/// transferred window. The Ordinary Identity page also stages public snapshot descriptors before
/// any Endpoint Start; it is erased once Snapshot returns and before transfer. This function clears
/// only locally owned history, control metadata and proven returned response pages.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 7],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
) -> Result<journal::HistorySummary, RecoveryError<ReadError>> {
    // SAFETY: Entry provides the exact classified windows and exclusive lifetime described above.
    unsafe {
        recover_with(
            history,
            handles,
            raw_buffer,
            raw_page,
            identity_buffer,
            identity_page,
            &mut |call| {
                // SAFETY: the bounded helper owns its stack descriptors and the Entry-bound
                // raw/identity windows throughout each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

unsafe fn recover_with(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 7],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<journal::HistorySummary, RecoveryError<ReadError>> {
    history.invalidate();
    if !separate_pages(raw_page as u64, identity_page as u64) || raw_buffer == identity_buffer {
        return Err(RecoveryError::Source(ReadError::Body));
    }
    let reply = unsafe {
        call_raw(
            &handles,
            RawRequest::DescribeSession {
                buffer_offset: 0,
                buffer: raw_buffer,
            },
            identity_page,
            execute,
        )
    }
    .map_err(RecoveryError::Source)?;
    // SAFETY: call_raw completed TakeResult and both closes; only now is owner custody proven.
    let store = unsafe {
        consume_page(raw_page, |page| {
            require_success(reply)?;
            let session = RawStoreSessionObservation::from_le_bytes(
                page[..RAW_STORE_SESSION_OBSERVATION_BYTES]
                    .try_into()
                    .unwrap(),
            )
            .ok_or(ReadError::Body)?;
            if !reply.matches_session_observation(session) {
                return Err(ReadError::Body);
            }
            Ok(session.store_id())
        })
    }
    .map_err(RecoveryError::Source)?;
    let reply = unsafe {
        call_raw(
            &handles,
            RawRequest::ReadRef {
                ref_key: words(journal::head_ref_key()),
                buffer_offset: 0,
                buffer: raw_buffer,
            },
            identity_page,
            execute,
        )
    }
    .map_err(RecoveryError::Source)?;
    // SAFETY: the original terminal rule returned this same exclusive window before decoding.
    let head = unsafe {
        consume_page(raw_page, |page| match reply.status() {
            RawStoreProviderStatus::NotFound => Ok(None),
            RawStoreProviderStatus::Success => {
                let head = RawStoreRefObservation::from_le_bytes(
                    page[..RAW_STORE_REF_OBSERVATION_BYTES].try_into().unwrap(),
                )
                .ok_or(ReadError::Body)?;
                if !reply.matches_ref_observation(head) {
                    return Err(ReadError::Body);
                }
                Ok(Some(head.object_id()))
            }
            status => Err(ReadError::RawProvider(status)),
        })
    }
    .map_err(RecoveryError::Source)?;
    // The core calls its two source callbacks sequentially. A checked local borrow shares the
    // executor without raw aliasing; no callback retains it or invokes the other callback.
    let execute = RefCell::new(execute);
    history.recover(
        store,
        Ok(head),
        CREDENTIAL_MAX_HISTORY_RECORDS,
        identity_buffer,
        |id, output| {
            let mut executor = execute
                .try_borrow_mut()
                .map_err(|_| ReadError::Kernel(KernelCallError::NonCanonicalSuccess))?;
            let reply = unsafe {
                call_raw(
                    &handles,
                    RawRequest::ReadObjectRange {
                        object_id: words(id),
                        object_offset: 0,
                        requested_bytes: output.len() as u64,
                        buffer_offset: 0,
                        buffer: raw_buffer,
                    },
                    identity_page,
                    &mut **executor,
                )
            }?;
            // SAFETY: successful call completion/close returned the raw owner page. No trap
            // occurs in the bounded hash/copy, and both success and parse failure erase it.
            unsafe {
                consume_page(raw_page, |page| {
                    require_success(reply)?;
                    let [total, copied] = reply.inline_words();
                    if total == 0
                        || total != copied
                        || total > output.len() as u64
                        || total > PAGE_BYTES as u64
                    {
                        return Err(ReadError::Body);
                    }
                    let bytes = &page[..total as usize];
                    let mut hash = blake3::Hasher::new();
                    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
                    hash.update(bytes);
                    if *hash.finalize().as_bytes() != id {
                        return Err(ReadError::Body);
                    }
                    output[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                })
            }
        },
        |request, output| {
            let mut executor = execute
                .try_borrow_mut()
                .map_err(|_| ReadError::Kernel(KernelCallError::NonCanonicalSuccess))?;
            let reply =
                unsafe { call_identity(&handles, request, identity_page, &mut **executor) }?;
            // SAFETY: original Identity ReturnOnAnyTerminal and both closes restored this distinct
            // Ordinary window. Only its actual bounded prefix is copied into classified history.
            unsafe {
                consume_page(identity_page, |page| {
                    if reply.status() != identity::Status::Success {
                        return Err(ReadError::IdentityProvider(reply.status()));
                    }
                    let length = reply.inline_words()[0] as usize;
                    if length > output.len() || length > PAGE_BYTES {
                        return Err(ReadError::Body);
                    }
                    output[..length].copy_from_slice(&page[..length]);
                    Ok(length)
                })
            }
        },
    )
}

fn separate_pages(first: u64, second: u64) -> bool {
    first != 0
        && second != 0
        && first != second
        && first % PAGE_BYTES as u64 == 0
        && second % PAGE_BYTES as u64 == 0
}

unsafe fn consume_page<T>(page: *mut u8, consume: impl FnOnce(&[u8]) -> T) -> T {
    // SAFETY: caller proves exact returned exclusive one-page custody. The callback performs no
    // trap and cannot return a reference to these bytes; zeroize runs before any result escapes.
    let page = unsafe { core::slice::from_raw_parts_mut(page, PAGE_BYTES) };
    let result = consume(page);
    page.zeroize();
    result
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}
fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    if reply.status() == RawStoreProviderStatus::Success {
        Ok(())
    } else {
        Err(ReadError::RawProvider(reply.status()))
    }
}

pub(crate) unsafe fn snapshot(
    handles: &[RawHandle; 7],
    bytes: &[u8],
    control_page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() > PROCESS_CONTROL_BUFFER_MAX_BYTES as usize {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: this exact Ordinary Identity page is exclusively caller-owned; only public
    // metadata enters the common synchronous staging helper, which erases the whole page.
    let page = unsafe { &mut *control_page.cast::<[u8; PAGE_BYTES]>() };
    boot_invocation::snapshot_public_descriptor(handles[0], bytes, page, end, execute)
}
pub(crate) fn close_snapshot(
    snapshot: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty)
}

unsafe fn call_raw(
    handles: &[RawHandle; 7],
    request: RawRequest,
    control_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let end = deadline(handles, execute).map_err(ReadError::Kernel)?;
    unsafe { call_raw_with_deadline(handles, request, control_page, end, execute) }
}

pub(crate) unsafe fn call_raw_with_deadline(
    handles: &[RawHandle; 7], request: RawRequest, control_page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let snapshot = if request.descriptor_word_count() != 0 || request.attachment_count() != 0 {
        let descriptor = request.encode_buffer_descriptor(end).ok_or(ReadError::Body)?;
        Some(unsafe { snapshot(handles, descriptor.as_bytes(), control_page, end, execute) }.map_err(ReadError::Kernel)?)
    } else { None };
    let start = TrapCall::raw_store_service_invoke_start(handles[3], request,
        snapshot.map_or(RawHandle::INVALID, |s| s.handle()), end)
        .map_err(KernelCallError::Kernel).and_then(&mut *execute)
        .and_then(|result| RawStoreInvocation::from_call_success(request, result));
    let closed = snapshot.map_or(Ok(()), |snapshot| close_snapshot(snapshot, execute));
    let result = finish(handles,start.as_ref().map(|i| i.invocation()).map_err(|e| *e),closed,end,execute)
        .map_err(ReadError::Kernel)?;
    start.map_err(ReadError::Kernel)?.decode_result(result).map_err(ReadError::RawProtocol)
}

/// Query only the fixed narrow Identity resolver; a typed absence is not a transport fallback.
/// # Safety
/// These are the original checked handles and returned Ordinary Identity owner window. `output`
/// is local owned storage, disjoint from that page, and no earlier transfer remains outstanding.
#[cfg(target_os = "scriptos")]
pub unsafe fn resolve_authentication(
    handles: &[RawHandle; 7], buffer: RawHandle, page: *mut u8,
    end: AbsoluteDeadline, expected_store: [u8; 32], login: &str, output: &mut [u8],
) -> Result<Option<usize>, ReadError> {
    unsafe { resolve_authentication_with(handles, buffer, page, end, expected_store, login, output,
        &mut |call| runtime_native::trap::invoke(call)) }
}

unsafe fn resolve_authentication_with(
    handles: &[RawHandle; 7], buffer: RawHandle, page: *mut u8,
    end: AbsoluteDeadline, expected_store: [u8; 32], login: &str, output: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<usize>, ReadError> {
    let request = identity::AuthenticationRequest { buffer_offset: 0, login_bytes: login.len() as u64, buffer };
    let mut descriptor = [0; identity::MAX_DESCRIPTOR_BYTES];
    let length = request.encode_descriptor(end, &mut descriptor).map_err(ReadError::IdentityProtocol)?;
    let snapshot = unsafe { snapshot(handles, &descriptor[..length], page, end, execute) }
        .map_err(ReadError::Kernel)?;
    // The immutable descriptor already owns its snapshot; stage only the public name afterwards.
    unsafe { core::ptr::copy_nonoverlapping(login.as_ptr(), page, login.len()) };
    let start = TrapCall::endpoint_invoke_start(handles[5], identity::RESOLVE_FOR_AUTHENTICATION,
        0, [0; 2], snapshot.handle(), 1, end)
        .map_err(KernelCallError::Kernel).and_then(&mut *execute)
        .and_then(InvocationStartResult::from_call_success).map(InvocationStartResult::invocation);
    let closed = close_snapshot(snapshot, execute);
    let envelope = finish(handles, start, closed, end, execute).map_err(ReadError::Kernel)?;
    let result = (|| {
        let reply = request.decode_reply(envelope).map_err(ReadError::IdentityProtocol)?;
        match reply.status() {
            identity::Status::NotFound => Ok(None),
            identity::Status::Success => {
                let length = reply.inline_words()[0] as usize;
                if length > output.len() { return Err(ReadError::Body); }
                // Original terminal/close returned this exact owner page before any access.
                let bytes = unsafe { core::slice::from_raw_parts(page, length) };
                request.parse_observation(expected_store, login, bytes).map_err(ReadError::IdentityProtocol)?;
                output[..length].copy_from_slice(bytes);
                Ok(Some(length))
            }
            status => Err(ReadError::IdentityProvider(status)),
        }
    })();
    unsafe { core::slice::from_raw_parts_mut(page, PAGE_BYTES) }.zeroize();
    result
}

unsafe fn call_identity(
    handles: &[RawHandle; 7],
    request: identity::Request,
    control_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<identity::Reply, ReadError> {
    let end = deadline(handles, execute).map_err(ReadError::Kernel)?;
    let mut descriptor = [0; identity::MAX_DESCRIPTOR_BYTES];
    let length = request
        .encode_descriptor(end, &mut descriptor)
        .map_err(ReadError::IdentityProtocol)?;
    let snapshot = unsafe { snapshot(handles, &descriptor[..length], control_page, end, execute) }
        .map_err(ReadError::Kernel)?;
    let start = TrapCall::endpoint_invoke_start(
        handles[5],
        request.operation(),
        0,
        [0; 2],
        snapshot.handle(),
        1,
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(InvocationStartResult::from_call_success)
    .map(|r| r.invocation());
    let closed = close_snapshot(snapshot, execute);
    let envelope = finish(handles, start, closed, end, execute).map_err(ReadError::Kernel)?;
    identity::Reply::decode(request, envelope).map_err(ReadError::IdentityProtocol)
}

pub(crate) fn finish(
    handles: &[RawHandle; 7],
    start: Result<RawHandle, KernelCallError>,
    snapshot_close: Result<(), KernelCallError>,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(error),
        (Err(_), Err(_)) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let result = boot_invocation::take_terminal(
        invocation,
        end,
        handles[2],
        CREDENTIAL_CALL_DEADLINE_TICKS,
        execute,
    );
    let close = TrapCall::close_invocation(invocation)
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    result
}

/// A live accepted enrollment or verification call. The password remains only in the caller's fixed Secret
/// scratch; this value carries no secret bytes and creates no persistent transaction or session.
/// The provider must complete the original Head transaction before replying Success.
pub struct ReceivedCredential {
    pub reply: RawHandle,
    pub request: shared::credential_service::Request,
    pub origin: shared::kernel_abi::ReceivedCallerIdentity,
    pub deadline: AbsoluteDeadline,
}

/// Receive the real shared Secret input for the provider's downstream KDF/Head path.
///
/// # Safety
/// All eight handles match the checked Credential Entry; slot7 is the sealed Credential provider
/// with the exact Credential input contracts (SystemSecret WriteTransferred, Move, ConsumeOnAnyTerminal).
/// `scratch` is the sole thread's fixed SystemSecret storage, disjoint from all received mappings.
/// `bindings` and `blocklist` are immutable machine-approved inputs for this deployment. The
/// actual NORMAL pair is observed after Receive and compared with the request before Describe.
/// There is no earlier accepted request still using the scratch. On Some, retain the exact
/// Reply and scrub scratch on every downstream terminal/error before reusing it. No borrowed view
/// of the input may cross a mapping-changing trap; only local owned copies may feed the KDF.
#[cfg(target_os = "scriptos")]
pub unsafe fn receive_credential(
    handles: [RawHandle; 8],
    bindings: shared::service_bindings::ServiceBindings<'_>,
    blocklist: &[u8],
    scratch: &mut [u8; shared::credential_service::MAX_INPUT_BYTES],
) -> Result<Option<ReceivedCredential>, KernelCallError> {
    // SAFETY: supplied by this function's caller contract and retained through the synchronous
    // kernel call seam. This entry does not publish a successful enrollment or CryptoReady.
    unsafe {
        receive_credential_with(handles, bindings, blocklist, scratch, &mut |call| {
            runtime_native::trap::invoke(call)
        })
    }
}

unsafe fn receive_credential_with(
    handles: [RawHandle; 8],
    bindings: shared::service_bindings::ServiceBindings<'_>,
    blocklist: &[u8],
    scratch: &mut [u8; shared::credential_service::MAX_INPUT_BYTES],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<ReceivedCredential>, KernelCallError> {
    use runtime_native::trap::{BufferLocalWindowObservation, EndpointReceiveDelivery};
    use shared::{
        credential_service as service,
        kernel_abi::{
            ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, BUFFER_RIGHT_READ,
            BUFFER_RIGHT_WRITE, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
        },
    };
    scratch.zeroize();
    let initial = core::array::from_fn(|index| handles[index]);
    let end = deadline(&initial, execute)?;
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let receive = TrapCall::endpoint_receive(
        handles[service::PROVIDER_SLOT as usize],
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
        )) => return Ok(None),
        Err(error) => return Err(error),
    };
    let reply = delivery
        .reply()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let envelope = ReceivedInvocationEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let mut caller = [0; shared::caller_source::OBSERVATION_BYTES];
    let call = TrapCall::reply_describe_caller_source(
        reply,
        caller.as_mut_ptr() as u64,
        envelope.deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    match execute(call).and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {}
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
            return reject_enrollment(reply, service::Status::NotAuthorized, execute)
        }
        Err(error) => return Err(error),
    }
    let caller = shared::caller_source::CallerSource::decode(&caller)
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    if envelope.origin != envelope.current_sender
        || envelope.delegated
        || envelope.origin.subject_kind != ReceivedSubjectKind::System
        || envelope.origin.issuer_kind != ReceivedIssuerKind::Assembler
        || !bindings.admits(service::PROVIDER_SLOT, caller)
    {
        return reject_enrollment(reply, service::Status::NotAuthorized, execute);
    }
    let operation = match service::Request::decode(envelope) {
        Ok(request) => request,
        Err(_) => return reject_enrollment(reply, service::Status::InvalidRequest, execute),
    };
    let request=operation.input();
    let normal_call = TrapCall::process_observe_normal_workspace(handles[0], envelope.deadline)
        .map_err(KernelCallError::Kernel)?;
    let normal = match execute(normal_call)
        .and_then(runtime_native::trap::process_normal_workspace_from_call_success)
    {
        Ok(observation) => (observation.workspace_id(), observation.workspace_generation()),
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => {
            return reject_enrollment(reply, service::Status::Unavailable, execute)
        }
        Err(error) => return Err(error),
    };
    if (request.normal_workspace, request.normal_generation) != normal {
        return reject_enrollment(reply, service::Status::NotAuthorized, execute);
    }
    let describe = TrapCall::buffer_describe_local_window(request.secret, envelope.deadline)
        .map_err(KernelCallError::Kernel)?;
    let window = match execute(describe).and_then(BufferLocalWindowObservation::from_call_success) {
        Ok(observation) => observation.get(),
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
            return reject_enrollment(reply, service::Status::NotAuthorized, execute)
        }
        Err(KernelCallError::Kernel(
            KernelStatus::StaleHandle
            | KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StalePermit
            | KernelStatus::AlreadyCompleted
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::WrongState,
        )) => return reject_enrollment(reply, service::Status::InvalidRequest, execute),
        Err(error) => return Err(error),
    };
    if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        || window.length() != service::SECRET_PAGE_BYTES as u64
    {
        return reject_enrollment(reply, service::Status::InvalidRequest, execute);
    }
    // SAFETY: exact approved Secret Move + this successful Describe establish the provider-local
    // one-page RW mapping. Copy and full-page erase occur with no intervening trap. No reference
    // or source pointer survives this scope, including on malformed input or blocked password.
    unsafe {
        core::ptr::copy_nonoverlapping(
            window.gva() as *const u8,
            scratch.as_mut_ptr(),
            request.payload_bytes as usize,
        );
        core::slice::from_raw_parts_mut(window.gva() as *mut u8, service::SECRET_PAGE_BYTES)
            .zeroize();
    }
    let checked = service::Input::parse(&scratch[..request.payload_bytes as usize])
        .and_then(|input| match operation {
            service::Request::EnrollFirst(_)=>input.check_new_password(blocklist),
            service::Request::VerifyLogin(_) if input.display_name.is_none()=>Ok(()),
            service::Request::VerifyLogin(_)=>Err(service::Error::Input),
        });
    if let Err(error) = checked {
        scratch.zeroize();
        let status = if error == service::Error::PolicyUnavailable {
            service::Status::Unavailable
        } else {
            service::Status::Rejected
        };
        return reject_enrollment(reply, status, execute);
    }
    Ok(Some(ReceivedCredential {
        reply,
        request:operation,
        origin: envelope.origin,
        deadline: envelope.deadline,
    }))
}

fn reject_enrollment(
    reply: RawHandle,
    status: shared::credential_service::Status,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<ReceivedCredential>, KernelCallError> {
    let call = TrapCall::reply_commit(reply, status as u32, [0; 2], RawHandle::INVALID, 0)
        .map_err(KernelCallError::Kernel)?;
    match execute(call).and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "credential_runtime_tests.rs"]
mod tests;
