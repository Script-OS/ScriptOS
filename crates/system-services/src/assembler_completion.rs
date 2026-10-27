//! Consume one PM completion at a clean Namespace boundary. The synchronous transaction keeps
//! its original frame, operation intents and handles on one stack until every effect is known.
//! Unknown decoded outcomes stop in that stack; they never authorize another invocation.

use crate::boot_invocation::{self, RawCallError};
use runtime_native::trap::{ControlBufferSnapshot, InvocationStartResult, KernelCallError,
    KernelCallSuccess, TrapCall};
use shared::{completion_record::{CompletionHistoryHeader, CompletionHistoryView,
    CompletionRecordObservation, CompletionObjectIdentity, CompletionContext, CompletionCause,
    COMPLETION_HISTORY_BYTES, COMPLETION_HISTORY_HEADER_BYTES,
    COMPLETION_RECORD_BYTES, decode_completion_ack_word},
    kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle}, process_service as pm,
    raw_store::{raw_store_object_id, RAW_STORE_PAGE_BYTES},
    raw_store_service::{RawStoreEndpointRequest as Request, RawStoreRefObservation,
        RawStoreServiceReply, RawStoreSessionObservation, RAW_STORE_SESSION_OBSERVATION_BYTES},
    system_boot::*};

const PREVIOUS: usize = 1536;
const DESCRIPTOR: usize = 3072;

/// Caller-owned Ordinary memory; the RawStore MM owner window is separate and never aliased.
#[repr(align(4096))]
pub struct CompletionScratchPage([u8; RAW_STORE_PAGE_BYTES]);
impl CompletionScratchPage {
    pub const fn new() -> Self { Self([0; RAW_STORE_PAGE_BYTES]) }
    pub fn record(&self)->&[u8;COMPLETION_RECORD_BYTES]{self.0[COMPLETION_HISTORY_HEADER_BYTES..COMPLETION_HISTORY_BYTES].try_into().unwrap()}
}
const _: () = assert!(COMPLETION_HISTORY_BYTES <= PREVIOUS);
const _: () = assert!(PREVIOUS + COMPLETION_HISTORY_BYTES <= DESCRIPTOR);
const _: () = assert!(DESCRIPTOR + pm::CONFIRM_COMPLETION_DESCRIPTOR_BYTES <= RAW_STORE_PAGE_BYTES);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error { Kernel(KernelCallError), Raw(RawCallError), InvalidRecord }
impl From<KernelCallError> for Error { fn from(value: KernelCallError) -> Self { Self::Kernel(value) } }
impl From<RawCallError> for Error { fn from(value: RawCallError) -> Self { Self::Raw(value) } }

/// Exact PM fact returned only after the complete history object is durable and Confirm succeeds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmedCompletion {
    pub process: CompletionObjectIdentity,
    pub lifecycle_epoch: u64,
    pub exit: u64,
    pub cause: CompletionCause,
    pub status: u64,
    pub context: Option<CompletionContext>,
}

pub fn history_head_key() -> [u8; 32] {
    *blake3::hash(b"ScriptOS Completion History Head v1\0").as_bytes()
}
pub fn history_retention_key(id: [u8; 32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Completion History Retention v1\0");
    hash.update(&id);
    *hash.finalize().as_bytes()
}

/// # Safety
/// The sole Assembler thread must own `scratch` and the original aligned one-page RawStore
/// owner mapping for `buffer`, with no Namespace, RawStore or PM invocation outstanding.
#[cfg(target_os = "scriptos")]
pub unsafe fn consume_one(expected_store: [u8; 32], boot_generation: u64, buffer: RawHandle,
    owner_page: *mut u8, scratch: &mut CompletionScratchPage) -> Result<Option<ConfirmedCompletion>, Error>
{
    unsafe { consume_one_with(expected_store, boot_generation, buffer, owner_page, scratch,
        hold_original_stack, &mut |call| runtime_native::trap::invoke(call)) }
}

/// Keep the exact trap and its enclosing transaction stack live. This has no completion-time
/// guarantee and is not recovery. Yield permits the original generation's D90 to run.
#[cfg(target_os = "scriptos")]
fn hold_original_stack(call: TrapCall, error: KernelCallError) -> core::convert::Infallible {
    loop {
        core::hint::black_box((call, error));
        let _ = unsafe { runtime_native::trap::invoke(TrapCall::yield_now()) };
    }
}

/// Return the original PM's D90 publication receipt for one child of the selected loader.
/// The caller has already checked the exact Namespace binding and original node epoch.
#[cfg(target_os = "scriptos")]
pub fn stop_bound_child(launcher_epoch: u64, child_epoch: u64,
    deadline: AbsoluteDeadline)
    -> Result<Result<u64, KernelStatus>, Error>
{
    stop_bound_child_with(launcher_epoch, child_epoch, deadline,
        hold_original_stack, &mut |call| unsafe { runtime_native::trap::invoke(call) })
}

pub(crate) fn stop_bound_child_with(launcher_epoch: u64, child_epoch: u64,
    deadline: AbsoluteDeadline,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<Result<u64, KernelStatus>, Error>
{
    stop_bound_child_from_with(assembler_pm_start_handle(),launcher_epoch,child_epoch,deadline,hold,execute)
}
#[cfg(target_os="scriptos")]
pub fn stop_bound_child_from(pm:RawHandle,launcher_epoch:u64,child_epoch:u64,deadline:AbsoluteDeadline)->Result<Result<u64,KernelStatus>,Error>{
    stop_bound_child_from_with(pm,launcher_epoch,child_epoch,deadline,hold_original_stack,&mut|call|unsafe{runtime_native::trap::invoke(call)})
}
fn stop_bound_child_from_with(pm:RawHandle,launcher_epoch:u64,child_epoch:u64,deadline:AbsoluteDeadline,
    hold:impl Fn(TrapCall,KernelCallError)->core::convert::Infallible+Copy,
    execute:&mut impl FnMut(TrapCall)->Result<KernelCallSuccess,KernelCallError>)->Result<Result<u64,KernelStatus>,Error>{
    let request = pm::StopOrdinaryRequest::new(launcher_epoch, child_epoch)
        .ok_or(Error::InvalidRecord)?;
    let start = TrapCall::endpoint_invoke_start(pm, pm::STOP_ORDINARY,
        2, request.inline_words(), RawHandle::INVALID, 0, deadline)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    let invocation = boot_invocation::retain_decoded(start,
        execute(start).and_then(InvocationStartResult::from_call_success), hold).invocation();
    let handles = assembler_initial_handles();
    let result = boot_invocation::take_terminal_retained(invocation, deadline,
        handles[ASSEMBLER_CLOCK_SLOT as usize], PM_BOOT_REQUEST_WINDOW_TICKS,
        |envelope| match pm::StopOrdinaryReply::decode(&envelope, request) {
            Ok(reply) => Ok(Ok(reply.exit_word())),
            Err(pm::StopOrdinaryReplyError::ProviderStatus(status)) => Ok(Err(status)),
            Err(_) => Err(KernelCallError::NonCanonicalSuccess),
        }, hold, execute);
    close_invocation(invocation, hold, execute)?;
    Ok(result)
}

pub(crate) unsafe fn consume_one_with(expected_store: [u8; 32], boot_generation: u64,
    buffer: RawHandle, owner_page: *mut u8, scratch: &mut CompletionScratchPage,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<Option<ConfirmedCompletion>, Error>
{
    unsafe{consume_one_from_with(assembler_pm_start_handle(),expected_store,boot_generation,buffer,owner_page,scratch,hold,execute)}
}

/// The local Assembler's original PM client may be a protected NORMAL peer endpoint.
#[cfg(target_os="scriptos")]
pub unsafe fn consume_one_from(pm_client:RawHandle,expected_store:[u8;32],boot_generation:u64,
    buffer:RawHandle,owner_page:*mut u8,scratch:&mut CompletionScratchPage)->Result<Option<ConfirmedCompletion>,Error>{
    unsafe{consume_one_from_with(pm_client,expected_store,boot_generation,buffer,owner_page,scratch,
        hold_original_stack,&mut|call|runtime_native::trap::invoke(call))}
}

pub(crate) unsafe fn consume_one_from_with(pm_client:RawHandle,expected_store: [u8; 32], boot_generation: u64,
    buffer: RawHandle, owner_page: *mut u8, scratch: &mut CompletionScratchPage,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<Option<ConfirmedCompletion>, Error>
{
    if expected_store == [0; 32] || boot_generation == 0 || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 { return Err(Error::InvalidRecord); }
    let mut sequence = 0;
    let mut outcome_word = 0;
    for offset in [0, 480, 960] {
        let request = pm::FetchCompletionRequest::new(sequence, offset).ok_or(Error::InvalidRecord)?;
        let result = fetch_chunk(pm_client,request, sequence, outcome_word, scratch, hold, execute)?;
        match result {
            Some((seen, outcome)) => { sequence = seen; outcome_word = outcome; },
            None if offset == 0 => return Ok(None),
            None => return Err(Error::InvalidRecord),
        }
    }
    let body = &scratch.0[COMPLETION_HISTORY_HEADER_BYTES..COMPLETION_HISTORY_BYTES];
    let record = CompletionRecordObservation::decode(body).map_err(|_| Error::InvalidRecord)?;
    let completed = ConfirmedCompletion {
        process: record.identity.process,
        lifecycle_epoch: record.termination.lifecycle_epoch,
        exit: record.identity.exit,
        cause: record.termination.cause,
        status: record.termination.status,
        context: record.termination.context,
    };
    let outcome = decode_completion_ack_word(outcome_word, Some(record.identity.process.generation))
        .map_err(|_| Error::InvalidRecord)?;
    let digest = *blake3::hash(body).as_bytes();
    // One request value remains on this stack through each invocation. Admission WouldBlock
    // may be retried only after raw_call_retained proved no Invocation and closed its descriptor.
    let handles = assembler_initial_handles();
    let mut call = |request| {
        for _ in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
            let result = boot_invocation::raw_call_retained(handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
                handles[ASSEMBLER_CLOCK_SLOT as usize], handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
                ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, request, hold, execute);
            if result != Err(RawCallError::StartRefused(KernelStatus::WouldBlock)) { return result; }
            let yield_call = TrapCall::yield_now();
            boot_invocation::retain_decoded(yield_call, execute(yield_call).and_then(KernelCallSuccess::expect_empty), hold);
        }
        Err(RawCallError::StartRefused(KernelStatus::WouldBlock))
    };
    unsafe { persist_record_with(expected_store, boot_generation, sequence, outcome, buffer,
        owner_page, scratch, &mut call) }?;
    confirm(pm_client,sequence, outcome_word, digest, scratch, hold, execute)?;
    Ok(Some(completed))
}

fn fetch_chunk(pm_client:RawHandle,request: pm::FetchCompletionRequest, sequence: u64, outcome_word: u64,
    scratch: &mut CompletionScratchPage, hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<Option<(u64, u64)>, Error>
{
    let handles = assembler_initial_handles();
    let end = boot_invocation::deadline(handles[ASSEMBLER_CLOCK_SLOT as usize], PM_BOOT_REQUEST_WINDOW_TICKS, execute)?;
    let start = TrapCall::pm_fetch_completion_start(pm_client, request, end)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    let invocation = boot_invocation::retain_decoded(start,
        execute(start).and_then(InvocationStartResult::from_call_success), hold).invocation();
    let result = boot_invocation::take_terminal_retained(invocation, end,
        handles[ASSEMBLER_CLOCK_SLOT as usize], PM_BOOT_REQUEST_WINDOW_TICKS, |envelope| {
            let result = pm::FetchCompletionReply::decode(&envelope, request)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            if let pm::FetchCompletionResult::Ready { sequence: seen, outcome_word: outcome, .. } = result {
                if sequence != 0 && (seen != sequence || outcome != outcome_word) {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
            }
            Ok(result)
        }, hold, execute);
    let observation = match result {
        pm::FetchCompletionResult::Empty => None,
        pm::FetchCompletionResult::ProviderError(KernelStatus::WouldBlock) if sequence == 0 => None,
        pm::FetchCompletionResult::ProviderError(status) => {
            close_invocation(invocation, hold, execute)?;
            return Err(Error::Kernel(KernelCallError::Kernel(status)));
        },
        pm::FetchCompletionResult::Ready { sequence: seen, outcome_word: outcome, buffer, bytes } => {
            let output = scratch.0.as_mut_ptr().wrapping_add(COMPLETION_HISTORY_HEADER_BYTES + request.offset() as usize);
            let read = TrapCall::read_buffer_control(buffer, output as u64, 0, bytes as usize, end)
                .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
            boot_invocation::retain_decoded(read,
                execute(read).and_then(|success| success.expect_buffer_control_read(bytes as usize)), hold);
            close_buffer(buffer, hold, execute)?;
            Some((seen, outcome))
        },
    };
    close_invocation(invocation, hold, execute)?;
    Ok(observation)
}

fn close_buffer(buffer: RawHandle, hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error>
{
    let call = TrapCall::close_control_buffer(buffer).map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    boot_invocation::retain_decoded(call, execute(call).and_then(KernelCallSuccess::expect_empty), hold);
    Ok(())
}
fn close_invocation(invocation: RawHandle, hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error>
{
    let call = TrapCall::close_invocation(invocation).map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    boot_invocation::retain_decoded(call, execute(call).and_then(KernelCallSuccess::expect_empty), hold);
    Ok(())
}

fn confirm(pm_client:RawHandle,sequence: u64, outcome_word: u64, digest: [u8; 32], scratch: &mut CompletionScratchPage,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>) -> Result<(), Error>
{
    let handles = assembler_initial_handles();
    let request = pm::ConfirmCompletionRequest::new(sequence, outcome_word, boot_invocation::raw_words(digest))
        .ok_or(Error::InvalidRecord)?;
    let bytes = pm::encode_confirm_completion_descriptor(request.digest_words());
    scratch.0[DESCRIPTOR..DESCRIPTOR + bytes.len()].copy_from_slice(&bytes);
    let end = boot_invocation::deadline(handles[ASSEMBLER_CLOCK_SLOT as usize], PM_BOOT_REQUEST_WINDOW_TICKS, execute)?;
    let snapshot_call = TrapCall::snapshot_control_buffer(handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
        scratch.0[DESCRIPTOR..].as_ptr() as u64, bytes.len() as u64, end)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    let descriptor = boot_invocation::retain_decoded(snapshot_call,
        execute(snapshot_call).and_then(|success| ControlBufferSnapshot::from_call_success(success, bytes.len() as u64)), hold).handle();
    let start = TrapCall::pm_confirm_completion_start(pm_client, request, descriptor, end)
        .map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))?;
    let invocation = boot_invocation::retain_decoded(start,
        execute(start).and_then(InvocationStartResult::from_call_success), hold).invocation();
    close_buffer(descriptor, hold, execute)?;
    boot_invocation::take_terminal_retained(invocation, end,
        handles[ASSEMBLER_CLOCK_SLOT as usize], PM_BOOT_REQUEST_WINDOW_TICKS,
        |envelope| pm::ConfirmCompletionReply::decode(&envelope, request)
            .map_err(|_| KernelCallError::NonCanonicalSuccess), hold, execute);
    close_invocation(invocation, hold, execute)
}

/// Persist the exact fetched body. All Raw calls return only after terminal/TakeResult/Close;
/// no reference to the transferred owner window crosses a call.
pub(crate) unsafe fn persist_record_with(expected_store: [u8; 32], boot_generation: u64,
    sequence: u64, outcome: shared::kernel_abi::ProcessCompletionAckOutcome, buffer: RawHandle,
    owner_page: *mut u8, scratch: &mut CompletionScratchPage,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>) -> Result<(), Error>
{
    let session_reply = call(Request::DescribeSession { buffer_offset: 0, buffer })?;
    boot_invocation::raw_require_success(session_reply)?;
    let session = RawStoreSessionObservation::from_le_bytes(unsafe {
        core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) }.try_into().unwrap())
        .filter(|session| session_reply.matches_session_observation(*session)).ok_or(Error::InvalidRecord)?;
    let mut anchor = session.anchor_generation();
    if session.store_id() != expected_store || anchor == 0 || anchor == u64::MAX { return Err(Error::InvalidRecord); }
    let head = unsafe { boot_invocation::raw_read_ref(history_head_key(), buffer, owner_page, call) }?;
    if !crate::assembler_preparation::valid_ref(head, anchor) { return Err(Error::InvalidRecord); }
    if let Some((id, head_sequence)) = head {
        let retained = unsafe { boot_invocation::raw_read_ref(history_retention_key(id), buffer, owner_page, call) }?;
        if !crate::assembler_preparation::valid_ref(retained, anchor)
            || retained.is_none_or(|(seen, sequence)| seen != id || sequence >= head_sequence) {
            return Err(Error::InvalidRecord);
        }
        let previous = &mut scratch.0[PREVIOUS..PREVIOUS + COMPLETION_HISTORY_BYTES];
        let (total, copied) = unsafe { boot_invocation::raw_read_object(id, COMPLETION_HISTORY_BYTES as u64,
            buffer, owner_page, previous, call) }?;
        if total != COMPLETION_HISTORY_BYTES as u64 || copied != COMPLETION_HISTORY_BYTES
            || raw_store_object_id(previous) != id { return Err(Error::InvalidRecord); }
        let view = CompletionHistoryView::parse(previous).map_err(|_| Error::InvalidRecord)?;
        if view.header().store_id() != expected_store
            || view.header().previous().is_some_and(|old| old.ref_sequence() >= head_sequence) {
            return Err(Error::InvalidRecord);
        }
    }
    // Reuse the previous-frame scratch after validating it. The body and output frame remain
    // disjoint while the canonical encoder initializes its complete destination.
    scratch.0.copy_within(COMPLETION_HISTORY_HEADER_BYTES..COMPLETION_HISTORY_BYTES, PREVIOUS);
    let (frame, rest) = scratch.0.split_at_mut(PREVIOUS);
    let header = CompletionHistoryHeader::new(expected_store,
        head.and_then(|(id, sequence)| RawStoreRefObservation::new(id, sequence)), boot_generation,
        sequence, outcome).ok_or(Error::InvalidRecord)?;
    CompletionHistoryView::new(header, &rest[..COMPLETION_RECORD_BYTES]).map_err(|_| Error::InvalidRecord)?
        .encode_into((&mut frame[..COMPLETION_HISTORY_BYTES]).try_into().unwrap()).map_err(|_| Error::InvalidRecord)?;
    let frame = &frame[..COMPLETION_HISTORY_BYTES];
    let id = raw_store_object_id(frame);
    let commit = unsafe { boot_invocation::raw_put_object(boot_invocation::raw_next_operation(anchor)?, id,
        frame, buffer, owner_page, RAW_STORE_PAGE_BYTES, call) }?;
    if commit <= anchor { return Err(Error::InvalidRecord); }
    anchor = commit;
    let key = history_retention_key(id);
    let retained = unsafe { boot_invocation::raw_read_ref(key, buffer, owner_page, call) }?;
    if !crate::assembler_preparation::valid_ref(retained, anchor) { return Err(Error::InvalidRecord); }
    if let Some((seen, _)) = retained {
        if seen != id { return Err(Error::InvalidRecord); }
    } else {
        anchor = replace_ref(key, None, id, anchor, call)?;
    }
    // The expected pair is exactly the one encoded in this immutable frame, never a rebased Head.
    replace_ref(history_head_key(), head, id, anchor, call)?;
    Ok(())
}

fn replace_ref(key: [u8; 32], expected: Option<([u8; 32], u64)>, desired: [u8; 32], anchor: u64,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>) -> Result<u64, Error>
{
    let (old_id, old_sequence) = expected.unwrap_or(([0; 32], 0));
    let reply = call(Request::CompareExchangeRef { operation_id: boot_invocation::raw_next_operation(anchor)?,
        ref_key: boot_invocation::raw_words(key), expected_object_id: boot_invocation::raw_words(old_id),
        expected_ref_sequence: old_sequence, desired_object_id: boot_invocation::raw_words(desired) })?;
    boot_invocation::raw_require_success(reply)?;
    let [next, sequence] = reply.inline_words();
    if next != sequence || next <= anchor || next == u64::MAX { return Err(Error::InvalidRecord); }
    Ok(next)
}
