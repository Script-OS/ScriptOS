//! Serial Native MM client. Storage is fixed and never uses the heap.
//!
//! The caller must serialize its entire MM request stream, including bootstrap requests.
//! After a possible Start, timeout is an unknown MM outcome: reap/close the same Invocation,
//! then replay the same request. A higher ID cannot resolve uncertainty. Only a whole request
//! proven never started can be explicitly retired after closing its owned snapshot.
use crate::trap::{
    BootMonotonicInstant, ControlBufferSnapshot, InvocationStartResult,
    InvocationTakeResultDelivery, IpcWaitResult, KernelCallError, KernelCallSuccess, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, HandleType, INVOCATION_RESULT_ENVELOPE_HEADER_BYTES,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES, InvocationResultEnvelope, KernelStatus,
    MAX_HANDLE_ATTACHMENTS, RawHandle,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError as ProtocolError, MmSystemMemoryProviderStatus as Status,
    MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request, MmSystemMemoryRequestId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Busy,
    InvalidConfiguration,
    InvalidRequest,
    RequestExhausted,
    Kernel(KernelCallError),
    /// The owned snapshot Close failed. Its status is not a query admission refusal.
    DescriptorClose(KernelCallError),
    Protocol(ProtocolError),
    /// No new request or allocator rollback is permitted after this observation.
    UncertainProvider(Status),
    Poisoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Idle,
    Pending,
    Completed { request: Request, reply: Reply },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Clock,
    Snapshot,
    Start,
    Wait,
    Cancel,
    Take,
    RejectDelivered,
    Close,
    ClosePending,
    Yield,
    Poisoned,
}

struct Pending {
    request: Request,
    phase: Phase,
    deadline: AbsoluteDeadline,
    descriptor: RawHandle,
    invocation: RawHandle,
    sequence: u64,
    reaping: bool,
    reply: Option<Reply>,
    poison_after_close: bool,
    // Whole-request history, including attempts whose Invocation has already been closed.
    start_may_have_effect: bool,
    // Actual TakeResult attachments rejected by the local decoder/request contract. Retain the
    // exact handles and cursor until each supported typed Close is definitive.
    cleanup_handles: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
    cleanup_count: u8,
    cleanup_index: u8,
}

/// One owner of the caller's MM request sequence and its outstanding Invocation/Buffer handles.
/// Dropping this object does not cancel MM effects or close handles. Keep it in wired control
/// storage until idle, or let the kernel's process teardown reclaim its owned resources.
pub struct AnonymousMemory {
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    attempt_ticks: u64,
    reap_ticks: u64,
    outer_deadline: Option<AbsoluteDeadline>,
    outer_guard: Option<RawHandle>,
    high_water: u64,
    pending: Option<Pending>,
    last_step: u32,
    last_phase: u32,
}

impl AnonymousMemory {
    /// `last_request` includes all earlier MM bootstrap/bulk requests from this caller. No other
    /// client may advance that stream while this object is in use. Handles must remain live and
    /// refer to the caller's own ProcessSelf/Clock and the authorized C4 MM endpoint.
    pub fn new(
        process_self: RawHandle,
        clock: RawHandle,
        endpoint: RawHandle,
        last_request: u64,
        attempt_ticks: u64,
        reap_ticks: u64,
    ) -> Result<Self, Error> {
        for (handle, kind) in [
            (process_self, HandleType::Process),
            (clock, HandleType::Clock),
            (endpoint, HandleType::Endpoint),
        ] {
            if handle.decode().is_none_or(|parts| parts.kind != kind) {
                return Err(Error::InvalidConfiguration);
            }
        }
        if attempt_ticks == 0 || reap_ticks == 0 {
            return Err(Error::InvalidConfiguration);
        }
        Ok(Self {
            process_self,
            clock,
            endpoint,
            attempt_ticks,
            reap_ticks,
            outer_deadline: None,
            outer_guard: None,
            high_water: last_request,
            pending: None,
            last_step: 0,
            last_phase: 0,
        })
    }

    // Only a decoded definitive reply may finish outside a caller's business poll budget.
    // The existing Close arm owns this exact request/Invocation; no replay phase is eligible.
    pub(crate) fn terminal_reply_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            p.phase == Phase::Close
                && p.descriptor == RawHandle::INVALID
                && p.invocation != RawHandle::INVALID
                && p.reply.is_some()
                && !p.poison_after_close
        })
    }

    /// Cleanup eligibility is owned state, never a diagnostic phase or inferred MM outcome.
    pub(crate) fn ordinary_failure_cleanup_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| {
            matches!(p.request, Request::Ordinary(_))
                && p.poison_after_close
                && matches!(
                    p.phase,
                    Phase::RejectDelivered | Phase::Close | Phase::Poisoned
                )
        })
    }

    pub fn next_request_id(&self) -> Result<MmSystemMemoryRequestId, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.high_water
            .checked_add(1)
            .and_then(MmSystemMemoryRequestId::new)
            .ok_or(Error::RequestExhausted)
    }

    pub fn pending_request(&self) -> Option<Request> {
        self.pending.as_ref().map(|p| p.request)
    }

    /// Bind one authenticated caller deadline while this client has no pending MM request.
    /// Clearing is allowed only after the request stream is idle; an active binding cannot be
    /// replaced with another deadline.
    pub fn set_outer_deadline(&mut self, deadline: Option<AbsoluteDeadline>) -> Result<(), Error> {
        self.set_outer_binding(deadline, None)
    }

    /// Bind the received query Reply and its deadline as one idle-client update. The kernel
    /// resolves the Reply at each Start; this local handle alone proves no liveness or rollback.
    pub fn set_query_binding(
        &mut self,
        binding: Option<(AbsoluteDeadline, RawHandle)>,
    ) -> Result<(), Error> {
        if binding.is_some_and(|(_, reply)| {
            reply
                .decode()
                .is_none_or(|parts| parts.kind != HandleType::Reply)
        }) {
            return Err(Error::InvalidConfiguration);
        }
        self.set_outer_binding(binding.map(|(end, _)| end), binding.map(|(_, reply)| reply))
    }

    fn set_outer_binding(
        &mut self,
        deadline: Option<AbsoluteDeadline>,
        guard: Option<RawHandle>,
    ) -> Result<(), Error> {
        if self.pending.is_some() || (self.outer_deadline.is_some() && deadline.is_some()) {
            return Err(Error::Busy);
        }
        self.outer_deadline = deadline;
        self.outer_guard = guard;
        Ok(())
    }

    pub fn outer_deadline(&self) -> Option<AbsoluteDeadline> {
        self.outer_deadline
    }

    pub(crate) fn has_query_guard(&self) -> bool {
        self.outer_guard.is_some()
    }

    /// Retire only this exact request before any Start could have reached MM. Closing its
    /// snapshot releases local custody; it is not an MM reply and does not rewind the sequence.
    pub(crate) fn retire_never_started_with(
        &mut self,
        expected: Request,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, Error> {
        let Some(p) = self.pending.as_mut() else {
            return Ok(false);
        };
        if p.request != expected
            || p.start_may_have_effect
            || !matches!(p.phase, Phase::Clock | Phase::Snapshot | Phase::Start)
            || p.invocation != RawHandle::INVALID
            || p.reply.is_some()
            || p.poison_after_close
        {
            return Ok(false);
        }
        if p.descriptor != RawHandle::INVALID {
            execute(call(TrapCall::close_control_buffer(p.descriptor))?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(|error| {
                    record_error(p, error);
                    Error::DescriptorClose(error)
                })?;
        }
        self.pending = None;
        Ok(true)
    }

    /// The terminal step of the most recent [`Self::poll_with`] return: `1` = owned-descriptor
    /// close `Pending`, `2` = TakeResult `WouldBlock` `Pending`, `3` = end-of-phase `Pending`,
    /// `4` = `Kernel(DeadlineExceeded)`, `5` = `Kernel(ClockEpochMismatch)`, `6` =
    /// `Kernel(AuditUnavailable)` or a Transport `Protocol` error carrying one of these three
    /// statuses, `7` = any other terminal return. Diagnostics only; not part of the MM contract.
    pub fn last_step(&self) -> u32 {
        self.last_step
    }

    /// The phase that the most recent step-3 landing (end-of-phase `Pending`) entered: `1` =
    /// Clock, `2` = Snapshot, `3` = Start, `4` = Wait, `5` = Cancel, `6` = Take, `7` = Close
    /// (including provider Pending), `8` = Yield, `9` = Close rejected result attachments.
    /// `Poisoned` never reaches that landing. `0` after any other return and before the first
    /// poll. Step 3 alone cannot tell these phases apart. Diagnostics only; not part of the MM
    /// contract.
    pub fn last_phase(&self) -> u32 {
        self.last_phase
    }

    pub fn begin(&mut self, request: Request) -> Result<(), Error> {
        let next = self.next_request_id()?;
        if let Request::SourceFactory(source) = request {
            if !source.is_canonical() || self.outer_guard.is_none() {
                return Err(Error::InvalidRequest);
            }
        }
        if let Request::Ordinary(ordinary) = request {
            if !ordinary.is_canonical() {
                return Err(Error::InvalidRequest);
            }
        }
        if request.request_id() != next
            || !matches!(
                request,
                Request::Reserve { .. }
                    | Request::ReserveAnonymous { .. }
                    | Request::AcquireBulkBufferWindow { .. }
                    | Request::CommitAnonymous { .. }
                    | Request::DecommitAnonymous { .. }
                    | Request::ReleaseAnonymous { .. }
                    | Request::SourceFactory(_)
                    | Request::Ordinary(_)
            )
        {
            return Err(Error::InvalidRequest);
        }
        self.high_water = next.raw();
        self.pending = Some(Pending {
            request,
            phase: Phase::Clock,
            deadline: AbsoluteDeadline::new(0, 0),
            descriptor: RawHandle::INVALID,
            invocation: RawHandle::INVALID,
            sequence: 0,
            reaping: false,
            reply: None,
            poison_after_close: false,
            start_may_have_effect: false,
            cleanup_handles: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            cleanup_count: 0,
            cleanup_index: 0,
        });
        Ok(())
    }

    /// Perform at most one kernel call. The caller schedules further progress explicitly;
    /// neither OOM nor timeout starts a background worker or an unbounded retry loop.
    ///
    /// # Safety
    /// This object, its handles, and all control storage used by the call must remain live and
    /// wired outside the affected anonymous payload. Before polling a request that can change a
    /// mapping, the caller must end Rust references to the affected payload; MM authorization
    /// and serial request IDs do not establish Rust lifetimes or aliasing. In particular, a
    /// Decommit may remove live pages after Start, before this method reports completion.
    /// Keep the request and affected payload quarantined across Pending, errors, cancellation,
    /// and unknown outcomes. Re-establish access only after a definitive result permits it;
    /// dropping this client or closing an Invocation does not cancel an MM effect. A Release
    /// still requires its reservation to be empty under the MM protocol.
    #[cfg(target_os = "scriptos")]
    pub unsafe fn poll(&mut self) -> Result<Progress, Error> {
        self.poll_with(&mut |call| {
            // SAFETY: poll_step keeps its copyin/copyout storage live during this synchronous
            // call. The caller of poll supplies the outstanding control and payload lifetime
            // obligations, including effects that can complete after this call returns.
            unsafe { crate::trap::invoke(call) }
        })
    }

    /// The callback executes the exact call synchronously, including copying snapshot bytes
    /// and writing TakeResult bytes before returning. This test seam conveys no MM authority.
    ///
    /// Before returning, records [`Self::last_step`] so the caller can tell which step a
    /// pending/swallowed-error sequence stopped at.
    pub fn poll_with(
        &mut self,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<Progress, Error> {
        let mut step = 0u32;
        let result = self.poll_step(execute, &mut step);
        self.last_step = match &result {
            // The three Pending returns already recorded their exact site (1-3).
            Ok(Progress::Pending) => step,
            other => terminal_error_step(other),
        };
        // Only the end-of-phase landing (step 3) names a phase; every other return keeps
        // `last_phase` at 0 so it reads 0 unless this exact poll landed on step 3.
        if self.last_step != 3 {
            self.last_phase = 0;
        }
        result
    }

    fn poll_step(
        &mut self,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
        step: &mut u32,
    ) -> Result<Progress, Error> {
        let Some(p) = self.pending.as_mut() else {
            return Ok(Progress::Idle);
        };
        if p.phase == Phase::Poisoned {
            // Explicitly abandon known observations without interpreting the MM outcome.
            // Close does not cancel provider effects. The request stays frozen forever, so
            // cleanup cannot release allocator quarantine or abandon replay with a higher ID.
            let handle = if p.descriptor != RawHandle::INVALID {
                &mut p.descriptor
            } else {
                &mut p.invocation
            };
            if *handle != RawHandle::INVALID {
                let close = if handle
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::Buffer)
                {
                    TrapCall::close_control_buffer(*handle)
                } else {
                    TrapCall::close_invocation(*handle)
                };
                match execute(call(close)?).and_then(KernelCallSuccess::expect_empty) {
                    Ok(())
                    | Err(KernelCallError::Kernel(
                        KernelStatus::InvalidHandle | KernelStatus::StaleHandle,
                    )) => {
                        *handle = RawHandle::INVALID;
                    }
                    Err(error) => return Err(Error::Kernel(error)),
                }
            }
            return Err(Error::Poisoned);
        }

        // Once Start has returned, keep both owned handles until the snapshot close succeeds.
        // Close errors retain this exact handle; no new snapshot/Invocation is allocated.
        if p.descriptor != RawHandle::INVALID && p.phase != Phase::Start {
            let result = execute(call(TrapCall::close_control_buffer(p.descriptor))?)
                .and_then(KernelCallSuccess::expect_empty);
            match result {
                Ok(()) => p.descriptor = RawHandle::INVALID,
                Err(error) => {
                    record_error(p, error);
                    return Err(Error::DescriptorClose(error));
                }
            }
            *step = 1;
            return Ok(Progress::Pending);
        }

        // The arms below advance `p.phase`; remember which phase this poll entered so the
        // end-of-phase landing can report it. Poisoned returns before that landing.
        let entered = p.phase;

        match p.phase {
            Phase::Clock => {
                let now = execute(call(TrapCall::clock_now(self.clock))?)
                    .and_then(BootMonotonicInstant::from_call_success)
                    .map_err(|e| record_error(p, e))?;
                let mut ticks = if p.reaping {
                    self.reap_ticks
                } else {
                    self.attempt_ticks
                };
                if let Some(end) = self.outer_deadline {
                    if now.clock_epoch() != end.clock_epoch {
                        return Err(record_error(
                            p,
                            KernelCallError::Kernel(KernelStatus::ClockEpochMismatch),
                        ));
                    }
                    let cap = if p.reaping {
                        end.ticks.saturating_add(self.reap_ticks)
                    } else {
                        end.ticks
                    };
                    if now.ticks() >= cap {
                        return Err(record_error(
                            p,
                            KernelCallError::Kernel(KernelStatus::DeadlineExceeded),
                        ));
                    }
                    ticks = core::cmp::min(ticks, cap - now.ticks());
                }
                p.deadline = now.checked_add_ticks(ticks).ok_or_else(|| {
                    p.phase = Phase::Poisoned;
                    Error::Kernel(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                })?;
                p.phase = if p.invocation != RawHandle::INVALID {
                    Phase::Wait
                } else if p.request.descriptor_word_count() != 0
                    || p.request.attachment_count() != 0
                    || self.outer_guard.is_some()
                {
                    Phase::Snapshot
                } else {
                    Phase::Start
                };
            }
            Phase::Snapshot => {
                let mut bytes = [0; shared::memory_service::MM_ORDINARY_DESCRIPTOR_MAX_BYTES];
                let length = if let Request::SourceFactory(source) = p.request {
                    let (encoded, length) = source
                        .encode_descriptor(p.deadline, self.outer_guard)
                        .ok_or(Error::InvalidRequest)?;
                    bytes[..length].copy_from_slice(&encoded[..length]);
                    length
                } else if let Request::Ordinary(ordinary) = p.request {
                    let (encoded, length) = ordinary
                        .encode_descriptor(p.deadline, self.outer_guard)
                        .ok_or(Error::InvalidRequest)?;
                    bytes[..length].copy_from_slice(&encoded[..length]);
                    length
                } else {
                    let (encoded, length) = if let Some(reply) = self.outer_guard {
                        p.request.encode_guarded_buffer_descriptor(reply)
                    } else {
                        p.request
                            .encode_buffer_descriptor()
                            .map(|bytes| (bytes, bytes.len()))
                    }
                    .ok_or(Error::InvalidRequest)?;
                    bytes[..length].copy_from_slice(&encoded[..length]);
                    length
                };
                let result = execute(call(TrapCall::snapshot_control_buffer(
                    self.process_self,
                    bytes.as_ptr() as u64,
                    length as u64,
                    p.deadline,
                ))?)
                .and_then(|raw| ControlBufferSnapshot::from_call_success(raw, length as u64));
                match result {
                    Ok(snapshot) => {
                        p.descriptor = snapshot.handle();
                        p.phase = Phase::Start;
                    }
                    Err(error) => {
                        p.phase = Phase::Clock;
                        return Err(record_error(p, error));
                    }
                }
            }
            Phase::Start => {
                let raw = execute(call(TrapCall::mm_system_memory_invoke_start_with_guard(
                    self.endpoint,
                    p.request,
                    p.descriptor,
                    p.deadline,
                    self.outer_guard,
                ))?);
                // A canonical kernel refusal precedes publication. Every other executed
                // result may have created an Invocation, even if its handle cannot be decoded.
                p.start_may_have_effect |= !matches!(raw, Err(KernelCallError::Kernel(_)));
                let result = raw.and_then(InvocationStartResult::from_call_success);
                match result {
                    Ok(start) => {
                        p.invocation = start.invocation();
                        p.phase = Phase::Wait;
                    }
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) =>
                    {
                        // A canonical Start refusal publishes no Invocation. Keep the same
                        // request and history, close this snapshot in the owned-descriptor
                        // branch, then give the draining/closing peer a turn before retry.
                        // Clock still enforces the original outer end; an unknown result
                        // never enters this branch.
                        p.phase = Phase::Yield;
                    }
                    Err(error) => {
                        p.phase = Phase::Clock;
                        return Err(record_error(p, error));
                    }
                }
            }
            Phase::Wait => {
                let result = execute(call(TrapCall::wait_invocation_terminal(
                    p.invocation,
                    p.sequence,
                    p.deadline,
                ))?)
                .and_then(IpcWaitResult::from_invocation_call_success);
                match result {
                    Ok(wait) => {
                        p.sequence = wait.readiness_sequence();
                        p.phase = Phase::Take;
                    }
                    Err(KernelCallError::Kernel(
                        status
                        @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch),
                    )) => {
                        p.phase = if p.reaping {
                            Phase::Clock
                        } else {
                            Phase::Cancel
                        };
                        return Err(Error::Kernel(KernelCallError::Kernel(status)));
                    }
                    Err(error) => return Err(record_error(p, error)),
                }
            }
            Phase::Cancel => {
                match execute(call(TrapCall::invocation_cancel(p.invocation))?)
                    .and_then(KernelCallSuccess::expect_empty)
                {
                    Ok(())
                    | Err(KernelCallError::Kernel(
                        KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                    )) => {
                        p.reaping = true;
                        p.phase = Phase::Clock;
                    }
                    Err(error) => return Err(record_error(p, error)),
                }
            }
            Phase::Take => {
                let mut bytes = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
                let result = execute(call(TrapCall::invocation_take_result(
                    p.invocation,
                    bytes.as_mut_ptr() as u64,
                    bytes.len() as u64,
                ))?)
                .and_then(InvocationTakeResultDelivery::from_call_success);
                let delivered = match result {
                    Ok(delivered) => delivered,
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => {
                        p.phase = Phase::Wait;
                        *step = 2;
                        return Ok(Progress::Pending);
                    }
                    Err(error) => return Err(record_error(p, error)),
                };
                // TakeResult is one-shot even if its bytes are malformed. Always close this
                // Invocation before replaying an unknown outcome; never Take twice.
                p.phase = Phase::Close;
                let envelope =
                    match InvocationResultEnvelope::decode(&bytes[..delivered.envelope_bytes()]) {
                        Ok(envelope) => envelope,
                        Err(_) => {
                            p.poison_after_close = true;
                            retain_raw_delivered_handles(p, &bytes[..delivered.envelope_bytes()]);
                            if p.cleanup_count != 0 {
                                p.phase = Phase::RejectDelivered;
                            }
                            return Err(Error::Protocol(ProtocolError::NonCanonicalReply));
                        }
                    };
                let reply = match Reply::decode(p.request.operation(), envelope) {
                    Ok(reply) => reply,
                    Err(error) => {
                        p.poison_after_close = !matches!(error, ProtocolError::Transport(_))
                            || matches!(
                                p.request,
                                Request::Ordinary(
                                    shared::memory_service::MmOrdinaryRequest::Begin {
                                        phase: shared::memory_service::MmOrdinaryPhase::SourceMove,
                                        ..
                                    }
                                )
                            );
                        if envelope.delivered_attachment_count != 0 {
                            retain_envelope_attachments(p, &envelope);
                            p.phase = Phase::RejectDelivered;
                            p.poison_after_close = true;
                        }
                        return Err(Error::Protocol(error));
                    }
                };
                if !matches_reply(p.request, reply) {
                    p.poison_after_close = true;
                    if envelope.delivered_attachment_count != 0 {
                        retain_envelope_attachments(p, &envelope);
                        p.phase = Phase::RejectDelivered;
                    }
                    return Err(Error::Protocol(ProtocolError::NonCanonicalReply));
                }
                match reply {
                    // A known provider frame result closes this exact Invocation. The caller
                    // chooses business Query/Cancel; the frontend never repeats a delivered Move.
                    Reply::Failed(_) if matches!(p.request, Request::Ordinary(_)) => {
                        p.reply = Some(reply)
                    }
                    Reply::Failed(Status::Pending) => p.phase = Phase::ClosePending,
                    // MM also uses Unavailable before its journal is active. It cannot prove
                    // rollback of an earlier unknown request; retain/replay the same identity.
                    Reply::Failed(Status::Unavailable) => {
                        return Err(Error::UncertainProvider(Status::Unavailable));
                    }
                    // These can signal lost caller/generation or replay identity. They do not
                    // prove that an earlier unknown operation rolled back.
                    Reply::Failed(
                        status
                        @ (Status::StaleRequest | Status::WrongPhase | Status::NotAuthorized),
                    ) => {
                        p.poison_after_close = true;
                        return Err(Error::UncertainProvider(status));
                    }
                    _ => p.reply = Some(reply),
                }
            }
            Phase::RejectDelivered => {
                while p.cleanup_index < p.cleanup_count {
                    let handle = p.cleanup_handles[p.cleanup_index as usize];
                    let Some(close) = typed_delivered_close(handle) else {
                        p.cleanup_index += 1;
                        continue;
                    };
                    match execute(call(close)?).and_then(KernelCallSuccess::expect_empty) {
                        Ok(())
                        | Err(KernelCallError::Kernel(
                            KernelStatus::InvalidHandle | KernelStatus::StaleHandle,
                        )) => p.cleanup_index += 1,
                        Err(error) => return Err(Error::Kernel(error)),
                    }
                    // One typed Close syscall per poll; preserve the next exact cursor.
                    break;
                }
                if p.cleanup_index == p.cleanup_count {
                    p.phase = Phase::Close;
                }
            }
            Phase::Close | Phase::ClosePending => {
                execute(call(TrapCall::close_invocation(p.invocation))?)
                    .and_then(KernelCallSuccess::expect_empty)
                    .map_err(|e| record_error(p, e))?;
                p.invocation = RawHandle::INVALID;
                if p.poison_after_close {
                    p.phase = Phase::Poisoned;
                    return Err(Error::Poisoned);
                }
                if let Some(reply) = p.reply {
                    let request = p.request;
                    self.pending = None;
                    return Ok(Progress::Completed { request, reply });
                }
                // Only a closed terminal Invocation allows a new transport attempt. It uses
                // the same request/descriptor identity, never a higher MM request ID.
                p.phase = if entered == Phase::ClosePending {
                    Phase::Yield
                } else {
                    Phase::Clock
                };
                p.sequence = 0;
                p.reaping = false;
            }
            Phase::Yield => {
                // Provider Pending or a pre-publication Start refusal needs peer progress.
                // Both owned transport handles are closed before the bounded replay.
                match execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty) {
                    Ok(()) => p.phase = Phase::Clock,
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) =>
                    {
                        // The scheduler can also be waiting for an AS mutation. Remain at
                        // Yield under the caller's existing finite poll bound; only a real
                        // yield permits Clock to recheck the unchanged outer end and replay.
                    }
                    Err(error) => return Err(record_error(p, error)),
                }
            }
            Phase::Poisoned => return Err(Error::Poisoned),
        }
        // Record the phase this poll entered, not the phase the arms advanced it to.
        self.last_phase = match entered {
            Phase::Clock => 1,
            Phase::Snapshot => 2,
            Phase::Start => 3,
            Phase::Wait => 4,
            Phase::Cancel => 5,
            Phase::Take => 6,
            Phase::Close | Phase::ClosePending => 7,
            Phase::Yield => 8,
            Phase::RejectDelivered => 9,
            // Poisoned never falls here (handled above and in its own arm); not numbered.
            Phase::Poisoned => 0,
        };
        *step = 3;
        Ok(Progress::Pending)
    }
}

fn call(result: Result<TrapCall, KernelStatus>) -> Result<TrapCall, Error> {
    result.map_err(|status| Error::Kernel(KernelCallError::Kernel(status)))
}

fn retain_envelope_attachments(p: &mut Pending, envelope: &InvocationResultEnvelope) {
    p.cleanup_handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    p.cleanup_count = envelope.delivered_attachment_count;
    p.cleanup_index = 0;
    let count = envelope.delivered_attachment_count as usize;
    p.cleanup_handles[..count].copy_from_slice(&envelope.attachments[..count]);
}

/// Even when the envelope header is malformed, TakeResult's returned byte count still bounds
/// the delivered attachment tail. Recover each complete trailing handle word without trusting
/// inline status/count fields; unusable or unsupported values remain retained in Pending.
fn retain_raw_delivered_handles(p: &mut Pending, bytes: &[u8]) {
    p.cleanup_handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    p.cleanup_count = 0;
    p.cleanup_index = 0;
    if bytes.len() < INVOCATION_RESULT_ENVELOPE_HEADER_BYTES {
        return;
    }
    let tail = &bytes[INVOCATION_RESULT_ENVELOPE_HEADER_BYTES..];
    let count = tail.len() / core::mem::size_of::<u64>();
    if count > MAX_HANDLE_ATTACHMENTS as usize {
        return;
    }
    for (index, chunk) in tail.chunks_exact(8).enumerate() {
        p.cleanup_handles[index] = RawHandle::from_raw_unchecked(u64::from_le_bytes(
            chunk.try_into().expect("eight-byte handle chunk"),
        ));
    }
    p.cleanup_count = count as u8;
}

fn typed_delivered_close(handle: RawHandle) -> Option<Result<TrapCall, KernelStatus>> {
    Some(match handle.decode()?.kind {
        HandleType::AddressSpace => TrapCall::close_address_space(handle),
        HandleType::Buffer => TrapCall::close_control_buffer(handle),
        HandleType::Source => TrapCall::close_source(handle),
        _ => return None,
    })
}

fn record_error(p: &mut Pending, error: KernelCallError) -> Error {
    if !matches!(error, KernelCallError::Kernel(_)) {
        // A malformed syscall success/failure may have consumed or created a handle without
        // a recoverable identity. Freeze rather than duplicate a side effect or guess a handle.
        p.phase = Phase::Poisoned;
    }
    Error::Kernel(error)
}

/// Classify a terminal poll return that is not one of the three inline `Progress::Pending`
/// sites: the exact statuses the driven heap swallows for bounded replay keep their own steps;
/// every other terminal return (including `Idle`, `Completed` and `Poisoned`) is 7.
fn terminal_error_step(result: &Result<Progress, Error>) -> u32 {
    match result {
        Err(
            Error::Kernel(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
            | Error::DescriptorClose(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)),
        ) => 4,
        Err(
            Error::Kernel(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch))
            | Error::DescriptorClose(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch)),
        ) => 5,
        Err(
            Error::Kernel(KernelCallError::Kernel(KernelStatus::AuditUnavailable))
            | Error::DescriptorClose(KernelCallError::Kernel(KernelStatus::AuditUnavailable)),
        )
        | Err(Error::Protocol(ProtocolError::Transport(
            KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::AuditUnavailable,
        ))) => 6,
        _ => 7,
    }
}

fn matches_reply(request: Request, reply: Reply) -> bool {
    match (request, reply) {
        (_, Reply::Failed(_)) => true,
        (Request::AcquireBulkBufferWindow { .. }, Reply::BulkBufferWindow { .. }) => true,
        (Request::Ordinary(_), Reply::Ordinary { creator_key, .. }) => creator_key != 0,
        (Request::Ordinary(shared::memory_service::MmOrdinaryRequest::Begin {
            phase: shared::memory_service::MmOrdinaryPhase::Finalize, .. }),
            Reply::OrdinaryPrepared { creator_key, .. }) => creator_key != 0,
        (Request::SourceFactory(request), Reply::SourceFactory { operation, .. }) => {
            operation != 0
                && (matches!(
                    request,
                    shared::memory_service::MmSourceFactoryRequest::Begin { .. }
                ) || request.inline_words()[1] == operation)
        }
        (Request::ReserveAnonymous { spec, .. }, Reply::Reserved { gva, .. }) => {
            gva % (1u64 << spec.alignment_log2()) == 0 && gva.checked_add(spec.length()).is_some()
        }
        (Request::Reserve { spec, .. }, Reply::Reserved { gva, .. }) => {
            gva % (1u64 << spec.alignment_log2()) == 0 && gva.checked_add(spec.length()).is_some()
        }
        (Request::CommitAnonymous { reservation, .. }, Reply::Committed { reservation: got })
        | (
            Request::DecommitAnonymous { reservation, .. },
            Reply::Decommitted { reservation: got },
        )
        | (Request::ReleaseAnonymous { reservation, .. }, Reply::Released { reservation: got }) => {
            reservation == got
        }
        _ => false,
    }
}

#[cfg(test)]
pub(crate) mod tests;
