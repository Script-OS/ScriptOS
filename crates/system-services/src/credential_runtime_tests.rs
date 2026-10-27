//! Typed call scripts with synthetic verifier bytes; no target class/authority claim.
extern crate std;
use super::*;
use shared::kernel_abi::*;
use shared::raw_store::{RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_SEGMENT_BYTES};
use shared::{
    credential_enrollment as cj, credential_record as cr, identity_creation as ic,
    identity_user_record as ur,
};
use std::{collections::VecDeque, vec, vec::Vec};
const STORE: [u8; 32] = [9; 32];
fn handle(slot: u32, kind: HandleType) -> RawHandle {
    RawHandle::new(slot, 1, kind).unwrap()
}
fn runtime_handles() -> [RawHandle; 7] {
    let old = credential_initial_handles();
    [
        old[0],
        RawHandle::new(20, 1, HandleType::Namespace).unwrap(),
        old[1],
        old[2],
        old[3],
        old[4],
        RawHandle::new(22, 1, HandleType::Endpoint).unwrap(),
    ]
}
fn snapshot() -> RawHandle {
    handle(20, HandleType::Buffer)
}
fn invocation() -> RawHandle {
    handle(21, HandleType::Invocation)
}
fn raw_buffer() -> RawHandle {
    handle(30, HandleType::Buffer)
}
fn identity_buffer() -> RawHandle {
    handle(31, HandleType::Buffer)
}
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn envelope(status: u32, words: [u64; 2]) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: words,
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}
#[derive(Clone, Copy)]
enum Query {
    Raw(RawRequest),
    Identity(identity::Request),
}
impl Query {
    fn descriptor(self, end: AbsoluteDeadline) -> Vec<u8> {
        match self {
            Self::Raw(r) => r.encode_buffer_descriptor(end).unwrap().as_bytes().to_vec(),
            Self::Identity(r) => {
                let mut b = vec![0; identity::MAX_DESCRIPTOR_BYTES];
                let n = r.encode_descriptor(end, &mut b).unwrap();
                b.truncate(n);
                b
            }
        }
    }
    fn start(self, snapshot: RawHandle, end: AbsoluteDeadline) -> TrapCall {
        let h = runtime_handles();
        match self {
            Self::Raw(r) => TrapCall::raw_store_service_invoke_start(
                h[3],
                r,
                snapshot,
                end,
            )
            .unwrap(),
            Self::Identity(r) => TrapCall::endpoint_invoke_start(
                h[5],
                r.operation(),
                0,
                [0; 2],
                snapshot,
                1,
                end,
            )
            .unwrap(),
        }
    }
}
fn identity_request(query: identity::Query) -> identity::Request {
    identity::Request {
        query,
        buffer_offset: 0,
        buffer: identity_buffer(),
    }
}
fn session() -> RawStoreSessionObservation {
    RawStoreSessionObservation::new(
        shared::raw_store::RawStoreSessionState::RecoveredOpen,
        4096,
        STORE,
        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_MINIMUM_CAPACITY_BYTES,
        4096,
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
    owner: *mut u8,
    request: Query,
    envelope: InvocationResultEnvelope,
    body: Vec<u8>,
}
struct Fake {
    control: *mut u8,
    responses: VecDeque<Response>,
    active: Option<Response>,
    faults: VecDeque<(Event, KernelCallError)>,
    events: Vec<Event>,
    waits: Vec<AbsoluteDeadline>,
    snapshot_end: Option<AbsoluteDeadline>,
    clocks: u64,
}
impl Fake {
    fn new(responses: Vec<Response>, control: *mut u8) -> Self {
        Self {
            control,
            responses: responses.into(),
            active: None,
            faults: VecDeque::new(),
            events: Vec::new(),
            waits: Vec::new(),
            snapshot_end: None,
            clocks: 0,
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    // Only caller-owned live descriptor/result ranges supplied by recover_with are dereferenced.
    // The test owns the page for successful bodies; sentinel pages appear only on failed reads.
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let initial = runtime_handles();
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
                    assert_eq!(cap.inline_words[0], self.control as u64);
                    let expected = self
                        .responses
                        .front()
                        .unwrap()
                        .request
                        .descriptor(cap.deadline);
                    let bytes = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(bytes, expected.as_slice());
                    self.snapshot_end = Some(cap.deadline);
                    Snapshot
                }
                (target, _) if target == initial[3] || target == initial[5] => {
                    assert_eq!(
                        call,
                        self.responses
                            .front()
                            .unwrap()
                            .request
                            .start(snapshot(), self.snapshot_end.unwrap())
                    );
                    assert!(self.active.is_none());
                    assert!(
                        core::slice::from_raw_parts(self.control, PAGE_BYTES)
                            .iter()
                            .all(|b| *b == 0),
                        "control metadata must be erased before transfer"
                    );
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
                [100 * self.clocks, 1, 1_000_003]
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
                    assert!(!response.owner.is_null());
                    core::ptr::copy_nonoverlapping(
                        response.body.as_ptr(),
                        response.owner,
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
struct Page([u8; PAGE_BYTES]);
fn user(id: u64) -> Vec<u8> {
    let mut bytes = vec![0; ur::MAX_BYTES];
    let n = ur::encode(
        &ur::RecordInput {
            user_id: id,
            identity_revision: 1,
            state: ur::UserState::Active,
            login_name: "owner",
            display_name: None,
            creation_operation: [id as u8; 32],
            created_by: ReceivedCallerIdentity {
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
            },
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(n);
    bytes
}
fn identity_event(user: &[u8], phase: ic::Phase, seq: u64, prev: [u8; 32], cid: u64) -> Vec<u8> {
    let fields = ur::UserRecord::parse(user).unwrap().input();
    let mut b = vec![0; ic::BYTES];
    ic::encode(
        &ic::RecordInput {
            phase,
            kind: ic::CreationKind::Bootstrap,
            sequence: seq,
            reserved_user_id: fields.user_id,
            previous: prev,
            store_id: STORE,
            user_record: raw_id(user),
            initial_membership: [0; 32],
            credential_id: if phase == ic::Phase::Created { cid } else { 0 },
            credential_generation: if phase == ic::Phase::Created { 1 } else { 0 },
        },
        &mut b,
    )
    .unwrap();
    b
}
fn credential_record(user: &[u8], id: u64, state: cr::State) -> Vec<u8> {
    let u = ur::UserRecord::parse(user).unwrap().input();
    let mut b = vec![0; cr::BYTES];
    cr::encode(
        &cr::RecordInput {
            credential_id: id,
            user_id: u.user_id,
            credential_generation: 1,
            changed_sequence: if state == cr::State::Prepared { 1 } else { 2 },
            identity_store: STORE,
            user_record: raw_id(user),
            creation_operation: u.creation_operation,
            state,
            failure_window: cr::FailureWindow::EMPTY,
            salt: &[0x17; 16],
            verifier: &[0x28; 32],
        },
        &mut b,
    )
    .unwrap();
    b
}
fn journal(record: &[u8], event: &[u8], phase: cj::Phase, seq: u64, prev: [u8; 32]) -> Vec<u8> {
    let record_fields = cr::CredentialRecord::parse(record).unwrap();
    let mut b = vec![0; cj::BYTES];
    cj::encode(
        &cj::RecordInput {
            phase,
            sequence: seq,
            credential_id: record_fields.input().credential_id,
            previous: prev,
            store_id: STORE,
            credential_record: raw_id(record),
            identity_event: raw_id(event),
        },
        &mut b,
    )
    .unwrap();
    b
}

fn responses(raw: *mut u8, idn: *mut u8, populated: bool) -> Vec<Response> {
    let user = user(1);
    let event = identity_event(&user, ic::Phase::Prepare, 1, [0; 32], 1);
    let credential = credential_record(&user, 1, cr::State::Prepared);
    let log = journal(&credential, &event, cj::Phase::Prepared, 1, [0; 32]);
    let entry = ic::HistoryEntry::parse(&event, &user, None).unwrap();
    let observation = |entry| {
        let mut bytes = vec![0; identity::MAX_OBSERVATION_BYTES];
        let n = identity::Observation {
            store_id: STORE,
            head: populated.then_some(raw_id(&event)),
            sequence: if populated { 1 } else { 0 },
            created_users: 0,
            entry,
        }
        .encode(&mut bytes)
        .unwrap();
        bytes.truncate(n);
        bytes
    };
    let describe = observation(None);
    let mut responses = vec![
        Response {
            owner: raw,
            request: Query::Raw(RawRequest::DescribeSession {
                buffer_offset: 0,
                buffer: raw_buffer(),
            }),
            envelope: envelope(0, [7, RAW_STORE_SESSION_OBSERVATION_BYTES as u64]),
            body: session().to_le_bytes().to_vec(),
        },
        Response {
            owner: raw,
            request: Query::Raw(RawRequest::ReadRef {
                ref_key: words(cj::head_ref_key()),
                buffer_offset: 0,
                buffer: raw_buffer(),
            }),
            envelope: if populated {
                envelope(0, [1, RAW_STORE_REF_OBSERVATION_BYTES as u64])
            } else {
                envelope(RawStoreProviderStatus::NotFound as u32, [0, 0])
            },
            body: if populated {
                RawStoreRefObservation::new(raw_id(&log), 1)
                    .unwrap()
                    .to_le_bytes()
                    .to_vec()
            } else {
                vec![]
            },
        },
        Response {
            owner: idn,
            request: Query::Identity(identity_request(identity::Query::DescribeRecovery)),
            envelope: envelope(0, [describe.len() as u64, 0]),
            body: describe,
        },
    ];
    if populated {
        let resolved = observation(Some(entry));
        responses.extend([
            Response {
                owner: raw,
                request: Query::Raw(RawRequest::ReadObjectRange {
                    object_id: words(raw_id(&log)),
                    object_offset: 0,
                    requested_bytes: cj::BYTES as u64,
                    buffer_offset: 0,
                    buffer: raw_buffer(),
                }),
                envelope: envelope(0, [log.len() as u64, log.len() as u64]),
                body: log,
            },
            Response {
                owner: idn,
                request: Query::Identity(identity_request(identity::Query::ResolveCreation {
                    event: raw_id(&event),
                })),
                envelope: envelope(0, [resolved.len() as u64, 0]),
                body: resolved,
            },
            Response {
                owner: raw,
                request: Query::Raw(RawRequest::ReadObjectRange {
                    object_id: words(raw_id(&credential)),
                    object_offset: 0,
                    requested_bytes: cr::BYTES as u64,
                    buffer_offset: 0,
                    buffer: raw_buffer(),
                }),
                envelope: envelope(0, [credential.len() as u64, credential.len() as u64]),
                body: credential,
            },
        ]);
    }
    responses
}
#[test]
fn actual_descriptors_restore_empty_and_prepared_histories_and_erase_both_pages() {
    for populated in [false, true] {
        let mut raw = Page([0xa5; PAGE_BYTES]);
        let mut idn = Page([0xa6; PAGE_BYTES]);
        let mut history = RecoveredHistory::new();
        let mut fake = Fake::new(
            responses(raw.0.as_mut_ptr(), idn.0.as_mut_ptr(), populated),
            idn.0.as_mut_ptr(),
        );
        let summary = unsafe {
            recover_with(
                &mut history,
                runtime_handles(),
                raw_buffer(),
                raw.0.as_mut_ptr(),
                identity_buffer(),
                idn.0.as_mut_ptr(),
                &mut |call| fake.run(call),
            )
        }
        .unwrap();
        assert_eq!(
            summary.latest.map(|i| i.phase),
            populated.then_some(cj::Phase::Prepared)
        );
        assert_eq!(summary.active_credentials, 0);
        assert!(fake.responses.is_empty());
        assert!(raw.0.iter().chain(&idn.0).all(|b| *b == 0));
        for events in fake.events.chunks_exact(7) {
            assert_eq!(
                events,
                [Clock, Snapshot, Start, SnapshotClose, Wait, Take, Close]
            );
        }
    }
}
#[test]
fn credential_raw_hash_and_identity_observation_errors_cannot_publish_recovery() {
    for variant in 0..4 {
        let mut raw = Page([0; PAGE_BYTES]);
        let mut idn = Page([0; PAGE_BYTES]);
        let mut history = RecoveredHistory::new();
        let mut replies = responses(raw.0.as_mut_ptr(), idn.0.as_mut_ptr(), true);
        match variant {
            0 => replies[5].body[184] ^= 1,
            1 => replies[2].body[16] ^= 1,
            2 => {
                replies[4].envelope = envelope(identity::Status::NotFound as u32, [0, 0]);
                replies[4].body.clear();
            }
            _ => replies[5].envelope = envelope(0, [256, 128]),
        }
        let mut fake = Fake::new(replies, idn.0.as_mut_ptr());
        let result = unsafe {
            recover_with(
                &mut history,
                runtime_handles(),
                raw_buffer(),
                raw.0.as_mut_ptr(),
                identity_buffer(),
                idn.0.as_mut_ptr(),
                &mut |call| fake.run(call),
            )
        };
        assert!(result.is_err());
        assert!(history.summary().is_none());
        if variant == 3 {
            // The typed raw reply is noncanonical, so recover_with has no successful call proof.
            // It must not read or scrub this window; the required Entry failure invokes D90.
            assert!(matches!(
                result,
                Err(RecoveryError::Source(ReadError::RawProtocol(_)))
            ));
            assert!(raw.0.iter().any(|b| *b != 0));
            assert!(idn.0.iter().all(|b| *b == 0));
        } else {
            assert!(raw.0.iter().chain(&idn.0).all(|b| *b == 0));
        }
    }
}
#[test]
fn identity_timeout_and_close_errors_reap_same_invocation_and_reject_late_success() {
    let request = identity_request(identity::Query::DescribeRecovery);
    for event in [Wait, SnapshotClose, Close] {
        let mut idn = Page([0xa6; PAGE_BYTES]);
        let mut fake = Fake::new(
            vec![Response {
                owner: idn.0.as_mut_ptr(),
                request: Query::Identity(request),
                envelope: envelope(0, [104, 0]),
                body: vec![0xb5; 104],
            }],
            idn.0.as_mut_ptr(),
        );
        fake.fail(
            event,
            if event == Wait {
                KernelStatus::DeadlineExceeded
            } else {
                KernelStatus::OperationDenied
            },
        );
        let result = unsafe {
            call_identity(
                &runtime_handles(),
                request,
                idn.0.as_mut_ptr(),
                &mut |call| fake.run(call),
            )
        };
        assert!(result.is_err());
        assert!(
            idn.0[..104].iter().all(|b| *b == 0xb5),
            "no cleanup may touch a response without a successful custody proof"
        );
        assert!(fake.events.contains(&Take));
        assert_eq!(fake.events.last(), Some(&Close));
        assert_eq!(fake.events.iter().filter(|e| **e == Start).count(), 1);
        if event == Wait {
            assert!(fake.events.contains(&Cancel));
            assert_eq!(fake.waits.len(), 2);
            assert_eq!(
                result,
                Err(ReadError::Kernel(KernelCallError::Kernel(
                    KernelStatus::DeadlineExceeded
                )))
            );
        }
    }
}
#[test]
fn failed_terminal_never_reads_or_scrubs_unknown_raw_owner() {
    for event in [SnapshotClose, Take, Close] {
        let raw = 0x1000 as *mut u8;
        let mut idn = Page([0xa6; PAGE_BYTES]);
        let mut replies = responses(raw, idn.0.as_mut_ptr(), false);
        for reply in &mut replies {
            reply.body.clear();
        }
        let mut fake = Fake::new(replies, idn.0.as_mut_ptr());
        fake.fail(event, KernelStatus::OperationDenied);
        let mut history = RecoveredHistory::new();
        assert!(
            unsafe {
                recover_with(
                    &mut history,
                    runtime_handles(),
                    raw_buffer(),
                    raw,
                    identity_buffer(),
                    idn.0.as_mut_ptr(),
                    &mut |call| fake.run(call),
                )
            }
            .is_err()
        );
        assert!(history.summary().is_none());
        assert_eq!(fake.events.last(), Some(&Close));
    }
}
#[test]
fn ready_snapshot_uses_ordinary_identity_page_zeroizes_it_and_decodes_typed_reply() {
    use shared::namespace::{NamespaceStatus, ReportNodeReadyRequest, DESCRIBE_GRANT, REPORT_NODE_READY};
    let mut identity = Page([0xa6; PAGE_BYTES]);
    let handles = runtime_handles();
    let snap = snapshot();
    let inv = invocation();
    let mut events = Vec::new();
    let result = unsafe {
        report_ready_with(
            handles,
            identity.0.as_mut_ptr(),
            &mut |call| match decode_request(call.call() as u64, call.words()).unwrap() {
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[1]
                        && cap.control.operation() == DESCRIBE_GRANT =>
                {
                    events.push("describe-grant");
                    Ok(KernelCallSuccess { words: [900, 1, 120] })
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[0]
                        && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
                {
                    events.push("snapshot");
                    assert_eq!(cap.inline_words[0], identity.0.as_ptr() as u64);
                    assert_eq!(cap.deadline, AbsoluteDeadline::new(120, 1));
                    let request = ReportNodeReadyRequest::new(handles[1], cap.deadline).unwrap();
                    let bytes = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(bytes, request.encode_descriptor());
                    Ok(KernelCallSuccess {
                        words: [snap.raw(), cap.inline_words[1], 0],
                    })
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[1] && cap.control.operation() == REPORT_NODE_READY =>
                {
                    events.push("start");
                    assert_eq!(cap.deadline, AbsoluteDeadline::new(120, 1));
                    assert_eq!(cap.descriptor, snap);
                    assert!(
                        identity.0.iter().all(|byte| *byte == 0),
                        "staged descriptor page must be erased before Start"
                    );
                    Ok(KernelCallSuccess {
                        words: [inv.raw(), 0, 0],
                    })
                }
                DecodedKernelRequest::WaitControl(wait) => {
                    events.push("wait");
                    assert_eq!(
                        wait.arguments,
                        WaitArguments::One {
                            target: inv,
                            interests: INVOCATION_TERMINAL,
                            expected: 0
                        }
                    );
                    Ok(KernelCallSuccess {
                        words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                    })
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == snap && cap.control.operation() == META_OPERATION_CLOSE =>
                {
                    events.push("snapshot-close");
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == inv
                        && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
                {
                    events.push("take");
                    let reply = InvocationResultEnvelope {
                        transport_status: KernelStatus::Success,
                        provider_status: NamespaceStatus::Ok as u32,
                        delivery_status: KernelStatus::Success,
                        result_attachment_count: 0,
                        delivered_attachment_count: 0,
                        inline_words: [7, 9],
                        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                    };
                    let output = core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    );
                    let bytes = reply.encode(output).unwrap();
                    Ok(KernelCallSuccess {
                        words: [bytes as u64, 0, 0],
                    })
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == inv && cap.control.operation() == META_OPERATION_CLOSE =>
                {
                    events.push("invocation-close");
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
                other => panic!("unexpected readiness call {other:?}"),
            },
        )
    };
    assert_eq!(result, Ok(()));
    assert_eq!(
        events,
        [
            "describe-grant",
            "snapshot",
            "start",
            "snapshot-close",
            "wait",
            "take",
            "invocation-close"
        ]
    );
    assert!(identity.0.iter().all(|byte| *byte == 0));
}

fn mm_script(
    replies: &[(u64, MmSystemMemoryReply)],
    close_failure: bool,
) -> (Result<[RawHandle; 2], KernelCallError>, Vec<&'static str>) {
    let mut completed = 0;
    let mut events = Vec::new();
    let mut deadlines = [None, None];
    let result = acquire_with(
        runtime_handles(),
        0x1000,
        0x2000,
        &mut |call| match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => {
                events.push("yield");
                Ok(KernelCallSuccess { words: [0; 3] })
            }
            DecodedKernelRequest::WaitControl(wait) => {
                events.push("wait");
                assert_eq!(
                    wait.arguments,
                    WaitArguments::One {
                        target: invocation(),
                        interests: INVOCATION_TERMINAL,
                        expected: 0
                    }
                );
                Ok(KernelCallSuccess {
                    words: [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == runtime_handles()[2] =>
            {
                events.push("clock");
                Ok(KernelCallSuccess { words: [100, 1, 1_000_003] })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target
                    == runtime_handles()[4] =>
            {
                let id = replies[completed].0;
                let expected = MmSystemMemoryRequest::AcquireBulkBufferWindow {
                    request: MmSystemMemoryRequestId::new(id).unwrap(),
                    profile_key: if id == 1 {
                        CREDENTIAL_RAW_READ_PROFILE_KEY
                    } else {
                        CREDENTIAL_IDENTITY_PROFILE_KEY
                    },
                };
                assert_eq!(
                    call,
                    TrapCall::mm_system_memory_invoke_start(
                        cap.target,
                        expected,
                        RawHandle::INVALID,
                        cap.deadline
                    )
                    .unwrap()
                );
                let previous = deadlines[id as usize - 1].get_or_insert(cap.deadline);
                assert_eq!(*previous, cap.deadline);
                events.push("start");
                Ok(KernelCallSuccess {
                    words: [invocation().raw(), 0, 0],
                })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == invocation()
                    && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT =>
            {
                let reply = replies[completed].1;
                let mut e = envelope(reply.provider_status() as u32, reply.inline_words());
                if let Some(buffer) = reply.result_attachment() {
                    e.result_attachment_count = 1;
                    e.delivered_attachment_count = 1;
                    e.attachments[0] = buffer;
                }
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                let n = e.encode(out).unwrap();
                completed += 1;
                events.push("take");
                Ok(KernelCallSuccess {
                    words: [n as u64, 0, 0],
                })
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == invocation()
                    && cap.control.operation() == META_OPERATION_CLOSE =>
            {
                events.push("close");
                if close_failure {
                    Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                } else {
                    Ok(KernelCallSuccess { words: [0; 3] })
                }
            }
            other => panic!("unexpected {other:?}"),
        },
    );
    (result, events)
}
#[test]
fn mm_pending_is_bounded_same_request_and_each_window_has_distinct_binding() {
    let pending = MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending);
    let raw = MmSystemMemoryReply::BulkBufferWindow {
        buffer: raw_buffer(),
        gva: 0x1000,
        length: 4096,
    };
    let idn = MmSystemMemoryReply::BulkBufferWindow {
        buffer: identity_buffer(),
        gva: 0x2000,
        length: 4096,
    };
    let (result, events) = mm_script(&[(1, pending), (1, raw), (2, idn)], false);
    assert_eq!(result, Ok([raw_buffer(), identity_buffer()]));
    assert_eq!(events.iter().filter(|e| **e == "yield").count(), 1);
    let (result, events) = mm_script(&[(1, pending)], true);
    assert!(result.is_err());
    assert!(!events.contains(&"yield"));
    let (result, events) = mm_script(&[(1, pending); 4], false);
    assert!(result.is_err());
    assert_eq!(events.iter().filter(|e| **e == "start").count(), 4);
    for invalid in [
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: raw_buffer(),
            gva: 0x2000,
            length: 4096,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: identity_buffer(),
            gva: 0x3000,
            length: 4096,
        },
        MmSystemMemoryReply::BulkBufferWindow {
            buffer: identity_buffer(),
            gva: 0x2000,
            length: 8192,
        },
    ] {
        let (result, events) = mm_script(&[(1, raw), (2, invalid)], false);
        assert!(result.is_err());
        assert_eq!(events.last(), Some(&"close"));
    }
    assert!(
        acquire_with(runtime_handles(), 0x1000, 0x1000, &mut |_| panic!(
            "aliased page invoked MM"
        ))
        .is_err()
    );
}

#[test]
fn failed_snapshot_erases_owned_control_metadata_without_starting_a_provider() {
    for malformed_success in [false, true] {
        let raw = 0x1000 as *mut u8;
        let mut idn = Page([0xa6; PAGE_BYTES]);
        let mut fake = Fake::new(
            responses(raw, idn.0.as_mut_ptr(), false),
            idn.0.as_mut_ptr(),
        );
        if !malformed_success {
            fake.fail(Snapshot, KernelStatus::OperationDenied);
        }
        let mut history = RecoveredHistory::new();
        assert!(
            unsafe {
                recover_with(
                    &mut history,
                    runtime_handles(),
                    raw_buffer(),
                    raw,
                    identity_buffer(),
                    idn.0.as_mut_ptr(),
                    &mut |call| {
                        let mut result = fake.run(call)?;
                        if malformed_success && fake.events.last() == Some(&Snapshot) {
                            result.words[0] = RawHandle::INVALID.raw();
                        }
                        Ok(result)
                    },
                )
            }
            .is_err()
        );
        assert_eq!(fake.events, [Clock, Snapshot]);
        assert!(idn.0.iter().all(|b| *b == 0));
        assert!(history.summary().is_none());
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn kdf_uses_one_mm_stream_ordinary_descriptors_and_scrubs_before_backing_release() {
    use runtime_native::memory::{AnonymousMemory, Error as MemoryError};
    use shared::credential_record::{ARGON2_MEMORY_KIB, MAX_PASSWORD_BYTES, SALT_BYTES, VERIFIER_BYTES};
    use shared::memory_service::{MmAnonymousPageRange, MmAnonymousReservationSpec};
    use std::alloc::{alloc, dealloc, Layout};

    let layout = Layout::from_size_align(ARGON2_MEMORY_KIB as usize * 1024, PAGE_BYTES).unwrap();
    // This arena simulates exact MM mapping effects only. It conveys no target Secret class.
    let arena = unsafe { alloc(layout) };
    assert!(!arena.is_null());
    unsafe { core::ptr::write_bytes(arena, 0xa5, layout.size()) };
    let mut ordinary = [0xa5; PAGE_BYTES];
    let ordinary_ptr = ordinary.as_mut_ptr();
    let handles = runtime_handles();
    let reservation = VirtualLayoutReservationId::new(1, 1).unwrap();
    let mut memory = AnonymousMemory::new(handles[0], handles[2], handles[4], 2, 1000, 1000).unwrap();
    memory.set_outer_deadline(Some(AbsoluteDeadline::new(10_000, 1))).unwrap();
    let range = MmAnonymousPageRange::new(0, 16_384).unwrap();
    let mut ids = Vec::new();
    let mut phase = 0usize;
    let mut active = None;
    let mut descriptor = Vec::new();
    let uncertain_commit = core::cell::Cell::new(false);
    let mut execute = |call: TrapCall| {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let words = match decoded {
            DecodedKernelRequest::WaitControl(_) => {
                [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)]
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[2] => [100, 1, 1_000_003],
            DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[0] => {
                assert_eq!(cap.control.operation(), PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                assert_eq!(cap.inline_words[0], ordinary_ptr as u64);
                descriptor = unsafe {
                    core::slice::from_raw_parts(ordinary_ptr, cap.inline_words[1] as usize).to_vec()
                };
                [snapshot().raw(), cap.inline_words[1], 0]
            }
            DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[4] => {
                let request = MmSystemMemoryRequestId::new(cap.inline_words[0]).unwrap();
                let expected = match phase % 4 {
                    0 => MmSystemMemoryRequest::ReserveAnonymous {
                        request, spec: MmAnonymousReservationSpec::new(16_384, 12).unwrap(),
                    },
                    1 => MmSystemMemoryRequest::CommitAnonymous { request, reservation, range },
                    2 => MmSystemMemoryRequest::DecommitAnonymous { request, reservation, range },
                    3 => MmSystemMemoryRequest::ReleaseAnonymous { request, reservation },
                    _ => unreachable!(),
                };
                let snapshot_handle = if let Some(bytes) = expected.encode_buffer_descriptor() {
                    assert_eq!(descriptor, bytes);
                    snapshot()
                } else { RawHandle::INVALID };
                assert_eq!(call, TrapCall::mm_system_memory_invoke_start(
                    handles[4], expected, snapshot_handle, cap.deadline,
                ).unwrap());
                if snapshot_handle != RawHandle::INVALID {
                    assert!(unsafe { core::slice::from_raw_parts(ordinary_ptr, PAGE_BYTES) }
                        .iter().all(|b| *b == 0), "ordinary scratch is erased before MM Start");
                }
                if matches!(expected, MmSystemMemoryRequest::DecommitAnonymous { .. }) {
                    assert!(unsafe { core::slice::from_raw_parts(arena, layout.size()) }
                        .iter().all(|b| *b == 0), "all Argon2 blocks erased before Decommit");
                }
                ids.push(request.raw());
                active = Some(expected);
                [invocation().raw(), 0, 0]
            }
            DecodedKernelRequest::CapInvoke(cap)
                if cap.control.operation() == META_OPERATION_CLOSE => [0; 3],
            DecodedKernelRequest::CapInvoke(cap)
                if cap.target == invocation() && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => {
                let reply = match active.unwrap() {
                    MmSystemMemoryRequest::ReserveAnonymous { .. } => MmSystemMemoryReply::Reserved {
                        reservation, gva: arena as u64,
                    },
                    MmSystemMemoryRequest::CommitAnonymous { .. } if uncertain_commit.get() => {
                        MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Unavailable)
                    }
                    MmSystemMemoryRequest::CommitAnonymous { .. } => MmSystemMemoryReply::Committed { reservation },
                    MmSystemMemoryRequest::DecommitAnonymous { .. } => MmSystemMemoryReply::Decommitted { reservation },
                    MmSystemMemoryRequest::ReleaseAnonymous { .. } => MmSystemMemoryReply::Released { reservation },
                    _ => unreachable!(),
                };
                let result = envelope(reply.provider_status() as u32, reply.inline_words());
                let out = unsafe { core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8, cap.inline_words[1] as usize,
                ) };
                let n = result.encode(out).unwrap();
                phase += 1;
                [n as u64, 0, 0]
            }
            other => panic!("unexpected KDF MM call {other:?}"),
        };
        Ok(KernelCallSuccess { words })
    };
    let mut password = [1; 32];
    let mut verifier = [0xa5; VERIFIER_BYTES];
    unsafe { derive_verifier_with(&mut memory, ordinary_ptr, &mut password, &[2; SALT_BYTES],
        &mut verifier, &mut execute) }.unwrap();
    assert_eq!(password, [0; 32]);
    assert_eq!(verifier, [
        0xfe,0xdd,0x80,0x2b,0x86,0xb1,0x72,0x30,0x84,0x3c,0x6d,0x3f,0x02,0x5c,0x81,0xd3,
        0xf4,0x72,0xfb,0xf9,0xda,0xaf,0x26,0x89,0x7f,0xa8,0x88,0x44,0x73,0x21,0x67,0xec,
    ]);
    let mut rejected = [1; MAX_PASSWORD_BYTES + 1];
    unsafe { core::ptr::write_bytes(arena, 0xa5, layout.size()) };
    assert_eq!(unsafe { derive_verifier_with(&mut memory, ordinary_ptr, &mut rejected,
        &[2; SALT_BYTES], &mut verifier, &mut execute) }, Err(KdfError::Kdf(argon2::Error::PwdTooLong)));
    assert!(rejected.iter().all(|b| *b == 0));
    assert_eq!(verifier, [0; VERIFIER_BYTES]);
    assert_eq!(memory.next_request_id().unwrap().raw(), 11);
    // MM uncertainty must not touch the alleged workspace or allocate a higher request ID.
    uncertain_commit.set(true);
    unsafe { core::ptr::write_bytes(arena, 0xa5, layout.size()) };
    password.fill(1);
    verifier.fill(0xa5);
    assert_eq!(unsafe { derive_verifier_with(&mut memory, ordinary_ptr, &mut password,
        &[2; SALT_BYTES], &mut verifier, &mut execute) },
        Err(KdfError::Memory(MemoryError::UncertainProvider(MmSystemMemoryProviderStatus::Unavailable))));
    assert_eq!(password, [0; 32]);
    assert_eq!(verifier, [0; VERIFIER_BYTES]);
    assert!(unsafe { core::slice::from_raw_parts(arena, layout.size()) }.iter().all(|b| *b == 0xa5));
    assert!(matches!(memory.pending_request(), Some(MmSystemMemoryRequest::CommitAnonymous {
        request, ..
    }) if request.raw() == 12));
    assert_eq!(memory.next_request_id(), Err(MemoryError::Busy));
    drop(execute);
    assert_eq!(ids, [3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    assert!(ordinary.iter().all(|b| *b == 0));
    unsafe { dealloc(arena, layout) };
}

#[test]
fn enrollment_receive_authorizes_before_describe_and_owns_secret_copy_before_return_or_reply() {
    use shared::{
        credential_service as service,
        service_bindings::{ServiceBindings, ServiceClientBinding},
    };
    #[repr(align(4096))]
    struct SecretPage([u8; service::SECRET_PAGE_BYTES]);
    let mut page = SecretPage([0xa5; service::SECRET_PAGE_BYTES]);
    let page_ptr = page.0.as_mut_ptr();
    let mut owned = [0xa5; service::MAX_INPUT_BYTES];
    let old = runtime_handles();
    let provider = handle(40, HandleType::Endpoint);
    let handles = [
        old[0], old[1], old[2], old[3], old[4], old[5], old[6], provider,
    ];
    let caller_source = shared::caller_source::CallerSource::new([2; 32], 5).unwrap();
    let own_source = shared::caller_source::CallerSource::new([2; 32], 1).unwrap();
    let mut configuration =
        [0; shared::service_bindings::HEADER_BYTES + shared::service_bindings::CLIENT_BYTES];
    let n = ServiceBindings::encode(
        own_source,
        &[ServiceClientBinding {
            provider_slot: service::PROVIDER_SLOT,
            client: caller_source,
            client_slot: 7,
        }],
        &mut configuration,
    )
    .unwrap();
    let bindings = ServiceBindings::parse(&configuration[..n]).unwrap();
    let caller = ReceivedCallerIdentity {
        process_slot: 10,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::System,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 5,
        workspace_id: 1,
        package_instance_id: 5,
        issuer_revision: 7,
    };
    let reply = handle(41, HandleType::Reply);
    let secret = handle(42, HandleType::Buffer);
    for (authorized, blocklist, expected_status) in [
        (true, &b"a blocked password\n"[..], None),
        (true, &b""[..], Some(service::Status::Unavailable)),
        (
            true,
            &b"correct horse battery staple\n"[..],
            Some(service::Status::Rejected),
        ),
        (
            false,
            &b"a blocked password\n"[..],
            Some(service::Status::NotAuthorized),
        ),
    ] {
        page.0.fill(0xa5);
        let length = service::Input {
            login_name: "member",
            display_name: Some("Member"),
            password: "correct horse battery staple",
        }
        .encode(&mut page.0)
        .unwrap();
        let request = service::EnrollFirst {
            creation_operation: [9; 32],
            normal_workspace: 2,
            normal_generation: 3,
            payload_bytes: length as u64,
            secret,
        };
        let mut descriptors = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptors[..service::DESCRIPTOR_WORDS as usize]
            .copy_from_slice(&request.descriptor_words());
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        attachments[0] = secret;
        let envelope = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: service::INTERFACE_REVISION,
            operation: service::ENROLL_FIRST,
            inline_count: 1,
            descriptor_word_count: service::DESCRIPTOR_WORDS,
            attachment_count: 1,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(99999, 1),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 7,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller,
            current_sender: caller,
            inline_words: [length as u64, 0],
            descriptor_words: descriptors,
            attachments,
        };
        let mut events = Vec::new();
        let mut committed = None;
        let outcome = unsafe {
            receive_credential_with(
                handles,
                bindings,
                blocklist,
                &mut owned,
                &mut |call| {
                    let DecodedKernelRequest::CapInvoke(cap) =
                        decode_request(call.call() as u64, call.words()).unwrap()
                    else {
                        panic!("unexpected call")
                    };
                    if cap.target == handles[2] {
                        events.push("clock");
                        Ok(KernelCallSuccess { words: [100, 1, 1_000_003] })
                    } else if cap.target == provider {
                        events.push("receive");
                        let out = core::slice::from_raw_parts_mut(
                            cap.inline_words[0] as *mut u8,
                            cap.inline_words[1] as usize,
                        );
                        let bytes = envelope.encode(out).unwrap();
                        Ok(KernelCallSuccess {
                            words: [reply.raw(), bytes as u64, 0],
                        })
                    } else if cap.target == reply
                        && cap.control.operation() == REPLY_OPERATION_DESCRIBE_CALLER_SOURCE
                    {
                        events.push("caller");
                        let source = if authorized {
                            caller_source
                        } else {
                            shared::caller_source::CallerSource::new([3; 32], 5).unwrap()
                        };
                        let observation = source.encode();
                        core::ptr::copy_nonoverlapping(
                            observation.as_ptr(),
                            cap.inline_words[0] as *mut u8,
                            observation.len(),
                        );
                        Ok(KernelCallSuccess { words: [0; 3] })
                    } else if cap.target == handles[0] {
                        events.push("normal");
                        assert_eq!(cap.control.operation(), PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE);
                        Ok(KernelCallSuccess { words: [2, 3, 0] })
                    } else if cap.target == secret {
                        events.push("describe");
                        assert_eq!(
                            cap.control.operation(),
                            BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW
                        );
                        let window = shared::kernel_abi::BufferLocalWindowObservation::new(
                            page_ptr as u64,
                            service::SECRET_PAGE_BYTES as u64,
                            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                        )
                        .unwrap();
                        Ok(KernelCallSuccess {
                            words: window.to_result_words(),
                        })
                    } else if cap.target == reply
                        && cap.control.operation() == REPLY_OPERATION_COMMIT
                    {
                        events.push("commit");
                        if authorized {
                            assert!(
                                core::slice::from_raw_parts(page_ptr, service::SECRET_PAGE_BYTES)
                                    .iter()
                                    .all(|b| *b == 0),
                                "source copy is erased before a later trap"
                            );
                        }
                        committed = Some((cap.deadline.ticks as u32, cap.inline_words));
                        Ok(KernelCallSuccess { words: [0; 3] })
                    } else {
                        panic!("unexpected enrollment call {cap:?}")
                    }
                },
            )
        }
        .unwrap();
        if let Some(status) = expected_status {
            assert!(outcome.is_none());
            assert_eq!(committed, Some((status as u32, [0; 2])));
            assert!(owned.iter().all(|b| *b == 0));
        } else {
            let accepted = outcome.unwrap();
            assert_eq!(accepted.reply, reply);
            assert_eq!(accepted.request, service::Request::EnrollFirst(request));
            assert_eq!(accepted.origin, caller);
            assert_eq!(accepted.deadline, envelope.deadline);
            assert_eq!(
                service::Input::parse(&owned[..length]).unwrap().password,
                "correct horse battery staple"
            );
            assert_eq!(
                committed, None,
                "derivation alone cannot commit enrollment success"
            );
            owned.zeroize();
        }
        if authorized {
            assert!(page.0.iter().all(|b| *b == 0));
            assert_eq!(&events[..5], &["clock", "receive", "caller", "normal", "describe"]);
        } else {
            assert_eq!(events, ["clock", "receive", "caller", "commit"]);
            assert_eq!(
                page.0[length..],
                [0xa5; service::SECRET_PAGE_BYTES][length..]
            );
        }
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn salt_uses_continuous_mm_ids_real_crypto_fill_and_erases_only_after_typed_return() {
    use runtime_native::memory::AnonymousMemory;
    use shared::credential_record::SALT_BYTES;
    use shared::memory_service::{MmAnonymousPageRange, MmAnonymousReservationSpec};
    use shared::random_service::{RandomEndpointRequest, RandomProviderStatus, RandomQuality,
        RandomServiceProtocolError, RandomServiceReply};
    use std::alloc::{alloc, dealloc, Layout};

    let layout = Layout::from_size_align(PAGE_BYTES, PAGE_BYTES).unwrap();
    // This host arena simulates MM and Random effects; it does not establish target class/custody.
    let page = unsafe { alloc(layout) };
    assert!(!page.is_null());
    let mut ordinary = [0xa5; PAGE_BYTES];
    let ordinary_ptr = ordinary.as_mut_ptr();
    let handles = runtime_handles();
    let profile_key = BulkBufferProfileKey::new(3).unwrap();
    let mut memory = AnonymousMemory::new(handles[0], handles[2], handles[4], 2, 1000, 1000).unwrap();
    memory.set_outer_deadline(Some(AbsoluteDeadline::new(10_000, 1))).unwrap();
    let mut ids = Vec::new();
    for attempt in 0..3 {
        let reservation = VirtualLayoutReservationId::new(1, attempt + 1).unwrap();
        let buffer = RawHandle::new(32, attempt + 1, HandleType::Buffer).unwrap();
        let random_invocation = handle(23, HandleType::Invocation);
        let range = MmAnonymousPageRange::new(0, 1).unwrap();
        let mut phase = 0usize;
        let mut active = None;
        let mut descriptor = Vec::new();
        let mut buffer_closed = false;
        let mut random_closed = false;
        unsafe { core::ptr::write_bytes(page, 0xb7, PAGE_BYTES) };
        let mut salt = [0xa5; SALT_BYTES];
        let mut execute = |call: TrapCall| {
            let decoded = decode_request(call.call() as u64, call.words()).unwrap();
            let words = match decoded {
                DecodedKernelRequest::WaitControl(_) =>
                    [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[2] => [100, 1, 1_000_003],
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[0] => {
                    assert_eq!(cap.control.operation(), PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER);
                    assert_eq!(cap.inline_words[0], ordinary_ptr as u64, "never Snapshot Secret stack");
                    descriptor = unsafe { core::slice::from_raw_parts(ordinary_ptr,
                        cap.inline_words[1] as usize).to_vec() };
                    [snapshot().raw(), cap.inline_words[1], 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[4] => {
                    let request = MmSystemMemoryRequestId::new(cap.inline_words[0]).unwrap();
                    let expected = match phase {
                        0 => MmSystemMemoryRequest::ReserveAnonymous {
                            request, spec: MmAnonymousReservationSpec::new(1, 12).unwrap(),
                        },
                        1 => MmSystemMemoryRequest::CommitAnonymous { request, reservation, range },
                        2 => MmSystemMemoryRequest::AcquireBulkBufferWindow { request, profile_key },
                        3 => MmSystemMemoryRequest::DecommitAnonymous { request, reservation, range },
                        4 => MmSystemMemoryRequest::ReleaseAnonymous { request, reservation },
                        _ => panic!("unexpected later MM request"),
                    };
                    let control = if let Some(bytes) = expected.encode_buffer_descriptor() {
                        assert_eq!(descriptor, bytes); snapshot()
                    } else { RawHandle::INVALID };
                    assert_eq!(call, TrapCall::mm_system_memory_invoke_start(
                        handles[4], expected, control, cap.deadline).unwrap());
                    if control != RawHandle::INVALID {
                        assert!(unsafe { core::slice::from_raw_parts(ordinary_ptr, PAGE_BYTES) }
                            .iter().all(|b| *b == 0));
                    }
                    if phase >= 3 {
                        assert!(buffer_closed, "last Buffer Close precedes anonymous release");
                        assert!(unsafe { core::slice::from_raw_parts(page, PAGE_BYTES) }
                            .iter().all(|b| *b == 0), "whole page erased before Decommit");
                    }
                    ids.push(request.raw());
                    active = Some(expected);
                    [invocation().raw(), 0, 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.target == handles[6] => {
                    assert_eq!(phase, 3, "Random requires committed acquired page");
                    let random = RandomEndpointRequest::random_fill(SALT_BYTES as u64,
                        RandomQuality::Cryptographic, buffer).unwrap();
                    assert_eq!(descriptor, random.encode_buffer_descriptor(cap.deadline).unwrap());
                    assert_eq!(call, TrapCall::random_service_invoke_start(
                        handles[6], random, snapshot(), cap.deadline).unwrap());
                    assert_eq!(cap.control.attachment_count(), 1);
                    assert!(unsafe { core::slice::from_raw_parts(ordinary_ptr, PAGE_BYTES) }
                        .iter().all(|b| *b == 0));
                    // Simulate provider-owned output, including nonzero padding on a refusal.
                    unsafe { core::ptr::write_bytes(page, 0xb7, PAGE_BYTES);
                        core::ptr::write_bytes(page, 0xa0 + attempt as u8, SALT_BYTES); }
                    [random_invocation.raw(), 0, 0]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.control.operation() == META_OPERATION_CLOSE => {
                    if cap.target == buffer {
                        assert!(random_closed);
                        assert!(unsafe { core::slice::from_raw_parts(page, PAGE_BYTES) }.iter().all(|b| *b == 0));
                        buffer_closed = true;
                    }
                    if cap.target == random_invocation {
                        assert_eq!(unsafe { *page }, 0xa0 + attempt as u8,
                            "salt page must not be touched before typed terminal and invocation close");
                        random_closed = true;
                    }
                    [0; 3]
                }
                DecodedKernelRequest::CapInvoke(cap) if cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => {
                    let result = if cap.target == random_invocation {
                        if attempt == 2 {
                            InvocationResultEnvelope { transport_status: KernelStatus::ProviderDead,
                                ..envelope(0, [0, 0]) }
                        } else {
                            let reply = if attempt == 0 { RandomServiceReply::random_fill(7, 1).unwrap() }
                                else { RandomServiceReply::failure(shared::random_service::RANDOM_SERVICE_OPERATION_FILL,
                                    RandomProviderStatus::EntropyUnavailable).unwrap() };
                            envelope(reply.status() as u32, reply.inline_words())
                        }
                    } else {
                        assert_eq!(cap.target, invocation());
                        let reply = match active.unwrap() {
                            MmSystemMemoryRequest::ReserveAnonymous { .. } => MmSystemMemoryReply::Reserved {
                                reservation, gva: page as u64,
                            },
                            MmSystemMemoryRequest::CommitAnonymous { .. } => MmSystemMemoryReply::Committed { reservation },
                            MmSystemMemoryRequest::AcquireBulkBufferWindow { .. } => MmSystemMemoryReply::BulkBufferWindow {
                                buffer, gva: page as u64, length: PAGE_BYTES as u64,
                            },
                            MmSystemMemoryRequest::DecommitAnonymous { .. } => MmSystemMemoryReply::Decommitted { reservation },
                            MmSystemMemoryRequest::ReleaseAnonymous { .. } => MmSystemMemoryReply::Released { reservation },
                            _ => unreachable!(),
                        };
                        let mut result = envelope(reply.provider_status() as u32, reply.inline_words());
                        if let MmSystemMemoryReply::BulkBufferWindow { buffer, .. } = reply {
                            result.result_attachment_count = 1;
                            result.delivered_attachment_count = 1;
                            result.attachments[0] = buffer;
                        }
                        phase += 1;
                        result
                    };
                    let out = unsafe { core::slice::from_raw_parts_mut(cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize) };
                    [result.encode(out).unwrap() as u64, 0, 0]
                }
                other => panic!("unexpected salt call {other:?}"),
            };
            Ok(KernelCallSuccess { words })
        };
        let result = unsafe { generate_salt_with(&mut memory, handles, profile_key, ordinary_ptr,
            &mut salt, &mut execute) };
        drop(execute);
        match attempt {
            0 => { assert_eq!(result, Ok(())); assert_eq!(salt, [0xa0; SALT_BYTES]); }
            1 => { assert_eq!(result, Err(KdfError::Entropy(RandomProviderStatus::EntropyUnavailable)));
                assert_eq!(salt, [0; SALT_BYTES]); }
            2 => { assert_eq!(result, Err(KdfError::RandomProtocol(RandomServiceProtocolError::Transport(KernelStatus::ProviderDead))));
                assert_eq!(salt, [0; SALT_BYTES]); assert!(!buffer_closed); assert_eq!(phase, 3);
                assert_eq!(unsafe { *page }, 0xa2, "unknown custody is untouched and left to D90"); }
            _ => unreachable!(),
        }
        assert!(ordinary.iter().all(|b| *b == 0));
    }
    assert_eq!(ids, (3..=15).collect::<Vec<_>>());
    assert_eq!(memory.next_request_id().unwrap().raw(), 16);
    unsafe { core::ptr::write_bytes(page, 0, PAGE_BYTES); dealloc(page, layout); }
}
