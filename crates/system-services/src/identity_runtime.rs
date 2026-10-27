//! Native initialization and the original Identity recovery/creation/admission provider boundary.

#[cfg(test)]
#[path = "identity_runtime_tests.rs"]
mod tests;

use crate::identity_raw::{deadline, take_terminal};
use crate::identity_recovery::{CallerPolicy, Error, RecoveredHistory};
use runtime_native::trap::{
    BufferLocalWindowObservation, EndpointReceiveDelivery, InvocationStartResult, KernelCallError,
    KernelCallSuccess, TrapCall,
};
use shared::identity_service::{self as service, Status};
use shared::kernel_abi::{
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KernelStatus, RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    RawHandle, ReceivedInvocationEnvelope,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::system_boot::*;

#[cfg(target_os = "scriptos")]
pub fn acquire_raw_window(
    handles: [RawHandle; 6],
    expected_gva: u64,
) -> Result<RawHandle, KernelCallError> {
    acquire_with(handles, expected_gva, &mut |call| {
        // SAFETY: the scoped helper owns its stack descriptors and receive storage; the raw
        // window has its Entry-bound owner.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    handles: [RawHandle; 6],
    expected_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let end = deadline(&handles, execute)?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: IDENTITY_RAW_READ_PROFILE_KEY,
    };
    let endpoint = handles[5];
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start =
            TrapCall::mm_system_memory_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)?;
        let invocation = execute(start)
            .and_then(InvocationStartResult::from_call_success)?
            .invocation();
        let result = take_terminal(&handles, invocation, end, execute);
        let close = TrapCall::close_invocation(invocation)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty);
        if close.is_err() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        // Never retry timeout/unknown publication. Only MM's explicit Pending result permits
        // another attempt, with the same request ID, profile, and original business deadline.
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
                && length == u64::from(IDENTITY_RAW_READ_PAGE_COUNT) * 4096 =>
            {
                return Ok(buffer);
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
                }));
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// Receive once through Identity's sealed provider after recovery and Ready.
///
/// # Safety
/// `credential`/`rights` are the immutable trusted deployment choice. `raw_buffer`/`raw_page`
/// are the original exclusive MM-issued Identity Raw owner window. A returned error requires D90.
#[cfg(target_os = "scriptos")]
pub unsafe fn receive_and_serve(
    handles: [RawHandle; 6], policy: CallerPolicy<'_>,
    credential: shared::caller_source::CallerSource, rights: shared::identity_membership::Rights,
    history: &mut RecoveredHistory, raw_buffer: RawHandle, raw_page: *mut u8,
    admission:&mut crate::identity_admission::AdmissionState,seat:Option<shared::caller_source::CallerSource>,
) -> Result<(), KernelCallError> {
    unsafe { receive_with(handles, policy, credential, rights, history, raw_buffer, raw_page,admission,seat, &mut |call| {
        runtime_native::trap::invoke(call)
    }) }
}

unsafe fn receive_with(
    handles: [RawHandle; 6], policy: CallerPolicy<'_>,
    credential: shared::caller_source::CallerSource, rights: shared::identity_membership::Rights,
    history: &mut RecoveredHistory, raw_buffer: RawHandle, raw_page: *mut u8,
    admission:&mut crate::identity_admission::AdmissionState,seat:Option<shared::caller_source::CallerSource>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let end = deadline(&handles, execute)?;
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let receive = TrapCall::endpoint_receive(
        handles[3],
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
    let mut caller_bytes = [0; shared::caller_source::OBSERVATION_BYTES];
    let describe_caller = TrapCall::reply_describe_caller_source(
        reply,
        caller_bytes.as_mut_ptr() as u64,
        envelope.deadline,
    )
    .map_err(KernelCallError::Kernel)?;
    match execute(describe_caller).and_then(KernelCallSuccess::expect_empty) {
        Ok(()) => {}
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
            return commit(reply, Status::NotAuthorized, [0, 0], execute);
        }
        Err(error) => return Err(error),
    }
    let caller_source = shared::caller_source::CallerSource::decode(&caller_bytes)
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    if matches!(envelope.operation,shared::identity_admission::EVALUATE|shared::identity_admission::CONSUME) {
        let Some(seat)=seat else {return commit(reply,Status::Unavailable,[0;2],execute);};
        let request=match policy.authorize_admission(envelope,caller_source,seat) {
            Ok(request)=>request,
            Err(Error::NotAuthorized)=>return commit(reply,Status::NotAuthorized,[0;2],execute),
            Err(_)=>return commit(reply,Status::InvalidRequest,[0;2],execute),
        };
        return unsafe {crate::identity_admission::serve_received_with(handles,admission,history,credential,
            policy.own_source(),reply,envelope,request,raw_page,execute)};
    }
    if envelope.operation == service::RESOLVE_FOR_AUTHENTICATION {
        return unsafe { serve_authentication_received_with(policy, credential, history,
            reply, envelope, caller_source, execute) };
    }
    if matches!(envelope.operation, service::PREPARE_FIRST | service::COMMIT_FIRST | service::RESOLVE_OPERATION) {
        return unsafe { serve_creation_received_with(handles, policy, credential, rights, history,
            raw_buffer, raw_page, reply, envelope, caller_source, execute) };
    }
    // Caller authorization precedes history lookup and any Buffer operation or dereference.
    let request = match policy.authorize(envelope, caller_source) {
        Ok(request) => request,
        Err(Error::NotAuthorized) => return commit(reply, Status::NotAuthorized, [0, 0], execute),
        Err(Error::Protocol(_)) => return commit(reply, Status::InvalidRequest, [0, 0], execute),
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let mut output = [0; service::MAX_OBSERVATION_BYTES];
    let result = history
        .reply(policy, envelope, caller_source, &mut output)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if result.status() == Status::Success {
        let describe = TrapCall::buffer_describe_local_window(request.buffer, envelope.deadline)
            .map_err(KernelCallError::Kernel)?;
        let window =
            match execute(describe).and_then(BufferLocalWindowObservation::from_call_success) {
                Ok(window) => window.get(),
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
                    return commit(reply, Status::NotAuthorized, [0, 0], execute);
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
                .buffer_offset
                .checked_add(request.window_bytes())
                .is_none_or(|end| end > window.length())
        {
            return commit(reply, Status::InvalidRequest, [0, 0], execute);
        }
        // The original live provider-local Describe is the final trap before this bounded copy.
        // No reference or pointer to the non-retained mapping survives ReplyCommit.
        let length = result.inline_words()[0] as usize;
        // SAFETY: the sealed bulk policy and successful Describe establish the live writable
        // mapping; canonical result length fits the request window checked above. Parsing/history
        // work happened in local storage before Describe. The sole thread performs no intervening
        // trap, and both checked window endpoints are representable.
        unsafe {
            core::ptr::copy_nonoverlapping(
                output.as_ptr(),
                (window.gva() + request.buffer_offset) as *mut u8,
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

#[cfg(target_os = "scriptos")]
pub fn report_ready(handles: [RawHandle; 6]) -> Result<(), KernelCallError> {
    crate::boot_invocation::report_node_ready_with(
        handles[0],
        handles[1],
        handles[2],
        IDENTITY_CALL_DEADLINE_TICKS,
        &mut |call| unsafe { runtime_native::trap::invoke(call) },
    )
}

fn observe_normal_workspace(
    process: RawHandle, end: shared::kernel_abi::AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(u64, u32), KernelCallError> {
    let call = TrapCall::process_observe_normal_workspace(process, end).map_err(KernelCallError::Kernel)?;
    let observation = execute(call).and_then(runtime_native::trap::process_normal_workspace_from_call_success)?;
    Ok((observation.workspace_id(), observation.workspace_generation()))
}

unsafe fn serve_authentication_received_with(
    policy: CallerPolicy<'_>, credential: shared::caller_source::CallerSource,
    history: &RecoveredHistory, reply: RawHandle, envelope: ReceivedInvocationEnvelope,
    caller: shared::caller_source::CallerSource,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let request = match policy.authorize_authentication(envelope, caller, credential) {
        Ok(request) => request,
        Err(Error::NotAuthorized) => return commit(reply, Status::NotAuthorized, [0; 2], execute),
        Err(_) => return commit(reply, Status::InvalidRequest, [0; 2], execute),
    };
    if history.summary().is_none() { return commit(reply, Status::Unavailable, [0; 2], execute); }
    let window = execute(TrapCall::buffer_describe_local_window(request.buffer, envelope.deadline)
        .map_err(KernelCallError::Kernel)?)
        .and_then(BufferLocalWindowObservation::from_call_success)?.get();
    if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        || request.buffer_offset.checked_add(service::MAX_OBSERVATION_BYTES as u64)
            .is_none_or(|end| end > window.length()) {
        return commit(reply, Status::InvalidRequest, [0; 2], execute);
    }
    // One final Describe covers the bounded read and write. The original writer performs only
    // local history lookup between them; no revocable mapping reference survives another trap.
    let mut name = [0; shared::identity_user_record::MAX_LOGIN_NAME_BYTES];
    unsafe { core::ptr::copy_nonoverlapping((window.gva()+request.buffer_offset) as *const u8,
        name.as_mut_ptr(), request.login_bytes as usize) };
    let login = match core::str::from_utf8(&name[..request.login_bytes as usize]) {
        Ok(login) => login,
        Err(_) => return commit(reply, Status::InvalidRequest, [0; 2], execute),
    };
    let mut output = [0; service::MAX_OBSERVATION_BYTES];
    match history.resolve_authentication(login, &mut output) {
        Ok(Some(length)) => {
            unsafe { core::ptr::copy_nonoverlapping(output.as_ptr(),
                (window.gva()+request.buffer_offset) as *mut u8, length) };
            commit(reply, Status::Success, [length as u64, 0], execute)
        }
        Ok(None) => commit(reply, Status::NotFound, [0; 2], execute),
        Err(_) => Err(KernelCallError::Kernel(KernelStatus::WrongState)),
    }
}

/// Route an already received creation call on the original Identity endpoint into its original
/// Raw Head owner. The caller routes the same live Receive/ReplyCallerSource observations here;
/// it must not synthesize envelopes or perform a second Receive for this request.
///
/// # Safety
/// `credential` and `rights` are immutable trusted deployment policy. NORMAL is observed live.
/// `raw_buffer`/`raw_page` are the original MM-issued Identity Raw owner window. All mappings are exclusive;
/// incoming public metadata is copied locally before Raw calls and a fresh Describe is required
/// afterwards before writing a response. Root must enter D90 on a returned error.
#[cfg(target_os = "scriptos")]
pub unsafe fn serve_creation_received(
    handles: [RawHandle; 6], policy: CallerPolicy<'_>, credential: shared::caller_source::CallerSource,
    rights: shared::identity_membership::Rights,
    history: &mut RecoveredHistory, raw_buffer: RawHandle, raw_page: *mut u8,
    reply: RawHandle, envelope: ReceivedInvocationEnvelope, caller: shared::caller_source::CallerSource,
) -> Result<(), KernelCallError> {
    unsafe { serve_creation_received_with(handles, policy, credential, rights, history,
        raw_buffer, raw_page, reply, envelope, caller, &mut |call| runtime_native::trap::invoke(call)) }
}

unsafe fn serve_creation_received_with(
    handles: [RawHandle; 6], policy: CallerPolicy<'_>, credential: shared::caller_source::CallerSource,
    rights: shared::identity_membership::Rights,
    history: &mut RecoveredHistory, raw_buffer: RawHandle, raw_page: *mut u8,
    reply: RawHandle, envelope: ReceivedInvocationEnvelope, caller: shared::caller_source::CallerSource,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let request = match policy.authorize_creation(envelope, caller, credential) {
        Ok(request) => request,
        Err(Error::NotAuthorized) => return commit(reply, Status::NotAuthorized, [0; 2], execute),
        Err(_) => return commit(reply, Status::InvalidRequest, [0; 2], execute),
    };
    let normal = match observe_normal_workspace(handles[0], envelope.deadline, execute) {
        Ok(normal) => normal,
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) =>
            return commit(reply, Status::Unavailable, [0; 2], execute),
        Err(error) => return Err(error),
    };
    let mut input = [0; service::MAX_FIRST_INPUT_BYTES];
    let input = match request.creation {
        service::CreationOperation::PrepareFirst { input_bytes, .. } => {
            let window = execute(TrapCall::buffer_describe_local_window(request.buffer, envelope.deadline)
                .map_err(KernelCallError::Kernel)?)
                .and_then(BufferLocalWindowObservation::from_call_success)?.get();
            if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
                || request.buffer_offset.checked_add(service::MAX_OBSERVATION_BYTES as u64)
                    .is_none_or(|end| end > window.length()) { return commit(reply, Status::InvalidRequest, [0; 2], execute); }
            // SAFETY: live Describe is the final trap before this bounded local metadata copy.
            // No incoming mapping borrow or saved VA survives the following Raw calls.
            unsafe { core::ptr::copy_nonoverlapping((window.gva()+request.buffer_offset) as *const u8,
                input.as_mut_ptr(), input_bytes as usize) };
            match service::FirstCreationInput::parse(&input[..input_bytes as usize]) {
                Ok(input) => Some(input),
                Err(_) => return commit(reply, Status::InvalidRequest, [0; 2], execute),
            }
        }
        _ => None,
    };
    let mut output = [0; service::MAX_OBSERVATION_BYTES];
    let result = unsafe { crate::identity_raw::creation_with(history, request, input.as_ref(), normal,
        rights, raw_buffer, raw_page, &mut output, &mut |request| {
            if matches!(request, shared::raw_store_service::RawStoreEndpointRequest::CompareExchangeRef { .. }) {
                let current = observe_normal_workspace(handles[0], envelope.deadline, execute)
                    .map_err(crate::identity_raw::ReadError::Kernel)?;
                if current != normal {
                    return Err(crate::identity_raw::ReadError::Kernel(
                        KernelCallError::Kernel(KernelStatus::StalePermit)));
                }
            }
            crate::boot_invocation::raw_call_with_deadline(handles[0], handles[2], handles[4],
                envelope.deadline, IDENTITY_RAW_REQUEST_WINDOW_TICKS, request, execute)
        }) };
    let length = match result {
        Ok(length) => length,
        Err(crate::identity_raw::CreationError::NotFound) => return commit(reply, Status::NotFound, [0; 2], execute),
        Err(crate::identity_raw::CreationError::History(error)) => {
            if history.summary().is_none() { return Err(KernelCallError::Kernel(KernelStatus::WrongState)); }
            let status = match error {
                Error::History(shared::identity_creation::Error::Incomplete) => Status::ResourceExhausted,
                Error::History(shared::identity_creation::Error::User | shared::identity_creation::Error::Membership) => Status::InvalidRequest,
                _ => Status::Conflict,
            };
            return commit(reply, status, [0; 2], execute);
        },
        Err(crate::identity_raw::CreationError::Source(_)) => return Err(KernelCallError::Kernel(KernelStatus::WrongState)),
    };
    // The input mapping was not retained. Cancellation may have revoked it while Raw committed;
    // this new Describe is the final trap before response copy and can fail without undoing Head.
    let window = execute(TrapCall::buffer_describe_local_window(request.buffer, envelope.deadline)
        .map_err(KernelCallError::Kernel)?)
        .and_then(BufferLocalWindowObservation::from_call_success)?.get();
    if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
        || request.buffer_offset.checked_add(service::MAX_OBSERVATION_BYTES as u64)
            .is_none_or(|end| end > window.length()) { return commit(reply, Status::InvalidRequest, [0; 2], execute); }
    unsafe { core::ptr::copy_nonoverlapping(output.as_ptr(), (window.gva()+request.buffer_offset) as *mut u8, length) };
    commit(reply, Status::Success, [length as u64, 0], execute)
}
