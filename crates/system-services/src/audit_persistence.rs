//! Audit-owned batch/Head persistence through the original RawStore protocol. The unique
//! machine domain and synchronous owner-window driver are supplied by Audit Entry.

use crate::boot_invocation;
pub use crate::boot_invocation::RawCallError;
use shared::audit_checkpoint::{self, Batch, Header, Stream, Verifier};
use shared::kernel_abi::{HandleType, RawHandle};
use shared::raw_store::{RawStoreDomainId, RAW_STORE_PAGE_BYTES};
use shared::raw_store_service::{
    audit_batch_physical_floor, RawStoreEndpointRequest as Request, RawStoreServiceReply,
    RawStoreSessionObservation, RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::system_boot::M1_AUDIT_RAW_WINDOW_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Source(RawCallError),
    Batch(audit_checkpoint::Error),
    Input,
    HeadChanged,
    PhysicalCapacity,
}

impl From<RawCallError> for Error {
    fn from(error: RawCallError) -> Self {
        Self::Source(error)
    }
}

/// Obtained only from exact Head recovery or a checked durable Head publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    object_id: [u8; 32],
    sequence: u64,
    header: Header,
}

impl Head {
    pub const fn reference(self) -> ([u8; 32], u64) {
        (self.object_id, self.sequence)
    }

    pub const fn header(self) -> Header {
        self.header
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Recovered {
    pub stream: Stream,
    pub head: Option<Head>,
}

/// Exact prefix whose original durable ObjectPut, exact Head CAS and final Ref agree.
/// Parsing a batch alone cannot construct this value. It does not itself perform an ack.
#[derive(Clone, Copy, Debug)]
pub struct Committed {
    head: Head,
}

impl Committed {
    pub const fn head(self) -> Head {
        self.head
    }

    pub const fn prefix(self) -> Header {
        self.head.header
    }
}

/// Arrange delivered records in creation order and select a closed sub-prefix that fits the
/// immutable batch. This never infers closure from the maximum drained ID: `closed_cut` must
/// come from the original AuditStream ReadProgress. The suffix remains in the caller's spool.
pub fn select_prefix(
    records: &mut [[u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES]],
    acknowledged_cut: u64,
    closed_cut: u64,
) -> Result<Option<(u64, usize)>, Error> {
    if records.len() > audit_checkpoint::MAX_CLOSED_EVENTS as usize || closed_cut < acknowledged_cut
    {
        return Err(Error::Input);
    }
    for bytes in records.iter() {
        let record = shared::audit_record::InvocationAuditRecord::decode(bytes)
            .map_err(|_| Error::Batch(audit_checkpoint::Error::Record))?;
        if record.event_clock_epoch == 0 || record.event_sequence <= acknowledged_cut {
            return Err(Error::Input);
        }
    }
    let sequence = |bytes: &[u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES]| {
        u64::from_le_bytes(bytes[24..32].try_into().unwrap())
    };
    records.sort_unstable_by_key(sequence);
    if records
        .windows(2)
        .any(|pair| sequence(&pair[0]) == sequence(&pair[1]))
    {
        return Err(Error::Input);
    }
    let mut cut = core::cmp::min(
        closed_cut,
        acknowledged_cut
            .checked_add(audit_checkpoint::MAX_CLOSED_EVENTS)
            .unwrap_or(u64::MAX),
    );
    if let Some(excluded) = records.get(audit_checkpoint::MAX_RECORDS) {
        cut = core::cmp::min(cut, sequence(excluded) - 1);
    }
    if cut == acknowledged_cut {
        return Ok(None);
    }
    let count = records.partition_point(|bytes| sequence(bytes) <= cut);
    if count > audit_checkpoint::MAX_RECORDS {
        return Err(Error::Input);
    }
    Ok(Some((cut, count)))
}

/// Original synchronous native transport; authorization comes solely from the signed Audit
/// initial table and RawStore's existing SystemAudit caller row.
#[cfg(any(target_os = "scriptos", test))]
pub fn call_raw(
    request: Request,
    execute: &mut impl FnMut(
        runtime_native::trap::TrapCall,
    ) -> Result<
        runtime_native::trap::KernelCallSuccess,
        runtime_native::trap::KernelCallError,
    >,
) -> Result<RawStoreServiceReply, RawCallError> {
    use shared::system_boot::*;
    let handles = m1_audit_initial_handles();
    let end = boot_invocation::deadline(
        handles[AUDIT_BOOT_CLOCK_SLOT as usize],
        M1_AUDIT_CALL_DEADLINE_TICKS,
        execute,
    )
    .map_err(RawCallError::Kernel)?;
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let result = boot_invocation::raw_call_with_deadline(
            handles[AUDIT_PROCESS_SELF_SLOT as usize],
            handles[AUDIT_BOOT_CLOCK_SLOT as usize],
            handles[M1_AUDIT_RAW_CLIENT_SLOT as usize],
            end,
            M1_AUDIT_CALL_DEADLINE_TICKS,
            request,
            execute,
        );
        match result {
            // Descriptor close succeeded before this canonical, effect-free refusal.
            Err(RawCallError::StartRefused(shared::kernel_abi::KernelStatus::WouldBlock))
                if attempt + 1 < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS =>
            {
                execute(runtime_native::trap::TrapCall::yield_now())
                    .and_then(runtime_native::trap::KernelCallSuccess::expect_empty)
                    .map_err(RawCallError::Kernel)?;
            }
            result => return result,
        }
    }
    Err(RawCallError::StartRefused(
        shared::kernel_abi::KernelStatus::WouldBlock,
    ))
}

/// Recovery owns no sealed persistence prefix. Wait for a proven unstarted Raw call to be
/// admitted within its original end; the collecting callback drains before retry Sleep.
#[cfg(any(target_os = "scriptos", test))]
pub fn call_raw_during_recovery(
    request: Request,
    execute: &mut impl FnMut(runtime_native::trap::TrapCall)
        -> Result<runtime_native::trap::KernelCallSuccess, runtime_native::trap::KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    use shared::system_boot::*;
    let handles = m1_audit_initial_handles();
    let end = boot_invocation::deadline(handles[AUDIT_BOOT_CLOCK_SLOT as usize],
        M1_AUDIT_CALL_DEADLINE_TICKS, execute).map_err(RawCallError::Kernel)?;
    boot_invocation::raw_call_with_admission_wait(
        handles[AUDIT_PROCESS_SELF_SLOT as usize], handles[AUDIT_BOOT_CLOCK_SLOT as usize],
        handles[M1_AUDIT_RAW_CLIENT_SLOT as usize], end, M1_AUDIT_CALL_DEADLINE_TICKS,
        M1_AUDIT_IDLE_TICKS, request, execute,
    )
}

#[cfg(any(target_os = "scriptos", test))]
pub fn acquire_window(
    gva: u64,
    execute: &mut impl FnMut(
        runtime_native::trap::TrapCall,
    ) -> Result<
        runtime_native::trap::KernelCallSuccess,
        runtime_native::trap::KernelCallError,
    >,
) -> Result<RawHandle, runtime_native::trap::KernelCallError> {
    use shared::system_boot::*;
    let handles = m1_audit_initial_handles();
    boot_invocation::acquire_bulk_window(
        handles[AUDIT_BOOT_CLOCK_SLOT as usize],
        handles[M1_AUDIT_MEMORY_CLIENT_SLOT as usize],
        M1_AUDIT_CALL_DEADLINE_TICKS,
        1,
        M1_AUDIT_RAW_PROFILE_KEY,
        gva,
        M1_AUDIT_RAW_WINDOW_BYTES as u64,
        execute,
    )
}

/// Collect on a refused Start's retry Yield/Sleep and while the original Invocation is pending.
/// The refusal flag belongs to this logical request; Raw calls close descriptors before Yield.
/// The caller lends only unused spool records, disjoint from the immutable sealed batch and retained suffix.
/// WaitMany observations never stand in for an Invocation result: the original WaitOne is
/// re-executed only after its terminal predicate is observed. Timeout/cancel/reap remain owned
/// by the original invocation driver.
#[cfg(any(target_os = "scriptos", test))]
pub fn invoke_collecting(
    call: runtime_native::trap::TrapCall,
    tail: &mut [[u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES]],
    drained: &mut usize,
    audit_sequence: &mut u64,
    start_refused: &mut bool,
    execute: &mut impl FnMut(
        runtime_native::trap::TrapCall,
    ) -> Result<
        runtime_native::trap::KernelCallSuccess,
        runtime_native::trap::KernelCallError,
    >,
) -> Result<runtime_native::trap::KernelCallSuccess, runtime_native::trap::KernelCallError> {
    use runtime_native::trap::{
        ControlBufferSnapshot, KernelCallError, KernelCallSuccess, TrapCall, WaitManyResult,
    };
    use shared::kernel_abi::{
        decode_request, CurrentExecutionRequest, DecodedKernelRequest, InvokeMode, KernelStatus,
        WaitArguments, WaitSpec, AUDIT_STREAM_READABLE, INVOCATION_TERMINAL,
    };
    use shared::system_boot::{
        audit_process_self_handle, audit_stream_handle, m1_audit_initial_handles,
        M1_AUDIT_MEMORY_CLIENT_SLOT, M1_AUDIT_RAW_CLIENT_SLOT,
    };
    let decoded = decode_request(call.call() as u64, call.words());
    if let Ok(DecodedKernelRequest::CapInvoke(request)) = decoded {
        if request.control.mode() == InvokeMode::Start {
            *start_refused = false;
            let result = execute(call);
            let handles = m1_audit_initial_handles();
            *start_refused = matches!(
                result,
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            ) && (request.target == handles[M1_AUDIT_MEMORY_CLIENT_SLOT as usize]
                || request.target == handles[M1_AUDIT_RAW_CLIENT_SLOT as usize]);
            return result;
        }
    }
    if matches!(
        decoded,
        Ok(DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield))
            | Ok(DecodedKernelRequest::WaitControl(shared::kernel_abi::WaitControlRequest {
                arguments: WaitArguments::Many { spec_count: 0, .. }, ..
            }))
    ) {
        if core::mem::take(start_refused) {
            drain_tail(tail, drained, execute)?;
        }
        return execute(call);
    }
    let Ok(DecodedKernelRequest::WaitControl(wait)) = decoded else {
        return execute(call);
    };
    let WaitArguments::One {
        target,
        interests: INVOCATION_TERMINAL,
        expected,
    } = wait.arguments
    else {
        return execute(call);
    };
    if target.decode().map(|parts| parts.kind) != Some(HandleType::Invocation) {
        return execute(call);
    }
    let mut invocation_sequence = expected;
    loop {
        drain_tail(tail, drained, execute)?;
        let specs = [
            WaitSpec {
                target,
                interests: INVOCATION_TERMINAL,
                flags: 0,
                expected: invocation_sequence,
                user_key: 0,
            },
            WaitSpec {
                target: audit_stream_handle(),
                interests: AUDIT_STREAM_READABLE,
                flags: 0,
                expected: *audit_sequence,
                user_key: 1,
            },
        ];
        let mut bytes = [0; WaitSpec::BYTE_LEN * 2];
        for (record, spec) in bytes.chunks_exact_mut(WaitSpec::BYTE_LEN).zip(specs) {
            record.copy_from_slice(&spec.to_le_bytes());
        }
        let snapshot = execute(
            TrapCall::snapshot_control_buffer(
                audit_process_self_handle(),
                bytes.as_ptr() as u64,
                bytes.len() as u64,
                wait.deadline,
            )
            .map_err(KernelCallError::Kernel)?,
        )
        .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64))?;
        let observation = TrapCall::wait_many(snapshot.handle(), 2, wait.deadline)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(|result| WaitManyResult::from_call_success(result, 2));
        TrapCall::close_control_buffer(snapshot.handle())
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
        let observation = observation?;
        if observation.user_key() != u64::from(observation.spec_index()) {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        match observation.spec_index() {
            0 if observation.readiness() & !INVOCATION_TERMINAL == 0 => {
                invocation_sequence = observation.readiness_sequence();
                if observation.readiness() == INVOCATION_TERMINAL {
                    return execute(call);
                }
            }
            1 if observation.readiness() & !AUDIT_STREAM_READABLE == 0 => {
                *audit_sequence = observation.readiness_sequence();
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
}

// The unused tail is finite; every completed copyout remains committed even on later error.
#[cfg(any(target_os = "scriptos", test))]
fn drain_tail(
    tail: &mut [[u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES]],
    drained: &mut usize,
    execute: &mut impl FnMut(
        runtime_native::trap::TrapCall,
    ) -> Result<
        runtime_native::trap::KernelCallSuccess,
        runtime_native::trap::KernelCallError,
    >,
) -> Result<(), runtime_native::trap::KernelCallError> {
    use runtime_native::trap::{AuditStreamDrainSuccess, KernelCallError, TrapCall};
    use shared::kernel_abi::KernelStatus;
    use shared::system_boot::audit_stream_handle;
    loop {
        let record = tail
            .get_mut(*drained)
            .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))?;
        match execute(
            TrapCall::audit_stream_drain(audit_stream_handle(), record.as_mut_ptr() as u64)
                .map_err(KernelCallError::Kernel)?,
        )
        .and_then(AuditStreamDrainSuccess::from_call_success)
        {
            Ok(_) => *drained += 1,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) => return Ok(()),
            Err(error) => return Err(error),
        }
    }
}

/// Recover only the last domain-local Head. Orphan objects are not checkpoints; an old
/// stream never grants current RAM credits. New Raw mount sequence creates a new stream.
///
/// # Safety
/// The arguments identify this Audit root's machine-approved domain/workspace/Audit role and current
/// BootGeneration. `owner_page` is the exact live, aligned, exclusive Ordinary MM mapping of
/// `M1_AUDIT_RAW_WINDOW_BYTES` for `buffer`;
/// `call` executes only the original synchronous Raw
/// requests and restores custody on success; errors forbid subsequent page access or replay.
pub unsafe fn recover(
    domain: RawStoreDomainId,
    workspace: u64,
    audit_role: u64,
    boot_generation: u64,
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Recovered, Error> {
    check_window(buffer, owner_page)?;
    let session = unsafe { describe_session(buffer, owner_page, call) }?;
    let stream = Stream {
        store_id: session.store_id(),
        domain: domain.raw(),
        workspace,
        audit_role,
        boot_generation,
        raw_session_sequence: session.session_sequence(),
    };
    if !stream.is_well_formed() {
        return Err(Error::Input);
    }
    let reference = unsafe {
        boot_invocation::raw_read_ref(audit_checkpoint::head_key(), buffer, owner_page, call)
    }?;
    let head = if let Some((object_id, sequence)) = reference {
        if sequence == u64::MAX || sequence > session.anchor_generation() {
            return Err(Error::Input);
        }
        let header = unsafe { read_batch(object_id, buffer, owner_page, call) }?;
        let old = header.stream;
        if old.store_id != stream.store_id
            || old.domain != stream.domain
            || old.workspace != stream.workspace
            || old.audit_role != stream.audit_role
            || old.raw_session_sequence >= stream.raw_session_sequence
            || header
                .previous
                .is_some_and(|(_, previous)| previous >= sequence)
        {
            return Err(Error::Input);
        }
        Some(Head {
            object_id,
            sequence,
            header,
        })
    } else {
        None
    };
    let last = unsafe {
        boot_invocation::raw_read_ref(audit_checkpoint::head_key(), buffer, owner_page, call)
    }?;
    if last != reference {
        return Err(Error::HeadChanged);
    }
    Ok(Recovered { stream, head })
}

/// Observe the current RawStore session before sealing a complete prefix. Non-Audit writes
/// preserve this full-batch floor at every proposed anchor, so a sufficient observation remains
/// sufficient across concurrent non-Audit commits. This does not reserve the Audit creation
/// window or prevent this Audit owner from consuming its own remaining floor later.
///
/// # Safety
/// Same authenticated domain, owner-window and callback contract as `recover`.
pub unsafe fn preseal_session(
    stream: Stream,
    previous: Option<Head>,
    buffer: RawHandle,
    owner_page: *mut u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<RawStoreSessionObservation, Error> {
    check_window(buffer, owner_page)?;
    let session = unsafe { describe_session(buffer, owner_page, call) }?;
    if session.store_id() != stream.store_id
        || session.session_sequence() != stream.raw_session_sequence
        || previous.is_some_and(|head| head.sequence > session.anchor_generation())
    {
        return Err(Error::Input);
    }
    let floor = audit_batch_physical_floor(session.committed_capacity_bytes())
        .ok_or(Error::Input)?;
    if session.remaining_allocatable_bytes() < floor {
        return Err(Error::PhysicalCapacity);
    }
    Ok(session)
}

/// Publish one exact sealed batch. Unknown effects stop this path without a changed ID/base.
/// The lower writer aborts only a canonical Chunk rejection after original custody returns.
///
/// # Safety
/// Same authenticated domain, owner-window and callback contract as `recover`. `record` is private,
/// immutable during every call, and cannot overlap the owner window. `previous` is the last Head
/// recovered/published by this unique Audit owner. `session` is the result of the immediately
/// preceding `preseal_session` call. No owner-page reference may span IPC.
pub unsafe fn persist(
    stream: Stream,
    previous: Option<Head>,
    session: RawStoreSessionObservation,
    record: &[u8],
    buffer: RawHandle,
    owner_page: *mut u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Committed, Error> {
    check_window(buffer, owner_page)?;
    let batch = Batch::parse(record).map_err(Error::Batch)?;
    let header = batch.header();
    let expected = previous.map(Head::reference);
    if header.stream != stream || header.previous != expected {
        return Err(Error::Input);
    }
    match previous {
        Some(previous) if previous.header.stream == stream => {
            if header.base_cut != previous.header.cut {
                return Err(Error::Input);
            }
        }
        Some(previous) => {
            let old = previous.header.stream;
            if header.base_cut != 0
                || old.store_id != stream.store_id
                || old.domain != stream.domain
                || old.workspace != stream.workspace
                || old.audit_role != stream.audit_role
                || old.raw_session_sequence >= stream.raw_session_sequence
            {
                return Err(Error::Input);
            }
        }
        None if header.base_cut != 0 => return Err(Error::Input),
        None => {}
    }
    let object_id = batch.raw_object_id();
    if session.store_id() != stream.store_id
        || session.session_sequence() != stream.raw_session_sequence
        || expected.is_some_and(|(_, sequence)| sequence > session.anchor_generation())
    {
        return Err(Error::Input);
    }
    if unsafe {
        boot_invocation::raw_read_ref(audit_checkpoint::head_key(), buffer, owner_page, call)
    }? != expected
    {
        return Err(Error::HeadChanged);
    }
    let operation = boot_invocation::raw_next_operation(session.anchor_generation())?;
    let commit_anchor = unsafe {
        boot_invocation::raw_put_object(
            operation,
            object_id,
            record,
            buffer,
            owner_page,
            M1_AUDIT_RAW_WINDOW_BYTES,
            call,
        )
    }?;
    let (expected_id, expected_sequence) = expected.unwrap_or(([0; 32], 0));
    let reply = call(Request::CompareExchangeRef {
        operation_id: boot_invocation::raw_next_operation(commit_anchor)?,
        ref_key: boot_invocation::raw_words(audit_checkpoint::head_key()),
        expected_object_id: boot_invocation::raw_words(expected_id),
        expected_ref_sequence: expected_sequence,
        desired_object_id: boot_invocation::raw_words(object_id),
    })?;
    boot_invocation::raw_require_success(reply)?;
    let [anchor, sequence] = reply.inline_words();
    if anchor <= commit_anchor || anchor == u64::MAX || sequence != anchor {
        return Err(Error::Source(RawCallError::Body));
    }
    // Original durable Commit/CAS replies are the publication authority. Complete object
    // readback belongs to recovery and the actual acceptance run: repeating it on every batch
    // creates more audited Raw/Block calls than this finite prefix can refund.
    let last = unsafe {
        boot_invocation::raw_read_ref(audit_checkpoint::head_key(), buffer, owner_page, call)
    }?;
    if last != Some((object_id, sequence)) {
        return Err(Error::HeadChanged);
    }
    Ok(Committed {
        head: Head {
            object_id,
            sequence,
            header,
        },
    })
}

unsafe fn describe_session(
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<RawStoreSessionObservation, Error> {
    let reply = call(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })?;
    boot_invocation::raw_require_success(reply)?;
    let bytes =
        unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
        .filter(|session| reply.matches_session_observation(*session))
        .ok_or(Error::Source(RawCallError::Body))
}

unsafe fn read_batch(
    object_id: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, RawCallError>,
) -> Result<Header, Error> {
    let mut verifier = None;
    let mut total = None;
    let mut offset = 0usize;
    loop {
        let chunk = total.map_or(M1_AUDIT_RAW_WINDOW_BYTES, |total: usize| {
            core::cmp::min(M1_AUDIT_RAW_WINDOW_BYTES, total - offset)
        });
        let reply = call(Request::ReadObjectRange {
            object_id: boot_invocation::raw_words(object_id),
            object_offset: offset as u64,
            requested_bytes: chunk as u64,
            buffer_offset: 0,
            buffer,
        })?;
        boot_invocation::raw_require_success(reply)?;
        let [observed_total, copied] = reply.inline_words();
        let observed_total = usize::try_from(observed_total).map_err(|_| Error::Input)?;
        if observed_total < audit_checkpoint::HEADER_BYTES
            || observed_total > audit_checkpoint::MAX_BYTES
            || total.is_some_and(|total| total != observed_total)
            || copied as usize != core::cmp::min(chunk, observed_total - offset)
        {
            return Err(Error::Source(RawCallError::Body));
        }
        total = Some(observed_total);
        // Exact original return restored the owner mapping. The verifier copies at most one
        // partial record; this borrowed window ends before the next original invocation.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied as usize) };
        let payload = if offset == 0 {
            verifier = Some(
                Verifier::new(
                    bytes[..audit_checkpoint::HEADER_BYTES].try_into().unwrap(),
                    observed_total,
                )
                .map_err(Error::Batch)?,
            );
            &bytes[audit_checkpoint::HEADER_BYTES..]
        } else {
            bytes
        };
        verifier
            .as_mut()
            .unwrap()
            .push(payload)
            .map_err(Error::Batch)?;
        offset += copied as usize;
        if offset == observed_total {
            break;
        }
    }
    let (header, actual_id) = verifier.unwrap().finish().map_err(Error::Batch)?;
    if actual_id != object_id {
        return Err(Error::Source(RawCallError::Body));
    }
    Ok(header)
}

fn check_window(buffer: RawHandle, page: *const u8) -> Result<(), Error> {
    if buffer
        .decode()
        .is_none_or(|parts| parts.kind != HandleType::Buffer)
        || page.is_null()
        || page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(Error::Input);
    }
    Ok(())
}

#[cfg(test)]
#[path = "audit_persistence_tests.rs"]
mod tests;
