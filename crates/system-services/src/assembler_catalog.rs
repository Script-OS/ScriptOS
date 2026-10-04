//! Assembler-owned Package catalog client. The eventual assembler Entry supplies the live
//! ProcessSelf, Clock, Package Endpoint and two-page Ordinary owner window; this module does
//! not invent slots, Ready, CatalogBinding delivery or a 156KiB catalog cache.
//!
//! `expected` is the assembler's independent machine CatalogBinding. A successful body is rebound
//! to that input; the provider's bytes never become the expectation. Range copies go into a
//! caller-owned destination.

use crate::boot_invocation;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::bootstrap_catalog::CatalogBinding;
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    PROCESS_CONTROL_BUFFER_MAX_BYTES,
};
use shared::package_catalog_service::{self as receipt, Observation};

const PAGE_BYTES: usize = 4096;
const WINDOW_BYTES: usize = receipt::WINDOW_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Kernel(KernelCallError),
    Protocol(receipt::Error),
    Provider(receipt::Status),
    Body,
}

/// Copy one DescribeCatalog observation through the sealed owner window and rebind it to
/// `expected`. `Status::Unavailable` is a legitimate provider answer, not Success and not absence
/// of a catalog object.
///
/// # Safety
/// The assembler Entry must validate these live ProcessSelf/Clock/Package Endpoint handles, the
/// current role/generation and the exclusive assembler domain before calling. `owner_page` must
/// be the exact live page-aligned, two-page Ordinary RW MM owner mapping for `buffer`. The sole
/// caller owns it without aliases or outstanding invocations. No Rust reference to the owner page
/// may span an invocation. On any error the page is not an observation; do not parse it.
#[cfg(target_os = "scriptos")]
pub unsafe fn describe_catalog(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
) -> Result<Observation, Error> {
    unsafe {
        describe_catalog_with(
            expected,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive catalog owner page
                // alive across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn describe_catalog_with(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Observation, Error> {
    if owner_page.is_null() || owner_page as usize % PAGE_BYTES != 0 || request_ticks == 0 {
        return Err(Error::Body);
    }
    let request = receipt::Request::DescribeCatalog {
        buffer_offset: 0,
        buffer,
    };
    let reply = unsafe {
        invoke(
            request,
            process_self,
            clock,
            package_endpoint,
            owner_page,
            request_ticks,
            execute,
        )
    }?;
    if reply.status() != receipt::Status::Success {
        return Err(Error::Provider(reply.status()));
    }
    let copied = request.success_copy_bytes(reply) as usize;
    if copied == 0 || copied > WINDOW_BYTES {
        return Err(Error::Body);
    }
    // SAFETY: TakeResult plus both closes completed with successful original delivery. The
    // bounded copy ends before any later trap; failed statuses never reach this parse.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
    Observation::parse(expected, bytes).map_err(Error::Protocol)
}

/// Copy the bound catalog named by `expected` through the same two-page owner window into
/// `destination`. This does not allocate and does not retain a mapping.
///
/// # Safety
/// Same owner-window and exclusive-lifetime contract as [`describe_catalog`].
#[cfg(target_os = "scriptos")]
pub unsafe fn read_catalog_range(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
) -> Result<usize, Error> {
    unsafe {
        read_catalog_range_with(
            expected,
            process_self,
            clock,
            package_endpoint,
            buffer,
            owner_page,
            request_ticks,
            destination,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive catalog owner page
                // alive across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn read_catalog_range_with(
    expected: CatalogBinding,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error> {
    let length = expected.byte_length() as usize;
    if (destination.len() as u64) < expected.byte_length()
        || owner_page.is_null()
        || owner_page as usize % PAGE_BYTES != 0
        || request_ticks == 0
    {
        return Err(Error::Body);
    }
    let mut offset = 0usize;
    while offset < length {
        let chunk = core::cmp::min(WINDOW_BYTES, length - offset) as u64;
        let request = receipt::Request::ReadCatalogRange {
            catalog_offset: offset as u64,
            requested_bytes: chunk,
            buffer_offset: 0,
            buffer,
        };
        let reply = unsafe {
            invoke(
                request,
                process_self,
                clock,
                package_endpoint,
                owner_page,
                request_ticks,
                execute,
            )
        }?;
        if reply.status() != receipt::Status::Success {
            return Err(Error::Provider(reply.status()));
        }
        let [total, copied] = reply.inline_words();
        if total != expected.byte_length()
            || copied == 0
            || copied > chunk
            || (offset as u64)
                .checked_add(copied)
                .is_none_or(|end| end > total)
        {
            return Err(Error::Body);
        }
        let copied = copied as usize;
        // SAFETY: successful original terminal delivery restored this owner mapping. The bounded
        // copy ends before the next invocation; check_catalog verifies the assembled object.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        destination[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
    }
    expected
        .check_catalog(expected.store_id(), &destination[..length])
        .map_err(|error| match error {
            shared::bootstrap_catalog::Error::Binding => Error::Protocol(receipt::Error::Binding),
            _ => Error::Body,
        })?;
    Ok(length)
}

unsafe fn invoke(
    request: receipt::Request,
    process_self: RawHandle,
    clock: RawHandle,
    package_endpoint: RawHandle,
    owner_page: *mut u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<receipt::Reply, Error> {
    if !request.is_canonical() {
        return Err(Error::Protocol(receipt::Error::Shape));
    }
    let end = boot_invocation::deadline(clock, request_ticks, execute).map_err(Error::Kernel)?;
    let mut descriptor = [0; receipt::MAX_DESCRIPTOR_BYTES];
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
        package_endpoint,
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
    receipt::Reply::decode(request, envelope).map_err(Error::Protocol)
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
    let page = unsafe { core::slice::from_raw_parts_mut(owner_page, WINDOW_BYTES) };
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
#[path = "assembler_catalog_tests.rs"]
mod tests;
