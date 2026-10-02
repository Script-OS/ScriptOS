extern crate std;
use super::*;
use shared::kernel_abi::*;
use std::vec::Vec;

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}
fn policy() -> CallerPolicy {
    CallerPolicy::new(ProcessBootContextObservation::new(7, 9, 1).unwrap(), 10, 11).unwrap()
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
    history: &RecoveredHistory,
    envelope: ReceivedInvocationEnvelope,
    window: Result<shared::kernel_abi::BufferLocalWindowObservation, KernelCallError>,
    commit_error: Option<KernelCallError>,
) -> (
    Result<(), KernelCallError>,
    Vec<&'static str>,
    Option<(u32, [u64; 2])>,
) {
    let initial = identity_initial_handles();
    let mut events = Vec::new();
    let mut committed = None;
    let reply = handle(31, HandleType::Reply);
    let result = receive_with(policy(), history, &mut |call| {
        let DecodedKernelRequest::CapInvoke(cap) =
            decode_request(call.call() as u64, call.words()).unwrap()
        else {
            panic!("unexpected trap")
        };
        if cap.target == initial[IDENTITY_CLOCK_SLOT as usize] {
            assert_eq!(cap.control.operation(), CLOCK_OPERATION_NOW);
            events.push("clock");
            Ok(KernelCallSuccess { words: [100, 1, 0] })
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
        } else if cap.target == reply {
            assert_eq!(cap.control.operation(), REPLY_OPERATION_COMMIT);
            assert_eq!(cap.control.attachment_count(), 0);
            events.push("commit");
            committed = Some((cap.deadline.ticks as u32, cap.inline_words));
            commit_error.map_or(Ok(KernelCallSuccess { words: [0, 0, 0] }), Err)
        } else {
            panic!("unexpected target {cap:?}");
        }
    });
    (result, events, committed)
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
    let (result, events, committed) = serve(&history, received(request(), 10), Ok(window), None);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "describe", "commit"]);
    assert_eq!(committed, Some((Status::Success as u32, [104, 0])));
    assert!(page.0[..13]
        .iter()
        .chain(page.0[117..].iter())
        .all(|b| *b == 0xa5));
    let observation = service::Observation::parse(request(), [9; 32], &page.0[13..117]).unwrap();
    assert!(observation.head.is_none() && observation.entry.is_none());
    assert_eq!((observation.sequence, observation.created_users), (0, 0));
}

#[test]
fn authorization_precedes_history_and_mapping_and_missing_event_never_writes() {
    let uninitialized = RecoveredHistory::new();
    let error = Err(KernelCallError::NonCanonicalSuccess);
    let (result, events, committed) = serve(&uninitialized, received(request(), 12), error, None);
    assert_eq!(result, Ok(()));
    assert_eq!(events, ["clock", "receive", "commit"]);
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
        let (result, events, committed) = serve(&history, received(request, role), error, None);
        assert_eq!(result, Ok(()));
        assert_eq!(events, ["clock", "receive", "commit"]);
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
            &history,
            received(request, 10),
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
        assert_eq!(page.0, [0xa5; 4096]);
    }
}

fn acquire(
    replies: &[MmSystemMemoryReply],
    close_failure: bool,
) -> (Result<RawHandle, KernelCallError>, Vec<&'static str>) {
    let initial = identity_initial_handles();
    let invocation = handle(32, HandleType::Invocation);
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: IDENTITY_RAW_READ_PROFILE_KEY,
    };
    let end = AbsoluteDeadline::new(100 + IDENTITY_RAW_REQUEST_WINDOW_TICKS, 1);
    let mut completed = 0;
    let mut events = Vec::new();
    let result = acquire_with(0x10000, &mut |call| {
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
