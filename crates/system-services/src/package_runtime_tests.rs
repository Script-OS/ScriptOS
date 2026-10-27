extern crate std;
use super::*;

#[cfg(feature = "c4-memory-import")]
pub(crate) fn source_binding_for_test(
    store: [u8; 32],
    object: &crate::package_raw::VerifiedPackageObject,
) -> shared::sealed_object::ContentBinding {
    super::source_content_binding(store, object).unwrap()
}

#[cfg(feature = "c4-memory-import")]
use crate::bootstrap_heap::allocate_zeroed_with;
use crate::package_catalog::{self, CallerPolicy, VerifiedCatalog};
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::kernel_abi::*;
use shared::package_catalog_service as service;
use shared::package_record;
use shared::startup_abi::{
    StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
    STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC,
    STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES,
    STARTUP_PROVISIONING_KIND_ASSEMBLER, STARTUP_PROVISIONING_KIND_PACKAGE,
};
use std::{vec, vec::Vec};

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}

fn acquire(
    replies: &[MmSystemMemoryReply],
    close_failure: bool,
) -> (Result<RawHandle, KernelCallError>, Vec<&'static str>) {
    acquire_script(replies, close_failure, |_, _| None)
}

fn acquire_script(
    replies: &[MmSystemMemoryReply],
    close_failure: bool,
    mut override_call: impl FnMut(&str, TrapCall) -> Option<Result<KernelCallSuccess, KernelCallError>>,
) -> (Result<RawHandle, KernelCallError>, Vec<&'static str>) {
    let initial = package_initial_handles();
    let invocation = handle(32, HandleType::Invocation);
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: PACKAGE_RAW_READ_PROFILE_KEY,
    };
    let end = AbsoluteDeadline::new(100 + PACKAGE_CALL_DEADLINE_TICKS, 1);
    let mut completed = 0;
    let mut events = Vec::new();
    let result = acquire_with(0x10000, &mut |call| match decode_request(
        call.call() as u64,
        call.words(),
    )
    .unwrap()
    {
        DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
            events.push("yield");
            if let Some(result) = override_call("yield", call) {
                return result;
            }
            Ok(KernelCallSuccess { words: [0, 0, 0] })
        }
        DecodedKernelRequest::WaitControl(wait) => {
            assert_eq!(wait.deadline, end);
            assert_eq!(
                wait.arguments,
                WaitArguments::One {
                    target: invocation,
                    interests: INVOCATION_TERMINAL,
                    expected: 0
                }
            );
            events.push("wait");
            if let Some(result) = override_call("wait", call) {
                return result;
            }
            Ok(KernelCallSuccess {
                words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == initial[PACKAGE_CLOCK_SLOT as usize] =>
        {
            events.push("clock");
            if let Some(result) = override_call("clock", call) {
                return result;
            }
            Ok(KernelCallSuccess { words: [100, 1, 0] })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == initial[PACKAGE_MEMORY_CLIENT_SLOT as usize] =>
        {
            assert_eq!(
                call,
                TrapCall::mm_system_memory_invoke_start(
                    initial[PACKAGE_MEMORY_CLIENT_SLOT as usize],
                    request,
                    RawHandle::INVALID,
                    end
                )
                .unwrap()
            );
            events.push("start");
            if let Some(result) = override_call("start", call) {
                return result;
            }
            Ok(KernelCallSuccess {
                words: [invocation.raw(), 0, 0],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == invocation
                && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
        {
            events.push("take");
            if let Some(result) = override_call("take", call) {
                return result;
            }
            let reply = replies[completed];
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let n = if let Some(buffer) = reply.result_attachment() {
                attachments[0] = buffer;
                1
            } else {
                0
            };
            let envelope = InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: reply.provider_status() as u32,
                delivery_status: KernelStatus::Success,
                result_attachment_count: n,
                delivered_attachment_count: n,
                inline_words: reply.inline_words(),
                attachments,
            };
            let out = unsafe {
                core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                )
            };
            let bytes = envelope.encode(out).unwrap();
            completed += 1;
            Ok(KernelCallSuccess {
                words: [bytes as u64, 0, 0],
            })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target == invocation && cap.control.operation() == META_OPERATION_CLOSE =>
        {
            events.push("close");
            if let Some(result) = override_call("close", call) {
                return result;
            }
            if close_failure {
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
            } else {
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            }
        }
        other => panic!("unexpected {other:?}"),
    });
    (result, events)
}

#[test]
fn mm_start_backpressure_reuses_the_original_request_and_shared_attempt_limit() {
    let buffer = handle(30, HandleType::Buffer);
    let window = MmSystemMemoryReply::BulkBufferWindow {
        buffer,
        gva: 0x10000,
        length: PACKAGE_RAW_READ_WINDOW_BYTES as u64,
    };
    let blocked = Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
    for refusals in 1..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let mut starts = 0;
        let (result, events) = acquire_script(&[window], false, |event, _| {
            if event != "start" {
                return None;
            }
            starts += 1;
            (starts <= refusals).then_some(blocked)
        });
        assert_eq!(result, Ok(buffer));
        let mut expected = vec!["clock"];
        for _ in 0..refusals {
            expected.extend(["start", "yield"]);
        }
        expected.extend(["start", "wait", "take", "close"]);
        assert_eq!(events, expected);
    }

    let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    let mut starts = 0;
    let (result, events) = acquire_script(&[pending, window], false, |event, _| {
        if event != "start" {
            return None;
        }
        starts += 1;
        (starts == 1 || starts == 3).then_some(blocked)
    });
    assert_eq!(result, Ok(buffer));
    assert_eq!(
        events,
        [
            "clock", "start", "yield", "start", "wait", "take", "close", "yield", "start", "yield",
            "start", "wait", "take", "close"
        ]
    );

    for final_pending in [false, true] {
        let mut starts = 0;
        let (result, events) = acquire_script(&[pending], false, |event, _| {
            if event != "start" {
                return None;
            }
            starts += 1;
            (!final_pending || starts < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS).then_some(blocked)
        });
        assert_eq!(starts, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(if final_pending {
                KernelStatus::ResourceExhausted
            } else {
                KernelStatus::WouldBlock
            }))
        );
        assert_eq!(events.iter().filter(|&&e| e == "yield").count(), 3);
        assert_eq!(
            events.last(),
            Some(&if final_pending { "close" } else { "start" })
        );
        assert_eq!(
            events.iter().filter(|&&e| e == "wait").count(),
            usize::from(final_pending)
        );
    }
    let mut starts = 0;
    let (result, events) = acquire_script(&[pending; 3], false, |event, _| {
        if event != "start" {
            return None;
        }
        starts += 1;
        (starts == C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS).then_some(blocked)
    });
    assert_eq!(result, blocked.map(|_| buffer));
    assert_eq!(starts, C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS);
    assert_eq!(events.last(), Some(&"start"));
    assert_eq!(events.iter().filter(|&&e| e == "yield").count(), 3);
}

#[test]
fn mm_only_retries_canonical_start_wouldblock() {
    for failure in [
        KernelCallError::Kernel(KernelStatus::AuditUnavailable),
        KernelCallError::Kernel(KernelStatus::OperationDenied),
        KernelCallError::Kernel(KernelStatus::DeadlineExceeded),
        KernelCallError::Kernel(KernelStatus::ClockEpochMismatch),
        KernelCallError::NonCanonicalSuccess,
    ] {
        let (result, events) = acquire_script(&[], false, |event, _| {
            (event == "start").then_some(Err(failure))
        });
        assert_eq!(result, Err(failure));
        assert_eq!(events, ["clock", "start"]);
    }
    let (result, events) = acquire_script(&[], false, |event, _| {
        (event == "start").then_some(Ok(KernelCallSuccess { words: [0; 3] }))
    });
    assert_eq!(result, Err(KernelCallError::NonCanonicalSuccess));
    assert_eq!(events, ["clock", "start"]);

    let blocked = Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
    for failed_event in ["clock", "yield", "wait", "take", "close"] {
        let (result, events) = acquire_script(
            &[MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending,
            )],
            false,
            |event, _| {
                (event == failed_event || failed_event == "yield" && event == "start")
                    .then_some(blocked)
            },
        );
        if matches!(failed_event, "clock" | "yield") {
            assert_eq!(result, blocked.map(|_| RawHandle::INVALID));
            assert_eq!(
                events,
                if failed_event == "clock" {
                    vec!["clock"]
                } else {
                    vec!["clock", "start", "yield"]
                }
            );
        } else {
            assert_eq!(result, Err(KernelCallError::NonCanonicalSuccess));
            assert_eq!(events.iter().filter(|&&e| e == "start").count(), 1);
            assert_eq!(events.last(), Some(&"close"));
            assert!(!events.contains(&"yield"));
        }
    }
}

#[test]
fn mm_terminal_delivery_backpressure_and_invalid_transport_do_not_restart() {
    for invalid_transport in [false, true] {
        let (result, events) = acquire_script(&[], false, |event, call| {
            if event != "take" {
                return None;
            }
            let DecodedKernelRequest::CapInvoke(cap) =
                decode_request(call.call() as u64, call.words()).unwrap()
            else {
                panic!("expected TakeResult")
            };
            let envelope = InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: 0,
                delivery_status: if invalid_transport {
                    KernelStatus::Success
                } else {
                    KernelStatus::WouldBlock
                },
                result_attachment_count: u8::from(!invalid_transport),
                delivered_attachment_count: 0,
                inline_words: [0; 2],
                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            };
            let output = unsafe {
                core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                )
            };
            let n = envelope.encode(output).unwrap();
            if invalid_transport {
                // Terminal transport WouldBlock is forbidden by the canonical envelope.
                output[12..16].copy_from_slice(&(KernelStatus::WouldBlock as u32).to_le_bytes());
            }
            Some(Ok(KernelCallSuccess {
                words: [n as u64, 0, 0],
            }))
        });
        assert_eq!(
            result,
            Err(if invalid_transport {
                KernelCallError::NonCanonicalSuccess
            } else {
                KernelCallError::Kernel(KernelStatus::WouldBlock)
            })
        );
        assert_eq!(events, ["clock", "start", "wait", "take", "close"]);
    }
}

#[test]
fn mm_pending_retries_same_request_and_deadline_but_close_failure_prevents_retry() {
    let buffer = handle(30, HandleType::Buffer);
    let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    let window = MmSystemMemoryReply::BulkBufferWindow {
        buffer,
        gva: 0x10000,
        length: PACKAGE_RAW_READ_WINDOW_BYTES as u64,
    };
    let (result, events) = acquire(&[pending, window], false);
    assert_eq!(result, Ok(buffer));
    assert_eq!(
        events,
        ["clock", "start", "wait", "take", "close", "yield", "start", "wait", "take", "close"]
    );
    let (result, events) = acquire(&[pending], true);
    assert_eq!(result, Err(KernelCallError::NonCanonicalSuccess));
    assert_eq!(events, ["clock", "start", "wait", "take", "close"]);
    let (result, events) = acquire(
        &[pending; C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS as usize],
        false,
    );
    assert_eq!(
        result,
        Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
    );
    assert_eq!(
        events.iter().filter(|event| **event == "start").count(),
        C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS as usize
    );
    assert_eq!(events.last(), Some(&"close"));
}

#[test]
fn mm_rejects_wrong_owner_window_and_provider_denial_after_closing_invocation() {
    for reply in [
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: handle(30, HandleType::Buffer),
            gva: 0x20000,
            length: PACKAGE_RAW_READ_WINDOW_BYTES as u64,
        },
        // The former one-page length must no longer satisfy the Package owner mapping.
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: handle(30, HandleType::Buffer),
            gva: 0x10000,
            length: shared::raw_store::RAW_STORE_PAGE_BYTES as u64,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: handle(30, HandleType::Buffer),
            gva: 0x10000,
            length: PACKAGE_RAW_READ_WINDOW_BYTES as u64
                + shared::raw_store::RAW_STORE_PAGE_BYTES as u64,
        },
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::NotAuthorized),
    ] {
        let (result, events) = acquire(&[reply], false);
        assert!(result.is_err());
        assert_eq!(events, ["clock", "start", "wait", "take", "close"]);
    }
}

#[test]
fn recover_rejects_unaligned_owner_and_zero_ticks_before_any_trap() {
    let mut history = RecoveredJournal::new();
    let buffer = handle(30, HandleType::Buffer);
    for (page, ticks) in [(1 as *const u8, 1_000_000u64), (0x10000 as *const u8, 0)] {
        let mut events = Vec::new();
        let result = unsafe {
            recover_with(&mut history, buffer, page, ticks, &mut |_call| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            })
        };
        assert_eq!(result, Err(Error::Source(ReadError::Body)));
        assert!(events.is_empty());
    }
}

#[test]
fn catalog_read_rejects_store_mismatch_and_unaligned_owner_before_any_trap() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let buffer = handle(30, HandleType::Buffer);
    let mut dest = [0xa5; 256];
    let mut events = Vec::new();
    let result = unsafe {
        read_catalog_with(
            expected,
            [0x66; 32],
            buffer,
            0x10000 as *const u8,
            1_000_000,
            &mut dest,
            &mut |_call| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            },
        )
    };
    assert_eq!(result, Err(Error::Input));
    assert!(events.is_empty());
    let result = unsafe {
        read_catalog_with(
            expected,
            package_catalog::tests::STORE,
            buffer,
            1 as *const u8,
            1_000_000,
            &mut dest,
            &mut |_call| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            },
        )
    };
    assert_eq!(result, Err(Error::Source(ReadError::Body)));
    assert!(events.is_empty());
}

fn policy() -> CallerPolicy {
    CallerPolicy::new(ProcessBootContextObservation::new(7, 8, 1).unwrap(), 11).unwrap()
}

fn catalog_request() -> service::Request {
    service::Request::DescribeCatalog {
        buffer_offset: 13,
        buffer: handle(30, HandleType::Buffer),
    }
}

fn package_range_request(operation: OperationId, revision: [u8; 32]) -> service::Request {
    let buffer = handle(30, HandleType::Buffer);
    match operation {
        service::READ_RECORD_RANGE => service::Request::ReadRecordRange {
            revision,
            record_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        service::READ_CONTENT_RANGE => service::Request::ReadContentRange {
            revision,
            object_index: 0,
            content_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        service::READ_PROVENANCE_RANGE => service::Request::ReadProvenanceRange {
            revision,
            provenance_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        _ => panic!("not a Package component range operation"),
    }
}

fn received(request: service::Request, role: u64) -> ReceivedInvocationEnvelope {
    let caller = ReceivedCallerIdentity {
        process_slot: 4,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: role,
        workspace_id: 1,
        package_instance_id: 100,
        issuer_revision: 7,
    };
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    let descriptors = request.descriptor_words();
    let descriptor_count = request.descriptor_word_count() as usize;
    words[..descriptor_count].copy_from_slice(&descriptors[..descriptor_count]);
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    attachments[0] = request.buffer();
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: service::INTERFACE_REVISION,
        operation: request.operation(),
        inline_count: 0,
        descriptor_word_count: request.descriptor_word_count(),
        attachment_count: u8::from(request.buffer() != RawHandle::INVALID),
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(999_999, 1),
        call_slot: 1,
        call_generation: 2,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: 12,
        endpoint_generation: 3,
        endpoint_epoch: 4,
        origin: caller,
        current_sender: caller,
        inline_words: [0; MAX_INLINE_WORDS as usize],
        descriptor_words: words,
        attachments,
    }
}

#[repr(align(4096))]
struct Page([u8; 16384]);

fn serve(
    catalog: Option<(CatalogBinding, &VerifiedCatalog<'_>)>,
    envelope: ReceivedInvocationEnvelope,
    window: Result<shared::kernel_abi::BufferLocalWindowObservation, KernelCallError>,
    commit_error: Option<KernelCallError>,
) -> (
    Result<(), KernelCallError>,
    Vec<&'static str>,
    Option<(u32, [u64; 2])>,
) {
    let (result, events, committed, _) =
        serve_with_range_read(catalog, envelope, window, commit_error, None);
    (result, events, committed)
}

enum RangeReadBehavior {
    Bytes { total: u64, bytes: Vec<u8> },
    SealedSource { source: RawHandle, words: [u64; 2] },
    SourceFailure,
    AllocationRefusal,
}

fn serve_with_range_read(
    catalog: Option<(CatalogBinding, &VerifiedCatalog<'_>)>,
    envelope: ReceivedInvocationEnvelope,
    window: Result<shared::kernel_abi::BufferLocalWindowObservation, KernelCallError>,
    commit_error: Option<KernelCallError>,
    read_behavior: Option<RangeReadBehavior>,
) -> (
    Result<(), KernelCallError>,
    Vec<&'static str>,
    Option<(u32, [u64; 2])>,
    Vec<(service::NodePublication, service::Request, AbsoluteDeadline)>,
) {
    let initial = package_initial_handles();
    let mut events = Vec::new();
    let mut committed = None;
    let mut range_reads = Vec::new();
    let reply = handle(31, HandleType::Reply);
    let mut read = |publication, request, end, query_reply, output: &mut [u8], _execute: &mut _| {
        assert_eq!(query_reply, reply);
        range_reads.push((publication, request, end));
        match &read_behavior {
            Some(RangeReadBehavior::Bytes { total, bytes }) => {
                if bytes.len() > output.len() {
                    return Err(WinnerRecordError::Capacity);
                }
                output[..bytes.len()].copy_from_slice(bytes);
                service::Reply::new(request, Status::Success, [*total, bytes.len() as u64])
                    .map_err(|_| WinnerRecordError::InvalidRange)
            }
            Some(RangeReadBehavior::SourceFailure) => {
                output[..4].fill(0xee);
                Err(WinnerRecordError::Read(Error::Source(ReadError::Body)))
            }
            Some(RangeReadBehavior::AllocationRefusal) => {
                output[..4].fill(0xee);
                Err(WinnerRecordError::Capacity)
            }
            Some(RangeReadBehavior::SealedSource { source, words }) => {
                service::Reply::source(request, *source, *words)
                    .map_err(|_| WinnerRecordError::InvalidRange)
            }
            None => Err(WinnerRecordError::InvalidRange),
        }
    };
    let mut output = [0; service::WINDOW_BYTES];
    let result = receive_with(policy(), catalog, &mut output, &mut read, &mut |call| {
        let DecodedKernelRequest::CapInvoke(cap) =
            decode_request(call.call() as u64, call.words()).unwrap()
        else {
            panic!("unexpected trap")
        };
        if cap.target == initial[PACKAGE_CLOCK_SLOT as usize] {
            assert_eq!(cap.control.operation(), CLOCK_OPERATION_NOW);
            events.push("clock");
            Ok(KernelCallSuccess { words: [100, 1, 0] })
        } else if cap.target == initial[PACKAGE_PROVIDER_SLOT as usize] {
            assert_eq!(cap.control.operation(), ENDPOINT_OPERATION_RECEIVE);
            events.push("receive");
            // SAFETY: the actual Receive call supplied this live local result range.
            let out = unsafe {
                core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                )
            };
            let n = envelope.encode(out).unwrap();
            Ok(KernelCallSuccess {
                words: [reply.raw(), n as u64, 0],
            })
        } else if cap.target == envelope.attachments[0] {
            assert_eq!(
                cap.control.operation(),
                BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW
            );
            assert_eq!(cap.deadline, envelope.deadline);
            events.push("describe");
            window.map(|w| KernelCallSuccess {
                words: [w.gva(), w.length(), w.access()],
            })
        } else if cap.target == initial[PACKAGE_PROCESS_SELF_SLOT as usize] {
            assert_eq!(
                cap.control.operation(),
                PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
            );
            events.push("snapshot-source-move");
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    cap.inline_words[0] as *const u8,
                    cap.inline_words[1] as usize,
                )
            };
            let header = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
            assert_eq!(
                (header.flags, header.word_count, header.attachment_count),
                (0, 0, 1)
            );
            let at = header.attachments_offset as usize;
            let attachment =
                HandleAttachment::from_le_bytes(bytes[at..at + 40].try_into().unwrap());
            let Some(RangeReadBehavior::SealedSource { source, .. }) = read_behavior.as_ref()
            else {
                panic!("unexpected Source Move")
            };
            assert_eq!(attachment.handle, *source);
            assert_eq!(attachment.transfer_mode, TransferMode::Move as u8);
            assert_eq!(
                (
                    attachment.rights,
                    attachment.deadline_ticks,
                    attachment.deadline_epoch,
                    attachment.operation_budget_ceiling,
                    attachment.delegation_depth,
                    attachment.reserved
                ),
                (0, 0, 0, 0, 0, 0)
            );
            Ok(KernelCallSuccess {
                words: [handle(32, HandleType::Buffer).raw(), bytes.len() as u64, 0],
            })
        } else if cap.target == handle(32, HandleType::Buffer) {
            assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
            events.push("close-source-descriptor");
            Ok(KernelCallSuccess { words: [0; 3] })
        } else if cap
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Source)
        {
            assert_eq!(cap.control.operation(), META_OPERATION_CLOSE);
            events.push("close-refused-source");
            Ok(KernelCallSuccess { words: [0; 3] })
        } else if cap.target == reply {
            assert_eq!(cap.control.operation(), REPLY_OPERATION_COMMIT);
            let source_result =
                envelope.operation == service::ACQUIRE_SOURCE && cap.deadline.ticks == 0;
            assert_eq!(cap.control.attachment_count(), u8::from(source_result));
            assert_eq!(
                cap.descriptor,
                if source_result {
                    handle(32, HandleType::Buffer)
                } else {
                    RawHandle::INVALID
                }
            );
            events.push("commit");
            committed = Some((cap.deadline.ticks as u32, cap.inline_words));
            commit_error.map_or(Ok(KernelCallSuccess { words: [0, 0, 0] }), Err)
        } else {
            panic!("unexpected target {cap:?}");
        }
    });
    drop(read);
    if !range_reads.is_empty() {
        events.insert(2, "raw");
    }
    (result, events, committed, range_reads)
}

#[test]
fn package_acquisition_moves_source_and_keeps_refused_keeper_for_fatal_cleanup() {
    // Typed wire and local Close probe only; this fake does not create a physical Source.
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let request = service::Request::AcquireSource {
        revision: verified.publications()[0].revision,
        object_index: 0,
    };
    for status in [
        None,
        Some(KernelStatus::Cancelled),
        Some(KernelStatus::DeadlineExceeded),
        Some(KernelStatus::StaleHandle),
        Some(KernelStatus::AlreadyCompleted),
        Some(KernelStatus::AuditUnavailable),
    ] {
        let error = status.map(KernelCallError::Kernel);
        let (result, events, committed, reads) = serve_with_range_read(
            Some((expected, &verified)),
            received(request, 11),
            Err(KernelCallError::NonCanonicalSuccess),
            error,
            Some(RangeReadBehavior::SealedSource {
                source: handle(33, HandleType::Source),
                words: [4097, 1],
            }),
        );
        assert_eq!(result, error.map_or(Ok(()), Err));
        assert_eq!(committed, Some((Status::Success as u32, [4097, 1])));
        assert_eq!(reads.len(), 1);
        let mut expected_events = vec![
            "clock",
            "receive",
            "raw",
            "snapshot-source-move",
            "commit",
            "close-source-descriptor",
        ];
        if status.is_some() && status != Some(KernelStatus::AuditUnavailable) {
            expected_events.push("close-refused-source");
        }
        assert_eq!(events, expected_events);
    }
}

#[test]
fn authorization_precedes_catalog_and_mapping_and_unbound_catalog_is_unavailable() {
    let error = Err(KernelCallError::NonCanonicalSuccess);
    let (result, events, committed) = serve(None, received(catalog_request(), 12), error, None);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "commit"]);
    assert_eq!(committed, Some((Status::NotAuthorized as u32, [0, 0])));
    let (result, events, committed) = serve(None, received(catalog_request(), 11), error, None);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "commit"]);
    assert_eq!(committed, Some((Status::Unavailable as u32, [0, 0])));
}

#[test]
fn provider_copies_only_encoded_prefix_after_current_window_check() {
    let mut page = Page([0xa5; 16384]);
    let owner = page.0.as_mut_ptr();
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        owner as u64,
        16384,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let (result, events, committed) = serve(
        Some((expected, &verified)),
        received(catalog_request(), 11),
        Ok(window),
        None,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "describe", "commit"]);
    let written = service::OBSERVATION_HEADER_BYTES + service::NODE_BYTES;
    assert_eq!(
        committed,
        Some((Status::Success as u32, [written as u64, 0]))
    );
    assert!(page.0[..13]
        .iter()
        .chain(page.0[13 + written..].iter())
        .all(|b| *b == 0xa5));
    let observation = service::Observation::parse(expected, &page.0[13..13 + written]).unwrap();
    assert_eq!(observation.commitment, expected.commitment());
    assert_eq!(observation.node_count, 1);
}

#[test]
fn provider_copies_bound_catalog_range_through_the_current_window() {
    let mut page = Page([0xa5; 16384]);
    let owner = page.0.as_mut_ptr();
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        owner as u64,
        16384,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let request = service::Request::ReadCatalogRange {
        catalog_offset: 0,
        requested_bytes: bytes.len() as u64,
        buffer_offset: 13,
        buffer: handle(30, HandleType::Buffer),
    };
    let (result, events, committed) = serve(
        Some((expected, &verified)),
        received(request, 11),
        Ok(window),
        None,
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "describe", "commit"]);
    assert_eq!(
        committed,
        Some((
            Status::Success as u32,
            [bytes.len() as u64, bytes.len() as u64]
        ))
    );
    assert_eq!(&page.0[13..13 + bytes.len()], bytes.as_slice());
    assert!(page.0[..13]
        .iter()
        .chain(page.0[13 + bytes.len()..].iter())
        .all(|b| *b == 0xa5));
}

#[test]
fn provider_routes_all_component_ranges_through_bound_typed_reader() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let publication = verified.publications()[0];
    let payload = vec![0x41, 0x52, 0x63, 0x74];

    for operation in [
        service::READ_RECORD_RANGE,
        service::READ_CONTENT_RANGE,
        service::READ_PROVENANCE_RANGE,
    ] {
        let mut page = Page([0xa5; 16384]);
        let window = shared::kernel_abi::BufferLocalWindowObservation::new(
            page.0.as_mut_ptr() as u64,
            16384,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        let request = package_range_request(operation, publication.revision);
        let envelope = received(request, 11);
        let deadline = envelope.deadline;
        let (result, events, committed, reads) = serve_with_range_read(
            Some((expected, &verified)),
            envelope,
            Ok(window),
            None,
            Some(RangeReadBehavior::Bytes {
                total: 64,
                bytes: payload.clone(),
            }),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "raw", "describe", "commit"]);
        assert_eq!(
            committed,
            Some((Status::Success as u32, [64, payload.len() as u64]))
        );
        assert_eq!(reads, [(publication, request, deadline)]);
        assert_eq!(&page.0[13..17], payload.as_slice());
        assert!(page.0[..13]
            .iter()
            .chain(page.0[17..].iter())
            .all(|byte| *byte == 0xa5));
    }
}

#[test]
fn unknown_or_unbound_component_revision_is_rejected_before_raw_callback() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let mut page = Page([0xa5; 16384]);
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        page.0.as_mut_ptr() as u64,
        16384,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();

    let unknown = package_range_request(service::READ_RECORD_RANGE, [0x99; 32]);
    let (result, events, committed, reads) = serve_with_range_read(
        Some((expected, &verified)),
        received(unknown, 11),
        Ok(window),
        None,
        Some(RangeReadBehavior::Bytes {
            total: 64,
            bytes: vec![0xee; 4],
        }),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "commit"]);
    assert_eq!(committed, Some((Status::NotAuthorized as u32, [0, 0])));
    assert!(reads.is_empty());
    assert_eq!(page.0, [0xa5; 16384]);

    let known = package_range_request(service::READ_CONTENT_RANGE, [7; 32]);
    let (result, events, committed, reads) = serve_with_range_read(
        None,
        received(known, 11),
        Err(KernelCallError::NonCanonicalSuccess),
        None,
        Some(RangeReadBehavior::Bytes {
            total: 64,
            bytes: vec![0xee; 4],
        }),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "commit"]);
    assert_eq!(committed, Some((Status::Unavailable as u32, [0, 0])));
    assert!(reads.is_empty());
    assert_eq!(page.0, [0xa5; 16384]);
}

#[test]
fn source_failure_after_private_copy_never_changes_the_caller_buffer() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let publication = verified.publications()[0];
    let mut page = Page([0xa5; 16384]);
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        page.0.as_mut_ptr() as u64,
        16384,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();
    let request = package_range_request(service::READ_PROVENANCE_RANGE, publication.revision);
    let envelope = received(request, 11);
    let deadline = envelope.deadline;
    let (result, events, committed, reads) = serve_with_range_read(
        Some((expected, &verified)),
        envelope,
        Ok(window),
        None,
        Some(RangeReadBehavior::SourceFailure),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "raw", "commit"]);
    assert_eq!(committed, Some((Status::Unavailable as u32, [0, 0])));
    assert_eq!(reads, [(publication, request, deadline)]);
    assert_eq!(page.0, [0xa5; 16384]);
}

#[test]
fn cancelled_allocation_refusal_leaves_buffer_unchanged_and_provider_can_serve_again() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let publication = verified.publications()[0];
    let mut page = Page([0xa5; 16384]);
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        page.0.as_mut_ptr() as u64,
        16384,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();
    let request = package_range_request(service::READ_PROVENANCE_RANGE, publication.revision);
    for status in [
        KernelStatus::AlreadyCompleted,
        KernelStatus::DeadlineExceeded,
    ] {
        let (result, events, committed, reads) = serve_with_range_read(
            Some((expected, &verified)),
            received(request, 11),
            Err(KernelCallError::NonCanonicalSuccess),
            Some(KernelCallError::Kernel(status)),
            Some(RangeReadBehavior::AllocationRefusal),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "raw", "commit"]);
        assert_eq!(committed, Some((Status::ResourceExhausted as u32, [0, 0])));
        assert_eq!(reads.len(), 1);
        assert_eq!(page.0, [0xa5; 16384]);
    }
    let (result, events, committed, _) = serve_with_range_read(
        Some((expected, &verified)),
        received(request, 11),
        Ok(window),
        None,
        Some(RangeReadBehavior::Bytes {
            total: 64,
            bytes: vec![0x73; 4],
        }),
    );
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "raw", "describe", "commit"]);
    assert_eq!(committed, Some((Status::Success as u32, [64, 4])));
    assert_eq!(&page.0[request.buffer_offset() as usize..][..4], &[0x73; 4]);
}

#[test]
fn rejected_windows_do_not_write_and_late_reply_cancellation_is_terminal() {
    let mut page = Page([0xa5; 16384]);
    let owner = page.0.as_mut_ptr();
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let verified = package_catalog::verify_published_catalog(
        expected,
        package_catalog::tests::STORE,
        &bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    for case in 0..4 {
        let mut request = catalog_request();
        if case == 1 {
            request = service::Request::DescribeCatalog {
                buffer_offset: 4000,
                buffer: request.buffer(),
            };
        }
        let window = if case == 2 {
            Err(KernelCallError::Kernel(KernelStatus::Cancelled))
        } else if case == 3 {
            Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
        } else {
            Ok(shared::kernel_abi::BufferLocalWindowObservation::new(
                owner as u64,
                4096,
                if case == 0 {
                    BUFFER_RIGHT_READ
                } else {
                    BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
                },
            )
            .unwrap())
        };
        let (result, events, committed) = serve(
            Some((expected, &verified)),
            received(request, 11),
            window,
            Some(KernelCallError::Kernel(KernelStatus::Cancelled)),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "describe", "commit"]);
        assert_eq!(
            committed,
            Some((
                if case == 3 {
                    Status::NotAuthorized
                } else {
                    Status::InvalidRequest
                } as u32,
                [0, 0]
            ))
        );
        assert_eq!(page.0, [0xa5; 16384]);
    }
}

fn catalog_binding() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn provenance_preimage() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.resize(
        STARTUP_PROVENANCE_TRUST_HEADER_BYTES + STARTUP_PROVENANCE_TRUST_KEY_BYTES,
        0,
    );
    bytes[..8].copy_from_slice(&7u64.to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
    bytes[16..48].fill(0x11);
    bytes[48..80].fill(0x22);
    bytes
}

fn startup(entry: shared::startup_abi::EntryContractId, kind: u32, payload: &[u8]) -> Vec<u8> {
    let total = STARTUP_DATA_HEADER_BYTES + payload.len();
    let mut bytes = Vec::new();
    bytes.resize(total, 0);
    bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
    bytes[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&STARTUP_DATA_FLAG_NO_ENVIRONMENT.to_le_bytes());
    bytes[16..20].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[24..26].copy_from_slice(&(STARTUP_ARG_RECORD_BYTES as u16).to_le_bytes());
    bytes[28..32].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    bytes[32..36].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    bytes[40..56].copy_from_slice(&entry.bytes());
    if kind != 0 {
        bytes[120..124].copy_from_slice(&kind.to_le_bytes());
        bytes[124..126].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
        bytes[126..128].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes[STARTUP_DATA_HEADER_BYTES..].copy_from_slice(payload);
    }
    bytes
}

#[test]
fn boot_selector_reads_package_kind_and_rejects_absent_or_cross_kind() {
    let binding = catalog_binding();
    let mut payload = binding.to_bytes().to_vec();
    payload.extend_from_slice(&provenance_preimage());
    let bytes = startup(
        PACKAGE_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_PACKAGE,
        &payload,
    );
    let selector = boot_selector(StartupDataView::parse(&bytes).unwrap()).unwrap();
    assert_eq!(selector.binding(), binding);
    assert_eq!(selector.trust_policy_epoch(), 7);
    assert_eq!(selector.key_count(), 1);

    let mut assembler_payload = binding.to_bytes().to_vec();
    assembler_payload.resize(shared::startup_abi::ASSEMBLER_PROVISIONING_PREFIX_BYTES, 0);
    assembler_payload.extend_from_slice(&provenance_preimage());
    let assembler = startup(
        PACKAGE_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_ASSEMBLER,
        &assembler_payload,
    );
    assert_eq!(
        boot_selector(StartupDataView::parse(&assembler).unwrap()).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
    let absent = startup(PACKAGE_ENTRY_CONTRACT_ID, 0, &[]);
    assert_eq!(
        boot_selector(StartupDataView::parse(&absent).unwrap()).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
    let wrong_entry = startup(
        ASSEMBLER_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_PACKAGE,
        &payload,
    );
    assert_eq!(
        boot_selector(StartupDataView::parse(&wrong_entry).unwrap()).unwrap_err(),
        KernelStatus::AbiRevisionMismatch
    );
}

#[test]
fn selector_policy_preimage_is_the_sealed_epoch_count_and_roster() {
    let binding = catalog_binding();
    let mut payload = binding.to_bytes().to_vec();
    payload.extend_from_slice(&provenance_preimage());
    let bytes = startup(
        PACKAGE_ENTRY_CONTRACT_ID,
        STARTUP_PROVISIONING_KIND_PACKAGE,
        &payload,
    );
    let selector = boot_selector(StartupDataView::parse(&bytes).unwrap()).unwrap();
    let mut output = [0xa5; package_record::POLICY_MAX_BYTES + 1];
    let length = write_provenance_trust_preimage(selector, &mut output).unwrap();
    assert_eq!(
        length,
        STARTUP_PROVENANCE_TRUST_HEADER_BYTES + STARTUP_PROVENANCE_TRUST_KEY_BYTES
    );
    // Byte-for-byte against the independently laid out selector preimage.
    assert_eq!(&output[..length], &provenance_preimage()[..]);
    assert_eq!(&output[..8], &7u64.to_le_bytes());
    assert_eq!(&output[8..12], &1u32.to_le_bytes());
    assert_eq!(&output[12..16], &[0; 4]);
    assert_eq!(&output[16..length], selector.trust_roster());
    assert!(output[length..].iter().all(|byte| *byte == 0xa5));
    assert!(write_provenance_trust_preimage(selector, &mut [0; 79]).is_none());
    assert_eq!(
        write_provenance_trust_preimage(selector, &mut [0; 80]),
        Some(80)
    );
}

#[cfg(feature = "c4-memory-import")]
pub(crate) struct CatalogHeapMm {
    pub(crate) base: u64,
    reservation: VirtualLayoutReservationId,
    pub(crate) process: RawHandle,
    clock: RawHandle,
    pub(crate) endpoint: RawHandle,
    pub(crate) invocation: RawHandle,
    pub(crate) snapshot: RawHandle,
    pub(crate) starts: Vec<u64>,
    calls: usize,
    pub(crate) reserve_pages: Vec<u32>,
    pub(crate) commit_ranges: Vec<(u64, u64)>,
    pub(crate) decommit_ranges: Vec<(u64, u64)>,
    last_range: Option<(u64, u64)>,
    decommit: bool,
    takes: usize,
    fail_clock: usize,
    pending_reply: bool,
    yields: usize,
    lost_transport_envelope: bool,
    failure: Option<(usize, shared::memory_service::MmSystemMemoryProviderStatus)>,
}

#[cfg(feature = "c4-memory-import")]
impl CatalogHeapMm {
    pub(crate) fn execute(
        &mut self,
        call: runtime_native::trap::TrapCall,
    ) -> Result<KernelCallSuccess, KernelCallError> {
        self.calls += 1;
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        if decoded == DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) {
            self.yields += 1;
            return Ok(KernelCallSuccess { words: [0; 3] });
        }
        let DecodedKernelRequest::CapInvoke(cap) = decoded else {
            assert!(matches!(decoded, DecodedKernelRequest::WaitControl(_)));
            return Ok(KernelCallSuccess {
                words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            });
        };
        if cap.target == self.clock {
            if self.fail_clock != 0 {
                self.fail_clock -= 1;
                return Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable));
            }
            return Ok(KernelCallSuccess { words: [100, 1, 0] });
        }
        if cap.target == self.process {
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    cap.inline_words[0] as *const u8,
                    cap.inline_words[1] as usize,
                )
            };
            assert!(bytes.len() >= InvocationDescriptorHeader::BYTE_LEN + 16);
            let base = u64::from_le_bytes(bytes[32..40].try_into().unwrap());
            let count = u64::from_le_bytes(bytes[40..48].try_into().unwrap());
            self.last_range = Some((base, count));
            return Ok(KernelCallSuccess {
                words: [self.snapshot.raw(), cap.inline_words[1], 0],
            });
        }
        if cap.target == self.endpoint {
            self.starts.push(cap.inline_words[0]);
            self.decommit = cap.control.operation()
                == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS;
            if self.decommit {
                self.decommit_ranges.push(self.last_range.unwrap());
            } else if cap.control.operation()
                == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
            {
                self.commit_ranges.push(self.last_range.unwrap());
            }
            if cap.control.operation()
                == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS
            {
                let spec = shared::memory_service::MmAnonymousReservationSpec::from_word(
                    cap.inline_words[1],
                )
                .unwrap();
                self.reserve_pages.push(spec.page_count());
            }
            return Ok(KernelCallSuccess {
                words: [self.invocation.raw(), 0, 0],
            });
        }
        if cap.target == self.snapshot || cap.control.operation() == META_OPERATION_CLOSE {
            return Ok(KernelCallSuccess { words: [0, 0, 0] });
        }
        if cap.target == self.invocation
            && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT
        {
            if self.pending_reply && self.takes == 0 {
                self.pending_reply = false;
                let envelope = InvocationResultEnvelope {
                    transport_status: KernelStatus::Success,
                    provider_status: shared::memory_service::MmSystemMemoryProviderStatus::Pending
                        as u32,
                    delivery_status: KernelStatus::Success,
                    result_attachment_count: 0,
                    delivered_attachment_count: 0,
                    inline_words: [0, 0],
                    attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                };
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                let bytes = envelope.encode(out).unwrap();
                return Ok(KernelCallSuccess {
                    words: [bytes as u64, 0, 0],
                });
            }
            if self.lost_transport_envelope && self.takes == 0 {
                self.lost_transport_envelope = false;
                let envelope = InvocationResultEnvelope {
                    transport_status: KernelStatus::AuditUnavailable,
                    provider_status: 0,
                    delivery_status: KernelStatus::Success,
                    result_attachment_count: 0,
                    delivered_attachment_count: 0,
                    inline_words: [0, 0],
                    attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                };
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                let bytes = envelope.encode(out).unwrap();
                return Ok(KernelCallSuccess {
                    words: [bytes as u64, 0, 0],
                });
            }
            let reply = if let Some((take, status)) = self.failure {
                if take == self.takes {
                    MmSystemMemoryReply::Failed(status)
                } else if self.takes == 0 {
                    MmSystemMemoryReply::Reserved {
                        reservation: self.reservation,
                        gva: self.base,
                    }
                } else if self.decommit {
                    MmSystemMemoryReply::Decommitted {
                        reservation: self.reservation,
                    }
                } else {
                    MmSystemMemoryReply::Committed {
                        reservation: self.reservation,
                    }
                }
            } else if self.takes == 0 {
                MmSystemMemoryReply::Reserved {
                    reservation: self.reservation,
                    gva: self.base,
                }
            } else if self.decommit {
                MmSystemMemoryReply::Decommitted {
                    reservation: self.reservation,
                }
            } else {
                MmSystemMemoryReply::Committed {
                    reservation: self.reservation,
                }
            };
            self.takes += 1;
            let envelope = InvocationResultEnvelope {
                transport_status: KernelStatus::Success,
                provider_status: reply.provider_status() as u32,
                delivery_status: KernelStatus::Success,
                result_attachment_count: 0,
                delivered_attachment_count: 0,
                inline_words: reply.inline_words(),
                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            };
            let out = unsafe {
                core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                )
            };
            let bytes = envelope.encode(out).unwrap();
            return Ok(KernelCallSuccess {
                words: [bytes as u64, 0, 0],
            });
        }
        panic!("unexpected catalog heap trap")
    }
}

#[cfg(feature = "c4-memory-import")]
pub(crate) fn with_catalog_heap<R>(
    page_count: usize,
    run: impl FnOnce(&mut runtime_native::heap::NativeHeap<'_>, &mut CatalogHeapMm) -> R,
) -> R {
    use runtime_native::heap::{NativeHeap, Page, PAGE};
    use runtime_native::memory::AnonymousMemory;

    // Cover the production Package arena; allocate it outside the test thread stack.
    // Successful fake Commit exposes exactly this writable, aligned test storage.
    #[repr(align(65536))]
    struct Arena([u8; shared::system_boot::PACKAGE_HEAP_ARENA_BYTES]);

    assert!(page_count <= shared::system_boot::PACKAGE_HEAP_ARENA_BYTES / PAGE);
    let mut arena = std::boxed::Box::<Arena>::new_uninit();
    unsafe {
        core::ptr::write_bytes(
            arena.as_mut_ptr().cast::<u8>(),
            0xa5,
            core::mem::size_of::<Arena>(),
        );
    }
    let mut arena = unsafe { arena.assume_init() };
    let handle_of = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
    let process = handle_of(1, HandleType::Process);
    let clock = handle_of(2, HandleType::Clock);
    let endpoint = handle_of(3, HandleType::Endpoint);
    let invocation = handle_of(4, HandleType::Invocation);
    let snapshot = handle_of(5, HandleType::Buffer);
    let reservation = VirtualLayoutReservationId::new(1, 1).unwrap();
    let memory = AnonymousMemory::new(process, clock, endpoint, 1, 100, 10).unwrap();
    let mut pages: Vec<_> = (0..page_count).map(|_| Page::EMPTY).collect();
    let mut heap = unsafe {
        NativeHeap::new(
            memory,
            &mut pages,
            runtime_native::heap::Owner {
                thread: 7,
                epoch: 3,
            },
            0x9911,
        )
    }
    .unwrap();
    let mut mm = CatalogHeapMm {
        base: arena.0.as_mut_ptr() as u64,
        reservation,
        process,
        clock,
        endpoint,
        invocation,
        snapshot,
        starts: Vec::new(),
        calls: 0,
        reserve_pages: Vec::new(),
        commit_ranges: Vec::new(),
        decommit_ranges: Vec::new(),
        last_range: None,
        decommit: false,
        takes: 0,
        fail_clock: 0,
        pending_reply: false,
        yields: 0,
        lost_transport_envelope: false,
        failure: None,
    };
    run(&mut heap, &mut mm)
}

#[cfg(feature = "c4-memory-import")]
fn binding_with_length(length: u64) -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], length, [3; 32]).unwrap()
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_maps_canonical_failures_without_a_new_request() {
    for (status, expected) in [
        (
            shared::memory_service::MmSystemMemoryProviderStatus::CapacityExceeded,
            KernelStatus::ResourceExhausted,
        ),
        (
            shared::memory_service::MmSystemMemoryProviderStatus::InvalidRequest,
            KernelStatus::InvalidDescriptor,
        ),
    ] {
        with_catalog_heap(1, |heap, mm| {
            mm.failure = Some((1, status));
            let result = unsafe { allocate_zeroed_with(heap, 146, &mut |call| mm.execute(call)) };
            assert_eq!(result, Err(KernelCallError::Kernel(expected)));
            assert_eq!(mm.starts, [2, 3]);
            assert_eq!(
                mm.reserve_pages,
                [(runtime_native::heap::PAGE / 4096) as u32]
            );
            assert_eq!(
                mm.commit_ranges,
                [(0, (runtime_native::heap::PAGE / 4096) as u64)]
            );
            assert!(heap.pending_request().is_none());
        });
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_replays_provider_pending_with_the_same_request_id() {
    with_catalog_heap(1, |heap, mm| {
        mm.pending_reply = true;
        let pointer =
            unsafe { allocate_zeroed_with(heap, 146, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!(pointer.as_ptr() as usize % 16, 0);
        assert_eq!(mm.starts, [2, 2, 3]);
        assert_eq!(mm.yields, 1);
        assert_eq!(
            mm.reserve_pages,
            [(runtime_native::heap::PAGE / 4096) as u32; 2]
        );
        assert_eq!(
            mm.commit_ranges,
            [(0, (runtime_native::heap::PAGE / 4096) as u64)]
        );
    });
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_replays_lost_terminal_transport_envelope() {
    with_catalog_heap(1, |heap, mm| {
        mm.lost_transport_envelope = true;
        let pointer =
            unsafe { allocate_zeroed_with(heap, 146, &mut |call| mm.execute(call)) }.unwrap();
        assert_eq!(pointer.as_ptr() as usize % 16, 0);
        assert_eq!(mm.starts, [2, 2, 3]);
        assert_eq!(
            mm.reserve_pages,
            [(runtime_native::heap::PAGE / 4096) as u32; 2]
        );
        assert_eq!(
            mm.commit_ranges,
            [(0, (runtime_native::heap::PAGE / 4096) as u64)]
        );
    });
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_stops_after_64_transient_steps_and_keeps_pending_request() {
    with_catalog_heap(1, |heap, mm| {
        mm.fail_clock = usize::MAX;
        let result = unsafe { allocate_zeroed_with(heap, 146, &mut |call| mm.execute(call)) };
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        assert_eq!(mm.calls, 64);
        assert!(heap.pending_request().is_some());
        assert!(mm.starts.is_empty());
    });
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_unavailable_keeps_unknown_request_pending() {
    with_catalog_heap(1, |heap, mm| {
        mm.failure = Some((
            0,
            shared::memory_service::MmSystemMemoryProviderStatus::Unavailable,
        ));
        let result = unsafe { allocate_zeroed_with(heap, 146, &mut |call| mm.execute(call)) };
        assert_eq!(
            result,
            Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
        );
        assert!(heap.pending_request().is_some());
        assert_eq!(mm.starts, [2]);
    });
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn catalog_allocation_uses_146_page_boundary_and_maximum_lengths() {
    for length in [146, 65536, 154532] {
        let page_count = (length as usize).div_ceil(runtime_native::heap::PAGE);
        with_catalog_heap(page_count, |heap, mm| {
            let expected = binding_with_length(length);
            let pointer = unsafe {
                allocate_zeroed_with(heap, expected.byte_length() as usize, &mut |call| {
                    mm.execute(call)
                })
            }
            .unwrap();
            let start = pointer.as_ptr() as usize;
            assert_eq!(start % 16, 0);
            let bytes = unsafe { core::slice::from_raw_parts(pointer.as_ptr(), length as usize) };
            assert!(bytes.iter().all(|byte| *byte == 0));
            assert_eq!(
                heap.committed_bytes(),
                page_count * runtime_native::heap::PAGE
            );
            assert_eq!(
                mm.reserve_pages,
                [(page_count * runtime_native::heap::PAGE / 4096) as u32]
            );
            assert_eq!(
                mm.commit_ranges,
                [(0, (page_count * runtime_native::heap::PAGE / 4096) as u64)]
            );
        });
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn package_arena_reserves_the_catalog_and_a_maximum_record_scratch() {
    use runtime_native::heap::PAGE;
    // Three allocations are live together during the current-trust check: the bound catalog, one
    // maximum-size winner record and one `MAX_READ_BYTES` mapping scratch. The D122 allocator
    // charges whole allocator pages per allocation, so each is rounded up independently instead of
    // summing the byte lengths first.
    let pages = shared::bootstrap_catalog::MAX_BYTES.div_ceil(PAGE)
        + package_record::MAX_BYTES.div_ceil(PAGE)
        + shared::package_object_storage::MAX_READ_BYTES.div_ceil(PAGE);
    assert_eq!(pages, 12);
    // The C4 machine catalog artifact fits one small allocator page, which is what leaves room
    // for a maximum record plus the mapping scratch in the same arena.
    let catalog_length = include_bytes!("../../../machines/qemu-virt-m1-catalog.bin").len();
    assert!(catalog_length <= PAGE);
    with_catalog_heap(pages, |heap, mm| {
        let catalog =
            unsafe { allocate_zeroed_with(heap, catalog_length, &mut |call| mm.execute(call)) }
                .unwrap();
        let record = unsafe {
            allocate_zeroed_with(heap, package_record::MAX_BYTES, &mut |call| {
                mm.execute(call)
            })
        }
        .unwrap();
        let mapping = unsafe {
            allocate_zeroed_with(
                heap,
                shared::package_object_storage::MAX_READ_BYTES,
                &mut |call| mm.execute(call),
            )
        }
        .unwrap();
        assert_ne!(catalog, record);
        assert_ne!(record, mapping);
        assert_ne!(catalog, mapping);
        assert_eq!(heap.stats().live_blocks, 3);
        assert_eq!(
            heap.stats().requested_bytes,
            catalog_length
                + package_record::MAX_BYTES
                + shared::package_object_storage::MAX_READ_BYTES
        );
        let scratch =
            unsafe { core::slice::from_raw_parts(record.as_ptr(), package_record::MAX_BYTES) };
        assert!(scratch.iter().all(|byte| *byte == 0));
        let mapping_bytes = unsafe {
            core::slice::from_raw_parts(
                mapping.as_ptr(),
                shared::package_object_storage::MAX_READ_BYTES,
            )
        };
        assert!(mapping_bytes.iter().all(|byte| *byte == 0));
        assert_eq!(mm.reserve_pages, [(pages * PAGE / 4096) as u32]);
        // Releasing the mapping scratch and then the record returns their pages while the
        // catalog stays live until D90.
        unsafe { heap.dealloc(mapping) }.unwrap();
        assert_eq!(heap.stats().live_blocks, 2);
        unsafe { heap.dealloc(record) }.unwrap();
        assert_eq!(heap.stats().live_blocks, 1);
        assert_eq!(heap.stats().requested_bytes, catalog_length);
        let again = unsafe {
            allocate_zeroed_with(heap, package_record::MAX_BYTES, &mut |call| {
                mm.execute(call)
            })
        }
        .unwrap();
        assert_eq!(again, record);
        assert_eq!(heap.stats().live_blocks, 2);
    });
}
