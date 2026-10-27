//! Persistent attempt admission/settlement in Credential's original Head. This owner performs no
//! password comparison, dummy KDF, session issuance or Verify wire dispatch.
use crate::{
    boot_invocation::RawCallError,
    credential_activation::{self, Error as TransactionError},
    credential_recovery::{RecordBytes, RecoveredHistory},
};
use shared::{
    credential_enrollment::{self as journal, AttemptInput, AttemptTarget, Phase},
    credential_record::{self as credential, FailureWindow},
    kernel_abi::{RawHandle, ReceivedCallerIdentity},
    raw_store::raw_store_object_id,
    raw_store_service::{RawStoreEndpointRequest as RawRequest, RawStoreServiceReply},
};

#[cfg(target_os = "scriptos")]
use shared::kernel_abi::AbsoluteDeadline;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candidate {
    NoAccount,
    Credential { credential_id: u64, generation: u64 },
}
#[derive(Clone, Copy)]
pub struct Request {
    pub operation: [u8; 32],
    pub origin: ReceivedCallerIdentity,
    pub candidate: Candidate,
}
/// The owner must obtain all three fields from the authenticated current Clock contract. A
/// caller-selected frequency cannot establish an attempt window; the current Now ABI is not enough.
#[derive(Clone, Copy)]
pub struct Clock {
    pub epoch: u32,
    pub ticks: u64,
    pub ticks_per_second: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settlement {
    Failure,
    Success,
}
/// Durable accounting facts only. In particular a replayed Success is not a new authentication
/// proof and must never recreate an old runtime session after process/clock generation changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    Run,
    Deferred {
        clock_epoch: u32,
        not_before_ticks: u64,
    },
    Locked,
    Settled(Settlement),
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Transaction(TransactionError),
    History(journal::Error),
    Binding,
    Clock,
    CapacityExceeded,
    Busy,
    DummyUnavailable,
}

fn copy_record(source: &RecordBytes, destination: &mut RecordBytes) {
    destination.journal.copy_from_slice(&source.journal);
    destination.credential.copy_from_slice(&source.credential);
    destination.identity.copy_from_slice(&source.identity);
    destination.identity_len = source.identity_len;
}
fn check_request(saved: &RecordBytes, request: Request) -> Result<AttemptInput, Error> {
    let attempt = journal::JournalRecord::parse(&saved.journal)
        .map_err(Error::History)?
        .attempt()
        .ok_or(Error::Binding)?;
    if attempt.operation != request.operation || attempt.origin != request.origin {
        return Err(Error::Binding);
    }
    match (request.candidate, attempt.target) {
        (Candidate::NoAccount, AttemptTarget::NoAccount) => {}
        (
            Candidate::Credential {
                credential_id,
                generation,
            },
            AttemptTarget::Credential {
                credential_id: id, ..
            },
        ) => {
            let record = credential::CredentialRecord::parse(&saved.credential)
                .map_err(|_| Error::History(journal::Error::Record))?;
            if credential_id != id || generation != record.input().credential_generation {
                return Err(Error::Binding);
            }
        }
        _ => return Err(Error::Binding),
    }
    Ok(attempt)
}
fn target(record: &RecordBytes, candidate: Candidate) -> Result<AttemptTarget, Error> {
    match candidate {
        Candidate::NoAccount => Ok(AttemptTarget::NoAccount),
        Candidate::Credential {
            credential_id,
            generation,
        } => {
            let parsed = credential::CredentialRecord::parse(&record.credential)
                .map_err(|_| Error::History(journal::Error::Record))?;
            if parsed.input().credential_id != credential_id
                || parsed.input().credential_generation != generation
            {
                return Err(Error::Binding);
            }
            let h = journal::JournalRecord::parse(&record.journal)
                .map_err(Error::History)?
                .input();
            Ok(AttemptTarget::Credential {
                credential_id,
                credential_record: raw_store_object_id(&record.credential),
                identity_event: h.identity_event,
            })
        }
    }
}
fn finish_error(history: &mut RecoveredHistory, result: &Result<impl Sized, Error>) {
    if matches!(result, Err(Error::Transaction(_) | Error::History(_))) {
        history.invalidate();
    }
}

/// Start only after the original Head durably precharges this real origin and exact candidate.
/// The caller must not execute any KDF on Deferred/Locked/Settled. NoAccount requires the future
/// actual fixed, persisted random dummy material and the same approved Argon2 cost as a real user.
///
/// # Safety
/// History/candidate/control stack and Raw owner are wired SystemSecret; the callback is the
/// authenticated original domain3 Raw client and proves terminal owner custody before returning.
/// The candidate came from the narrow authenticated Identity resolver; clock frequency is already
/// independently verified. Unknown publication requires D90/recovery of this same Head.
pub(crate) unsafe fn begin_with(
    history: &mut RecoveredHistory,
    request: Request,
    clock: Clock,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Begin, Error> {
    let mut record = RecordBytes::EMPTY;
    let result = unsafe {
        begin_inner(
            history,
            request,
            clock,
            raw_buffer,
            raw_page,
            identity_buffer,
            &mut record,
            raw_call,
        )
    };
    record.clear();
    finish_error(history, &result);
    result
}
unsafe fn begin_inner(
    history: &mut RecoveredHistory,
    request: Request,
    clock: Clock,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    record: &mut RecordBytes,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Begin, Error> {
    if request.operation == [0; 32]
        || !request.origin.is_well_formed()
        || request.origin.subject_kind == shared::kernel_abi::ReceivedSubjectKind::BootRoot
    {
        return Err(Error::Binding);
    }
    if clock.epoch == 0 || clock.ticks_per_second == 0 {
        return Err(Error::Clock);
    }
    let store = history
        .store_id()
        .ok_or(Error::History(journal::Error::Head))?;
    if let Some(dummy) = history.dummy_record().map_err(Error::History)? {
        if journal::JournalRecord::parse(&dummy.journal)
            .map_err(Error::History)?
            .dummy()
            .is_some_and(|d| d.operation == request.operation)
        {
            return Err(Error::Binding);
        }
    } else if request.candidate == Candidate::NoAccount {
        return Err(Error::DummyUnavailable);
    }
    if history
        .enrollment_operation(request.operation)
        .map_err(Error::History)?
        .is_some()
    {
        return Err(Error::Binding);
    }
    let pending = history
        .summary()
        .ok_or(Error::History(journal::Error::Head))?
        .pending;
    if let Some(pending) = pending {
        // No second begin can resume an abandoned in-flight KDF. Its already committed debit
        // is settled as failure, including the exact hundredth attempt, before another admission.
        unsafe {
            settle_inner(
                history,
                pending.operation,
                pending.origin,
                Settlement::Failure,
                raw_buffer,
                raw_page,
                identity_buffer,
                record,
                raw_call,
            )
        }?;
        record.clear();
    }
    if let Some(saved) = history
        .attempt_operation(request.operation)
        .map_err(Error::History)?
    {
        let prior = check_request(saved, request)?;
        match prior.phase {
            Phase::AttemptFailed => return Ok(Begin::Settled(Settlement::Failure)),
            Phase::AttemptSucceeded => return Ok(Begin::Settled(Settlement::Success)),
            Phase::WindowRebased => {}
            _ => return Err(Error::Binding),
        }
    }
    let summary = history
        .summary()
        .ok_or(Error::History(journal::Error::Head))?;
    if summary.latest.is_some_and(|h| h.phase == Phase::Prepared) {
        return Err(Error::Busy);
    }
    let mut rebase = false;
    if let Some(gate) = summary.service_gate {
        if gate.clock_epoch == clock.epoch {
            if gate.ticks_per_second != clock.ticks_per_second || clock.ticks < gate.now_ticks {
                return Err(Error::Clock);
            }
            if clock.ticks < gate.service_not_before_ticks {
                return Ok(Begin::Deferred {
                    clock_epoch: clock.epoch,
                    not_before_ticks: gate.service_not_before_ticks,
                });
            }
        } else {
            rebase = true;
        }
    }
    let mut window = FailureWindow::EMPTY;
    if let Candidate::Credential {
        credential_id,
        generation,
    } = request.candidate
    {
        let source = history
            .latest_credential(credential_id)
            .map_err(Error::History)?
            .ok_or(Error::Binding)?;
        let current = credential::CredentialRecord::parse(&source.credential)
            .map_err(|_| Error::History(journal::Error::Record))?;
        if current.input().credential_generation != generation {
            return Err(Error::Binding);
        }
        if current.input().state != credential::State::Active {
            return Ok(Begin::Locked);
        }
        window = current.input().failure_window;
        if window.consecutive_failures != 0 {
            if window.clock_epoch != clock.epoch {
                rebase = true;
            } else {
                if clock.ticks < window.last_attempt_ticks {
                    return Err(Error::Clock);
                }
                if clock.ticks < window.not_before_ticks {
                    return Ok(Begin::Deferred {
                        clock_epoch: clock.epoch,
                        not_before_ticks: window.not_before_ticks,
                    });
                }
            }
        }
        copy_record(source, record);
    }
    if history.enrollment_remaining() < if rebase { 3 } else { 2 } {
        return Err(Error::CapacityExceeded);
    }
    if rebase {
        if window.consecutive_failures != 0 && window.clock_epoch != clock.epoch {
            window = journal::window(
                window.consecutive_failures,
                clock.epoch,
                clock.ticks,
                clock.ticks_per_second,
            )
            .map_err(|_| Error::Clock)?;
            credential::set_failure_window(&mut record.credential, window)
                .map_err(|_| Error::History(journal::Error::Record))?;
        }
    } else if matches!(request.candidate, Candidate::Credential { .. }) {
        window = journal::debit_window(window, clock.epoch, clock.ticks, clock.ticks_per_second)
            .map_err(|_| Error::Clock)?;
    }
    let target = target(record, request.candidate)?;
    let attempt = AttemptInput {
        phase: if rebase {
            Phase::WindowRebased
        } else {
            Phase::AttemptPending
        },
        sequence: summary
            .sequence
            .checked_add(1)
            .ok_or(Error::CapacityExceeded)?,
        previous: history
            .enrollment_head()
            .map_err(Error::History)?
            .unwrap_or([0; 32]),
        store_id: store,
        operation: request.operation,
        origin: request.origin,
        target,
        clock_epoch: clock.epoch,
        now_ticks: clock.ticks,
        ticks_per_second: clock.ticks_per_second,
        failure_window: window,
        service_not_before_ticks: clock
            .ticks
            .checked_add(
                clock
                    .ticks_per_second
                    .checked_mul(journal::SERVICE_ATTEMPT_INTERVAL_SECONDS)
                    .ok_or(Error::Clock)?,
            )
            .ok_or(Error::Clock)?,
    };
    journal::encode_attempt(&attempt, &mut record.journal).map_err(Error::History)?;
    unsafe {
        credential_activation::publish(
            history,
            record,
            store,
            raw_buffer,
            raw_page,
            identity_buffer,
            raw_call,
        )
    }
    .map_err(Error::Transaction)?;
    if rebase {
        Ok(Begin::Deferred {
            clock_epoch: clock.epoch,
            not_before_ticks: window
                .not_before_ticks
                .max(attempt.service_not_before_ticks),
        })
    } else {
        Ok(Begin::Run)
    }
}

/// Commit only the actual comparison outcome for the exact running operation. Recovery must
/// supply Failure for any abandoned Pending; persisted Success never restores runtime sessions.
///
/// # Safety
/// Same ownership/Raw requirements as begin_with. Success additionally requires the actual
/// constant-time comparison for this exact known version in this live invocation; NoAccount
/// cannot settle Success. This trusted owner helper is not a client-controlled Verify operation.
pub(crate) unsafe fn settle_with(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    outcome: Settlement,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Settlement, Error> {
    let mut record = RecordBytes::EMPTY;
    let result = unsafe {
        settle_inner(
            history,
            operation,
            origin,
            outcome,
            raw_buffer,
            raw_page,
            identity_buffer,
            &mut record,
            raw_call,
        )
    };
    record.clear();
    finish_error(history, &result);
    result
}
unsafe fn settle_inner(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    outcome: Settlement,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    record: &mut RecordBytes,
    raw_call: &mut impl FnMut(RawRequest) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Settlement, Error> {
    let store = history
        .store_id()
        .ok_or(Error::History(journal::Error::Head))?;
    let saved = history
        .attempt_operation(operation)
        .map_err(Error::History)?
        .ok_or(Error::Binding)?;
    let mut attempt = journal::JournalRecord::parse(&saved.journal)
        .map_err(Error::History)?
        .attempt()
        .ok_or(Error::Binding)?;
    if attempt.origin != origin {
        return Err(Error::Binding);
    }
    if matches!(
        attempt.phase,
        Phase::AttemptFailed | Phase::AttemptSucceeded
    ) {
        let settled = if attempt.phase == Phase::AttemptSucceeded {
            Settlement::Success
        } else {
            Settlement::Failure
        };
        return if settled == outcome {
            Ok(settled)
        } else {
            Err(Error::Binding)
        };
    }
    let summary = history
        .summary()
        .ok_or(Error::History(journal::Error::Head))?;
    if attempt.phase != Phase::AttemptPending || summary.pending != Some(attempt) {
        return Err(Error::Binding);
    }
    if history.enrollment_remaining() == 0 {
        return Err(Error::CapacityExceeded);
    }
    copy_record(saved, record);
    attempt.target = match attempt.target {
        AttemptTarget::NoAccount if outcome == Settlement::Failure => AttemptTarget::NoAccount,
        AttemptTarget::Credential {
            credential_id,
            identity_event,
            ..
        } => {
            let window = if outcome == Settlement::Success {
                FailureWindow::EMPTY
            } else {
                attempt.failure_window
            };
            credential::set_failure_window(&mut record.credential, window)
                .map_err(|_| Error::History(journal::Error::Record))?;
            AttemptTarget::Credential {
                credential_id,
                identity_event,
                credential_record: raw_store_object_id(&record.credential),
            }
        }
        _ => return Err(Error::Binding),
    };
    attempt.phase = if outcome == Settlement::Success {
        Phase::AttemptSucceeded
    } else {
        Phase::AttemptFailed
    };
    attempt.sequence = summary
        .sequence
        .checked_add(1)
        .ok_or(Error::CapacityExceeded)?;
    attempt.previous = history
        .enrollment_head()
        .map_err(Error::History)?
        .ok_or(Error::Binding)?;
    journal::encode_attempt(&attempt, &mut record.journal).map_err(Error::History)?;
    unsafe {
        credential_activation::publish(
            history,
            record,
            store,
            raw_buffer,
            raw_page,
            identity_buffer,
            raw_call,
        )
    }
    .map_err(Error::Transaction)?;
    Ok(outcome)
}

#[cfg(target_os = "scriptos")]
pub(crate) unsafe fn raw_native(
    handles: &[RawHandle; 7],
    request: RawRequest,
    page: *mut u8,
    end: AbsoluteDeadline,
) -> Result<RawStoreServiceReply, RawCallError> {
    unsafe {
        crate::credential_runtime::call_raw_with_deadline(
            handles,
            request,
            page,
            end,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
    .map_err(|e| match e {
        crate::credential_runtime::ReadError::Kernel(e) => RawCallError::Kernel(e),
        crate::credential_runtime::ReadError::RawProtocol(e) => RawCallError::Protocol(e),
        crate::credential_runtime::ReadError::RawProvider(e) => RawCallError::Provider(e),
        _ => RawCallError::Body,
    })
}
/// Actual Native original Raw persistence for the attempt owner, ready for the future Verify loop.
/// # Safety
/// Same contract as begin_with; handles/windows are the original checked Credential Entry owners,
/// page0 is Secret Raw, page1 Ordinary control staging, end is the authenticated invocation deadline.
#[cfg(target_os = "scriptos")]
pub unsafe fn begin_attempt(
    history: &mut RecoveredHistory,
    request: Request,
    clock: Clock,
    handles: [RawHandle; 7],
    buffers: [RawHandle; 2],
    raw_page: *mut u8,
    identity_page: *mut u8,
    end: AbsoluteDeadline,
) -> Result<Begin, Error> {
    unsafe {
        begin_with(
            history,
            request,
            clock,
            buffers[0],
            raw_page,
            buffers[1],
            &mut |request| raw_native(&handles, request, identity_page, end),
        )
    }
}
/// Actual Native settlement, with no session or outward VerifySuccess shortcut.
/// # Safety
/// Same contract as settle_with and begin_attempt; Success requires the real live comparison.
#[cfg(target_os = "scriptos")]
pub unsafe fn settle_attempt(
    history: &mut RecoveredHistory,
    operation: [u8; 32],
    origin: ReceivedCallerIdentity,
    outcome: Settlement,
    handles: [RawHandle; 7],
    buffers: [RawHandle; 2],
    raw_page: *mut u8,
    identity_page: *mut u8,
    end: AbsoluteDeadline,
) -> Result<Settlement, Error> {
    unsafe {
        settle_with(
            history,
            operation,
            origin,
            outcome,
            buffers[0],
            raw_page,
            buffers[1],
            &mut |request| raw_native(&handles, request, identity_page, end),
        )
    }
}
