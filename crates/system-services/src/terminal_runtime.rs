//! C3 draft. A real Byte consumer with one trusted presentation and a closed login gate.

use crate::boot_invocation;
use runtime_native::trap::{ControlBufferSnapshot, InvocationStartResult, KernelCallError,
    KernelCallSuccess, TrapCall, WaitManyResult};
use shared::{
    byte_stream::{ByteIoOutcomeKind, ByteIoResult, BYTE_SINK_BROKEN, BYTE_SOURCE_EOF, BYTE_SOURCE_READABLE},
    kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle, WaitSpec},
    namespace::{NamespaceStatus, ReportNodeReadyReply, ReportNodeReadyRequest},
    terminal_service::*,
};
use zeroize::Zeroize;

#[cfg(feature = "c4-memory-import")]
#[path = "terminal_interactive.rs"]
mod interactive;
#[cfg(feature = "c4-memory-import")]
pub use interactive::run as run_interactive;

const TRUSTED_BANNER: &[u8] = b"\r\nScriptOS trusted console\r\nInteractive login is not ready. Input is closed.\r\n";

/// The two local-seat presentation flows that may collect credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustedInputMode {
    Enrollment,
    Verify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputCollectorError {
    Busy,
    StaleEpoch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputCollectorReject {
    TooLong,
    InvalidInput,
}

/// Encoded credential input kept in the Terminal's local sensitive memory.
/// It deliberately has no `Debug`, `Clone`, or `Copy` implementation.
pub struct CollectedCredentialInput {
    mode: TrustedInputMode,
    bytes: [u8; shared::credential_service::MAX_INPUT_BYTES],
    length: usize,
}

impl CollectedCredentialInput {
    pub const fn mode(&self) -> TrustedInputMode { self.mode }

    /// The caller may pass this exact prefix to the matching Credential consumer. That
    /// consumer owns the subsequent move/scrub boundary; dropping this value also scrubs it.
    pub fn bytes_mut(&mut self) -> &mut [u8] { &mut self.bytes[..self.length] }
}

impl Drop for CollectedCredentialInput {
    fn drop(&mut self) { self.bytes.zeroize(); self.length = 0; }
}

/// Bounded collector for the one trusted presentation consumer. `epoch` is supplied by the
/// owner of the seat transition; this object neither manufactures seat authority nor opens the
/// interactive gate. The input slice is always scrubbed before `push` returns.
pub struct TrustedInputCollector {
    login: [u8; shared::identity_user_record::MAX_LOGIN_NAME_BYTES],
    password: [u8; shared::credential_record::MAX_PASSWORD_BYTES],
    login_length: usize,
    password_length: usize,
    last_epoch: u64,
    epoch: u64,
    mode: Option<TrustedInputMode>,
    phase: InputPhase,
    skip_lf: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InputPhase { Idle, Login, Password, Discarding }

pub enum InputCollectorEvent {
    Pending,
    Complete(CollectedCredentialInput),
    Cancelled,
    Rejected(InputCollectorReject),
    StaleEpoch,
}

impl TrustedInputCollector {
    pub const fn new() -> Self {
        Self { login: [0; shared::identity_user_record::MAX_LOGIN_NAME_BYTES],
            password: [0; shared::credential_record::MAX_PASSWORD_BYTES],
            login_length: 0, password_length: 0, last_epoch: 0, epoch: 0,
            mode: None, phase: InputPhase::Idle, skip_lf: false }
    }

    /// Start one collector generation. The caller must have selected TrustedPresentation and
    /// drained old seat input before advancing its externally owned epoch.
    pub fn begin(&mut self, mode: TrustedInputMode, epoch: u64) -> Result<(), InputCollectorError> {
        if self.phase != InputPhase::Idle { return Err(InputCollectorError::Busy); }
        if epoch == 0 || epoch <= self.last_epoch { return Err(InputCollectorError::StaleEpoch); }
        self.clear_fields();
        self.mode = Some(mode);
        self.epoch = epoch;
        self.last_epoch = epoch;
        self.phase = InputPhase::Login;
        Ok(())
    }

    /// Feed one raw byte chunk from the original Terminal pump. CR or LF separates fields;
    /// CRLF is one separator. Backspace removes the preceding UTF-8 scalar's bytes, Ctrl-C
    /// cancels, and field bytes otherwise pass through unchanged (no trim/normalization).
    pub fn push(&mut self, epoch: u64, bytes: &mut [u8]) -> InputCollectorEvent {
        if self.phase == InputPhase::Idle || epoch == 0 || epoch != self.epoch {
            bytes.zeroize();
            return InputCollectorEvent::StaleEpoch;
        }
        let mut event = None;
        for byte in bytes.iter().copied() {
            if byte == 0x03 {
                self.clear_attempt();
                event = Some(InputCollectorEvent::Cancelled);
                break;
            }
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' { continue; }
            }
            if byte == b'\r' || byte == b'\n' {
                self.skip_lf = byte == b'\r';
                if let Some(done) = self.separator() {
                    event = Some(done);
                    break;
                }
                continue;
            }
            match self.phase {
                InputPhase::Discarding => continue,
                InputPhase::Login | InputPhase::Password if byte == 0x08 || byte == 0x7f => {
                    self.backspace();
                }
                InputPhase::Login => {
                    if self.login_length == self.login.len() {
                        self.clear_fields();
                        self.phase = InputPhase::Discarding;
                    } else {
                        self.login[self.login_length] = byte;
                        self.login_length += 1;
                    }
                }
                InputPhase::Password => {
                    if self.password_length == self.password.len() {
                        self.clear_fields();
                        self.phase = InputPhase::Discarding;
                    } else {
                        self.password[self.password_length] = byte;
                        self.password_length += 1;
                    }
                }
                InputPhase::Idle => unreachable!(),
            }
        }
        bytes.zeroize();
        event.unwrap_or(InputCollectorEvent::Pending)
    }

    fn separator(&mut self) -> Option<InputCollectorEvent> {
        match self.phase {
            InputPhase::Login => { self.phase = InputPhase::Password; None }
            InputPhase::Password => Some(self.finish()),
            InputPhase::Discarding => {
                self.clear_attempt();
                Some(InputCollectorEvent::Rejected(InputCollectorReject::TooLong))
            }
            InputPhase::Idle => None,
        }
    }

    fn finish(&mut self) -> InputCollectorEvent {
        let mode = self.mode.expect("active collection has a mode");
        let login = core::str::from_utf8(&self.login[..self.login_length]);
        let password = core::str::from_utf8(&self.password[..self.password_length]);
        let mut collected = CollectedCredentialInput { mode,
            bytes: [0; shared::credential_service::MAX_INPUT_BYTES], length: 0 };
        let result = match (login, password) {
            (Ok(login_name), Ok(password)) => shared::credential_service::Input {
                login_name, display_name: None, password,
            }.encode(&mut collected.bytes),
            _ => Err(shared::credential_service::Error::Input),
        };
        self.clear_attempt();
        match result {
            Ok(length) => {
                collected.length = length;
                InputCollectorEvent::Complete(collected)
            }
            Err(_) => {
                collected.bytes.zeroize();
                InputCollectorEvent::Rejected(InputCollectorReject::InvalidInput)
            }
        }
    }

    fn backspace(&mut self) {
        let (field, length) = match self.phase {
            InputPhase::Login => (&mut self.login[..], &mut self.login_length),
            InputPhase::Password => (&mut self.password[..], &mut self.password_length),
            _ => return,
        };
        if *length == 0 { return; }
        *length -= 1;
        while *length > 0 && field[*length] & 0xc0 == 0x80 { *length -= 1; }
        field[*length..].zeroize();
    }

    fn clear_fields(&mut self) {
        self.login.zeroize();
        self.password.zeroize();
        self.login_length = 0;
        self.password_length = 0;
    }

    fn clear_attempt(&mut self) {
        self.clear_fields();
        self.mode = None;
        self.epoch = 0;
        self.phase = InputPhase::Idle;
        self.skip_lf = false;
    }
}

impl Default for TrustedInputCollector { fn default() -> Self { Self::new() } }
impl Drop for TrustedInputCollector { fn drop(&mut self) { self.clear_fields(); } }

pub struct TerminalPump {
    banner_offset: usize,
    input: [u8; TERMINAL_BUFFER_BYTES],
    input_sequence: u64,
    output_sequence: u64,
    input_checked: bool,
}

impl TerminalPump {
    pub const fn new() -> Self {
        Self { banner_offset: 0, input: [0; TERMINAL_BUFFER_BYTES],
            input_sequence: 0, output_sequence: 0, input_checked: false }
    }

    /// One write and one read at most. Partial output remains in its original presentation;
    /// no UART input is echoed, logged, retained as a credential, or offered to a shell.
    pub fn turn(&mut self, execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
        -> Result<bool, KernelCallError> {
        let handles = initial_handles();
        let mut progress = false;
        let pending = &TRUSTED_BANNER[self.banner_offset..];
        if !pending.is_empty() {
            let result = execute(TrapCall::byte_sink_write(handles[4], pending.as_ptr() as u64,
                pending.len() as u64).map_err(KernelCallError::Kernel)?)?;
            let result = ByteIoResult::from_write_words(result.words, pending.len() as u64)
                .ok_or(KernelCallError::NonCanonicalSuccess)?;
            self.output_sequence = result.readiness_sequence;
            match result.kind {
                ByteIoOutcomeKind::Bytes => {
                    self.banner_offset += result.count as usize;
                    progress = true;
                }
                ByteIoOutcomeKind::WouldBlock => {}
                ByteIoOutcomeKind::BrokenStream => return Err(KernelCallError::Kernel(KernelStatus::ProviderDead)),
                _ => return Err(KernelCallError::NonCanonicalSuccess),
            }
        }
        let result = execute(TrapCall::byte_source_read(handles[3], self.input.as_mut_ptr() as u64,
            self.input.len() as u64).map_err(KernelCallError::Kernel)?)?;
        let result = ByteIoResult::from_read_words(result.words, self.input.len() as u64)
            .ok_or(KernelCallError::NonCanonicalSuccess)?;
        self.input_sequence = result.readiness_sequence;
        match result.kind {
            ByteIoOutcomeKind::Bytes => {
                self.input.zeroize();
                self.input_checked = true;
                progress = true;
            }
            ByteIoOutcomeKind::WouldBlock => { self.input.zeroize(); self.input_checked = true; }
            ByteIoOutcomeKind::EndOfFile => return Err(KernelCallError::Kernel(KernelStatus::ProviderDead)),
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
        Ok(progress)
    }

    fn wait_specs(&self) -> ([WaitSpec; 2], usize) {
        let handles = initial_handles();
        let specs = [
            WaitSpec { target: handles[3], interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                expected: self.input_sequence, flags: 0, user_key: 0 },
            // Sequence changes wake a blocked atomic write even while WRITABLE stays true.
            WaitSpec { target: handles[4], interests: BYTE_SINK_BROKEN,
                expected: self.output_sequence, flags: 0, user_key: 1 },
        ];
        (specs, if self.banner_offset == TRUSTED_BANNER.len() { 1 } else { 2 })
    }
}

impl Drop for TerminalPump { fn drop(&mut self) { self.input.zeroize(); } }

fn deadline(execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<AbsoluteDeadline, KernelCallError> {
    boot_invocation::deadline(initial_handles()[2], TERMINAL_CALL_TICKS, execute)
}

fn snapshot(bytes: &[u8], control_page: &mut [u8; 4096], end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<ControlBufferSnapshot, KernelCallError> {
    boot_invocation::snapshot_public_descriptor(initial_handles()[0], bytes, control_page, end, execute)
}

fn close_buffer(buffer: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<(), KernelCallError> {
    execute(TrapCall::close_control_buffer(buffer.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)
}

/// Ordinary service liveness only; this is not an InteractiveGateReady publication.
fn report_node_ready(control_page: &mut [u8; 4096], execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<(), KernelCallError> {
    let end = boot_invocation::namespace_deadline(initial_handles()[1], execute)?;
    let request = ReportNodeReadyRequest::new(initial_handles()[1], end).unwrap();
    let buffer = snapshot(&request.encode_descriptor(), control_page, end, execute)?;
    let start = execute(TrapCall::namespace_report_node_ready_start(initial_handles()[1], request,
        buffer.handle()).map_err(KernelCallError::Kernel)?)
        .and_then(InvocationStartResult::from_call_success);
    close_buffer(buffer, execute)?;
    let invocation = start?.invocation();
    let terminal = boot_invocation::take_terminal(invocation, end, initial_handles()[2], TERMINAL_CALL_TICKS, execute);
    execute(TrapCall::close_invocation(invocation).map_err(KernelCallError::Kernel)?)
        .and_then(KernelCallSuccess::expect_empty)?;
    let reply = ReportNodeReadyReply::decode(&terminal?).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if reply.status() != NamespaceStatus::Ok { return Err(KernelCallError::Kernel(KernelStatus::WrongState)); }
    Ok(())
}

/// Invalid local Input is erased before any new MM work. A typed Credential refusal has
/// completed anonymous cleanup. Other memory/kernel/protocol errors require the same client
/// and process to enter D90; no readable secret or successful enrollment is inferred.
#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnrollmentError {
    Memory(runtime_native::memory::Error),
    Provider(shared::memory_service::MmSystemMemoryProviderStatus),
    Kernel(KernelCallError),
    Wire(shared::credential_service::Error),
}

#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CredentialInputOperation {
    Enroll,
    Verify,
}

#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CredentialInputReply {
    Enrolled(shared::credential_service::Status, [u64; 2]),
    Verified(shared::credential_service::Status, Option<RawHandle>),
}

/// Submit one bounded credential Input using the shared anonymous SystemSecret Move lifecycle.
/// The operation selects only the wire op and its typed terminal decoder.
///
/// # Safety
/// `memory` is the process's sole MM stream bound to this query's deadline. `profile_key`
/// approves its one-page anonymous SystemSecret source and the actual Credential client with
/// WriteTransferred/ConsumeOnAnyTerminal. `input` is the exact Input::encode prefix in exclusive
/// wired Secret scratch, not a revocable window; it is erased on every exit. `control_page` is
/// the original exclusive Ordinary descriptor page. No alias or outstanding transfer may access
/// either scratch. After MM admission, errors require D90 retaining this same memory client.
#[cfg(feature = "c4-memory-import")]
unsafe fn submit_credential_input(
    operation: CredentialInputOperation,
    memory: &mut runtime_native::memory::AnonymousMemory,
    credential: RawHandle,
    profile_key: shared::kernel_abi::BulkBufferProfileKey,
    normal_workspace: u64,
    normal_generation: u32,
    creation_operation: [u8; 32],
    input: &mut [u8],
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<CredentialInputReply, EnrollmentError> {
    use shared::{credential_service as wire, memory_service::{MmAnonymousPageRange,
        MmAnonymousReservationSpec, MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request}};
    let mut retained_reference = None;
    let result = (|| {
        wire::Input::parse(input).map_err(EnrollmentError::Wire)?;
        let end = memory.outer_deadline().ok_or(EnrollmentError::Memory(
            runtime_native::memory::Error::InvalidConfiguration))?;
        let request = Request::ReserveAnonymous {
            request: memory.next_request_id().map_err(EnrollmentError::Memory)?,
            spec: MmAnonymousReservationSpec::new(1, 12).unwrap(),
        };
        let Reply::Reserved { reservation, gva } =
            (unsafe { enrollment_memory_request(memory, request, control_page, execute) })?
        else { unreachable!("AnonymousMemory checks exact reply kind") };
        let range = MmAnonymousPageRange::new(0, 1).unwrap();
        let request = Request::CommitAnonymous {
            request: memory.next_request_id().map_err(EnrollmentError::Memory)?, reservation, range,
        };
        unsafe { enrollment_memory_request(memory, request, control_page, execute) }?;
        let request = Request::AcquireBulkBufferWindow {
            request: memory.next_request_id().map_err(EnrollmentError::Memory)?, profile_key,
        };
        let Reply::BulkBufferWindow { buffer, gva: window_gva, length } =
            (unsafe { enrollment_memory_request(memory, request, control_page, execute) })?
        else { unreachable!("AnonymousMemory checks exact reply kind") };
        if window_gva != gva || length != wire::SECRET_PAGE_BYTES as u64 {
            return Err(EnrollmentError::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        let request = wire::EnrollFirst { creation_operation, normal_workspace,
            normal_generation, payload_bytes: input.len() as u64, secret: buffer };
        let descriptor_bytes = request.encode_descriptor(end).map_err(EnrollmentError::Wire)?;
        {
            let page = unsafe { core::slice::from_raw_parts_mut(gva as *mut u8, wire::SECRET_PAGE_BYTES) };
            page.zeroize();
            page[..input.len()].copy_from_slice(input);
        }
        input.zeroize();
        let descriptor = snapshot(&descriptor_bytes, control_page, end, execute)
            .map_err(EnrollmentError::Kernel)?;
        let operation_id = match operation {
            CredentialInputOperation::Enroll => wire::ENROLL_FIRST,
            CredentialInputOperation::Verify => wire::VERIFY_LOGIN,
        };
        let started = TrapCall::endpoint_invoke_start(credential, operation_id,
            1, [request.payload_bytes, 0], descriptor.handle(), 1, end)
            .map_err(KernelCallError::Kernel).and_then(&mut *execute)
            .and_then(InvocationStartResult::from_call_success);
        let descriptor_closed = close_buffer(descriptor, execute);
        let invocation = started.map_err(EnrollmentError::Kernel)?.invocation();
        let terminal = boot_invocation::take_terminal(invocation, end,
            initial_handles()[2], TERMINAL_CALL_TICKS, execute);
        let invocation_closed = TrapCall::close_invocation(invocation)
            .map_err(KernelCallError::Kernel).and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty);
        let envelope = match terminal {
            Ok(envelope) => envelope,
            Err(error) => {
                if descriptor_closed.is_err() || invocation_closed.is_err() {
                    return Err(EnrollmentError::Kernel(KernelCallError::NonCanonicalSuccess));
                }
                return Err(EnrollmentError::Kernel(error));
            }
        };
        let reply = match operation {
            CredentialInputOperation::Enroll => wire::decode_reply(envelope)
                .map(|(status, words)| CredentialInputReply::Enrolled(status, words)),
            CredentialInputOperation::Verify => wire::decode_verify_reply(envelope)
                .map(|(status, reference)| {
                    retained_reference = reference;
                    CredentialInputReply::Verified(status, reference)
                }),
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(error) => {
                close_delivered_service_references(&envelope, execute)
                    .map_err(EnrollmentError::Kernel)?;
                return Err(EnrollmentError::Wire(error));
            }
        };
        if descriptor_closed.is_err() || invocation_closed.is_err() {
            if operation == CredentialInputOperation::Enroll {
                close_delivered_service_references(&envelope, execute)
                    .map_err(EnrollmentError::Kernel)?;
            }
            return Err(EnrollmentError::Kernel(KernelCallError::NonCanonicalSuccess));
        }
        // The Verify reference remains local until anonymous source reclamation completes.
        let request = Request::DecommitAnonymous {
            request: memory.next_request_id().map_err(EnrollmentError::Memory)?, reservation, range,
        };
        unsafe { enrollment_memory_request(memory, request, control_page, execute) }?;
        let request = Request::ReleaseAnonymous {
            request: memory.next_request_id().map_err(EnrollmentError::Memory)?, reservation,
        };
        unsafe { enrollment_memory_request(memory, request, control_page, execute) }?;
        Ok(reply)
    })();
    input.zeroize();
    if result.is_err() {
        if let Some(reference) = retained_reference.take() {
            execute(TrapCall::close_service_reference(reference)
                .map_err(KernelCallError::Kernel).map_err(EnrollmentError::Kernel)?)
                .and_then(KernelCallSuccess::expect_empty)
                .map_err(EnrollmentError::Kernel)?;
        }
    }
    result
}

/// Submit one bounded UTF-8 enrollment Input. This performs no prompting, echo, Ready publication,
/// session creation or interactive-gate transition.
///
/// # Safety
/// The caller established the original trusted NORMAL tuple and exclusive wired Secret input
/// storage described by `submit_credential_input`.
#[cfg(feature = "c4-memory-import")]
pub unsafe fn submit_enrollment(
    memory: &mut runtime_native::memory::AnonymousMemory,
    credential: RawHandle,
    profile_key: shared::kernel_abi::BulkBufferProfileKey,
    normal_workspace: u64,
    normal_generation: u32,
    creation_operation: [u8; 32],
    input: &mut [u8],
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(shared::credential_service::Status, [u64; 2]), EnrollmentError> {
    match unsafe { submit_credential_input(CredentialInputOperation::Enroll, memory, credential,
        profile_key, normal_workspace, normal_generation, creation_operation, input, control_page, execute) }? {
        CredentialInputReply::Enrolled(status, words) => Ok((status, words)),
        CredentialInputReply::Verified(..) => Err(EnrollmentError::Kernel(KernelCallError::NonCanonicalSuccess)),
    }
}

/// Submit one collected Verify input. A successful result transfers one actual typed
/// SessionReference to the caller; every reference delivered with an invalid or refused reply is
/// closed before an error is returned.
///
/// # Safety
/// The caller established the same NORMAL tuple, creation operation, Credential Endpoint, MM
/// binding and exclusive wired Secret custody required by `submit_enrollment`. `input` is the
/// completed Verify collector result and is scrubbed on every exit.
#[cfg(feature = "c4-memory-import")]
pub unsafe fn submit_verify(
    input: &mut CollectedCredentialInput,
    memory: &mut runtime_native::memory::AnonymousMemory,
    credential: RawHandle,
    profile_key: shared::kernel_abi::BulkBufferProfileKey,
    normal_workspace: u64,
    normal_generation: u32,
    creation_operation: [u8; 32],
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(shared::credential_service::Status, Option<RawHandle>), EnrollmentError> {
    if input.mode() != TrustedInputMode::Verify {
        input.bytes_mut().zeroize();
        return Err(EnrollmentError::Wire(shared::credential_service::Error::Input));
    }
    match unsafe { submit_credential_input(CredentialInputOperation::Verify, memory, credential,
        profile_key, normal_workspace, normal_generation, creation_operation, input.bytes_mut(), control_page, execute) }? {
        CredentialInputReply::Verified(status, reference) => Ok((status, reference)),
        CredentialInputReply::Enrolled(..) => Err(EnrollmentError::Kernel(KernelCallError::NonCanonicalSuccess)),
    }
}

#[cfg(feature = "c4-memory-import")]
fn close_delivered_service_references(
    envelope: &shared::kernel_abi::InvocationResultEnvelope,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    use shared::kernel_abi::HandleType;
    // take_terminal returns only InvocationResultEnvelope::decode output, whose delivered count
    // is canonical and bounded by MAX_HANDLE_ATTACHMENTS.
    let mut first_error = None;
    for reference in envelope.attachments[..envelope.delivered_attachment_count as usize].iter().copied() {
        if reference.decode().is_some_and(|parts| parts.kind == HandleType::ServiceReference) {
            let closed = TrapCall::close_service_reference(reference)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(KernelCallSuccess::expect_empty);
            if let Err(error) = closed {
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Invoke Identity through the machine-bound seat client. The caller retains its borrowed
/// Session/Admission reference and the original activation operation and deadline. A failed or
/// unknown call must leave this attempt through D90; it never implies a successful handoff.
#[cfg(feature = "c4-memory-import")]
pub fn request_workspace_admission(
    request: shared::identity_admission::Request,
    end: AbsoluteDeadline,
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<shared::identity_admission::Reply, KernelCallError> {
    use shared::identity_admission::{Request, EVALUATE, CONSUME};
    let bytes = request.descriptor(end)
        .map_err(|_| KernelCallError::Kernel(KernelStatus::InvalidDescriptor))?;
    let descriptor = snapshot(&bytes[..request.descriptor_bytes()], control_page, end, execute)?;
    let operation = match request {
        Request::Evaluate { .. } => EVALUATE,
        Request::Consume { .. } => CONSUME,
    };
    let started = TrapCall::endpoint_invoke_start(
        initial_handles()[shared::identity_admission::SEAT_CLIENT_SLOT as usize],
        operation, 0, [0; 2], descriptor.handle(), 1, end,
    ).map_err(KernelCallError::Kernel).and_then(&mut *execute)
        .and_then(InvocationStartResult::from_call_success);
    let descriptor_closed = close_buffer(descriptor, execute);
    let invocation = started?.invocation();
    let terminal = boot_invocation::take_terminal(
        invocation, end, initial_handles()[2], TERMINAL_CALL_TICKS, execute);
    let invocation_closed = TrapCall::close_invocation(invocation)
        .map_err(KernelCallError::Kernel).and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    let envelope = terminal?;
    let reply = request.decode_reply(envelope);
    if descriptor_closed.is_err() || invocation_closed.is_err() || reply.is_err() {
        close_delivered_service_references(&envelope, execute)?;
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    reply.map_err(|_| KernelCallError::NonCanonicalSuccess)
}

#[cfg(feature = "c4-memory-import")]
unsafe fn enrollment_memory_request(
    memory: &mut runtime_native::memory::AnonymousMemory,
    request: shared::memory_service::MmSystemMemoryRequest,
    control_page: &mut [u8; 4096],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<shared::memory_service::MmSystemMemoryReply, EnrollmentError> {
    use runtime_native::memory::Progress;
    use shared::kernel_abi::{decode_request, DecodedKernelRequest, HandleType, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER};
    memory.begin(request).map_err(EnrollmentError::Memory)?;
    loop {
        let progress = memory.poll_with(&mut |call| {
            if let Ok(DecodedKernelRequest::CapInvoke(cap)) = decode_request(call.call() as u64, call.words()) {
                if cap.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
                    && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER {
                    // The runtime encoder owns public descriptor bytes on the Secret stack;
                    // the actual Snapshot reads only the original Ordinary console page.
                    let bytes = unsafe { core::slice::from_raw_parts(cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize) };
                    control_page.get_mut(..bytes.len()).ok_or(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))?
                        .copy_from_slice(bytes);
                    let result = TrapCall::snapshot_control_buffer(cap.target, control_page.as_ptr() as u64,
                        bytes.len() as u64, cap.deadline).map_err(KernelCallError::Kernel).and_then(&mut *execute);
                    control_page.zeroize();
                    return result;
                }
            }
            execute(call)
        }).map_err(EnrollmentError::Memory)?;
        if let Progress::Completed { reply, .. } = progress {
            return match reply {
                shared::memory_service::MmSystemMemoryReply::Failed(status) => Err(EnrollmentError::Provider(status)),
                reply => Ok(reply),
            };
        }
    }
}

pub fn run(control_page: &mut [u8; 4096], execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>)
    -> Result<(), KernelCallError> {
    let mut pump = TerminalPump::new();
    let mut ready_reported = false;
    loop {
        let progress = pump.turn(execute)?;
        if !ready_reported && pump.input_checked && pump.banner_offset == TRUSTED_BANNER.len() {
            report_node_ready(control_page, execute)?;
            ready_reported = true;
        }
        if progress {
            execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            continue;
        }
        let (specs, count) = pump.wait_specs();
        let mut bytes = [0; WaitSpec::BYTE_LEN * 2];
        for (index, spec) in specs[..count].iter().enumerate() {
            bytes[index * WaitSpec::BYTE_LEN..(index + 1) * WaitSpec::BYTE_LEN]
                .copy_from_slice(&spec.to_le_bytes());
        }
        let end = deadline(execute)?;
        let buffer = snapshot(&bytes[..count * WaitSpec::BYTE_LEN], control_page, end, execute)?;
        let waited = execute(TrapCall::wait_many(buffer.handle(), count as u8, end)
            .map_err(KernelCallError::Kernel)?)
            .and_then(|result| WaitManyResult::from_call_success(result, count as u8));
        close_buffer(buffer, execute)?;
        match waited {
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)) => {}
            Err(error) => return Err(error),
            Ok(observation) => match (observation.spec_index(), observation.user_key()) {
                (0, 0) => {
                    if observation.readiness() & BYTE_SOURCE_EOF != 0 {
                        return Err(KernelCallError::Kernel(KernelStatus::ProviderDead));
                    }
                    pump.input_sequence = observation.readiness_sequence();
                }
                (1, 1) if count == 2 => {
                    if observation.readiness() & BYTE_SINK_BROKEN != 0 {
                        return Err(KernelCallError::Kernel(KernelStatus::ProviderDead));
                    }
                    pump.output_sequence = observation.readiness_sequence();
                }
                _ => return Err(KernelCallError::NonCanonicalSuccess),
            },
        }
    }
}

#[cfg(all(test, feature = "c4-memory-import"))]
#[path = "terminal_enrollment_tests.rs"]
mod enrollment_tests;


#[cfg(test)]
mod trusted_input_collector_tests {
    use super::*;
    use shared::credential_service as credential;

    #[test]
    fn collector_preserves_input_and_rejects_old_epoch_then_scrubs_cancel() {
        let mut collector = TrustedInputCollector::new();
        collector.begin(TrustedInputMode::Enrollment, 4).unwrap();

        let mut stale = b"wrong".to_vec();
        assert!(matches!(collector.push(3, &mut stale), InputCollectorEvent::StaleEpoch));
        assert!(stale.iter().all(|byte| *byte == 0));
        assert_eq!(collector.login_length, 0);

        let mut login = "ali ce".as_bytes().to_vec();
        assert!(matches!(collector.push(4, &mut login), InputCollectorEvent::Pending));
        assert!(login.iter().all(|byte| *byte == 0));
        let mut separator = b"\r\n".to_vec();
        assert!(matches!(collector.push(4, &mut separator), InputCollectorEvent::Pending));
        let mut password = "exact 密码 phrase".as_bytes().to_vec();
        password.push(b'\r');
        let InputCollectorEvent::Complete(mut input) = collector.push(4, &mut password) else {
            panic!("second field delimiter completes Input")
        };
        assert!(password.iter().all(|byte| *byte == 0));
        assert_eq!(input.mode(), TrustedInputMode::Enrollment);
        let parsed = credential::Input::parse(input.bytes_mut()).unwrap();
        assert_eq!(parsed.login_name, "ali ce");
        assert_eq!(parsed.display_name, None);
        assert_eq!(parsed.password, "exact 密码 phrase");
        assert_eq!(collector.phase, InputPhase::Idle);
        assert!(collector.login.iter().all(|byte| *byte == 0));
        assert!(collector.password.iter().all(|byte| *byte == 0));
        drop(input);

        collector.begin(TrustedInputMode::Verify, 5).unwrap();
        let mut partial = b"alice".to_vec();
        collector.push(5, &mut partial);
        let mut cancel = [0x03];
        assert!(matches!(collector.push(5, &mut cancel), InputCollectorEvent::Cancelled));
        assert_eq!(collector.phase, InputPhase::Idle);
        assert!(collector.login.iter().all(|byte| *byte == 0));
        assert!(collector.password.iter().all(|byte| *byte == 0));
        assert!(matches!(collector.begin(TrustedInputMode::Enrollment, 5), Err(InputCollectorError::StaleEpoch)));
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn verify_reply_requires_one_typed_reference_and_closes_malformed_delivery() {
        use shared::kernel_abi::{HandleType, InvocationResultEnvelope, KernelStatus, RawHandle,
            MAX_HANDLE_ATTACHMENTS};
        let reference = RawHandle::new(70, 3, HandleType::ServiceReference).unwrap();
        let mut valid = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: credential::Status::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 1,
            delivered_attachment_count: 1,
            inline_words: [0; 2],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        valid.attachments[0] = reference;
        assert_eq!(credential::decode_verify_reply(valid),
            Ok((credential::Status::Success, Some(reference))));

        // A success-shaped delivery with forbidden inline claims is rejected, but its actual
        // delivered ServiceReference is still closed exactly once before the caller sees error.
        let malformed = InvocationResultEnvelope { inline_words: [99, 0], ..valid };
        assert!(credential::decode_verify_reply(malformed).is_err());
        let mut closed = 0;
        let mut execute = |call: TrapCall| {
            let request = shared::kernel_abi::decode_request(call.call() as u64, call.words()).unwrap();
            let shared::kernel_abi::DecodedKernelRequest::CapInvoke(cap) = request else {
                panic!("reference cleanup uses one typed Close")
            };
            assert_eq!(cap.target, reference);
            assert_eq!(cap.control.operation(), shared::kernel_abi::META_OPERATION_CLOSE);
            closed += 1;
            Ok(KernelCallSuccess { words: [0; 3] })
        };
        close_delivered_service_references(&malformed, &mut execute).unwrap();
        assert_eq!(closed, 1);
    }
}
