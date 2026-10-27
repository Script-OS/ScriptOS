extern crate std;
use super::*;
use shared::kernel_abi::*;
use std::vec::Vec;

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}
fn runtime_handles() -> [RawHandle; 6] {
    let old = identity_initial_handles();
    [
        old[0],
        handle(24, HandleType::Namespace),
        old[2],
        old[1],
        old[3],
        old[4],
    ]
}
const fn service_bindings() -> [u8; 104] {
    let mut b = [0; 104];
    b[0] = b'S';
    b[1] = b'O';
    b[2] = b'S';
    b[3] = b'S';
    b[4] = b'V';
    b[5] = b'C';
    b[6] = b'0';
    b[7] = b'1';
    b[8] = 1;
    b[10] = 56;
    b[12] = 1;
    b[48] = 99;
    let mut i = 0;
    while i < 32 {
        b[16 + i] = 0xaa;
        b[64 + i] = 0x77;
        i += 1;
    }
    b[56] = 3;
    b[60] = 10;
    b[96] = 4;
    b
}
static BINDINGS: [u8; 104] = service_bindings();
fn source(instance: u64) -> shared::caller_source::CallerSource {
    shared::caller_source::CallerSource::new(
        if instance == 10 {
            [0x77; 32]
        } else {
            [0x99; 32]
        },
        instance as u16,
    )
    .unwrap()
}
fn policy() -> CallerPolicy<'static> {
    CallerPolicy::new(
        shared::service_bindings::ServiceBindings::parse(&BINDINGS).unwrap(),
        3,
    )
    .unwrap()
}
fn request() -> service::Request {
    service::Request {
        query: service::Query::DescribeRecovery,
        buffer_offset: 13,
        buffer: handle(30, HandleType::Buffer),
    }
}
fn received(request: service::Request, role: u64) -> ReceivedInvocationEnvelope {
    let caller = ReceivedCallerIdentity {
        process_slot: 4,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: role,
        workspace_id: 1,
        package_instance_id: role,
        issuer_revision: 7,
    };
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    words[..5].copy_from_slice(&request.descriptor_words());
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    attachments[0] = request.buffer;
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: service::INTERFACE_REVISION,
        operation: request.operation(),
        inline_count: 0,
        descriptor_word_count: request.descriptor_word_count(),
        attachment_count: 1,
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
struct Page([u8; 4096]);

fn serve(
    history: &mut RecoveredHistory,
    envelope: ReceivedInvocationEnvelope,
    window: Result<shared::kernel_abi::BufferLocalWindowObservation, KernelCallError>,
    commit_error: Option<KernelCallError>,
    normal: Result<[u64; 3], KernelCallError>,
) -> (
    Result<(), KernelCallError>,
    Vec<&'static str>,
    Option<(u32, [u64; 2])>,
) {
    let initial = identity_initial_handles();
    let handles = runtime_handles();
    let mut events = Vec::new();
    let mut committed = None;
    let reply = handle(31, HandleType::Reply);
    let rights = shared::identity_membership::Rights {
        admission: shared::identity_membership::admission::ENTER,
        membership: shared::identity_membership::membership::INSPECT
            | shared::identity_membership::membership::MANAGE,
        workspace: shared::identity_membership::workspace::MANAGE,
    };
    // Creation lookup and pre-transaction Unavailable paths never dereference the Raw window.
    let result = unsafe { receive_with(handles, policy(), source(10), rights, history,
        RawHandle::INVALID, core::ptr::null_mut(), &mut crate::identity_admission::AdmissionState::new(),None,&mut |call| {
        let DecodedKernelRequest::CapInvoke(cap) =
            decode_request(call.call() as u64, call.words()).unwrap()
        else {
            panic!("unexpected trap")
        };
        if cap.target == initial[IDENTITY_CLOCK_SLOT as usize] {
            assert_eq!(cap.control.operation(), CLOCK_OPERATION_NOW);
            events.push("clock");
            Ok(KernelCallSuccess { words: [100, 1, 1000] })
        } else if cap.target == initial[IDENTITY_PROVIDER_SLOT as usize] {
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
        } else if cap.target == reply
            && cap.control.operation() == REPLY_OPERATION_DESCRIBE_CALLER_SOURCE
        {
            assert_eq!(
                cap.inline_words[1],
                shared::caller_source::OBSERVATION_BYTES as u64
            );
            events.push("caller");
            let observation = source(envelope.origin.subject_role).encode();
            // SAFETY: the request provides the writable caller-source result buffer.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    observation.as_ptr(),
                    cap.inline_words[0] as *mut u8,
                    observation.len(),
                );
            }
            Ok(KernelCallSuccess { words: [0, 0, 0] })
        } else if cap.target == handles[0]
            && cap.control.operation() == PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE
        {
            assert_eq!(cap.deadline, envelope.deadline);
            events.push("normal");
            normal.map(|words| KernelCallSuccess { words })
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
        } else if cap.target == reply && cap.control.operation() == REPLY_OPERATION_COMMIT {
            assert_eq!(cap.control.attachment_count(), 0);
            events.push("commit");
            committed = Some((cap.deadline.ticks as u32, cap.inline_words));
            commit_error.map_or(Ok(KernelCallSuccess { words: [0, 0, 0] }), Err)
        } else {
            panic!("unexpected target {cap:?}");
        }
    }) };
    (result, events, committed)
}

#[test]
fn one_receive_routes_creation_through_live_normal_without_changing_read_calls() {
    let creation = |operation| {
        let creation = service::CreationRequest { creation: operation, buffer_offset: 0,
            buffer: handle(30, HandleType::Buffer) };
        let mut envelope = received(request(), 10);
        envelope.operation = creation.operation();
        envelope.descriptor_word_count = creation.descriptor_word_count();
        envelope.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        envelope.descriptor_words[..7].copy_from_slice(&creation.descriptor_words());
        envelope
    };
    let unavailable = Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
    let no_window = Err(KernelCallError::NonCanonicalSuccess);
    for operation in [
        service::CreationOperation::PrepareFirst { operation: [1; 32], input_bytes: 81 },
        service::CreationOperation::CommitFirst { prepare_event: [2; 32], credential_id: 1, credential_generation: 1 },
        service::CreationOperation::ResolveOperation { operation: [1; 32] },
    ] {
        let mut history = RecoveredHistory::new();
        let (result, events, committed) = serve(&mut history, creation(operation), no_window, None, unavailable);
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "caller", "normal", "commit"]);
        assert_eq!(committed, Some((Status::Unavailable as u32, [0; 2])));
    }
    let mut history = RecoveredHistory::new();
    history.recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!()).unwrap();
    let lookup = creation(service::CreationOperation::ResolveOperation { operation: [1; 32] });
    let (result, events, committed) = serve(&mut history, lookup, no_window, None, Ok([6, 19, 0]));
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "normal", "commit"]);
    assert_eq!(committed, Some((Status::NotFound as u32, [0; 2])));
    let mut unauthorized = lookup;
    unauthorized.origin.package_instance_id = 11;
    unauthorized.origin.subject_role = 11;
    unauthorized.current_sender = unauthorized.origin;
    let (result, events, committed) = serve(&mut history, unauthorized, no_window, None, unavailable);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "commit"]);
    assert_eq!(committed, Some((Status::NotAuthorized as u32, [0; 2])));
    let mut page = Page([0xa5; 4096]);
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(page.0.as_mut_ptr() as u64,
        4096, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).unwrap();
    let (result, events, committed) = serve(&mut history, received(request(), 10), Ok(window), None, unavailable);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "describe", "commit"]);
    assert_eq!(committed, Some((Status::Success as u32, [104, 0])));
}

#[test]
fn authentication_lookup_uses_current_created_history_and_authorizes_before_describe() {
    let mut history = RecoveredHistory::new();
    history.recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!()).unwrap();
    let request = service::AuthenticationRequest { buffer_offset: 0, login_bytes: 5,
        buffer: handle(30, HandleType::Buffer) };
    let envelope = |role| {
        let mut e = received(self::request(), role);
        e.operation = service::RESOLVE_FOR_AUTHENTICATION;
        e.descriptor_word_count = 2;
        e.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        e.descriptor_words[..2].copy_from_slice(&[0, 5]);
        e
    };
    let mut page = Page([0; 4096]);
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(page.0.as_mut_ptr() as u64,
        4096, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE).unwrap();
    let no_normal = Err(KernelCallError::NonCanonicalSuccess);
    page.0[..5].copy_from_slice(b"owner");
    let (result, events, committed) = serve(&mut history, envelope(10), Ok(window), None, no_normal);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "describe", "commit"]);
    assert_eq!(committed, Some((Status::NotFound as u32, [0; 2])));

    let input = service::FirstCreationInput { origin: envelope(10).origin,
        login_name: "owner", display_name: None };
    let rights = shared::credential_service::INITIAL_OWNER_RIGHTS;
    let prepared = history.prepare_first([3; 32], &input, (6, 19), rights).unwrap();
    let event = shared::raw_store::raw_store_object_id(&prepared.journal);
    history.retain_creation(prepared).unwrap();
    let (_, _, committed) = serve(&mut history, envelope(10), Ok(window), None, no_normal);
    assert_eq!(committed, Some((Status::NotFound as u32, [0; 2])));
    let created = history.commit_first(event, 7, 1, (6, 19), rights).unwrap();
    history.retain_creation(created).unwrap();
    let (result, events, committed) = serve(&mut history, envelope(10), Ok(window), None, no_normal);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "describe", "commit"]);
    let (status, words) = committed.unwrap();
    assert_eq!(status, Status::Success as u32);
    let bytes = &page.0[..words[0] as usize];
    let observation = request.parse_observation([9; 32], "owner", bytes).unwrap();
    let entry = observation.entry.unwrap();
    assert_eq!(entry.record().input().credential_id, 7);
    assert_eq!(entry.user().input().login_name, "owner");
    assert!(request.parse_observation([9; 32], "Owner", bytes).is_err());
    assert!(request.parse_observation([8; 32], "owner", bytes).is_err());

    page.0.fill(0xa5);
    let (result, events, committed) = serve(&mut history, envelope(11), Ok(window), None, no_normal);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "commit"]);
    assert_eq!(committed, Some((Status::NotAuthorized as u32, [0; 2])));
    assert!(page.0.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn provider_copies_only_encoded_prefix_after_current_window_check() {
    let mut page = Page([0xa5; 4096]);
    let owner = page.0.as_mut_ptr();
    let window = shared::kernel_abi::BufferLocalWindowObservation::new(
        owner as u64,
        4096,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
    )
    .unwrap();
    let mut history = RecoveredHistory::new();
    history
        .recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    let (result, events, committed) = serve(&mut history, received(request(), 10), Ok(window), None, Err(KernelCallError::NonCanonicalSuccess));
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "describe", "commit"]);
    assert_eq!(committed, Some((Status::Success as u32, [104, 0])));
    assert!(
        page.0[..13]
            .iter()
            .chain(page.0[117..].iter())
            .all(|b| *b == 0xa5)
    );
    let observation = service::Observation::parse(request(), [9; 32], &page.0[13..117]).unwrap();
    assert!(observation.head.is_none() && observation.entry.is_none());
    assert_eq!((observation.sequence, observation.created_users), (0, 0));
}

#[test]
fn authorization_precedes_history_and_mapping_and_missing_event_never_writes() {
    let mut uninitialized = RecoveredHistory::new();
    let error = Err(KernelCallError::NonCanonicalSuccess);
    let (result, events, committed) = serve(&mut uninitialized, received(request(), 12), error, None, Err(KernelCallError::NonCanonicalSuccess));
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "caller", "commit"]);
    assert_eq!(committed, Some((Status::NotAuthorized as u32, [0, 0])));
    let request = service::Request {
        query: service::Query::ResolveCreation { event: [1; 32] },
        ..request()
    };
    let mut history = RecoveredHistory::new();
    history
        .recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    for (role, status) in [(10, Status::NotFound), (11, Status::NotAuthorized)] {
        let (result, events, committed) = serve(&mut history, received(request, role), error, None, Err(KernelCallError::NonCanonicalSuccess));
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "caller", "commit"]);
        assert_eq!(committed, Some((status as u32, [0, 0])));
    }
}

#[test]
fn rejected_windows_do_not_write_and_late_reply_cancellation_is_terminal() {
    let mut page = Page([0xa5; 4096]);
    let owner = page.0.as_mut_ptr();
    let mut history = RecoveredHistory::new();
    history
        .recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
        .unwrap();
    for case in 0..4 {
        let mut request = request();
        if case == 1 {
            request.buffer_offset = 4000;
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
            &mut history,
            received(request, 10),
            window,
            Some(KernelCallError::Kernel(KernelStatus::Cancelled)),
            Err(KernelCallError::NonCanonicalSuccess),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "caller", "describe", "commit"]);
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
        assert_eq!(page.0, [0xa5; 4096]);
    }
}

fn acquire(
    replies: &[MmSystemMemoryReply],
    close_failure: bool,
) -> (Result<RawHandle, KernelCallError>, Vec<&'static str>) {
    let initial = identity_initial_handles();
    let handles = runtime_handles();
    let invocation = handle(32, HandleType::Invocation);
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: IDENTITY_RAW_READ_PROFILE_KEY,
    };
    let end = AbsoluteDeadline::new(100 + IDENTITY_RAW_REQUEST_WINDOW_TICKS, 1);
    let mut completed = 0;
    let mut events = Vec::new();
    let result = acquire_with(handles, 0x10000, &mut |call| {
        match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                events.push("yield");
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
                Ok(KernelCallSuccess {
                    words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                })
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == initial[2] => {
                events.push("clock");
                Ok(KernelCallSuccess { words: [100, 1, 0] })
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == initial[4] => {
                assert_eq!(
                    call,
                    TrapCall::mm_system_memory_invoke_start(
                        initial[4],
                        request,
                        RawHandle::INVALID,
                        end
                    )
                    .unwrap()
                );
                events.push("start");
                Ok(KernelCallSuccess {
                    words: [invocation.raw(), 0, 0],
                })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == invocation
                    && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
            {
                events.push("take");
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
                // SAFETY: TakeResult supplies its bounded live output range.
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
                if close_failure {
                    Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                } else {
                    Ok(KernelCallSuccess { words: [0, 0, 0] })
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    });
    (result, events)
}

#[test]
fn mm_pending_retries_same_request_and_deadline_but_close_failure_prevents_retry() {
    let buffer = handle(30, HandleType::Buffer);
    let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    let window = MmSystemMemoryReply::BulkBufferWindow {
        buffer,
        gva: 0x10000,
        length: 4096,
    };
    let (result, events) = acquire(&[pending, window], false);
    assert_eq!(result, Ok(buffer));
    assert_eq!(
        events,
        [
            "clock", "start", "wait", "take", "close", "yield", "start", "wait", "take", "close"
        ]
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
            length: 4096,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: handle(30, HandleType::Buffer),
            gva: 0x10000,
            length: 8192,
        },
        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::NotAuthorized),
    ] {
        let (result, events) = acquire(&[reply], false);
        assert!(result.is_err());
        assert_eq!(events, ["clock", "start", "wait", "take", "close"]);
    }
}
