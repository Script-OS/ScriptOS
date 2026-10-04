//! Assembler-owned DescribeRecovery client. The eventual assembler Entry supplies the live
//! ProcessSelf, Clock, Identity Endpoint and one-page Ordinary owner window; this module does
//! not invent slots, Ready, ResolveCreation or CatalogBinding delivery.
//!
//! `expected_store` is the assembler's independent raw-session store, never derived from the
//! response. Assembler is authorized only for DescribeRecovery; empty history is a valid Success.

use crate::boot_invocation;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::identity_service as identity;
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    PROCESS_CONTROL_BUFFER_MAX_BYTES,
};

const PAGE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Kernel(KernelCallError),
    Protocol(identity::Error),
    Provider(identity::Status),
    Body,
}

/// Owned DescribeRecovery header. The wire observation's optional creation entry is never
/// present on this operation; assembler does not call ResolveCreation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescribedRecovery {
    pub store_id: [u8; 32],
    pub head: Option<[u8; 32]>,
    pub sequence: u64,
    pub created_users: u64,
}

/// Copy one DescribeRecovery observation through the sealed owner window and rebind it to
/// `expected_store`. `Status::Unavailable` is a legitimate provider answer, not Success and not
/// an empty library. Empty history is Success with `head = None` and `created_users = 0`.
///
/// # Safety
/// The assembler Entry must validate these live ProcessSelf/Clock/Identity Endpoint handles, the
/// current role/generation and the exclusive assembler domain before calling. `owner_page` must
/// be the exact live page-aligned, one-page Ordinary RW MM owner mapping for `buffer`. The sole
/// caller owns it without aliases or outstanding invocations. No Rust reference to the owner page
/// may span an invocation. On any error the page is not an observation; do not parse it.
#[cfg(target_os = "scriptos")]
pub unsafe fn describe_recovery(
    expected_store: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    identity_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
) -> Result<DescribedRecovery, Error> {
    unsafe {
        describe_recovery_with(
            expected_store,
            process_self,
            clock,
            identity_endpoint,
            buffer,
            owner_page,
            request_ticks,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive identity owner page
                // alive across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn describe_recovery_with(
    expected_store: [u8; 32],
    process_self: RawHandle,
    clock: RawHandle,
    identity_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<DescribedRecovery, Error> {
    if owner_page.is_null() || owner_page as usize % PAGE_BYTES != 0 || request_ticks == 0 {
        return Err(Error::Body);
    }
    let request = identity::Request {
        query: identity::Query::DescribeRecovery,
        buffer_offset: 0,
        buffer,
    };
    if !request.is_canonical() {
        return Err(Error::Protocol(identity::Error::Shape));
    }
    let end = boot_invocation::deadline(clock, request_ticks, execute).map_err(Error::Kernel)?;
    let mut descriptor = [0; identity::MAX_DESCRIPTOR_BYTES];
    let length = request
        .encode_descriptor(end, &mut descriptor)
        .map_err(Error::Protocol)?;
    let snapshot = unsafe {
        snapshot(
            process_self,
            &descriptor[..length],
            owner_page,
            end,
            execute,
        )
    }
    .map_err(Error::Kernel)?;
    let start = TrapCall::endpoint_invoke_start(
        identity_endpoint,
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
    .map(|started| started.invocation());
    let snapshot_close = close_snapshot(snapshot, execute);
    let envelope =
        finish(start, snapshot_close, clock, request_ticks, end, execute).map_err(Error::Kernel)?;
    let reply = identity::Reply::decode(request, envelope).map_err(Error::Protocol)?;
    if reply.status() != identity::Status::Success {
        return Err(Error::Provider(reply.status()));
    }
    let copied = reply.inline_words()[0] as usize;
    if copied != identity::OBSERVATION_HEADER_BYTES {
        return Err(Error::Body);
    }
    // SAFETY: TakeResult plus both closes completed with successful original delivery. The
    // bounded copy ends before any later trap; failed statuses never reach this parse.
    let mut header = [0u8; identity::OBSERVATION_HEADER_BYTES];
    header.copy_from_slice(unsafe { core::slice::from_raw_parts(owner_page, copied) });
    let observation =
        identity::Observation::parse(request, expected_store, &header).map_err(Error::Protocol)?;
    Ok(DescribedRecovery {
        store_id: observation.store_id,
        head: observation.head,
        sequence: observation.sequence,
        created_users: observation.created_users,
    })
}

unsafe fn snapshot(
    process_self: RawHandle,
    bytes: &[u8],
    owner_page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() as u64 > PROCESS_CONTROL_BUFFER_MAX_BYTES {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the exact Ordinary owner page is caller-owned with no invocation outstanding.
    // Only the encoded public descriptor enters it; it is erased before Endpoint Start.
    let page = unsafe { core::slice::from_raw_parts_mut(owner_page, PAGE_BYTES) };
    page[..bytes.len()].copy_from_slice(bytes);
    let result =
        TrapCall::snapshot_control_buffer(process_self, owner_page as u64, bytes.len() as u64, end)
            .map_err(KernelCallError::Kernel)
            .and_then(execute)
            .and_then(|result| {
                ControlBufferSnapshot::from_call_success(result, bytes.len() as u64)
            });
    page.fill(0);
    result
}

fn close_snapshot(
    snapshot: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty)
}

fn finish(
    start: Result<RawHandle, KernelCallError>,
    snapshot_close: Result<(), KernelCallError>,
    clock: RawHandle,
    grace_ticks: u64,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(error),
        (Err(_), Err(_)) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let result = boot_invocation::take_terminal(invocation, end, clock, grace_ticks, execute);
    let close = TrapCall::close_invocation(invocation)
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    result
}

#[cfg(test)]
#[path = "assembler_identity_tests.rs"]
mod tests;
