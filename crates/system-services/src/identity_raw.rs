//! Identity's Native raw reader. The Entry adapter supplies the exact MM-issued owner window;
//! no provider-local DescribeLocalWindow observation can establish that owner binding.

#[cfg(test)]
#[path = "identity_raw_tests.rs"]
mod tests;

use crate::identity_recovery::{RecoveredHistory, RecoveryError};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::{AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle};
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RAW_STORE_REF_OBSERVATION_BYTES, RAW_STORE_SESSION_OBSERVATION_BYTES,
    RawStoreEndpointRequest as Request, RawStoreProviderStatus as Status, RawStoreRefObservation,
    RawStoreServiceProtocolError, RawStoreServiceReply, RawStoreSessionObservation,
};
use shared::{identity_creation, system_boot};

pub use crate::boot_invocation::RawCallError as ReadError;

/// Recover only from Identity's sealed raw Endpoint and its domain's claimed objects.
///
/// # Safety
/// Entry and the six initial handles must already be validated against the Identity contract.
/// `owner_page` must name the exact live, page-aligned, one-page MM-issued Ordinary
/// WriteTransferred RW window belonging to `buffer`, with the sealed ReturnOnAnyTerminal rule.
/// The sole root thread must own this window exclusively; neither aliases nor another operation
/// may access/reuse it during recovery. No Rust reference to the page may span a raw invocation.
/// Any error is a pre-Ready failure: the caller must enter the existing boot failure/D90 path,
/// without reading, scrubbing or reborrowing this page. In particular, a custody failure does
/// not establish that the owner mapping has returned. This function does not publish Ready.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 6],
    buffer: RawHandle,
    owner_page: *const u8,
) -> Result<identity_creation::HistorySummary, RecoveryError<ReadError>> {
    // SAFETY: the Entry caller supplies the exact MM binding and exclusive lifetime above.
    unsafe {
        recover_with(history, handles, buffer, owner_page, &mut |call| {
            // SAFETY: the helper keeps its descriptor and exclusive raw owner page alive across
            // each synchronous call.
            runtime_native::trap::invoke(call)
        })
    }
}

unsafe fn recover_with(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 6],
    buffer: RawHandle,
    owner_page: *const u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<identity_creation::HistorySummary, RecoveryError<ReadError>> {
    // Session failure must invalidate an older successful recovery too.
    history.invalidate();
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(RecoveryError::Source(ReadError::Body));
    }
    let session = call_raw(
        &handles,
        Request::DescribeSession {
            buffer_offset: 0,
            buffer,
        },
        execute,
    )
    .map_err(RecoveryError::Source)?;
    require_success(session).map_err(RecoveryError::Source)?;
    // SAFETY: successful TakeResult and the sealed ReturnOnAnyTerminal rule returned the
    // exact owner mapping; call_raw also completed both closes. Consume before the next borrow.
    let bytes =
        unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    let store = session_store(session, bytes).map_err(RecoveryError::Source)?;
    let reply = call_raw(
        &handles,
        Request::ReadRef {
            ref_key: words(identity_creation::head_ref_key()),
            buffer_offset: 0,
            buffer,
        },
        execute,
    )
    .map_err(RecoveryError::Source)?;
    let head = match reply.status() {
        Status::NotFound => None,
        Status::Success => {
            // SAFETY: same terminal owner-return proof as the session read above.
            let bytes =
                unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_REF_OBSERVATION_BYTES) };
            Some(ref_head(reply, bytes).map_err(RecoveryError::Source)?)
        }
        status => return Err(RecoveryError::Source(ReadError::Provider(status))),
    };
    history.recover(
        store,
        Ok(head),
        system_boot::IDENTITY_MAX_HISTORY_RECORDS,
        |id, output| {
            let reply = call_raw(
                &handles,
                Request::ReadObjectRange {
                    object_id: words(id),
                    object_offset: 0,
                    requested_bytes: output.len() as u64,
                    buffer_offset: 0,
                    buffer,
                },
                execute,
            )?;
            require_success(reply)?;
            let length = complete_length(reply, output.len())?;
            // SAFETY: call_raw returned the original terminal delivery and completed custody
            // cleanup. The validated complete object fits this MM-issued page and output.
            let bytes = unsafe { core::slice::from_raw_parts(owner_page, length) };
            copy_object(id, bytes, output)
        },
    )
}

/// The collapsed failure classes all report `KernelStatus::WrongState`; only the legacy
/// `Kernel` class keeps its own mapped status.
const WRONG_STATE: u32 = KernelStatus::WrongState as u32;

/// Boot failure status and digest for a failed `recover`, consumed by the guest's Recovery
/// failure branch. Kernel source failures keep the exact legacy `fail()` bytes: the mapped
/// status and the two-word digest (stage, status). Every other class reports the same
/// `KernelStatus::WrongState` as before, so its digest appends class and detail words that
/// distinguish the collapsed classes (Protocol's detail separates the protocol error
/// variants, and Transport/Delivery append their mapped `KernelStatus` as a fifth word)
/// without changing the sealed prefix, the stage, or any kernel ABI. This is an observation
/// aid only: the guest ELF is not rebuilt here. `stage` is the caller's Recovery stage
/// number, the same first digest word `fail()` encodes.
pub fn recovery_failure(stage: u32, error: RecoveryError<ReadError>) -> (KernelStatus, [u8; 32]) {
    match error {
        RecoveryError::Source(ReadError::StartRefused(status)) => {
            (status, failure_digest(&[stage, status as u32]))
        }
        RecoveryError::Source(ReadError::Kernel(error)) => {
            let status = crate::kernel_call_failure_status(error);
            (status, failure_digest(&[stage, status as u32]))
        }
        // Local query budgets are never constructed by this unbudgeted recovery client.
        // Keep their source status if a future adapter forwards one; they grant no recovery.
        RecoveryError::Source(ReadError::Capacity) => (
            KernelStatus::ResourceExhausted,
            failure_digest(&[stage, KernelStatus::ResourceExhausted as u32]),
        ),
        RecoveryError::Source(ReadError::OuterDeadline(status)) => {
            (status, failure_digest(&[stage, status as u32]))
        }
        RecoveryError::Source(ReadError::Protocol(error)) => (
            KernelStatus::WrongState,
            protocol_failure_digest(stage, error),
        ),
        RecoveryError::Source(ReadError::Provider(status)) => (
            KernelStatus::WrongState,
            failure_digest(&[stage, WRONG_STATE, 2, status as u32]),
        ),
        RecoveryError::Source(ReadError::Body) => (
            KernelStatus::WrongState,
            failure_digest(&[stage, WRONG_STATE, 3, 0]),
        ),
        RecoveryError::History(error) => (
            KernelStatus::WrongState,
            failure_digest(&[stage, WRONG_STATE, 4, history_error_detail(error)]),
        ),
        RecoveryError::ObjectBinding => (
            KernelStatus::WrongState,
            failure_digest(&[stage, WRONG_STATE, 5, 0]),
        ),
    }
}

/// Explicit detail numbering: `RawStoreServiceProtocolError` has no `repr`, so the digest
/// must not follow declaration order or `as u32`. Transport/Delivery also append their
/// mapped `KernelStatus` (`repr(u32)`) as a fifth word after the detail.
fn protocol_failure_digest(stage: u32, error: RawStoreServiceProtocolError) -> [u8; 32] {
    let (detail, status) = match error {
        RawStoreServiceProtocolError::InvalidShape => (1, None),
        RawStoreServiceProtocolError::UnsupportedOperation => (2, None),
        RawStoreServiceProtocolError::NonCanonicalReply => (3, None),
        RawStoreServiceProtocolError::Transport(status) => (4, Some(status)),
        RawStoreServiceProtocolError::Delivery(status) => (5, Some(status)),
    };
    match status {
        Some(status) => failure_digest(&[stage, WRONG_STATE, 1, detail, status as u32]),
        None => failure_digest(&[stage, WRONG_STATE, 1, detail]),
    }
}

/// Explicit detail numbering: `creation::Error` has no `repr`, so the digest must not follow
/// declaration order.
fn history_error_detail(error: identity_creation::Error) -> u32 {
    match error {
        identity_creation::Error::Format => 1,
        identity_creation::Error::Output => 2,
        identity_creation::Error::Link => 3,
        identity_creation::Error::User => 4,
        identity_creation::Error::Head => 5,
        identity_creation::Error::Incomplete => 6,
        identity_creation::Error::ReusedOperation => 7,
        identity_creation::Error::NameConflict => 8,
        identity_creation::Error::Bootstrap => 9,
        identity_creation::Error::Creator => 10,
        identity_creation::Error::Credential => 11,
        identity_creation::Error::Membership => 12,
    }
}

/// The exact `fail()` digest in bin/identity.rs: the sealed prefix, then each u32 little-endian.
fn failure_digest(words: &[u32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(b"ScriptOS Identity Failure v1\0");
    for word in words {
        hash.update(&word.to_le_bytes());
    }
    *hash.finalize().as_bytes()
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    match reply.status() {
        Status::Success => Ok(()),
        status => Err(ReadError::Provider(status)),
    }
}

fn session_store(reply: RawStoreServiceReply, bytes: &[u8]) -> Result<[u8; 32], ReadError> {
    let session =
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().map_err(|_| ReadError::Body)?)
            .ok_or(ReadError::Body)?;
    if !reply.matches_session_observation(session) {
        return Err(ReadError::Body);
    }
    Ok(session.store_id())
}

fn ref_head(reply: RawStoreServiceReply, bytes: &[u8]) -> Result<[u8; 32], ReadError> {
    let head =
        RawStoreRefObservation::from_le_bytes(bytes.try_into().map_err(|_| ReadError::Body)?)
            .ok_or(ReadError::Body)?;
    if !reply.matches_ref_observation(head) {
        return Err(ReadError::Body);
    }
    Ok(head.object_id())
}

fn complete_length(reply: RawStoreServiceReply, capacity: usize) -> Result<usize, ReadError> {
    let [total, copied] = reply.inline_words();
    if total == 0
        || copied != total
        || total > capacity as u64
        || total > RAW_STORE_PAGE_BYTES as u64
    {
        return Err(ReadError::Body);
    }
    Ok(total as usize)
}

fn copy_object(id: [u8; 32], bytes: &[u8], output: &mut [u8]) -> Result<usize, ReadError> {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    if *hash.finalize().as_bytes() != id || bytes.len() > output.len() {
        return Err(ReadError::Body);
    }
    output[..bytes.len()].copy_from_slice(bytes);
    Ok(bytes.len())
}

pub(crate) fn deadline(
    handles: &[RawHandle; 6],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    crate::boot_invocation::deadline(
        handles[2],
        system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS,
        execute,
    )
}

fn call_raw(
    handles: &[RawHandle; 6],
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    crate::boot_invocation::raw_call(
        handles[0],
        handles[2],
        handles[4],
        system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS,
        request,
        execute,
    )
}

pub(crate) fn take_terminal(
    handles: &[RawHandle; 6],
    invocation: RawHandle,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    crate::boot_invocation::take_terminal(
        invocation,
        end,
        handles[2],
        system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS,
        execute,
    )
}

#[derive(Debug, PartialEq, Eq)]
pub enum CreationError {
    Source(ReadError),
    History(crate::identity_recovery::Error),
    NotFound,
}

/// Perform the original Identity Head transaction after the provider has authenticated the exact
/// Credential edge and copied public input into local storage. This owns no separate operation
/// registry; replay resolves only records reachable from the complete recovered Head.
///
/// # Safety
/// `buffer`/`owner_page` are Identity's original exclusive Ordinary Raw owner window. `call`
/// executes the actual sealed domain2 Raw client and finishes terminal/custody cleanup. No local
/// input/output may overlap the owner page. Any Source error has unknown effects/custody: enter
/// D90 and recover the original Head before retrying the same creation operation.
pub(crate) unsafe fn creation_with(
    history: &mut RecoveredHistory,
    request: shared::identity_service::CreationRequest,
    input: Option<&shared::identity_service::FirstCreationInput<'_>>,
    normal: (u64, u32),
    rights: shared::identity_membership::Rights,
    buffer: RawHandle,
    owner_page: *mut u8,
    output: &mut [u8],
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<usize, CreationError> {
    let result = unsafe { creation_inner(history, request, input, normal, rights, buffer, owner_page, output, call) };
    if matches!(result, Err(CreationError::Source(_))) { history.invalidate(); }
    result
}

unsafe fn creation_inner(
    history: &mut RecoveredHistory,
    request: shared::identity_service::CreationRequest,
    input: Option<&shared::identity_service::FirstCreationInput<'_>>,
    normal: (u64, u32),
    rights: shared::identity_membership::Rights,
    buffer: RawHandle,
    owner_page: *mut u8,
    output: &mut [u8],
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<usize, CreationError> {
    use shared::identity_service::CreationOperation;
    use crate::boot_invocation;
    let (store, expected_head, _) = history.creation_state().map_err(CreationError::History)?;
    let proposed = match request.creation {
        CreationOperation::ResolveOperation { operation } => {
            let event = history.operation_event(operation).map_err(CreationError::History)?.ok_or(CreationError::NotFound)?;
            return history.encode_creation(event, output).map_err(CreationError::History);
        }
        CreationOperation::PrepareFirst { operation, .. } => {
            let input = input.ok_or(CreationError::Source(ReadError::Body))?;
            if let Some(event) = history.operation_event(operation).map_err(CreationError::History)? {
                history.check_prepare_replay(event, input, normal, rights).map_err(CreationError::History)?;
                return history.encode_creation(event, output).map_err(CreationError::History);
            }
            history.prepare_first(operation, input, normal, rights).map_err(CreationError::History)?
        }
        CreationOperation::CommitFirst { prepare_event, credential_id, credential_generation } => {
            if let Some(event) = history.committed_for_prepare(prepare_event, credential_id, credential_generation)
                .map_err(CreationError::History)? {
                let member = history.event(event).map_err(CreationError::History)?.membership()
                    .ok_or(CreationError::Source(ReadError::Body))?.input();
                if (member.workspace_id, member.workspace_generation) != normal || member.rights != rights {
                    return Err(CreationError::History(crate::identity_recovery::Error::History(identity_creation::Error::Membership)));
                }
                return history.encode_creation(event, output).map_err(CreationError::History);
            }
            history.commit_first(prepare_event, credential_id, credential_generation, normal, rights).map_err(CreationError::History)?
        }
    };
    let session_reply = call(Request::DescribeSession { buffer_offset: 0, buffer }).map_err(CreationError::Source)?;
    require_success(session_reply).map_err(CreationError::Source)?;
    let observed = unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    let session = RawStoreSessionObservation::from_le_bytes(observed.try_into().unwrap())
        .filter(|s| session_reply.matches_session_observation(*s) && s.store_id() == store)
        .ok_or(CreationError::Source(ReadError::Body))?;
    let reference = unsafe { boot_invocation::raw_read_ref(identity_creation::head_ref_key(), buffer, owner_page, call) }
        .map_err(CreationError::Source)?;
    if reference.map(|(id, _)| id) != expected_head { return Err(CreationError::Source(ReadError::Body)); }
    let mut anchor = session.anchor_generation();
    // The existing records are immutable and retained before publishing the same Head. Each Put
    // and CAS uses the original Raw operation stream's next durable anchor, never a guessed retry.
    for bytes in [&proposed.user[..proposed.user_len], proposed.membership.as_slice(), proposed.journal.as_slice()] {
        let object_id = shared::raw_store::raw_store_object_id(bytes);
        let operation = boot_invocation::raw_next_operation(anchor).map_err(CreationError::Source)?;
        anchor = unsafe { boot_invocation::raw_put_object(operation, object_id, bytes, buffer, owner_page,
            RAW_STORE_PAGE_BYTES, call) }.map_err(CreationError::Source)?;
    }
    let event = shared::raw_store::raw_store_object_id(&proposed.journal);
    let (old_id, old_sequence) = reference.unwrap_or(([0; 32], 0));
    let operation_id = boot_invocation::raw_next_operation(anchor).map_err(CreationError::Source)?;
    let reply = call(Request::CompareExchangeRef { operation_id,
        ref_key: boot_invocation::raw_words(identity_creation::head_ref_key()),
        expected_object_id: boot_invocation::raw_words(old_id), expected_ref_sequence: old_sequence,
        desired_object_id: boot_invocation::raw_words(event) }).map_err(CreationError::Source)?;
    boot_invocation::raw_require_success(reply).map_err(CreationError::Source)?;
    let [committed_anchor, sequence] = reply.inline_words();
    if committed_anchor <= anchor || committed_anchor == u64::MAX || sequence != committed_anchor {
        return Err(CreationError::Source(ReadError::Body));
    }
    if unsafe { boot_invocation::raw_read_ref(identity_creation::head_ref_key(), buffer, owner_page, call) }
        .map_err(CreationError::Source)? != Some((event, sequence)) { return Err(CreationError::Source(ReadError::Body)); }
    if let Err(error) = history.retain_creation(proposed) { history.invalidate(); return Err(CreationError::History(error)); }
    history.encode_creation(event, output).map_err(CreationError::History)
}
