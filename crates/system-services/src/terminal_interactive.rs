//! Trusted login and the ordinary Terminal provider share the original single seat.
use super::*;
use crate::terminal_session::Seat;
use runtime_native::{
    memory::AnonymousMemory,
    trap::{self, BufferLocalWindowObservation, EndpointReceiveDelivery},
};
use shared::{
    credential_service as credential, identity_admission as admission,
    kernel_abi::{
        HandleType, ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind,
        RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
    },
};

const PROMPT: &[u8] = b"\r\n[ScriptOS trusted console]\r\nType enroll or login: ";

fn write(
    mut bytes: &[u8],
    page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    while !bytes.is_empty() {
        let r = execute(
            TrapCall::byte_sink_write(
                initial_handles()[4],
                bytes.as_ptr() as u64,
                bytes.len() as u64,
            )
            .map_err(KernelCallError::Kernel)?,
        )?;
        let r = ByteIoResult::from_write_words(r.words, bytes.len() as u64)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        match r.kind {
            ByteIoOutcomeKind::Bytes if r.count != 0 => bytes = &bytes[r.count as usize..],
            ByteIoOutcomeKind::WouldBlock => {
                let _ = wait(
                    &[WaitSpec {
                        target: initial_handles()[4],
                        interests: shared::byte_stream::BYTE_SINK_BROKEN,
                        expected: r.readiness_sequence,
                        flags: 0,
                        user_key: 0,
                    }],
                    page,
                    execute,
                )?;
            }
            ByteIoOutcomeKind::BrokenStream => {
                return Err(KernelCallError::Kernel(KernelStatus::ProviderDead))
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Ok(())
}
fn wait(
    specs: &[WaitSpec],
    page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<WaitManyResult>, KernelCallError> {
    let mut bytes = [0; 2 * WaitSpec::BYTE_LEN];
    for (out, spec) in bytes.chunks_exact_mut(WaitSpec::BYTE_LEN).zip(specs) {
        out.copy_from_slice(&spec.to_le_bytes());
    }
    let end = deadline(execute)?;
    let b = snapshot(
        &bytes[..specs.len() * WaitSpec::BYTE_LEN],
        page,
        end,
        execute,
    )?;
    let r = execute(
        TrapCall::wait_many(b.handle(), specs.len() as u8, end).map_err(KernelCallError::Kernel)?,
    )
    .and_then(|r| WaitManyResult::from_call_success(r, specs.len() as u8));
    close_buffer(b, execute)?;
    match r {
        Ok(observation) => Ok(Some(observation)),
        Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => Ok(None),
        Err(e) => Err(e),
    }
}
fn discard_uart(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    loop {
        let mut bytes = [0; TERMINAL_BUFFER_BYTES];
        let r = execute(
            TrapCall::byte_source_read(
                initial_handles()[3],
                bytes.as_mut_ptr() as u64,
                bytes.len() as u64,
            )
            .map_err(KernelCallError::Kernel)?,
        )?;
        bytes.zeroize();
        match ByteIoResult::from_read_words(r.words, bytes.len() as u64)
            .ok_or(KernelCallError::NonCanonicalSuccess)?
            .kind
        {
            ByteIoOutcomeKind::Bytes => {}
            ByteIoOutcomeKind::WouldBlock => return Ok(()),
            _ => return Err(KernelCallError::Kernel(KernelStatus::ProviderDead)),
        }
    }
}

/// All provider callers are the protected, machine-approved NORMAL Assembler. The peer kernel
/// joins this actual Endpoint, the signed export and the original request before Receive/Reply.
fn serve(
    seat: &mut Seat,
    normal: shared::kernel_abi::ProcessNormalWorkspaceObservation,
    page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<bool, KernelCallError> {
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let end = deadline(execute)?;
    let delivery = match execute(
        TrapCall::endpoint_receive(
            initial_handles()[8],
            bytes.as_mut_ptr() as u64,
            bytes.len() as u64,
            end,
        )
        .map_err(KernelCallError::Kernel)?,
    )
    .and_then(EndpointReceiveDelivery::from_call_success)
    {
        Ok(r) => r,
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => return Ok(false),
        Err(e) => return Err(e),
    };
    let reply = delivery
        .reply()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let envelope = ReceivedInvocationEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let parsed = Request::from_words(
        envelope.operation,
        envelope.inline_count,
        envelope.inline_words,
        envelope.descriptor_word_count,
        &envelope.descriptor_words[..envelope.descriptor_word_count as usize],
    );
    let mut status = Status::Denied;
    let mut words = [0; 2];
    if envelope.expects_reply
        && !envelope.delegated
        && envelope.origin == envelope.current_sender
        && envelope.origin.subject_kind == ReceivedSubjectKind::BootRoot
        && envelope.origin.issuer_kind == ReceivedIssuerKind::BootServiceSet
        && envelope.origin.workspace_id == normal.workspace_id()
        && envelope.origin.workspace_generation == normal.workspace_generation()
        && envelope.interface_revision == INTERFACE_REVISION
    {
        if let Some(request) = parsed {
            let buffered = matches!(
                request,
                Request::ReadInput { .. } | Request::WriteOutput { .. }
            );
            let result = if envelope.attachment_count != if buffered { 1 } else { 0 } {
                Err(Status::Denied)
            } else if buffered {
                let observed = execute(
                    TrapCall::buffer_describe_peer_local_window(
                        envelope.attachments[0],
                        page.as_mut_ptr() as u64,
                        page.len() as u64,
                        envelope.deadline,
                    )
                    .map_err(KernelCallError::Kernel)?,
                )
                .and_then(BufferLocalWindowObservation::from_call_success)?
                .get();
                let offset = envelope.descriptor_words[3];
                let count = envelope.descriptor_words[2];
                if observed.gva() != page.as_ptr() as u64
                    || offset
                        .checked_add(count)
                        .is_none_or(|end| end > observed.length())
                {
                    return Err(KernelCallError::NonCanonicalSuccess);
                }
                let data = &mut page[offset as usize..(offset + count) as usize];
                match request {
                    Request::ReadInput {
                        session_id,
                        session_epoch,
                        ..
                    } => seat
                        .read(session_id, session_epoch, data)
                        .map(|n| [0, n as u64]),
                    Request::WriteOutput {
                        session_id,
                        session_epoch,
                        ..
                    } => {
                        if let Err(e) = seat.check_attached(session_id, session_epoch) {
                            Err(e)
                        } else {
                            // Ordinary presentation cannot emit terminal controls, clipboard or
                            // cursor escapes into the following trusted login presentation.
                            for byte in data.iter_mut() {
                                if *byte < 32 && !matches!(*byte, b'\r' | b'\n' | b'\t')
                                    || *byte == 127
                                {
                                    *byte = b'?';
                                }
                            }
                            let r = execute(
                                TrapCall::byte_sink_write(
                                    initial_handles()[4],
                                    data.as_ptr() as u64,
                                    data.len() as u64,
                                )
                                .map_err(KernelCallError::Kernel)?,
                            )?;
                            let r = ByteIoResult::from_write_words(r.words, data.len() as u64)
                                .ok_or(KernelCallError::NonCanonicalSuccess)?;
                            match r.kind {
                                ByteIoOutcomeKind::Bytes => Ok([0, r.count]),
                                ByteIoOutcomeKind::WouldBlock => Err(Status::WouldBlock),
                                _ => {
                                    return Err(KernelCallError::Kernel(KernelStatus::ProviderDead))
                                }
                            }
                        }
                    }
                    _ => unreachable!(),
                }
            } else {
                if let Request::Attach {
                    session_id,
                    session_epoch,
                    ..
                } = request
                {
                    if seat.check_attached(session_id, session_epoch) == Err(Status::NotAttached) {
                        discard_uart(execute)?;
                    }
                }
                seat.control(request)
            };
            match result {
                Ok(w) => {
                    words = w;
                    status = Status::Success;
                }
                Err(s) => status = s,
            }
        }
    }
    execute(
        TrapCall::reply_commit(reply, status as u32, words, RawHandle::INVALID, 0)
            .map_err(KernelCallError::Kernel)?,
    )
    .and_then(KernelCallSuccess::expect_empty)?;
    Ok(true)
}

// Yield can be refused before an address-space switch while MM has a live mutation.
// The event loop keeps its current state and observes the same gate on its next turn.
fn yield_now(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    match execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty) {
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => Ok(()),
        result => result,
    }
}

/// Read only the current protected pair and its actual acknowledged boot cursors.
fn interactive_gate_ready(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<bool, KernelCallError> {
    let end = deadline(execute)?;
    match execute(TrapCall::process_observe_interactive_gate(initial_handles()[0], end)
        .map_err(KernelCallError::Kernel)?) {
        Ok(result) => shared::kernel_abi::InteractiveGateObservation::from_result_words(result.words)
            .map(|_| true).ok_or(KernelCallError::NonCanonicalSuccess),
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => Ok(false),
        Err(error) => Err(error),
    }
}

fn operation(
    normal: shared::kernel_abi::ProcessNormalWorkspaceObservation,
    epoch: u64,
    ticks: u64,
) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS trusted seat activation v1\0");
    h.update(&normal.workspace_id().to_le_bytes());
    h.update(&normal.workspace_generation().to_le_bytes());
    h.update(&epoch.to_le_bytes());
    h.update(&ticks.to_le_bytes());
    *h.finalize().as_bytes()
}
fn close_reference(
    reference: RawHandle,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    execute(TrapCall::close_service_reference(reference).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
}
fn auth_error(error: EnrollmentError) -> KernelCallError {
    match error {
        EnrollmentError::Kernel(e) => e,
        EnrollmentError::Memory(
            runtime_native::memory::Error::Kernel(e)
            | runtime_native::memory::Error::DescriptorClose(e),
        ) => e,
        _ => KernelCallError::NonCanonicalSuccess,
    }
}

pub fn run(
    page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let h = initial_handles();
    let normal = loop {
        let end = deadline(execute)?;
        match execute(
            TrapCall::process_observe_normal_workspace(h[0], end)
                .map_err(KernelCallError::Kernel)?,
        )
        .and_then(trap::process_normal_workspace_from_call_success)
        {
            Ok(n) => break n,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => {
                yield_now(execute)?;
            }
            Err(e) => return Err(e),
        }
    };
    let mut memory = AnonymousMemory::new(
        h[0],
        h[2],
        h[5],
        0,
        shared::system_boot::CREDENTIAL_CALL_DEADLINE_TICKS,
        shared::system_boot::CREDENTIAL_CALL_DEADLINE_TICKS,
    )
    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    discard_uart(execute)?;
    report_node_ready(page, execute)?;
    // The Ready trigger has returned before this observation. It cannot remain a Pending
    // hole inside the boot cut the original Assembler fixes after its Reply commit.
    while !interactive_gate_ready(execute)? {
        yield_now(execute)?;
    }
    discard_uart(execute)?;
    write(PROMPT, page, execute)?;
    let mut seat = Seat::new();
    let mut collector = TrustedInputCollector::new();
    let mut command = [0; 8];
    let mut command_len = 0;
    let mut collecting = false;
    let mut skip_lf = false;
    let mut activation = 0u64;
    let mut session_reference = None;
    let mut input_sequence = 0;
    let mut endpoint_sequence = 0;
    loop {
        let was_idle = seat.is_idle();
        let mut progress = serve(&mut seat, normal, page, execute)?;
        if !was_idle && seat.is_idle() {
            if let Some(reference) = session_reference.take() {
                close_reference(reference, execute)?;
            }
            discard_uart(execute)?;
            collector.clear_attempt();
            collecting = false;
            command.zeroize();
            command_len = 0;
            skip_lf = false;
            write(PROMPT, page, execute)?;
        }
        if seat.is_idle() && !interactive_gate_ready(execute)? {
            collector.clear_attempt();
            collecting = false;
            command.zeroize();
            command_len = 0;
            discard_uart(execute)?;
            yield_now(execute)?;
            continue;
        }
        if seat.is_idle() || seat.attached() && seat.input_credit() != 0 || !seat.attached() {
            let mut byte = [0];
            let result = execute(
                TrapCall::byte_source_read(h[3], byte.as_mut_ptr() as u64, 1)
                    .map_err(KernelCallError::Kernel)?,
            )?;
            let result = ByteIoResult::from_read_words(result.words, 1)
                .ok_or(KernelCallError::NonCanonicalSuccess)?;
            input_sequence = result.readiness_sequence;
            match result.kind {
                ByteIoOutcomeKind::WouldBlock => {}
                ByteIoOutcomeKind::Bytes if result.count == 1 => {
                    progress = true;
                    if seat.attached() {
                        let epoch = seat.input_epoch();
                        seat.collect(epoch, &mut byte);
                    } else if !seat.is_idle() {
                        byte.zeroize();
                    } else if collecting {
                        let carriage_return = byte[0] == b'\r';
                        let previous = collector.phase;
                        match collector.push(activation, &mut byte) {
                            InputCollectorEvent::Pending
                                if previous == InputPhase::Login
                                    && collector.phase == InputPhase::Password =>
                            {
                                write(b"\r\nPassword: ", page, execute)?
                            }
                            InputCollectorEvent::Complete(mut input) => {
                                collecting = false;
                                skip_lf = carriage_return;
                                let now = execute(
                                    TrapCall::clock_now(h[2]).map_err(KernelCallError::Kernel)?,
                                )
                                .and_then(trap::BootMonotonicInstant::from_call_success)?;
                                let end = now
                                    .checked_add_ticks(
                                        shared::system_boot::CREDENTIAL_CALL_DEADLINE_TICKS,
                                    )
                                    .ok_or(KernelCallError::Kernel(
                                        KernelStatus::ResourceExhausted,
                                    ))?;
                                memory
                                    .set_outer_deadline(Some(end))
                                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                                let op = operation(normal, activation, now.ticks());
                                let verified = if input.mode() == TrustedInputMode::Enrollment {
                                    let r = unsafe {
                                        submit_enrollment(
                                            &mut memory,
                                            h[6],
                                            shared::kernel_abi::BulkBufferProfileKey::new(1)
                                                .unwrap(),
                                            normal.workspace_id(),
                                            normal.workspace_generation(),
                                            op,
                                            input.bytes_mut(),
                                            page,
                                            execute,
                                        )
                                    }
                                    .map_err(auth_error)?;
                                    if r.0 == credential::Status::Success {
                                        write(
                                            b"\r\nEnrollment complete. Use login.\r\n",
                                            page,
                                            execute,
                                        )?;
                                    } else {
                                        write(b"\r\nEnrollment refused.\r\n", page, execute)?;
                                    }
                                    None
                                } else {
                                    let (status, reference) = unsafe {
                                        submit_verify(
                                            &mut input,
                                            &mut memory,
                                            h[6],
                                            shared::kernel_abi::BulkBufferProfileKey::new(1)
                                                .unwrap(),
                                            normal.workspace_id(),
                                            normal.workspace_generation(),
                                            op,
                                            page,
                                            execute,
                                        )
                                    }
                                    .map_err(auth_error)?;
                                    if status != credential::Status::Success {
                                        write(b"\r\nLogin refused.\r\n", page, execute)?;
                                    }
                                    reference
                                };
                                memory
                                    .set_outer_deadline(None)
                                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                                if let Some(reference) = verified {
                                    match request_workspace_admission(
                                        admission::Request::Evaluate {
                                            operation: op,
                                            normal_workspace: normal.workspace_id(),
                                            normal_generation: normal.workspace_generation(),
                                            session: reference,
                                        },
                                        end,
                                        page,
                                        execute,
                                    )? {
                                        admission::Reply::Evaluated(admitted) => {
                                            let consumed = request_workspace_admission(
                                                admission::Request::Consume {
                                                    operation: op,
                                                    admission: admitted,
                                                },
                                                end,
                                                page,
                                                execute,
                                            );
                                            close_reference(admitted, execute)?;
                                            if let admission::Reply::Consumed(key) = consumed? {
                                                seat.pending_admission(key).map_err(|_| {
                                                    KernelCallError::NonCanonicalSuccess
                                                })?;
                                                session_reference = Some(reference);
                                                discard_uart(execute)?;
                                                write(
                                                    b"\r\nPreparing user session...\r\n",
                                                    page,
                                                    execute,
                                                )?;
                                            } else {
                                                close_reference(reference, execute)?;
                                                write(
                                                    b"\r\nAdmission refused.\r\n",
                                                    page,
                                                    execute,
                                                )?;
                                            }
                                        }
                                        _ => {
                                            close_reference(reference, execute)?;
                                            write(b"\r\nAdmission refused.\r\n", page, execute)?;
                                        }
                                    }
                                }
                                if seat.is_idle() {
                                    write(PROMPT, page, execute)?;
                                }
                            }
                            InputCollectorEvent::Cancelled | InputCollectorEvent::Rejected(_) => {
                                collecting = false;
                                write(b"\r\nInput cancelled.\r\n", page, execute)?;
                                write(PROMPT, page, execute)?;
                            }
                            _ => {}
                        }
                    } else {
                        let b = byte[0];
                        byte.zeroize();
                        if skip_lf && b == b'\n' {
                            skip_lf = false;
                            continue;
                        }
                        skip_lf = b == b'\r';
                        if matches!(b, b'\r' | b'\n') {
                            let mode = match &command[..command_len] {
                                b"enroll" => Some(TrustedInputMode::Enrollment),
                                b"login" => Some(TrustedInputMode::Verify),
                                _ => None,
                            };
                            command.zeroize();
                            command_len = 0;
                            if let Some(mode) = mode {
                                activation = activation.checked_add(1).ok_or(
                                    KernelCallError::Kernel(KernelStatus::ResourceExhausted),
                                )?;
                                collector
                                    .begin(mode, activation)
                                    .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
                                collector.skip_lf = skip_lf;
                                skip_lf = false;
                                collecting = true;
                                write(b"\r\nUser: ", page, execute)?;
                            } else {
                                write(PROMPT, page, execute)?;
                            }
                        } else if b == 3 {
                            command.zeroize();
                            command_len = 0;
                            write(PROMPT, page, execute)?;
                        } else if matches!(b, 8 | 127) {
                            command_len = command_len.saturating_sub(1);
                            command[command_len] = 0;
                        } else if command_len < command.len() {
                            command[command_len] = b;
                            command_len += 1;
                        }
                    }
                }
                _ => return Err(KernelCallError::Kernel(KernelStatus::ProviderDead)),
            }
        }
        if progress {
            continue;
        }
        let specs = [
            WaitSpec {
                target: h[8],
                interests: shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                expected: endpoint_sequence,
                flags: 0,
                user_key: 0,
            },
            WaitSpec {
                target: h[3],
                interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                expected: input_sequence,
                flags: 0,
                user_key: 1,
            },
        ];
        if let Some(observation) = wait(
            &specs[..if seat.attached() && seat.input_credit() == 0 {
                1
            } else {
                2
            }],
            page,
            execute,
        )? {
            match observation.user_key() {
                0 => endpoint_sequence = observation.readiness_sequence(),
                1 => input_sequence = observation.readiness_sequence(),
                _ => return Err(KernelCallError::NonCanonicalSuccess),
            }
        }
    }
}
