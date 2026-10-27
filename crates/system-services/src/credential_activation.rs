//! First enrollment through Credential's original journal and the live Identity endpoint.
//! Salt/verifier enter only after the trusted input, entropy and real KDF path has succeeded.

use crate::{
    boot_invocation::{self, RawCallError},
    credential_recovery::{RecordBytes, RecoveredHistory},
};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::{
    credential_enrollment as journal, credential_record as credential,
    identity_creation as creation,
    identity_membership::Rights,
    identity_service as identity,
    kernel_abi::{AbsoluteDeadline, RawHandle},
    raw_store::{raw_store_object_id, RAW_STORE_PAGE_BYTES},
    raw_store_service::{
        RawStoreEndpointRequest as RawRequest, RawStoreServiceReply, RawStoreSessionObservation,
        RAW_STORE_SESSION_OBSERVATION_BYTES,
    },
};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activated {
    pub user_id: u64,
    pub credential_id: u64,
    pub credential_generation: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Raw(RawCallError),
    Identity(crate::credential_runtime::ReadError),
    History(journal::Error),
    Binding,
    Conflict,
}

fn check_enrollment_operation(
    history: &RecoveredHistory,
    operation: [u8; 32],
) -> Result<(), Error> {
    if history
        .non_enrollment_operation(operation)
        .map_err(Error::History)?
    {
        return Err(Error::Conflict);
    }
    Ok(())
}

/// Check the original durable operation before asking for entropy or deriving another verifier.
/// Existing Prepared/Active records must match this exact authenticated origin and public input.
pub fn requires_kdf(
    history: &RecoveredHistory,
    operation: [u8; 32],
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
    store: [u8; 32],
    identity_buffer: RawHandle,
) -> Result<bool, Error> {
    let summary = history
        .summary()
        .ok_or(Error::History(journal::Error::Head))?;
    check_enrollment_operation(history, operation)?;
    if history.store_id() != Some(store) || operation == [0; 32] {
        return Err(Error::Binding);
    }
    if let Some(saved) = history
        .enrollment_operation(operation)
        .map_err(Error::History)?
    {
        check_association(saved, store, identity_buffer, input, normal, rights)?;
        let phase = journal::JournalRecord::parse(&saved.journal)
            .map_err(Error::History)?
            .input()
            .phase;
        return match phase {
            journal::Phase::Prepared | journal::Phase::Activated => Ok(false),
            _ => Err(Error::Conflict),
        };
    }
    if summary.active_credentials != 0
        || summary
            .latest
            .is_some_and(|r| r.phase == journal::Phase::Prepared)
    {
        return Err(Error::Conflict);
    }
    Ok(true)
}

/// Complete or resume one original creation operation. Only returned durable Active IDs may
/// become EnrollFirst success. This creates neither a session nor workspace admission.
///
/// # Safety
/// The history, candidate/control stack, salt and verifier are wired SystemSecret storage.
/// `raw_page` is the exact exclusive SystemSecret MM owner window for the Credential domain3
/// Raw client; the callback returns its terminal custody before canonical replies. Identity
/// callback uses the real fixed Endpoint/Ordinary owner window, verifies terminal custody and
/// copies only bounded public observations. Input names/origin are the same authenticated seat
/// operation accepted by Credential; normal/rights/store are trusted current deployment facts.
/// No input/output aliases either transferred owner page. Any unknown result requires D90 and
/// recovery of these original Heads before retrying the same operation. No callback may substitute
/// a local model or manufacture an Identity fact in production.
pub(crate) unsafe fn enroll_with(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
    expected_store: [u8; 32],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    salt: &mut [u8; credential::SALT_BYTES],
    verifier: &mut [u8; credential::VERIFIER_BYTES],
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
    identity_call: &mut impl FnMut(
        identity::CreationRequest,
        Option<&[u8]>,
        &mut [u8],
    ) -> Result<usize, Error>,
) -> Result<Activated, Error> {
    let mut candidate = RecordBytes::EMPTY;
    let result = unsafe {
        enroll_inner(
            history,
            operation,
            input,
            normal,
            rights,
            expected_store,
            raw_buffer,
            raw_page,
            identity_buffer,
            salt,
            verifier,
            &mut candidate,
            raw_call,
            identity_call,
        )
    };
    candidate.clear();
    salt.zeroize();
    verifier.zeroize();
    if matches!(
        result,
        Err(Error::Raw(_) | Error::Identity(_) | Error::History(_) | Error::Binding)
    ) {
        history.invalidate();
    }
    result
}

unsafe fn enroll_inner(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
    expected_store: [u8; 32],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    salt: &[u8; credential::SALT_BYTES],
    verifier: &[u8; credential::VERIFIER_BYTES],
    candidate: &mut RecordBytes,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
    identity_call: &mut impl FnMut(
        identity::CreationRequest,
        Option<&[u8]>,
        &mut [u8],
    ) -> Result<usize, Error>,
) -> Result<Activated, Error> {
    let summary = history
        .summary()
        .ok_or(Error::History(journal::Error::Head))?;
    check_enrollment_operation(history, operation)?;
    let phase = if let Some(saved) = history
        .enrollment_operation(operation)
        .map_err(Error::History)?
    {
        let fields = journal::JournalRecord::parse(&saved.journal)
            .map_err(Error::History)?
            .input();
        check_association(
            saved,
            expected_store,
            identity_buffer,
            input,
            normal,
            rights,
        )?;
        if fields.phase == journal::Phase::Activated {
            let credential = credential::CredentialRecord::parse(&saved.credential)
                .map_err(|_| Error::History(journal::Error::Record))?;
            return Ok(Activated {
                user_id: credential.input().user_id,
                credential_id: fields.credential_id,
                credential_generation: credential.input().credential_generation,
            });
        }
        if fields.phase != journal::Phase::Prepared {
            return Err(Error::Conflict);
        }
        if history.enrollment_remaining() == 0 {
            return Err(Error::History(journal::Error::Incomplete));
        }
        candidate.journal.copy_from_slice(&saved.journal);
        candidate.credential.copy_from_slice(&saved.credential);
        candidate.identity.copy_from_slice(&saved.identity);
        candidate.identity_len = saved.identity_len;
        fields
    } else {
        if operation == [0; 32] || expected_store == [0; 32] || normal.0 == 0 || normal.1 == 0 {
            return Err(Error::Binding);
        }
        if summary.active_credentials != 0
            || summary
                .latest
                .is_some_and(|r| r.phase == journal::Phase::Prepared)
        {
            return Err(Error::Conflict);
        }
        if history.enrollment_remaining() < 2 {
            return Err(Error::History(journal::Error::Incomplete));
        }
        let mut body = [0; identity::MAX_FIRST_INPUT_BYTES];
        let length = input.encode(&mut body).map_err(|_| Error::Binding)?;
        let request = identity::CreationRequest {
            creation: identity::CreationOperation::PrepareFirst {
                operation,
                input_bytes: length as u64,
            },
            buffer_offset: 0,
            buffer: identity_buffer,
        };
        candidate.identity_len =
            identity_call(request, Some(&body[..length]), &mut candidate.identity)?;
        let source = request
            .parse_observation(
                expected_store,
                &candidate.identity[..candidate.identity_len],
            )
            .map_err(|e| {
                Error::Identity(crate::credential_runtime::ReadError::IdentityProtocol(e))
            })?;
        let event = source.entry.ok_or(Error::Binding)?;
        if event.record().input().phase != creation::Phase::Prepare {
            return Err(Error::Conflict);
        }
        check_user(&event, input, normal, rights)?;
        let id = summary
            .latest
            .map_or(0, |r| r.credential_id)
            .checked_add(1)
            .ok_or(Error::History(journal::Error::Incomplete))?;
        let sequence = summary
            .sequence
            .checked_add(1)
            .ok_or(Error::History(journal::Error::Incomplete))?;
        credential::encode(
            &credential::RecordInput {
                credential_id: id,
                user_id: event.user().input().user_id,
                credential_generation: 1,
                changed_sequence: 1,
                identity_store: expected_store,
                user_record: event.record().input().user_record,
                creation_operation: operation,
                state: credential::State::Prepared,
                failure_window: credential::FailureWindow::EMPTY,
                salt,
                verifier,
            },
            &mut candidate.credential,
        )
        .map_err(|_| Error::History(journal::Error::Record))?;
        let fields = journal::RecordInput {
            phase: journal::Phase::Prepared,
            sequence,
            credential_id: id,
            previous: history
                .enrollment_head()
                .map_err(Error::History)?
                .unwrap_or([0; 32]),
            store_id: expected_store,
            credential_record: raw_store_object_id(&candidate.credential),
            identity_event: event.record().raw_object_id(),
        };
        journal::encode(&fields, &mut candidate.journal).map_err(Error::History)?;
        candidate
            .entry(expected_store, identity_buffer)
            .map_err(Error::History)?;
        unsafe {
            publish(
                history,
                candidate,
                expected_store,
                raw_buffer,
                raw_page,
                identity_buffer,
                raw_call,
            )
        }?;
        fields
    };
    // This is the original durable Prepared record, including its salt/verifier after restart.
    // Newly supplied KDF output is never substituted for a previously committed version.
    let prepared = credential::CredentialRecord::parse(&candidate.credential)
        .map_err(|_| Error::History(journal::Error::Record))?;
    let request = identity::CreationRequest {
        creation: identity::CreationOperation::CommitFirst {
            prepare_event: phase.identity_event,
            credential_id: phase.credential_id,
            credential_generation: prepared.input().credential_generation,
        },
        buffer_offset: 0,
        buffer: identity_buffer,
    };
    candidate.identity_len = identity_call(request, None, &mut candidate.identity)?;
    let source = request
        .parse_observation(
            expected_store,
            &candidate.identity[..candidate.identity_len],
        )
        .map_err(|e| Error::Identity(crate::credential_runtime::ReadError::IdentityProtocol(e)))?;
    let event = source.entry.ok_or(Error::Binding)?;
    check_user(&event, input, normal, rights)?;
    prepared
        .check_identity_creation(event.record(), event.user().as_bytes())
        .map_err(|_| Error::Binding)?;
    let user_id = prepared.input().user_id;
    let generation = prepared.input().credential_generation;
    // The fixed format changes only state/changed_sequence for this exact immutable version.
    // No new secret owner, persistent record format or verifier copy is introduced.
    credential::activate_prepared(&mut candidate.credential)
        .map_err(|_| Error::History(journal::Error::Record))?;
    let active = journal::RecordInput {
        phase: journal::Phase::Activated,
        sequence: phase
            .sequence
            .checked_add(1)
            .ok_or(Error::History(journal::Error::Incomplete))?,
        previous: raw_store_object_id(&candidate.journal),
        credential_record: raw_store_object_id(&candidate.credential),
        identity_event: event.record().raw_object_id(),
        ..phase
    };
    journal::encode(&active, &mut candidate.journal).map_err(Error::History)?;
    candidate
        .entry(expected_store, identity_buffer)
        .map_err(Error::History)?;
    unsafe {
        publish(
            history,
            candidate,
            expected_store,
            raw_buffer,
            raw_page,
            identity_buffer,
            raw_call,
        )
    }?;
    Ok(Activated {
        user_id,
        credential_id: active.credential_id,
        credential_generation: generation,
    })
}

fn check_association(
    record: &RecordBytes,
    store: [u8; 32],
    buffer: RawHandle,
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
) -> Result<(), Error> {
    let fields = journal::JournalRecord::parse(&record.journal)
        .map_err(Error::History)?
        .input();
    let source = identity::Observation::parse(
        identity::Request {
            query: identity::Query::ResolveCreation {
                event: fields.identity_event,
            },
            buffer_offset: 0,
            buffer,
        },
        store,
        &record.identity[..record.identity_len],
    )
    .map_err(|_| Error::Binding)?;
    check_user(&source.entry.ok_or(Error::Binding)?, input, normal, rights)
}
fn check_user(
    event: &creation::HistoryEntry<'_>,
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
) -> Result<(), Error> {
    let user = event.user().input();
    let member = event.membership().ok_or(Error::Binding)?.input();
    if user.created_by != input.origin
        || user.login_name != input.login_name
        || user.display_name != input.display_name
        || (member.workspace_id, member.workspace_generation) != normal
        || member.rights != rights
    {
        return Err(Error::Binding);
    }
    Ok(())
}

pub(crate) unsafe fn publish(
    history: &mut RecoveredHistory,
    record: &RecordBytes,
    store: [u8; 32],
    buffer: RawHandle,
    page: *mut u8,
    identity_buffer: RawHandle,
    call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<(), Error> {
    let reply = call(RawRequest::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Raw)?;
    boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        let session = RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|s| reply.matches_session_observation(*s) && s.store_id() == store)
            .ok_or(Error::Binding)?;
        unsafe { core::slice::from_raw_parts_mut(page, RAW_STORE_PAGE_BYTES) }.zeroize();
        session
    };
    let reference =
        unsafe { boot_invocation::raw_read_ref(journal::head_ref_key(), buffer, page, call) }
            .map_err(Error::Raw)?;
    unsafe { core::slice::from_raw_parts_mut(page, RAW_STORE_PAGE_BYTES) }.zeroize();
    if reference.map(|r| r.0) != history.enrollment_head().map_err(Error::History)? {
        return Err(Error::Binding);
    }
    let mut anchor = session.anchor_generation();
    let has_credential = journal::JournalRecord::parse(&record.journal)
        .map_err(Error::History)?
        .input()
        .credential_record
        != [0; 32];
    for bytes in [
        has_credential.then_some(record.credential.as_slice()),
        Some(record.journal.as_slice()),
    ]
    .into_iter()
    .flatten()
    {
        let operation = boot_invocation::raw_next_operation(anchor).map_err(Error::Raw)?;
        anchor = unsafe {
            boot_invocation::raw_put_object(
                operation,
                raw_store_object_id(bytes),
                bytes,
                buffer,
                page,
                RAW_STORE_PAGE_BYTES,
                &mut |request| {
                    let result = call(request);
                    if matches!(request, RawRequest::WriteObjectChunk { .. }) && result.is_ok() {
                        // Canonical terminal/close returned this exact Secret owner mapping.
                        unsafe { core::slice::from_raw_parts_mut(page, RAW_STORE_PAGE_BYTES) }
                            .zeroize();
                    }
                    result
                },
            )
        }
        .map_err(Error::Raw)?;
    }
    let (old, sequence) = reference.unwrap_or(([0; 32], 0));
    let event = raw_store_object_id(&record.journal);
    let reply = call(RawRequest::CompareExchangeRef {
        operation_id: boot_invocation::raw_next_operation(anchor).map_err(Error::Raw)?,
        ref_key: boot_invocation::raw_words(journal::head_ref_key()),
        expected_object_id: boot_invocation::raw_words(old),
        expected_ref_sequence: sequence,
        desired_object_id: boot_invocation::raw_words(event),
    })
    .map_err(Error::Raw)?;
    boot_invocation::raw_require_success(reply).map_err(Error::Raw)?;
    let [committed, sequence] = reply.inline_words();
    if committed <= anchor || committed == u64::MAX || sequence != committed {
        return Err(Error::Binding);
    }
    let observed =
        unsafe { boot_invocation::raw_read_ref(journal::head_ref_key(), buffer, page, call) }
            .map_err(Error::Raw)?;
    unsafe { core::slice::from_raw_parts_mut(page, RAW_STORE_PAGE_BYTES) }.zeroize();
    if observed != Some((event, sequence)) {
        return Err(Error::Binding);
    }
    history
        .append_enrollment(record, store, identity_buffer)
        .map_err(Error::History)
}

/// Native client for the same transaction, using only the original Credential Raw and Identity
/// endpoints. Salt/verifier must come from the real approved Entropy/KDF path, after input policy.
///
/// # Safety
/// In addition to `enroll_with`'s requirements, handles and both distinct owner windows match
/// Entry. The Ordinary Identity page is locally owned when this call starts and has at least
/// two operation units for Prepare. `end` is the authenticated original operation deadline.
/// Local history/input/secret arguments never alias either transferred page. On error, the
/// provider must retain the original creation operation and follow D90/recovery before retry.
#[cfg(target_os = "scriptos")]
pub unsafe fn enroll_first(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 7],
    operation: [u8; 32],
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
    expected_store: [u8; 32],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    end: AbsoluteDeadline,
    salt: &mut [u8; credential::SALT_BYTES],
    verifier: &mut [u8; credential::VERIFIER_BYTES],
) -> Result<Activated, Error> {
    unsafe {
        enroll_native_with(
            history,
            handles,
            operation,
            input,
            normal,
            rights,
            expected_store,
            raw_buffer,
            raw_page,
            identity_buffer,
            identity_page,
            end,
            salt,
            verifier,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

unsafe fn enroll_native_with(
    history: &mut RecoveredHistory,
    handles: [RawHandle; 7],
    operation: [u8; 32],
    input: &identity::FirstCreationInput<'_>,
    normal: (u64, u32),
    rights: Rights,
    expected_store: [u8; 32],
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    end: AbsoluteDeadline,
    salt: &mut [u8; credential::SALT_BYTES],
    verifier: &mut [u8; credential::VERIFIER_BYTES],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Activated, Error> {
    let execute = core::cell::RefCell::new(execute);
    unsafe {
        enroll_with(
            history,
            operation,
            input,
            normal,
            rights,
            expected_store,
            raw_buffer,
            raw_page,
            identity_buffer,
            salt,
            verifier,
            &mut |request| {
                if matches!(request, RawRequest::CompareExchangeRef { .. }) {
                    // Only the original commit boundary rechecks the current protected pair.
                    // Object Put does not publish enrollment authority.
                    let call = TrapCall::process_observe_normal_workspace(handles[0], end)
                        .map_err(|e| RawCallError::Kernel(KernelCallError::Kernel(e)))?;
                    let current = (**execute.borrow_mut())(call)
                        .and_then(runtime_native::trap::process_normal_workspace_from_call_success)
                        .map_err(RawCallError::Kernel)?;
                    if (current.workspace_id(), current.workspace_generation()) != normal {
                        return Err(RawCallError::Body);
                    }
                }
                crate::credential_runtime::call_raw_with_deadline(
                    &handles,
                    request,
                    identity_page,
                    end,
                    &mut **execute.borrow_mut(),
                )
                .map_err(|error| match error {
                    crate::credential_runtime::ReadError::Kernel(e) => RawCallError::Kernel(e),
                    crate::credential_runtime::ReadError::RawProtocol(e) => {
                        RawCallError::Protocol(e)
                    }
                    crate::credential_runtime::ReadError::RawProvider(e) => {
                        RawCallError::Provider(e)
                    }
                    _ => RawCallError::Body,
                })
            },
            &mut |request, body, output| {
                identity_creation_call(
                    &handles,
                    request,
                    body,
                    identity_page,
                    end,
                    output,
                    &mut **execute.borrow_mut(),
                )
            },
        )
    }
}

unsafe fn identity_creation_call(
    handles: &[RawHandle; 7],
    request: identity::CreationRequest,
    body: Option<&[u8]>,
    page: *mut u8,
    end: AbsoluteDeadline,
    output: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<usize, Error> {
    use crate::credential_runtime::{self as runtime, ReadError};
    use runtime_native::trap::InvocationStartResult;
    let mut descriptor = [0; identity::MAX_DESCRIPTOR_BYTES];
    let length = request
        .encode_descriptor(end, &mut descriptor)
        .map_err(|e| Error::Identity(ReadError::IdentityProtocol(e)))?;
    let snapshot = unsafe { runtime::snapshot(handles, &descriptor[..length], page, end, execute) }
        .map_err(|e| Error::Identity(ReadError::Kernel(e)))?;
    // Snapshot is immutable now and its Ordinary source page has been erased. Only public
    // Prepare metadata is staged here afterwards, before the original owner transfer begins.
    if let Some(body) = body {
        unsafe {
            core::ptr::copy_nonoverlapping(
                body.as_ptr(),
                page.add(request.buffer_offset as usize),
                body.len(),
            )
        };
    }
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
    .map(InvocationStartResult::invocation);
    let closed = runtime::close_snapshot(snapshot, execute);
    let envelope = runtime::finish(handles, start, closed, end, execute)
        .map_err(|e| Error::Identity(ReadError::Kernel(e)))?;
    let reply = request
        .decode_reply(envelope)
        .map_err(|e| Error::Identity(ReadError::IdentityProtocol(e)))?;
    // Only the exact terminal/close proof above permits access to the returned owner page.
    let result = if reply.status() != identity::Status::Success {
        Err(Error::Identity(ReadError::IdentityProvider(reply.status())))
    } else {
        let length = reply.inline_words()[0] as usize;
        if length > output.len() || length > identity::MAX_OBSERVATION_BYTES {
            Err(Error::Binding)
        } else {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    page.add(request.buffer_offset as usize),
                    output.as_mut_ptr(),
                    length,
                )
            };
            Ok(length)
        }
    };
    unsafe { core::slice::from_raw_parts_mut(page, RAW_STORE_PAGE_BYTES) }.zeroize();
    result
}

#[cfg(test)]
#[path = "credential_activation_tests.rs"]
mod tests;
