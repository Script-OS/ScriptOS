extern crate std;

use super::*;
use shared::kernel_abi::*;
use shared::raw_store::{RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_SEGMENT_BYTES};
use std::{collections::VecDeque, vec, vec::Vec};

fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}
fn runtime_handles() -> [RawHandle; 6] {
    let old = system_boot::identity_initial_handles();
    [
        old[0],
        handle(24, HandleType::Namespace),
        old[2],
        old[1],
        old[3],
        old[4],
    ]
}
fn buffer() -> RawHandle {
    handle(30, HandleType::Buffer)
}
fn snapshot() -> RawHandle {
    handle(20, HandleType::Buffer)
}
fn invocation() -> RawHandle {
    handle(21, HandleType::Invocation)
}
fn request() -> Request {
    Request::DescribeSession {
        buffer_offset: 0,
        buffer: buffer(),
    }
}
fn envelope(status: Status, words: [u64; 2]) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: words,
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}
fn session() -> RawStoreSessionObservation {
    RawStoreSessionObservation::new(
        shared::raw_store::RawStoreSessionState::RecoveredOpen,
        4096,
        [9; 32],
        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_MINIMUM_CAPACITY_BYTES,
        RAW_STORE_PAGE_BYTES as u64,
        7,
        2,
        1,
        1,
        [1; 32],
        [2; 32],
        [3; 32],
        [4; 32],
        1,
        1,
        0,
    )
    .unwrap()
}
fn object_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Clock,
    Snapshot,
    Start,
    SnapshotClose,
    Wait,
    Cancel,
    Take,
    Close,
}
use Event::*;

struct Response {
    request: Request,
    envelope: InvocationResultEnvelope,
    body: Vec<u8>,
}
struct Fake {
    owner: *mut u8,
    responses: VecDeque<Response>,
    active: Option<Response>,
    faults: VecDeque<(Event, KernelCallError)>,
    events: Vec<Event>,
    waits: Vec<AbsoluteDeadline>,
    snapshot_end: Option<AbsoluteDeadline>,
    clocks: u64,
}
impl Fake {
    fn new(owner: *mut u8, responses: Vec<Response>) -> Self {
        Self {
            owner,
            responses: responses.into(),
            active: None,
            faults: VecDeque::new(),
            events: Vec::new(),
            waits: Vec::new(),
            snapshot_end: None,
            clocks: 0,
        }
    }
    fn single() -> Self {
        Self::new(
            core::ptr::null_mut(),
            vec![Response {
                request: request(),
                envelope: envelope(
                    Status::Success,
                    [7, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
                ),
                body: vec![],
            }],
        )
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    // Only caller-owned live descriptor/result ranges supplied by recover_with are dereferenced.
    // The test owns the page for successful bodies; sentinel pages appear only on failed reads.
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let initial = system_boot::identity_initial_handles();
        let event = match decoded {
            DecodedKernelRequest::WaitControl(wait) => {
                assert_eq!(
                    wait.arguments,
                    WaitArguments::One {
                        target: invocation(),
                        interests: INVOCATION_TERMINAL,
                        expected: 0,
                    }
                );
                self.waits.push(wait.deadline);
                Wait
            }
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (target, CLOCK_OPERATION_NOW) if target == initial[2] => Clock,
                (target, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) if target == initial[0] => {
                    let expected = self
                        .responses
                        .front()
                        .unwrap()
                        .request
                        .encode_buffer_descriptor(cap.deadline)
                        .unwrap();
                    let bytes = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(bytes, expected.as_bytes());
                    self.snapshot_end = Some(cap.deadline);
                    Snapshot
                }
                (target, _) if target == initial[3] => {
                    assert_eq!(
                        call,
                        TrapCall::raw_store_service_invoke_start(
                            initial[3],
                            self.responses.front().unwrap().request,
                            snapshot(),
                            self.snapshot_end.unwrap(),
                        )
                        .unwrap()
                    );
                    assert!(self.active.is_none());
                    Start
                }
                (target, META_OPERATION_CLOSE) if target == snapshot() => SnapshotClose,
                (target, INVOCATION_OPERATION_CANCEL) if target == invocation() => Cancel,
                (target, INVOCATION_OPERATION_TAKE_RESULT) if target == invocation() => Take,
                (target, META_OPERATION_CLOSE) if target == invocation() => Close,
                _ => panic!("unexpected cap call {cap:?}"),
            },
            other => panic!("unexpected request {other:?}"),
        };
        self.events.push(event);
        if self.faults.front().is_some_and(|(next, _)| *next == event) {
            return Err(self.faults.pop_front().unwrap().1);
        }
        let words = match event {
            Clock => {
                self.clocks += 1;
                [100 * self.clocks, 1, 0]
            }
            Snapshot => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                [snapshot().raw(), cap.inline_words[1], 0]
            }
            Start => {
                self.active = self.responses.pop_front();
                [invocation().raw(), 0, 0]
            }
            Wait => [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            Take => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                let response = self.active.as_ref().unwrap();
                let output = core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                );
                let n = response.envelope.encode(output).unwrap();
                if !response.body.is_empty() {
                    assert!(!self.owner.is_null());
                    core::ptr::copy_nonoverlapping(
                        response.body.as_ptr(),
                        self.owner,
                        response.body.len(),
                    );
                }
                [n as u64, 0, 0]
            }
            Close => {
                self.active = None;
                [0, 0, 0]
            }
            Cancel | SnapshotClose => [0, 0, 0],
        };
        Ok(KernelCallSuccess { words })
    }
}

#[repr(align(4096))]
struct Page([u8; RAW_STORE_PAGE_BYTES]);

#[test]
fn successful_call_uses_exact_descriptor_and_one_invocation() {
    let mut fake = Fake::single();
    let reply = call_raw(&runtime_handles(), request(), &mut |call| unsafe {
        fake.run(call)
    })
    .unwrap();
    assert_eq!(
        reply.inline_words(),
        [7, RAW_STORE_SESSION_OBSERVATION_BYTES as u64]
    );
    assert_eq!(
        fake.events,
        [Clock, Snapshot, Start, SnapshotClose, Wait, Take, Close]
    );
    assert_eq!(
        fake.waits,
        [AbsoluteDeadline::new(
            100 + system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS,
            1
        )]
    );
}

#[test]
fn timeout_reaps_original_invocation_and_discards_late_success() {
    for timeout in [
        KernelStatus::DeadlineExceeded,
        KernelStatus::ClockEpochMismatch,
    ] {
        for cancel in [
            None,
            Some(KernelStatus::AlreadyCompleted),
            Some(KernelStatus::Cancelled),
        ] {
            let mut fake = Fake::single();
            fake.fail(Wait, timeout);
            if let Some(status) = cancel {
                fake.fail(Cancel, status);
            }
            let result = call_raw(&runtime_handles(), request(), &mut |call| unsafe {
                fake.run(call)
            });
            assert_eq!(
                result,
                Err(ReadError::Kernel(KernelCallError::Kernel(timeout)))
            );
            assert_eq!(
                fake.events,
                [
                    Clock,
                    Snapshot,
                    Start,
                    SnapshotClose,
                    Wait,
                    Cancel,
                    Clock,
                    Wait,
                    Take,
                    Close
                ]
            );
            assert_eq!(
                fake.waits,
                [
                    AbsoluteDeadline::new(100 + system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS, 1),
                    AbsoluteDeadline::new(200 + system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS, 1)
                ]
            );
            assert!(fake.active.is_none());
        }
    }
}

#[test]
fn descriptor_close_failure_still_reaps_and_invocation_close_failure_dominates_timeout() {
    let mut fake = Fake::single();
    fake.fail(SnapshotClose, KernelStatus::OperationDenied);
    assert_eq!(
        call_raw(&runtime_handles(), request(), &mut |call| unsafe {
            fake.run(call)
        }),
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    );
    assert_eq!(
        fake.events,
        [Clock, Snapshot, Start, SnapshotClose, Wait, Take, Close]
    );
    let mut fake = Fake::single();
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    fake.fail(Close, KernelStatus::OperationDenied);
    assert_eq!(
        call_raw(&runtime_handles(), request(), &mut |call| unsafe {
            fake.run(call)
        }),
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    );
    assert!(fake.events.ends_with(&[Take, Close]));
}

#[test]
fn failed_take_and_failed_cleanup_wait_never_read_owner_or_keep_previous_history() {
    for failures in [
        vec![(Take, KernelStatus::WrongState)],
        vec![
            (Wait, KernelStatus::DeadlineExceeded),
            (Wait, KernelStatus::DeadlineExceeded),
        ],
    ] {
        // This aligned sentinel is never dereferenceable; only the failure path may receive it.
        let sentinel = RAW_STORE_PAGE_BYTES as *const u8;
        let mut history = RecoveredHistory::new();
        history
            .recover([9; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
            .unwrap();
        let mut fake = Fake::single();
        for (event, status) in failures {
            fake.fail(event, status);
        }
        let result = unsafe {
            recover_with(
                &mut history,
                runtime_handles(),
                buffer(),
                sentinel,
                &mut |call| fake.run(call),
            )
        };
        assert_eq!(
            result,
            Err(RecoveryError::Source(ReadError::Kernel(
                KernelCallError::NonCanonicalSuccess
            )))
        );
        assert!(history.summary().is_none());
        assert_eq!(fake.events.last(), Some(&Close));
    }
}

#[test]
fn missing_head_is_empty_but_session_and_head_errors_invalidate_recovery() {
    for status in [
        Status::NotFound,
        Status::Unavailable,
        Status::ResourceExhausted,
    ] {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(
            owner,
            vec![
                Response {
                    request: request(),
                    envelope: envelope(
                        Status::Success,
                        [7, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
                    ),
                    body: session().to_le_bytes().to_vec(),
                },
                Response {
                    request: Request::ReadRef {
                        ref_key: words(identity_creation::head_ref_key()),
                        buffer_offset: 0,
                        buffer: buffer(),
                    },
                    envelope: envelope(status, [0, 0]),
                    body: vec![],
                },
            ],
        );
        let mut history = RecoveredHistory::new();
        history
            .recover([8; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
            .unwrap();
        let result = unsafe {
            recover_with(
                &mut history,
                runtime_handles(),
                buffer(),
                owner,
                &mut |call| fake.run(call),
            )
        };
        if status == Status::NotFound {
            assert_eq!(
                result.unwrap(),
                identity_creation::HistorySummary {
                    latest: None,
                    created_users: 0
                }
            );
            assert!(history.summary().is_some());
        } else {
            assert_eq!(
                result,
                Err(RecoveryError::Source(ReadError::Provider(status)))
            );
            assert!(history.summary().is_none());
        }
        // A Session failure must also invalidate a previous successful empty recovery.
        history
            .recover([8; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
            .unwrap();
        let error = KernelCallError::Kernel(KernelStatus::ClockEpochMismatch);
        assert_eq!(
            unsafe {
                recover_with(
                    &mut history,
                    runtime_handles(),
                    buffer(),
                    owner,
                    &mut |_| Err(error),
                )
            },
            Err(RecoveryError::Source(ReadError::Kernel(error)))
        );
        assert!(history.summary().is_none());
    }
}

#[test]
fn body_echo_and_complete_object_binding_reject_partial_or_corrupt_output() {
    let session_bytes = session().to_le_bytes();
    assert_eq!(
        session_store(
            RawStoreServiceReply::describe_session(8).unwrap(),
            &session_bytes
        ),
        Err(ReadError::Body)
    );
    assert_eq!(
        session_store(
            RawStoreServiceReply::describe_session(7).unwrap(),
            &session_bytes
        ),
        Ok([9; 32])
    );
    let head = RawStoreRefObservation::new([3; 32], 2)
        .unwrap()
        .to_le_bytes();
    assert_eq!(
        ref_head(RawStoreServiceReply::read_ref(3).unwrap(), &head),
        Err(ReadError::Body)
    );
    assert_eq!(
        ref_head(RawStoreServiceReply::read_ref(2).unwrap(), &head),
        Ok([3; 32])
    );
    assert_eq!(
        complete_length(RawStoreServiceReply::read_object_range(3, 3).unwrap(), 8),
        Ok(3)
    );
    for (total, copied, capacity) in [(3, 2, 8), (9, 9, 8), (4097, 4097, 8192)] {
        assert_eq!(
            complete_length(
                RawStoreServiceReply::read_object_range(total, copied).unwrap(),
                capacity
            ),
            Err(ReadError::Body)
        );
    }
    let mut output = [0xa5; 8];
    assert_eq!(
        copy_object([1; 32], b"abc", &mut output),
        Err(ReadError::Body)
    );
    assert_eq!(output, [0xa5; 8]);
    assert_eq!(copy_object(object_id(b"abc"), b"abc", &mut output), Ok(3));
    assert_eq!(output, [b'a', b'b', b'c', 0xa5, 0xa5, 0xa5, 0xa5, 0xa5]);
}

#[test]
fn native_reader_fetches_original_history_and_never_turns_missing_or_bad_object_into_absence() {
    use shared::identity_user_record as user;
    let origin = ReceivedCallerIdentity {
        process_slot: 4,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 9,
        workspace_id: 1,
        package_instance_id: 9,
        issuer_revision: 7,
    };
    let mut user_bytes = [0; user::MAX_BYTES];
    let n = user::encode(
        &user::RecordInput {
            user_id: 1,
            identity_revision: 1,
            created_by: origin,
            creation_operation: [5; 32],
            state: user::UserState::Active,
            login_name: "x",
            display_name: None,
        },
        &mut user_bytes,
    )
    .unwrap();
    assert_eq!(n, 137);
    let fields = identity_creation::RecordInput {
        phase: identity_creation::Phase::Prepare,
        kind: identity_creation::CreationKind::Bootstrap,
        sequence: 1,
        reserved_user_id: 1,
        previous: [0; 32],
        store_id: [9; 32],
        user_record: object_id(&user_bytes[..n]),
        initial_membership: [0; 32],
        credential_id: 0,
        credential_generation: 0,
    };
    let mut journal = [0; identity_creation::BYTES];
    identity_creation::encode(&fields, &mut journal).unwrap();
    let head = object_id(&journal);
    for case in 0..4 {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let (last_envelope, mut body) = match case {
            1 => (envelope(Status::NotFound, [0, 0]), vec![]),
            // A valid raw range reply is still not a complete Identity object.
            3 => (
                envelope(Status::Success, [500, user::MAX_BYTES as u64]),
                user_bytes.to_vec(),
            ),
            _ => (
                envelope(Status::Success, [n as u64, n as u64]),
                user_bytes[..n].to_vec(),
            ),
        };
        if case == 2 {
            body[n - 1] = b'y';
        }
        let mut fake = Fake::new(
            owner,
            vec![
                Response {
                    request: request(),
                    envelope: envelope(
                        Status::Success,
                        [7, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
                    ),
                    body: session().to_le_bytes().to_vec(),
                },
                Response {
                    request: Request::ReadRef {
                        ref_key: words(identity_creation::head_ref_key()),
                        buffer_offset: 0,
                        buffer: buffer(),
                    },
                    envelope: envelope(Status::Success, [1, 56]),
                    body: RawStoreRefObservation::new(head, 1)
                        .unwrap()
                        .to_le_bytes()
                        .to_vec(),
                },
                Response {
                    request: Request::ReadObjectRange {
                        object_id: words(head),
                        object_offset: 0,
                        requested_bytes: journal.len() as u64,
                        buffer_offset: 0,
                        buffer: buffer(),
                    },
                    envelope: envelope(Status::Success, [journal.len() as u64; 2]),
                    body: journal.to_vec(),
                },
                Response {
                    request: Request::ReadObjectRange {
                        object_id: words(fields.user_record),
                        object_offset: 0,
                        requested_bytes: user::MAX_BYTES as u64,
                        buffer_offset: 0,
                        buffer: buffer(),
                    },
                    envelope: last_envelope,
                    body,
                },
            ],
        );
        let mut history = RecoveredHistory::new();
        history
            .recover([8; 32], Ok::<_, ()>(None), 64, |_, _| unreachable!())
            .unwrap();
        let result = unsafe {
            recover_with(
                &mut history,
                runtime_handles(),
                buffer(),
                owner,
                &mut |call| fake.run(call),
            )
        };
        if case == 0 {
            let expected = identity_creation::HistorySummary {
                latest: Some(fields),
                created_users: 0,
            };
            assert_eq!(result, Ok(expected));
            assert_eq!(history.summary(), Some(expected));
        } else {
            let expected = if case == 1 {
                ReadError::Provider(Status::NotFound)
            } else {
                ReadError::Body
            };
            assert_eq!(result, Err(RecoveryError::Source(expected)));
            assert!(history.summary().is_none());
        }
        assert!(fake.responses.is_empty() && fake.active.is_none());
        assert_eq!(
            fake.events.iter().filter(|event| **event == Start).count(),
            4
        );
    }
}

#[test]
fn recovery_failure_keeps_kernel_formula_and_appends_class_and_detail_to_other_classes() {
    // The exact guest fail() digest: the sealed prefix, then each u32 little-endian.
    let digest = |words: &[u32]| {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Identity Failure v1\0");
        for word in words {
            hash.update(&word.to_le_bytes());
        }
        *hash.finalize().as_bytes()
    };
    // A Kernel source failure keeps the legacy two-word formula (stage 5, mapped status)
    // with no class or detail word; OperationDenied is the KernelCallError::Kernel payload
    // the descriptor-close tests above already exercise. The stage is the guest's
    // `Stage::Recovery` = 5, as in bin/identity.rs.
    let error = KernelCallError::Kernel(KernelStatus::OperationDenied);
    assert_eq!(
        recovery_failure(5, RecoveryError::Source(ReadError::Kernel(error))),
        (
            KernelStatus::OperationDenied,
            digest(&[5, KernelStatus::OperationDenied as u32])
        )
    );
    // Every other class stays WrongState and appends its class/detail words after the
    // legacy pair: History(Head) = class 4 detail 5.
    assert_eq!(
        recovery_failure(5, RecoveryError::History(identity_creation::Error::Head)),
        (KernelStatus::WrongState, digest(&[5, 22, 4, 5]))
    );
    // Provider(NotFound) = class 2, detail 3 (RawStoreProviderStatus::NotFound = 3).
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Provider(Status::NotFound))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 2, 3]))
    );
    // Protocol detail separates the RawStoreServiceProtocolError variants explicitly (the
    // enum has no repr): InvalidShape=1, UnsupportedOperation=2, NonCanonicalReply=3, and
    // Transport/Delivery append their mapped KernelStatus after the detail (WouldBlock=10).
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::InvalidShape
            ))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 1, 1]))
    );
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::UnsupportedOperation
            ))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 1, 2]))
    );
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::NonCanonicalReply
            ))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 1, 3]))
    );
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::Transport(
                    KernelStatus::WouldBlock
                )
            ))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 1, 4, 10]))
    );
    assert_eq!(
        recovery_failure(
            5,
            RecoveryError::Source(ReadError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::Delivery(
                    KernelStatus::WouldBlock
                )
            ))
        ),
        (KernelStatus::WrongState, digest(&[5, 22, 1, 5, 10]))
    );
    assert_eq!(
        recovery_failure(5, RecoveryError::Source(ReadError::Body)),
        (KernelStatus::WrongState, digest(&[5, 22, 3, 0]))
    );
    assert_eq!(
        recovery_failure(5, RecoveryError::ObjectBinding),
        (KernelStatus::WrongState, digest(&[5, 22, 5, 0]))
    );
}

#[test]
fn first_creation_cas_reply_loss_recovers_same_operation_without_second_user_or_head() {
    use shared::{identity_service as service, identity_membership as member, raw_store_service::RawStoreCommitDisposition};
    use std::collections::BTreeMap;
    const STORE: [u8; 32] = [9; 32];
    struct Store {
        anchor: u64,
        head: Option<([u8; 32], u64)>,
        objects: BTreeMap<[u8; 32], Vec<u8>>,
        put: Option<(u64, [u8; 32], usize, Vec<u8>)>,
        cas: usize,
        lose_cas_reply: bool,
    }
    impl Store {
        unsafe fn call(&mut self, request: Request, page: *mut u8) -> Result<RawStoreServiceReply, ReadError> {
            Ok(match request {
                Request::DescribeSession {..} => {
                    let body = RawStoreSessionObservation::new(
                        shared::raw_store::RawStoreSessionState::RecoveredOpen, 4096, STORE,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
                        RAW_STORE_MINIMUM_CAPACITY_BYTES, 4096, self.anchor, 2, 1, 1,
                        [1;32], [2;32], [3;32], [4;32], 1, 1, 0).unwrap().to_le_bytes();
                    core::ptr::copy_nonoverlapping(body.as_ptr(), page, body.len());
                    RawStoreServiceReply::describe_session(self.anchor).unwrap()
                }
                Request::ReadRef { ref_key, .. } => {
                    assert_eq!(ref_key, words(identity_creation::head_ref_key()));
                    match self.head {
                        None => RawStoreServiceReply::failure(request.operation(), Status::NotFound).unwrap(),
                        Some((id, sequence)) => {
                            let body = RawStoreRefObservation::new(id, sequence).unwrap().to_le_bytes();
                            core::ptr::copy_nonoverlapping(body.as_ptr(), page, body.len());
                            RawStoreServiceReply::read_ref(sequence).unwrap()
                        }
                    }
                }
                Request::BeginObjectPut { operation_id, expected_object_id, total_bytes } => {
                    assert_eq!(operation_id, self.anchor + 1);
                    assert!(self.put.is_none());
                    let mut id = [0;32];
                    for (b,w) in id.chunks_exact_mut(8).zip(expected_object_id) { b.copy_from_slice(&w.to_le_bytes()); }
                    self.put = Some((operation_id,id,total_bytes as usize,Vec::new()));
                    RawStoreServiceReply::object_put_progress(request.operation(),0,total_bytes).unwrap()
                }
                Request::WriteObjectChunk { operation_id, object_offset, chunk_bytes, .. } => {
                    let (op,_,length,body) = self.put.as_mut().unwrap();
                    assert_eq!(operation_id,*op); assert_eq!(object_offset as usize,body.len());
                    body.extend_from_slice(core::slice::from_raw_parts(page,chunk_bytes as usize));
                    RawStoreServiceReply::object_put_progress(request.operation(),body.len() as u64,*length as u64).unwrap()
                }
                Request::CommitObjectPut { operation_id } => {
                    let (op,id,length,body) = self.put.take().unwrap();
                    assert_eq!(operation_id,op); assert_eq!(body.len(),length);
                    assert_eq!(shared::raw_store::raw_store_object_id(&body),id);
                    let existed = self.objects.insert(id,body).is_some(); self.anchor+=1;
                    RawStoreServiceReply::object_put_committed(self.anchor,if existed { RawStoreCommitDisposition::Deduplicated } else { RawStoreCommitDisposition::New }).unwrap()
                }
                Request::CompareExchangeRef { operation_id, ref_key, expected_object_id, expected_ref_sequence, desired_object_id } => {
                    assert_eq!(operation_id,self.anchor+1);
                    assert_eq!(ref_key,words(identity_creation::head_ref_key()));
                    let (old,sequence) = self.head.unwrap_or(([0;32],0));
                    assert_eq!(expected_object_id,words(old)); assert_eq!(expected_ref_sequence,sequence);
                    let mut desired = [0;32];
                    for (b,w) in desired.chunks_exact_mut(8).zip(desired_object_id) { b.copy_from_slice(&w.to_le_bytes()); }
                    assert!(self.objects.contains_key(&desired));
                    self.anchor+=1; self.head=Some((desired,self.anchor)); self.cas+=1;
                    if self.lose_cas_reply { self.lose_cas_reply=false; return Err(ReadError::Kernel(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))); }
                    RawStoreServiceReply::ref_compared_exchange(self.anchor,self.anchor).unwrap()
                }
                other => panic!("unexpected creation Raw call {other:?}"),
            })
        }
        fn recover(&self, history: &mut RecoveredHistory) {
            history.recover(STORE,Ok::<_,()>(self.head.map(|h|h.0)),64,|id,out| {
                let bytes=&self.objects[&id]; out[..bytes.len()].copy_from_slice(bytes); Ok(bytes.len())
            }).unwrap();
        }
    }
    #[repr(align(4096))]
    struct Page([u8;4096]);
    let mut page=Page([0;4096]); let ptr=page.0.as_mut_ptr();
    let mut store=Store { anchor:100, head:None, objects:BTreeMap::new(), put:None, cas:0, lose_cas_reply:true };
    let mut history=RecoveredHistory::new(); store.recover(&mut history);
    let origin=ReceivedCallerIdentity { process_slot:10,process_generation:1,subject_kind:ReceivedSubjectKind::System,
        issuer_kind:ReceivedIssuerKind::Assembler,workspace_generation:1,subject_primary:7,subject_role:5,
        workspace_id:1,package_instance_id:5,issuer_revision:7 };
    let input=service::FirstCreationInput { origin,login_name:"member",display_name:Some("Member") };
    let mut encoded=[0;service::MAX_FIRST_INPUT_BYTES]; let length=input.encode(&mut encoded).unwrap();
    let operation=[8;32];
    let prepare=service::CreationRequest { creation:service::CreationOperation::PrepareFirst { operation,input_bytes:length as u64 },buffer_offset:0,buffer:buffer() };
    let rights=member::Rights { admission:member::admission::ENTER,membership:0,workspace:0 };
    let mut output=[0;service::MAX_OBSERVATION_BYTES];
    let result=unsafe { creation_with(&mut history,prepare,Some(&input),(2,3),rights,buffer(),ptr,&mut output,&mut |r|store.call(r,ptr)) };
    assert!(matches!(result,Err(CreationError::Source(_))));
    assert!(history.summary().is_none()); assert_eq!(store.cas,1);
    store.recover(&mut history);
    let n=unsafe { creation_with(&mut history,prepare,Some(&input),(2,3),rights,buffer(),ptr,&mut output,&mut |_|panic!("replay must not issue another Raw mutation")) }.unwrap();
    let observation=prepare.parse_observation(STORE,&output[..n]).unwrap();
    let prepared=observation.entry.unwrap();
    let prepare_event=prepared.record().raw_object_id(); let allocated=prepared.user().input().user_id;
    assert_eq!(prepared.record().input().phase,identity_creation::Phase::Prepare);
    assert_eq!(prepared.user().input().created_by,origin);
    assert_eq!(prepared.membership().unwrap().input().workspace_generation,3);
    let commit=service::CreationRequest { creation:service::CreationOperation::CommitFirst { prepare_event,credential_id:33,credential_generation:1 },..prepare };
    store.lose_cas_reply=true;
    let result=unsafe { creation_with(&mut history,commit,None,(2,3),rights,buffer(),ptr,&mut output,&mut |r|store.call(r,ptr)) };
    assert!(matches!(result,Err(CreationError::Source(_)))); assert!(history.summary().is_none()); assert_eq!(store.cas,2);
    store.recover(&mut history);
    let n=unsafe { creation_with(&mut history,commit,None,(2,3),rights,buffer(),ptr,&mut output,&mut |_|panic!("commit replay must not issue another Raw mutation")) }.unwrap();
    let observation=commit.parse_observation(STORE,&output[..n]).unwrap();
    assert_eq!(observation.created_users,1); assert_eq!(observation.sequence,2);
    assert_eq!(observation.entry.unwrap().user().input().user_id,allocated);
    let query=service::CreationRequest { creation:service::CreationOperation::ResolveOperation { operation },..prepare };
    let n=unsafe { creation_with(&mut history,query,None,(2,3),rights,buffer(),ptr,&mut output,&mut |_|panic!("query must use recovered original history")) }.unwrap();
    assert_eq!(query.parse_observation(STORE,&output[..n]).unwrap().entry.unwrap().record().input().phase,identity_creation::Phase::Created);
    let changed=service::CreationRequest { creation:service::CreationOperation::CommitFirst { prepare_event,credential_id:34,credential_generation:1 },..commit };
    assert!(matches!(unsafe { creation_with(&mut history,changed,None,(2,3),rights,buffer(),ptr,&mut output,&mut |_|panic!("cannot rebind an existing Prepare")) },Err(CreationError::History(_))));
    assert_eq!(store.cas,2); assert_eq!(history.summary().unwrap().created_users,1);
}
