//! Shared invocation cleanup for Native boot clients. Each caller supplies
//! its actual initial clock and bounded grace. Admission waiting is an explicit caller choice;
//! an accepted invocation always retains its original one-shot cleanup path.
use runtime_native::trap::{
    BootMonotonicInstant, ControlBufferSnapshot, InvocationStartResult,
    InvocationTakeResultDelivery, IpcWaitResult, KernelCallError, KernelCallSuccess,
    RawStoreInvocation, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreEndpointRequest as Request,
    RawStoreProviderStatus as Status, RawStoreRefObservation, RawStoreServiceProtocolError,
    RawStoreServiceReply, RAW_STORE_REF_OBSERVATION_BYTES,
};
use shared::system_boot::C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS;

pub(crate) fn deadline(
    clock: RawHandle,
    ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let now = execute(TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?)
        .and_then(BootMonotonicInstant::from_call_success)?;
    now.checked_add_ticks(ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// Use the Kernel's bounded call window for one Namespace grant. The grant's held end is
/// intentionally not an invocation deadline; clients that are about to call the Namespace
/// consume only the smaller `call_deadline` from this intrinsic reply.
pub(crate) fn namespace_deadline(
    namespace: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    execute(TrapCall::namespace_describe_grant(namespace).map_err(KernelCallError::Kernel)?)
        .and_then(|success| {
            shared::namespace::DescribeGrantReply::from_result_words(success.words)
                .map(|reply| reply.call_deadline())
                .map_err(|_| KernelCallError::NonCanonicalSuccess)
        })
}

/// Snapshot public control bytes through the caller's exclusive Ordinary image page.
/// Secret-stack clients never expose their stack as a SnapshotControlBuffer source.
pub(crate) fn snapshot_public_descriptor(
    process: RawHandle,
    bytes: &[u8],
    control_page: &mut [u8; 4096],
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    use zeroize::Zeroize;
    control_page
        .get_mut(..bytes.len())
        .ok_or(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))?
        .copy_from_slice(bytes);
    let result = TrapCall::snapshot_control_buffer(
        process,
        control_page.as_ptr() as u64,
        bytes.len() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(execute)
    .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64));
    control_page.zeroize();
    result
}

/// Route runtime-generated public descriptors through the caller's Ordinary control page.
/// Other calls, including Secret byte I/O and result copyout, retain their original buffers.
///
/// # Safety
/// Snapshot source bytes must be readable and disjoint from the exclusive control page.
pub(crate) unsafe fn invoke_with_public_control_page(
    call: TrapCall,
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<KernelCallSuccess, KernelCallError> {
    use shared::kernel_abi::{decode_request, DecodedKernelRequest, HandleType,
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER};
    use zeroize::Zeroize;
    if let Ok(DecodedKernelRequest::CapInvoke(cap)) = decode_request(call.call() as u64, call.words()) {
        if cap.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
            && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER {
            // Runtime encoders own these public bytes until the synchronous call returns.
            let bytes = unsafe { core::slice::from_raw_parts(cap.inline_words[0] as *const u8,
                cap.inline_words[1] as usize) };
            control_page.get_mut(..bytes.len()).ok_or(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))?
                .copy_from_slice(bytes);
            let result = TrapCall::snapshot_control_buffer(cap.target, control_page.as_ptr() as u64,
                bytes.len() as u64, cap.deadline).map_err(KernelCallError::Kernel).and_then(execute);
            control_page.zeroize();
            return result;
        }
    }
    execute(call)
}

pub(crate) fn report_node_ready_with(
    process: RawHandle,
    namespace: RawHandle,
    clock: RawHandle,
    ticks: u64,
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<shared::namespace::ReportNodeReadyReply, KernelCallError> {
    use shared::namespace::{NamespaceStatus, ReportNodeReadyReply, ReportNodeReadyRequest};
    let end = namespace_deadline(namespace, execute)?;
    let request =
        ReportNodeReadyRequest::new(namespace, end).ok_or(KernelCallError::NonCanonicalSuccess)?;
    let bytes = request.encode_descriptor();
    let descriptor = snapshot_public_descriptor(process, &bytes, control_page, end, execute)?;
    let start_call = TrapCall::namespace_report_node_ready_start(namespace, request, descriptor.handle())
        .map_err(KernelCallError::Kernel)?;
    let mut start = execute(start_call);
    // Like Namespace ControlClient, retry only an explicit pre-publication queue refusal.
    // Keep the same descriptor and business deadline while the provider drains its queue.
    while matches!(start, Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))) {
        match execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty) {
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => continue,
            Err(error) => { start = Err(error); break; }
            Ok(()) => start = execute(start_call),
        }
    }
    let start = start.and_then(InvocationStartResult::from_call_success);
    execute(TrapCall::close_control_buffer(descriptor.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    let invocation = start?.invocation();
    let terminal = take_terminal(invocation, end, clock, ticks, execute);
    execute(TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    let reply = ReportNodeReadyReply::decode(&terminal?)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if reply.status() != NamespaceStatus::Ok {
        return Err(KernelCallError::Kernel(KernelStatus::WrongState));
    }
    Ok(reply)
}

pub(crate) fn take_terminal(
    invocation: RawHandle,
    end: AbsoluteDeadline,
    clock: RawHandle,
    grace_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let wait = |end, execute: &mut _| {
        TrapCall::wait_invocation_terminal(invocation, 0, end)
            .map_err(KernelCallError::Kernel)
            .and_then(execute)
            .and_then(IpcWaitResult::from_invocation_call_success)
    };
    let timeout = match wait(end, &mut *execute) {
        Ok(_) => None,
        Err(KernelCallError::Kernel(
            status @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch),
        )) => {
            let cancel = TrapCall::invocation_cancel(invocation)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(KernelCallSuccess::expect_empty);
            match cancel {
                Ok(())
                | Err(KernelCallError::Kernel(
                    KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                )) => {}
                Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
            }
            // One new deadline only for reaping this same cancelled invocation; never retry
            // the provider operation or accept its late success as recovery evidence.
            let grace = deadline(clock, grace_ticks, execute)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            wait(grace, &mut *execute).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            Some(status)
        }
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let mut bytes = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
    let delivery =
        TrapCall::invocation_take_result(invocation, bytes.as_mut_ptr() as u64, bytes.len() as u64)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(InvocationTakeResultDelivery::from_call_success)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let envelope = InvocationResultEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    match timeout {
        Some(status) => Err(KernelCallError::Kernel(status)),
        None => Ok(envelope),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawCallError {
    Kernel(KernelCallError),
    /// Canonical Start rejection before any Invocation exists, after descriptor close succeeds.
    /// Never emitted for a terminal, transport uncertainty or noncanonical Start success.
    StartRefused(KernelStatus),
    Protocol(RawStoreServiceProtocolError),
    Provider(Status),
    Body,
    /// A caller's independent local work budget was exhausted before starting another call.
    Capacity,
    /// Checked outer clock expiry/epoch mismatch while no new invocation is outstanding.
    OuterDeadline(KernelStatus),
}

/// Caller supplies its sealed initial handles and operation budget. Descriptor storage on this
/// calling stack must be Ordinary; secret-stack clients use their own approved control window.
/// This neither authorizes a raw domain nor establishes the caller's owner mapping. On error,
/// the caller cannot access a transferred page, even if a late provider result was successful.
pub(crate) fn raw_call(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    let end = deadline(clock, ticks, execute).map_err(RawCallError::Kernel)?;
    raw_call_with_deadline(process_self, clock, endpoint, end, ticks, request, execute)
}

/// Opt-in admission wait under the caller's existing absolute end. Only StartRefused
/// WouldBlock (including known descriptor Close) may retry; accepted calls and unknown custody
/// never enter another Start. The caller supplies its existing idle interval and grace.
pub(crate) fn raw_call_with_admission_wait(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    end: AbsoluteDeadline,
    grace_ticks: u64,
    idle_ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    loop {
        let result = raw_call_with_deadline(
            process_self,
            clock,
            endpoint,
            end,
            grace_ticks,
            request,
            execute,
        );
        if result != Err(RawCallError::StartRefused(KernelStatus::WouldBlock)) {
            break result;
        }
        let now = execute(
            TrapCall::clock_now(clock)
                .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?,
        )
        .and_then(runtime_native::trap::BootMonotonicInstant::from_call_success)
        .map_err(RawCallError::Kernel)?;
        if now.clock_epoch() != end.clock_epoch || now.ticks() >= end.ticks {
            break Err(RawCallError::OuterDeadline(
                if now.clock_epoch() != end.clock_epoch {
                    KernelStatus::ClockEpochMismatch
                } else {
                    KernelStatus::DeadlineExceeded
                },
            ));
        }
        let mut wake = now
            .checked_add_ticks(idle_ticks)
            .ok_or(RawCallError::Kernel(KernelCallError::Kernel(
                KernelStatus::ResourceExhausted,
            )))?;
        wake.ticks = wake.ticks.min(end.ticks);
        let sleep = TrapCall::sleep_until(wake)
            .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
        match execute(sleep).and_then(KernelCallSuccess::expect_empty) {
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => {}
            Err(KernelCallError::Kernel(KernelStatus::ClockEpochMismatch)) => {
                break Err(RawCallError::OuterDeadline(
                    KernelStatus::ClockEpochMismatch,
                ));
            }
            Ok(()) => break Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess)),
            Err(error) => break Err(RawCallError::Kernel(error)),
        }
        // A timer wake is not proof that execution resumed before the original end.
        // Check the same clock again before another descriptor/Start attempt.
        let resumed = execute(
            TrapCall::clock_now(clock)
                .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?,
        )
        .and_then(BootMonotonicInstant::from_call_success)
        .map_err(RawCallError::Kernel)?;
        if resumed.clock_epoch() != end.clock_epoch || resumed.ticks() >= end.ticks {
            break Err(RawCallError::OuterDeadline(
                if resumed.clock_epoch() != end.clock_epoch {
                    KernelStatus::ClockEpochMismatch
                } else {
                    KernelStatus::DeadlineExceeded
                },
            ));
        }
    }
}

/// Use one already checked absolute end for a nested request. `grace_ticks` is only for
/// reaping the same cancelled Invocation after that end, never for another provider operation.
pub(crate) fn raw_call_with_deadline(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    end: AbsoluteDeadline,
    grace_ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    raw_call_with_deadline_inner(
        process_self,
        clock,
        endpoint,
        end,
        grace_ticks,
        request,
        None,
        execute,
    )
}

pub(crate) fn raw_call_with_deadline_guarded(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    end: AbsoluteDeadline,
    grace_ticks: u64,
    request: Request,
    guard: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    if request.descriptor_word_count() == 0 && request.attachment_count() == 0 {
        return Err(RawCallError::Body);
    }
    raw_call_with_deadline_inner(
        process_self,
        clock,
        endpoint,
        end,
        grace_ticks,
        request,
        Some(guard),
        execute,
    )
}

fn raw_call_with_deadline_inner(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    end: AbsoluteDeadline,
    grace_ticks: u64,
    request: Request,
    guard: Option<RawHandle>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    if !end.is_well_formed() || end.clock_epoch == 0 || grace_ticks == 0 {
        return Err(RawCallError::Body);
    }
    if request.descriptor_word_count() == 0 && request.attachment_count() == 0 {
        let start =
            TrapCall::raw_store_service_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(|result| RawStoreInvocation::from_call_success(request, result))
                .map_err(raw_start_error)?;
        return finish_raw(start, Ok(()), end, clock, grace_ticks, execute);
    }
    let descriptor = match guard {
        Some(guard) => request.encode_buffer_descriptor_with_guard(end, guard),
        None => request.encode_buffer_descriptor(end),
    }
    .ok_or(RawCallError::Body)?;
    let snapshot_call = TrapCall::snapshot_control_buffer(
        process_self,
        descriptor.as_bytes().as_ptr() as u64,
        descriptor.len() as u64,
        end,
    )
    .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
    // Snapshot copies these original, live descriptor bytes synchronously before they expire.
    let snapshot = execute(snapshot_call)
        .and_then(|result| {
            ControlBufferSnapshot::from_call_success(result, descriptor.len() as u64)
        })
        .map_err(RawCallError::Kernel)?;
    let start_call = match guard {
        Some(guard) => TrapCall::raw_store_service_invoke_start_guarded(
            endpoint,
            request,
            snapshot.handle(),
            end,
            guard,
        ),
        None => TrapCall::raw_store_service_invoke_start(endpoint, request, snapshot.handle(), end),
    };
    let start = start_call
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(|result| RawStoreInvocation::from_call_success(request, result));
    let snapshot_close = TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(raw_start_error(error)),
        (Err(_), Err(_)) => return Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess)),
    };
    finish_raw(invocation, snapshot_close, end, clock, grace_ticks, execute)
}

/// Completion consumption keeps this synchronous stack alive at every unknown *decoded*
/// boundary. `hold` never returns or reissues the saved call. Existing bootstrap callers retain
/// their original D90 behavior through `raw_call`; this entry adds no recovery authority.
pub(crate) fn raw_call_retained(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    request: Request,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    let end = deadline(clock, ticks, execute).map_err(RawCallError::Kernel)?;
    let descriptor_bytes = request.encode_buffer_descriptor(end);
    let descriptor = if request.descriptor_word_count() != 0 || request.attachment_count() != 0 {
        let bytes = descriptor_bytes.as_ref().ok_or(RawCallError::Body)?;
        let call = TrapCall::snapshot_control_buffer(
            process_self,
            bytes.as_bytes().as_ptr() as u64,
            bytes.len() as u64,
            end,
        )
        .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
        retain_decoded(
            call,
            execute(call).and_then(|success| {
                ControlBufferSnapshot::from_call_success(success, bytes.len() as u64)
            }),
            hold,
        )
        .handle()
    } else {
        RawHandle::INVALID
    };
    let call = TrapCall::raw_store_service_invoke_start(endpoint, request, descriptor, end)
        .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
    let started =
        execute(call).and_then(|success| RawStoreInvocation::from_call_success(request, success));
    let invocation = match started {
        Ok(invocation) => invocation,
        Err(KernelCallError::Kernel(status)) => {
            // Canonical admission refusal has no Invocation or transferred window. Descriptor
            // Close must be known before the caller can consider another attempt of this intent.
            if descriptor != RawHandle::INVALID {
                let close = TrapCall::close_control_buffer(descriptor)
                    .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
                retain_decoded(
                    close,
                    execute(close).and_then(KernelCallSuccess::expect_empty),
                    hold,
                );
            }
            return Err(RawCallError::StartRefused(status));
        }
        Err(error) => match hold(call, error) {},
    };
    if descriptor != RawHandle::INVALID {
        let close = TrapCall::close_control_buffer(descriptor)
            .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
        retain_decoded(
            close,
            execute(close).and_then(KernelCallSuccess::expect_empty),
            hold,
        );
    }
    let reply = take_terminal_retained(
        invocation.invocation(),
        end,
        clock,
        ticks,
        |envelope| {
            invocation
                .decode_result(envelope)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)
        },
        hold,
        execute,
    );
    let close = invocation
        .close()
        .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
    retain_decoded(
        close,
        execute(close).and_then(KernelCallSuccess::expect_empty),
        hold,
    );
    Ok(reply)
}

pub(crate) fn retain_decoded<T>(
    call: TrapCall,
    result: Result<T, KernelCallError>,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
) -> T {
    match result {
        Ok(value) => value,
        Err(error) => match hold(call, error) {},
    }
}

/// Reap only this original Invocation. Unknown Wait, TakeResult delivery or envelope decode
/// freezes before any Close. A canonical wait timeout uses the original Cancel/grace path.
pub(crate) fn take_terminal_retained<T>(
    invocation: RawHandle,
    end: AbsoluteDeadline,
    clock: RawHandle,
    grace_ticks: u64,
    decode: impl FnOnce(InvocationResultEnvelope) -> Result<T, KernelCallError>,
    hold: impl Fn(TrapCall, KernelCallError) -> core::convert::Infallible + Copy,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> T {
    let call =
        TrapCall::wait_invocation_terminal(invocation, 0, end)
            .unwrap_or_else(|status| {
                match hold(TrapCall::yield_now(), KernelCallError::Kernel(status)) {}
            });
    match execute(call).and_then(IpcWaitResult::from_invocation_call_success) {
        Ok(_) => {}
        Err(KernelCallError::Kernel(
            status @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch),
        )) => {
            let cancel = TrapCall::invocation_cancel(invocation)
                .unwrap_or_else(|status| match hold(call, KernelCallError::Kernel(status)) {});
            match execute(cancel).and_then(KernelCallSuccess::expect_empty) {
                Ok(())
                | Err(KernelCallError::Kernel(
                    KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                )) => {}
                Err(error) => match hold(cancel, error) {},
            }
            let clock_call = TrapCall::clock_now(clock)
                .unwrap_or_else(|status| match hold(call, KernelCallError::Kernel(status)) {});
            let now = retain_decoded(
                clock_call,
                execute(clock_call).and_then(BootMonotonicInstant::from_call_success),
                hold,
            );
            let grace = now.checked_add_ticks(grace_ticks).unwrap_or_else(|| {
                match hold(
                    clock_call,
                    KernelCallError::Kernel(KernelStatus::ResourceExhausted),
                ) {}
            });
            let wait = TrapCall::wait_invocation_terminal(invocation, 0, grace)
                .unwrap_or_else(|status| match hold(call, KernelCallError::Kernel(status)) {});
            retain_decoded(
                wait,
                execute(wait).and_then(IpcWaitResult::from_invocation_call_success),
                hold,
            );
            // The timed-out attempt may have committed before cancellation. Retain its terminal
            // Invocation and original intent; a late success cannot authorize the next write.
            match hold(wait, KernelCallError::Kernel(status)) {}
        }
        Err(error) => match hold(call, error) {},
    }
    let mut bytes = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
    let take =
        TrapCall::invocation_take_result(invocation, bytes.as_mut_ptr() as u64, bytes.len() as u64)
            .unwrap_or_else(|status| match hold(call, KernelCallError::Kernel(status)) {});
    let delivery = retain_decoded(
        take,
        execute(take).and_then(InvocationTakeResultDelivery::from_call_success),
        hold,
    );
    let envelope = retain_decoded(
        take,
        InvocationResultEnvelope::decode(&bytes[..delivery.envelope_bytes()])
            .map_err(|_| KernelCallError::NonCanonicalSuccess),
        hold,
    );
    // Operation-specific decoding still belongs to this exact TakeResult. A canonical wire
    // envelope alone cannot authorize Invocation Close or the next business operation.
    retain_decoded(take, decode(envelope), hold)
}

fn raw_start_error(error: KernelCallError) -> RawCallError {
    match error {
        KernelCallError::Kernel(status) => RawCallError::StartRefused(status),
        error => RawCallError::Kernel(error),
    }
}

fn finish_raw(
    invocation: RawStoreInvocation,
    snapshot_close: Result<(), KernelCallError>,
    end: AbsoluteDeadline,
    clock: RawHandle,
    ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    // Even descriptor-close failure after Start must reap this invocation before failing.
    let result = take_terminal(invocation.invocation(), end, clock, ticks, execute);
    let close = invocation
        .close()
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess));
    }
    invocation
        .decode_result(result.map_err(RawCallError::Kernel)?)
        .map_err(RawCallError::Protocol)
}

// Shared RawStore owner-window I/O. Callers supply their authenticated session/domain and
// exact synchronous request driver; no reference to the transferred window spans a call.

/// Stream one immutable payload through the original exclusive MM owner window.
///
/// # Safety
/// `owner_page` must name a live, aligned, exclusive RW mapping of at least `window_bytes`,
/// corresponding to `buffer`, with the same machine-approved security class as `record`.
/// Secret callers must scrub returned staging after each canonical Chunk result. `record`
/// cannot overlap that mapping.
/// `call` must finish the original synchronous invocation and
/// return its custody before success or a canonical provider rejection; on transport/custody
/// error no later access, abort, or replay is permitted. No owner-page reference may span IPC.
pub(crate) unsafe fn raw_put_object(
    operation_id: u64,
    object_id: [u8; 32],
    record: &[u8],
    buffer: RawHandle,
    owner_page: *mut u8,
    window_bytes: usize,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<u64, RawCallError> {
    if window_bytes == 0 || window_bytes > shared::raw_store::RAW_STORE_MAX_TRANSFER_BYTES as usize
    {
        return Err(RawCallError::Body);
    }
    let total = record.len() as u64;
    let reply = call(Request::BeginObjectPut {
        operation_id,
        expected_object_id: raw_words(object_id),
        total_bytes: total,
    })?;
    raw_require_success(reply)?;
    let [mut prefix, observed_total] = reply.inline_words();
    if observed_total != total || prefix > total {
        return Err(RawCallError::Body);
    }
    while prefix < total {
        let chunk = core::cmp::min(window_bytes as u64, total - prefix) as usize;
        // SAFETY: the exclusive classified owner mapping is live and no invocation is outstanding.
        unsafe {
            core::ptr::copy_nonoverlapping(
                record.as_ptr().wrapping_add(prefix as usize),
                owner_page,
                chunk,
            );
        }
        let reply = call(Request::WriteObjectChunk {
            operation_id,
            object_offset: prefix,
            chunk_bytes: chunk as u64,
            buffer_offset: 0,
            buffer,
        })?;
        if let Err(error) = raw_require_success(reply) {
            // Only a canonical provider rejection after successful terminal/close permits Abort.
            // A transport, custody or progress error has unknown effects: leave it to D90/recovery.
            raw_abort_put(operation_id, call)?;
            return Err(error);
        }
        let [accepted, observed_total] = reply.inline_words();
        if observed_total != total || accepted != prefix + chunk as u64 {
            return Err(RawCallError::Body);
        }
        prefix = accepted;
    }
    let reply = call(Request::CommitObjectPut { operation_id })?;
    raw_require_success(reply)?;
    let [anchor, disposition] = reply.inline_words();
    match RawStoreCommitDisposition::from_raw(disposition) {
        Some(RawStoreCommitDisposition::New | RawStoreCommitDisposition::Deduplicated)
            if anchor != 0 && anchor != u64::MAX =>
        {
            Ok(anchor)
        }
        _ => Err(RawCallError::Body),
    }
}

pub(crate) fn raw_abort_put(
    operation_id: u64,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<(), RawCallError> {
    raw_require_success(call(Request::AbortObjectPut { operation_id })?)
}

pub(crate) fn raw_next_operation(anchor: u64) -> Result<u64, RawCallError> {
    match anchor.checked_add(1) {
        Some(id) if id != u64::MAX => Ok(id),
        _ => Err(RawCallError::Body),
    }
}

/// Observe the domain-local Ref through its original exclusive MM owner page.
///
/// # Safety
/// `owner_page` is the live aligned Ordinary RW page for `buffer`, without aliases. `call`
/// returns only after the original synchronous invocation restores custody; failed/noncanonical
/// returns do not permit reading, scrubbing or retrying that page. No page reference spans IPC.
pub(crate) unsafe fn raw_read_ref(
    key: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Option<([u8; 32], u64)>, RawCallError> {
    let reply = call(Request::ReadRef {
        ref_key: raw_words(key),
        buffer_offset: 0,
        buffer,
    })?;
    if reply.status() == Status::NotFound {
        return Ok(None);
    }
    raw_require_success(reply)?;
    // SAFETY: the caller guarantees the exact MM owner mapping; raw_call completed original
    // TakeResult and both closes before success. Failed/noncanonical replies never read the page.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_REF_OBSERVATION_BYTES) };
    let reference = RawStoreRefObservation::from_le_bytes(bytes.try_into().unwrap())
        .filter(|reference| reply.matches_ref_observation(*reference))
        .ok_or(RawCallError::Body)?;
    Ok(Some((reference.object_id(), reference.ref_sequence())))
}

/// Copy a bounded immutable object into caller-private memory after each original return.
///
/// # Safety
/// Same exact page/Buffer/callback custody contract as `raw_read_ref`. `output` cannot overlap
/// the owner page and remains private to this caller. An error permits no later window access.
pub(crate) unsafe fn raw_read_object(
    object_id: [u8; 32],
    maximum_bytes: u64,
    buffer: RawHandle,
    owner_page: *const u8,
    output: &mut [u8],
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<(u64, usize), RawCallError> {
    if output.is_empty() {
        return Err(RawCallError::Body);
    }
    let mut offset = 0usize;
    let mut total = None;
    loop {
        let mut chunk = core::cmp::min(RAW_STORE_PAGE_BYTES, output.len() - offset);
        if let Some(total) = total {
            let remaining = (total as usize).saturating_sub(offset);
            chunk = core::cmp::min(chunk, remaining);
        }
        if chunk == 0 {
            return Ok((total.unwrap_or(offset as u64), offset));
        }
        let reply = call(Request::ReadObjectRange {
            object_id: raw_words(object_id),
            object_offset: offset as u64,
            requested_bytes: chunk as u64,
            buffer_offset: 0,
            buffer,
        })?;
        raw_require_success(reply)?;
        let [observed_total, copied] = reply.inline_words();
        if copied == 0 || copied > chunk as u64 {
            return Err(RawCallError::Body);
        }
        match total {
            None => {
                if observed_total == 0 || observed_total > maximum_bytes {
                    return Ok((observed_total, 0));
                }
                total = Some(observed_total);
            }
            Some(known) if known != observed_total => return Err(RawCallError::Body),
            Some(_) => {}
        }
        let copied = copied as usize;
        let known = total.unwrap();
        if (offset as u64)
            .checked_add(copied as u64)
            .is_none_or(|end| end > known)
        {
            return Err(RawCallError::Body);
        }
        // SAFETY: successful original terminal delivery restored this owner mapping. The bounded
        // copy ends before the next invocation; recover checks exact total/copy/raw ID.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        output[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
        if offset as u64 == known || offset == output.len() {
            return Ok((known, offset));
        }
    }
}

/// Read one bounded range of an immutable object through the exclusive RawStore owner page.
///
/// `output.len()` is the requested range length and is limited to one page because the caller
/// supplies one owner page. `maximum_bytes` is the caller's object-size bound. The returned
/// count may be zero at EOF.
///
/// # Safety
/// The owner page and callback have the same custody contract as [`raw_read_object`]. `output`
/// cannot overlap the owner page. The owner page is read only after the callback completes the
/// original terminal return and restores custody.
pub(crate) unsafe fn raw_read_object_range(
    object_id: [u8; 32],
    object_offset: u64,
    maximum_bytes: u64,
    buffer: RawHandle,
    owner_page: *const u8,
    output: &mut [u8],
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<(u64, usize), RawCallError> {
    if output.is_empty() || output.len() > RAW_STORE_PAGE_BYTES {
        return Err(RawCallError::Body);
    }
    let requested_bytes = output.len() as u64;
    let request = Request::ReadObjectRange {
        object_id: raw_words(object_id),
        object_offset,
        requested_bytes,
        buffer_offset: 0,
        buffer,
    };
    let reply = call(request)?;
    raw_require_success(reply)?;
    let [total, copied] = reply.inline_words();
    if total > maximum_bytes || object_offset > total {
        return Err(RawCallError::Body);
    }
    let expected = core::cmp::min(requested_bytes, total - object_offset);
    if copied != expected {
        return Err(RawCallError::Body);
    }
    let copied = copied as usize;
    // SAFETY: successful callback completion restored the exact owner page and no invocation is
    // outstanding. The checked copied count is bounded by both output and one page.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
    output[..copied].copy_from_slice(bytes);
    Ok((total, copied))
}

pub(crate) fn raw_require_success(reply: RawStoreServiceReply) -> Result<(), RawCallError> {
    match reply.status() {
        Status::Success => Ok(()),
        status => Err(RawCallError::Provider(status)),
    }
}

pub(crate) fn raw_words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

/// Acquire one original machine-approved MM bulk window. The caller supplies its initial
/// clients and exact mapping; this helper performs no root/domain/profile selection.
pub(crate) fn acquire_bulk_window(
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    id: u64,
    key: shared::kernel_abi::BulkBufferProfileKey,
    expected_gva: u64,
    expected_length: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let end = deadline(clock, ticks, execute)?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(id).ok_or(KernelCallError::NonCanonicalSuccess)?,
        profile_key: key,
    };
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
        let result = take_terminal(invocation, end, clock, ticks, execute);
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
            } if gva == expected_gva && length == expected_length => return Ok(buffer),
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

#[cfg(test)]
mod tests {
    use super::*;
    use shared::kernel_abi::*;
    extern crate std;
    use std::{vec, vec::Vec};

    #[test]
    fn secret_stack_public_descriptors_snapshot_only_the_ordinary_page_and_clear_it() {
        let process = RawHandle::new(0, 1, HandleType::Process).unwrap();
        let buffer = RawHandle::new(9, 1, HandleType::Buffer).unwrap();
        let end = AbsoluteDeadline::new(100, 7);
        let descriptor = WaitSpec {
            target: RawHandle::new(3, 1, HandleType::ByteSource).unwrap(),
            interests: shared::byte_stream::BYTE_SOURCE_READABLE,
            expected: 2,
            flags: 0,
            user_key: 0,
        }
        .to_le_bytes();
        for failure in [false, true] {
            let mut page = [0xa5; 4096];
            let page_address = page.as_ptr() as u64;
            let result =
                snapshot_public_descriptor(process, &descriptor, &mut page, end, &mut |call| {
                    let DecodedKernelRequest::CapInvoke(request) =
                        decode_request(call.call() as u64, call.words()).unwrap()
                    else {
                        panic!("expected SnapshotControlBuffer")
                    };
                    assert_eq!(request.target, process);
                    assert_eq!(
                        request.control.operation(),
                        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
                    );
                    assert_eq!(
                        request.inline_words,
                        [page_address, descriptor.len() as u64]
                    );
                    assert_ne!(page_address, descriptor.as_ptr() as u64);
                    assert_eq!(
                        unsafe {
                            core::slice::from_raw_parts(page_address as *const u8, descriptor.len())
                        },
                        descriptor
                    );
                    if failure {
                        Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                    } else {
                        Ok(KernelCallSuccess {
                            words: [buffer.raw(), descriptor.len() as u64, 0],
                        })
                    }
                });
            if failure {
                assert_eq!(
                    result,
                    Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                );
            } else {
                assert_eq!(result.unwrap().handle(), buffer);
            }
            assert!(page.iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn raw_read_object_range_checks_reply_and_copies_only_returned_bytes() {
        let buffer = RawHandle::new(30, 1, HandleType::Buffer).unwrap();
        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        page[..4].copy_from_slice(b"data");
        let mut output = [0xa5; 4];
        let mut requests = Vec::new();
        let result = unsafe {
            raw_read_object_range(
                [7; 32],
                3,
                12,
                buffer,
                page.as_ptr(),
                &mut output,
                &mut |request| {
                    requests.push(request);
                    Ok(RawStoreServiceReply::read_object_range(12, 4).unwrap())
                },
            )
        };
        assert_eq!(result, Ok((12, 4)));
        assert_eq!(&output, b"data");
        assert_eq!(requests.len(), 1);
        assert!(matches!(
            requests[0],
            Request::ReadObjectRange {
                object_offset: 3,
                requested_bytes: 4,
                buffer_offset: 0,
                ..
            }
        ));

        let mut eof_output = [0xa5; 4];
        let eof = unsafe {
            raw_read_object_range(
                [7; 32],
                12,
                12,
                buffer,
                page.as_ptr(),
                &mut eof_output,
                &mut |_| Ok(RawStoreServiceReply::read_object_range(12, 0).unwrap()),
            )
        };
        assert_eq!(eof, Ok((12, 0)));
        assert_eq!(eof_output, [0xa5; 4]);
    }

    #[test]
    fn raw_read_object_range_rejects_bad_bounds_and_copy_counts() {
        let buffer = RawHandle::new(30, 1, HandleType::Buffer).unwrap();
        let page = [0u8; RAW_STORE_PAGE_BYTES];
        let cases = [(13, 12, 0), (8, 12, 3)];
        for (offset, total, copied) in cases {
            let mut output = [0xa5; 4];
            let result = unsafe {
                raw_read_object_range(
                    [7; 32],
                    offset,
                    12,
                    buffer,
                    page.as_ptr(),
                    &mut output,
                    &mut |_| Ok(RawStoreServiceReply::read_object_range(total, copied).unwrap()),
                )
            };
            assert_eq!(result, Err(RawCallError::Body));
            assert_eq!(output, [0xa5; 4]);
        }

        let mut output = [0xa5; 4];
        let over_caller_bound = unsafe {
            raw_read_object_range(
                [7; 32],
                0,
                11,
                buffer,
                page.as_ptr(),
                &mut output,
                &mut |_| Ok(RawStoreServiceReply::read_object_range(12, 4).unwrap()),
            )
        };
        assert_eq!(over_caller_bound, Err(RawCallError::Body));
    }

    #[test]
    fn ready_start_failure_closes_descriptor_without_reissuing_uncertain_calls() {
        let handle = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let process = handle(0, HandleType::Process);
        let namespace = handle(1, HandleType::Namespace);
        let clock = handle(2, HandleType::Clock);
        let descriptor = handle(20, HandleType::Buffer);
        for (start_error, yield_error) in [
            (KernelCallError::Kernel(KernelStatus::DeadlineExceeded), None),
            (KernelCallError::NonCanonicalSuccess, None),
            (KernelCallError::Kernel(KernelStatus::ResourceExhausted),
                Some(KernelCallError::Kernel(KernelStatus::ProviderDead))),
        ] {
            let mut page = [0xa5; 4096];
            let mut events = Vec::new();
            let result = report_node_ready_with(process, namespace, clock, 10, &mut page,
                &mut |call| match decode_request(call.call() as u64, call.words()).unwrap() {
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == namespace
                        && cap.control.operation() == shared::namespace::DESCRIBE_GRANT => {
                        events.push("grant");
                        Ok(KernelCallSuccess { words: [1000, 9, 800] })
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == process => {
                        assert_eq!(cap.control.operation(), PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                        events.push("snapshot");
                        Ok(KernelCallSuccess { words: [descriptor.raw(), cap.inline_words[1], 0] })
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == namespace => {
                        assert_eq!(cap.control.operation(), shared::namespace::REPORT_NODE_READY);
                        events.push("start");
                        Err(start_error)
                    }
                    DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                        events.push("yield");
                        Err(yield_error.unwrap())
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == descriptor => {
                        assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                        events.push("close");
                        Ok(KernelCallSuccess { words: [0; 3] })
                    }
                    other => panic!("unexpected Ready call {other:?}"),
                });
            assert_eq!(result, Err(yield_error.unwrap_or(start_error)));
            assert_eq!(events, if yield_error.is_some() {
                vec!["grant", "snapshot", "start", "yield", "close"]
            } else {
                vec!["grant", "snapshot", "start", "close"]
            });
            assert!(page.iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn no_buffer_sink_probe_only_retries_canonical_refusal_before_invocation() {
        let handle = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let process = handle(0, HandleType::Process);
        let clock = handle(1, HandleType::Clock);
        let endpoint = handle(3, HandleType::Endpoint);
        let invocation = handle(32, HandleType::Invocation);
        for case in 0..4 {
            let mut calls = Vec::new();
            let result = raw_call(
                process,
                clock,
                endpoint,
                10,
                Request::ProbeReady,
                &mut |call| {
                    let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                    match decoded {
                        DecodedKernelRequest::CapInvoke(cap) if cap.target == clock => {
                            calls.push("clock");
                            Ok(KernelCallSuccess { words: [100, 1, 0] })
                        }
                        DecodedKernelRequest::CapInvoke(cap) if cap.target == endpoint => {
                            calls.push("start");
                            assert_eq!(cap.descriptor, RawHandle::INVALID);
                            assert_eq!(cap.control.attachment_count(), 0);
                            match case {
                                0 => Err(KernelCallError::Kernel(KernelStatus::WrongState)),
                                1 => Err(KernelCallError::Kernel(KernelStatus::OperationDenied)),
                                2 => Ok(KernelCallSuccess { words: [0; 3] }),
                                _ => Ok(KernelCallSuccess {
                                    words: [invocation.raw(), 0, 0],
                                }),
                            }
                        }
                        DecodedKernelRequest::WaitControl(_) => {
                            calls.push("wait");
                            Err(KernelCallError::Kernel(KernelStatus::WrongState))
                        }
                        DecodedKernelRequest::CapInvoke(cap) if cap.target == invocation => {
                            assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                            calls.push("invocation-close");
                            Ok(KernelCallSuccess { words: [0; 3] })
                        }
                        _ => panic!("unexpected probe transport call: {decoded:?}"),
                    }
                },
            );
            assert_eq!(&calls[..2], ["clock", "start"]);
            match case {
                0 => assert_eq!(
                    result,
                    Err(RawCallError::StartRefused(KernelStatus::WrongState))
                ),
                1 => assert_eq!(
                    result,
                    Err(RawCallError::StartRefused(KernelStatus::OperationDenied))
                ),
                _ => assert_eq!(
                    result,
                    Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess))
                ),
            }
            if case == 3 {
                assert_eq!(&calls[2..], ["wait", "invocation-close"]);
            } else {
                assert_eq!(calls.len(), 2);
            }
        }
    }

    #[test]
    fn only_canonical_pre_start_rejection_with_successful_descriptor_close_is_retryable() {
        let handle = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let process = handle(0, HandleType::Process);
        let clock = handle(1, HandleType::Clock);
        let endpoint = handle(3, HandleType::Endpoint);
        let snapshot = handle(31, HandleType::Buffer);
        let invocation = handle(32, HandleType::Invocation);
        let request = Request::DescribeSession {
            buffer_offset: 0,
            buffer: handle(30, HandleType::Buffer),
        };
        let descriptor_length = request
            .encode_buffer_descriptor(AbsoluteDeadline::new(1, 110))
            .unwrap()
            .len() as u64;
        for (start_ok, close_ok) in [(false, true), (false, false), (true, true)] {
            let mut calls = Vec::new();
            let result = raw_call(process, clock, endpoint, 10, request, &mut |call| {
                let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                match decoded {
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == clock => {
                        calls.push("clock");
                        Ok(KernelCallSuccess { words: [100, 1, 0] })
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == process => {
                        calls.push("snapshot");
                        Ok(KernelCallSuccess {
                            words: [snapshot.raw(), descriptor_length, 0],
                        })
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == endpoint => {
                        calls.push("start");
                        if start_ok {
                            Ok(KernelCallSuccess {
                                words: [invocation.raw(), 0, 0],
                            })
                        } else {
                            Err(KernelCallError::Kernel(KernelStatus::WrongState))
                        }
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == snapshot => {
                        calls.push("snapshot-close");
                        if close_ok {
                            Ok(KernelCallSuccess { words: [0; 3] })
                        } else {
                            Err(KernelCallError::Kernel(KernelStatus::WrongState))
                        }
                    }
                    DecodedKernelRequest::WaitControl(_) => {
                        calls.push("wait");
                        Err(KernelCallError::Kernel(KernelStatus::WrongState))
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == invocation => {
                        assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
                        calls.push("invocation-close");
                        Ok(KernelCallSuccess { words: [0; 3] })
                    }
                    _ => panic!("unexpected transport call: {decoded:?}"),
                }
            });
            if !start_ok && close_ok {
                assert_eq!(
                    result,
                    Err(RawCallError::StartRefused(KernelStatus::WrongState))
                );
                assert_eq!(calls, ["clock", "snapshot", "start", "snapshot-close"]);
            } else {
                assert_eq!(
                    result,
                    Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess))
                );
                if start_ok {
                    assert_eq!(&calls[4..], ["wait", "invocation-close"]);
                }
            }
        }
    }

    #[derive(Clone, Copy)]
    enum RetainedMalformedSuccess {
        Snapshot,
        Start,
        Wait,
        TakeDelivery,
        Envelope,
        RawReply,
        InvocationClose,
    }

    fn freeze_retained_call(call: TrapCall, error: KernelCallError) -> core::convert::Infallible {
        std::panic::panic_any((call, error))
    }

    #[test]
    fn retained_decoder_rejections_freeze_the_exact_call_without_advancing() {
        let handle = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let process = handle(0, HandleType::Process);
        let clock = handle(1, HandleType::Clock);
        let endpoint = handle(3, HandleType::Endpoint);
        let snapshot = handle(31, HandleType::Buffer);
        let invocation = handle(32, HandleType::Invocation);
        let request = Request::DescribeSession {
            buffer_offset: 0,
            buffer: handle(30, HandleType::Buffer),
        };
        let end = AbsoluteDeadline::new(110, 1);
        let descriptor_bytes = request.encode_buffer_descriptor(end).unwrap().len() as u64;
        let envelope_bytes = INVOCATION_RESULT_ENVELOPE_HEADER_BYTES as u64;

        for (fault, expected_events, expected_call, expected_error) in [
            (
                RetainedMalformedSuccess::Snapshot,
                vec!["clock", "snapshot"],
                KernelCall::CapInvoke,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::Start,
                vec!["clock", "snapshot", "start"],
                KernelCall::CapInvoke,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::Wait,
                vec!["clock", "snapshot", "start", "descriptor-close", "wait"],
                KernelCall::WaitControl,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::TakeDelivery,
                vec![
                    "clock",
                    "snapshot",
                    "start",
                    "descriptor-close",
                    "wait",
                    "take",
                ],
                KernelCall::CapInvoke,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::Envelope,
                vec![
                    "clock",
                    "snapshot",
                    "start",
                    "descriptor-close",
                    "wait",
                    "take",
                ],
                KernelCall::CapInvoke,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::RawReply,
                vec![
                    "clock",
                    "snapshot",
                    "start",
                    "descriptor-close",
                    "wait",
                    "take",
                ],
                KernelCall::CapInvoke,
                KernelCallError::NonCanonicalSuccess,
            ),
            (
                RetainedMalformedSuccess::InvocationClose,
                vec![
                    "clock",
                    "snapshot",
                    "start",
                    "descriptor-close",
                    "wait",
                    "take",
                    "invocation-close",
                ],
                KernelCall::CapInvoke,
                KernelCallError::Kernel(KernelStatus::WouldBlock),
            ),
        ] {
            let mut calls = Vec::new();
            let mut executed_calls = Vec::new();
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = raw_call_retained(process, clock, endpoint, 10, request,
                    freeze_retained_call, &mut |call| {
                        executed_calls.push(call);
                        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                        match decoded {
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == clock => {
                                calls.push("clock");
                                Ok(KernelCallSuccess { words: [100, 1, 0] })
                            }
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == process => {
                                calls.push("snapshot");
                                let copied = if matches!(fault, RetainedMalformedSuccess::Snapshot) {
                                    descriptor_bytes + 1
                                } else { descriptor_bytes };
                                Ok(KernelCallSuccess { words: [snapshot.raw(), copied, 0] })
                            }
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == endpoint => {
                                calls.push("start");
                                let words = if matches!(fault, RetainedMalformedSuccess::Start) {
                                    [invocation.raw(), 1, 0]
                                } else { [invocation.raw(), 0, 0] };
                                Ok(KernelCallSuccess { words })
                            }
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == snapshot => {
                                calls.push("descriptor-close");
                                Ok(KernelCallSuccess { words: [0; 3] })
                            }
                            DecodedKernelRequest::WaitControl(_) => {
                                calls.push("wait");
                                let words = if matches!(fault, RetainedMalformedSuccess::Wait) {
                                    [1, 0, 0]
                                } else { [0, 1, pack_wait_observation(0, 0)] };
                                Ok(KernelCallSuccess { words })
                            }
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == invocation
                                && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => {
                                calls.push("take");
                                if matches!(fault, RetainedMalformedSuccess::RawReply | RetainedMalformedSuccess::InvocationClose) {
                                    let envelope = InvocationResultEnvelope {
                                        transport_status: KernelStatus::Success,
                                        provider_status: 0,
                                        delivery_status: KernelStatus::Success,
                                        result_attachment_count: 0,
                                        delivered_attachment_count: 0,
                                        inline_words: if matches!(fault, RetainedMalformedSuccess::RawReply) { [0, 0] }
                                            else { [1, shared::raw_store_service::RAW_STORE_SESSION_OBSERVATION_BYTES as u64] },
                                        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                                    };
                                    let output = unsafe { core::slice::from_raw_parts_mut(
                                        cap.inline_words[0] as *mut u8, envelope_bytes as usize) };
                                    envelope.encode(output).unwrap();
                                }
                                let words = if matches!(fault, RetainedMalformedSuccess::TakeDelivery) {
                                    [0, 1, 0]
                                } else { [envelope_bytes, 0, 0] };
                                Ok(KernelCallSuccess { words })
                            }
                            DecodedKernelRequest::CapInvoke(cap) if cap.target == invocation
                                && cap.control.operation() == META_OPERATION_CLOSE => {
                                calls.push("invocation-close");
                                if matches!(fault, RetainedMalformedSuccess::InvocationClose) {
                                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                                } else { Ok(KernelCallSuccess { words: [0; 3] }) }
                            }
                            _ => panic!("unexpected retained-call probe request: {decoded:?}"),
                        }
                    });
            })).expect_err("malformed success or unknown close must freeze at its exact call");
            let held = panic
                .downcast_ref::<(TrapCall, KernelCallError)>()
                .expect("hold receives the exact original TrapCall and decoder error");
            assert_eq!(held.0, *executed_calls.last().unwrap());
            assert_eq!(held.0.call(), expected_call);
            assert_eq!(held.1, expected_error);
            assert_eq!(
                calls, expected_events,
                "the retained call cannot advance to Close, TakeResult, or another Start"
            );
        }
    }

    #[derive(Clone, Copy)]
    enum BulkStep {
        StartWouldBlock,
        Reply(MmSystemMemoryReply),
        MalformedStart([u64; 3]),
    }

    fn bulk_acquire_script(
        steps: &[BulkStep],
        failure_at: Option<(&'static str, KernelCallError)>,
        delivery_would_block: bool,
    ) -> (
        Result<RawHandle, KernelCallError>,
        Vec<&'static str>,
        usize,
        usize,
    ) {
        let h = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let clock = h(1, HandleType::Clock);
        let endpoint = h(4, HandleType::Endpoint);
        let invocation = h(32, HandleType::Invocation);
        let key = BulkBufferProfileKey::new(0x51).unwrap();
        let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request: MmSystemMemoryRequestId::new(0x35).unwrap(),
            profile_key: key,
        };
        let gva = 0x12000;
        let length = 0x4000;
        let end = AbsoluteDeadline::new(110, 1);
        let mut events = Vec::new();
        let mut next_step = 0usize;
        let mut starts = 0usize;
        let mut clock_calls = 0usize;
        let mut active_reply = None;
        let result =
            acquire_bulk_window(clock, endpoint, 10, 0x35, key, gva, length, &mut |call| {
                let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                let event = match decoded {
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == clock => "clock",
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == endpoint => "start",
                    DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                        "yield"
                    }
                    DecodedKernelRequest::WaitControl(_) => "wait",
                    DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == invocation
                            && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                    {
                        "take"
                    }
                    DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == invocation
                            && cap.control.operation() == META_OPERATION_CLOSE =>
                    {
                        "close"
                    }
                    other => panic!("unexpected MM acquire transport call: {other:?}"),
                };
                events.push(event);
                if event == "clock" {
                    clock_calls += 1;
                }
                if event == "start" {
                    starts += 1;
                }
                if let Some((at, error)) = failure_at {
                    if at == event {
                        return Err(error);
                    }
                }
                match decoded {
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == clock => {
                        assert_eq!(call, TrapCall::clock_now(clock).unwrap());
                        Ok(KernelCallSuccess { words: [100, 1, 0] })
                    }
                    DecodedKernelRequest::CapInvoke(cap) if cap.target == endpoint => {
                        assert_eq!(
                            call,
                            TrapCall::mm_system_memory_invoke_start(
                                endpoint,
                                request,
                                RawHandle::INVALID,
                                end,
                            )
                            .unwrap()
                        );
                        let step = steps[next_step];
                        next_step += 1;
                        match step {
                            BulkStep::StartWouldBlock => {
                                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                            }
                            BulkStep::MalformedStart(words) => Ok(KernelCallSuccess { words }),
                            BulkStep::Reply(reply) => {
                                active_reply = Some(reply);
                                Ok(KernelCallSuccess {
                                    words: [invocation.raw(), 0, 0],
                                })
                            }
                        }
                    }
                    DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                        assert_eq!(call, TrapCall::yield_now());
                        Ok(KernelCallSuccess { words: [0, 0, 0] })
                    }
                    DecodedKernelRequest::WaitControl(wait) => {
                        assert_eq!(wait.deadline, end);
                        assert_eq!(
                            wait.arguments,
                            WaitArguments::One {
                                target: invocation,
                                interests: INVOCATION_TERMINAL,
                                expected: 0,
                            }
                        );
                        Ok(KernelCallSuccess {
                            words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                        })
                    }
                    DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == invocation
                            && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                    {
                        let reply = active_reply.take().unwrap();
                        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                        let count = if let Some(handle) = reply.result_attachment() {
                            attachments[0] = handle;
                            1
                        } else {
                            0
                        };
                        let envelope = InvocationResultEnvelope {
                            transport_status: KernelStatus::Success,
                            provider_status: reply.provider_status() as u32,
                            delivery_status: if delivery_would_block {
                                KernelStatus::WouldBlock
                            } else {
                                KernelStatus::Success
                            },
                            result_attachment_count: if delivery_would_block { 1 } else { count },
                            delivered_attachment_count: if delivery_would_block {
                                0
                            } else {
                                count
                            },
                            inline_words: if delivery_would_block {
                                [0; MAX_INLINE_WORDS as usize]
                            } else {
                                reply.inline_words()
                            },
                            attachments: if delivery_would_block {
                                [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize]
                            } else {
                                attachments
                            },
                        };
                        let out = unsafe {
                            core::slice::from_raw_parts_mut(
                                cap.inline_words[0] as *mut u8,
                                cap.inline_words[1] as usize,
                            )
                        };
                        let n = envelope.encode(out).unwrap();
                        Ok(KernelCallSuccess {
                            words: [n as u64, 0, 0],
                        })
                    }
                    DecodedKernelRequest::CapInvoke(cap)
                        if cap.target == invocation
                            && cap.control.operation() == META_OPERATION_CLOSE =>
                    {
                        Ok(KernelCallSuccess { words: [0, 0, 0] })
                    }
                    _ => unreachable!(),
                }
            });
        (result, events, starts, clock_calls)
    }

    fn successful_bulk_reply() -> MmSystemMemoryReply {
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: RawHandle::new(30, 1, HandleType::Buffer).unwrap(),
            gva: 0x12000,
            length: 0x4000,
        }
    }

    #[test]
    fn shared_bulk_start_retries_are_bounded_and_share_one_request_deadline() {
        let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
        let success = successful_bulk_reply();
        let cases = [
            (
                vec![
                    BulkStep::StartWouldBlock,
                    BulkStep::StartWouldBlock,
                    BulkStep::StartWouldBlock,
                    BulkStep::Reply(success),
                ],
                Ok(RawHandle::new(30, 1, HandleType::Buffer).unwrap()),
            ),
            (
                vec![
                    BulkStep::StartWouldBlock,
                    BulkStep::Reply(pending),
                    BulkStep::StartWouldBlock,
                    BulkStep::Reply(success),
                ],
                Ok(RawHandle::new(30, 1, HandleType::Buffer).unwrap()),
            ),
            (
                vec![BulkStep::StartWouldBlock; 4],
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)),
            ),
            (
                vec![
                    BulkStep::StartWouldBlock,
                    BulkStep::StartWouldBlock,
                    BulkStep::StartWouldBlock,
                    BulkStep::Reply(pending),
                ],
                Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted)),
            ),
            (
                vec![
                    BulkStep::Reply(pending),
                    BulkStep::Reply(pending),
                    BulkStep::Reply(pending),
                    BulkStep::StartWouldBlock,
                ],
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock)),
            ),
        ];
        for (steps, expected) in cases {
            let (result, events, starts, clock_calls) = bulk_acquire_script(&steps, None, false);
            assert_eq!(result, expected);
            assert_eq!(starts, 4);
            assert_eq!(clock_calls, 1);
            assert_eq!(events.iter().filter(|&&e| e == "yield").count(), 3);
            assert_eq!(events.iter().filter(|&&e| e == "start").count(), 4);
            assert!(!events.ends_with(&["yield"]));
            let pending_count = steps
                .iter()
                .filter(|step| {
                    matches!(
                        step,
                        BulkStep::Reply(MmSystemMemoryReply::Failed(
                            MmSystemMemoryProviderStatus::Pending
                        ))
                    )
                })
                .count();
            assert_eq!(events.iter().filter(|&&e| e == "close").count(), pending_count +
                usize::from(steps.iter().any(|step| matches!(step, BulkStep::Reply(r) if r.provider_status() == MmSystemMemoryProviderStatus::Success))));
            assert_eq!(
                events.iter().filter(|&&e| e == "wait").count(),
                events.iter().filter(|&&e| e == "close").count()
            );
            assert_eq!(
                events.iter().filter(|&&e| e == "take").count(),
                events.iter().filter(|&&e| e == "close").count()
            );
        }
    }

    #[test]
    fn shared_bulk_start_retries_only_pre_start_wouldblock_and_reaps_started_calls() {
        let one_success = [BulkStep::Reply(successful_bulk_reply())];
        for error in [
            KernelCallError::Kernel(KernelStatus::OperationDenied),
            KernelCallError::Kernel(KernelStatus::AuditUnavailable),
            KernelCallError::Kernel(KernelStatus::DeadlineExceeded),
            KernelCallError::Kernel(KernelStatus::ClockEpochMismatch),
            KernelCallError::NonCanonicalSuccess,
        ] {
            let (result, events, starts, clocks) =
                bulk_acquire_script(&one_success, Some(("start", error)), false);
            assert_eq!(result, Err(error));
            assert_eq!((starts, clocks), (1, 1));
            assert_eq!(events, ["clock", "start"]);
        }
        let invocation = RawHandle::new(32, 1, HandleType::Invocation).unwrap();
        let (result, events, starts, clocks) = bulk_acquire_script(
            &[BulkStep::MalformedStart([invocation.raw(), 1, 0])],
            None,
            false,
        );
        assert_eq!(result, Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!((starts, clocks), (1, 1));
        assert_eq!(events, ["clock", "start"]);

        let failures = vec![
            (
                "clock",
                vec![one_success[0]],
                vec!["clock"],
                KernelCallError::Kernel(KernelStatus::WouldBlock),
                0,
            ),
            (
                "yield",
                vec![BulkStep::StartWouldBlock, one_success[0]],
                vec!["clock", "start", "yield"],
                KernelCallError::Kernel(KernelStatus::WouldBlock),
                1,
            ),
            (
                "wait",
                vec![one_success[0]],
                vec!["clock", "start", "wait", "close"],
                KernelCallError::NonCanonicalSuccess,
                1,
            ),
            (
                "take",
                vec![one_success[0]],
                vec!["clock", "start", "wait", "take", "close"],
                KernelCallError::NonCanonicalSuccess,
                1,
            ),
            (
                "close",
                vec![one_success[0]],
                vec!["clock", "start", "wait", "take", "close"],
                KernelCallError::NonCanonicalSuccess,
                1,
            ),
        ];
        for (site, steps, expected_events, expected_error, expected_starts) in failures {
            let (result, events, starts, clocks) = bulk_acquire_script(
                &steps,
                Some((site, KernelCallError::Kernel(KernelStatus::WouldBlock))),
                false,
            );
            assert_eq!(result, Err(expected_error));
            assert_eq!(events, expected_events);
            assert_eq!(starts, expected_starts);
            assert_eq!(clocks, 1);
            assert_eq!(
                events.iter().filter(|&&e| e == "close").count(),
                usize::from(site == "wait" || site == "take" || site == "close")
            );
        }

        let (result, events, starts, clocks) = bulk_acquire_script(&one_success, None, true);
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        );
        assert_eq!((starts, clocks), (1, 1));
        assert_eq!(events, ["clock", "start", "wait", "take", "close"]);
    }
}
