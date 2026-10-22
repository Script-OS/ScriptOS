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
        let h = credential_initial_handles();
        match self {
            Self::Raw(r) => TrapCall::raw_store_service_invoke_start(
                h[CREDENTIAL_RAW_CLIENT_SLOT as usize],
                r,
                snapshot,
                end,
            )
            .unwrap(),
            Self::Identity(r) => TrapCall::endpoint_invoke_start(
                h[CREDENTIAL_IDENTITY_CLIENT_SLOT as usize],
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
        let initial = credential_initial_handles();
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
                (target, CLOCK_OPERATION_NOW) if target == initial[1] => Clock,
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
                (target, _) if target == initial[2] || target == initial[4] => {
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
                subject_kind: ReceivedSubjectKind::BootRoot,
                issuer_kind: ReceivedIssuerKind::BootServiceSet,
                workspace_generation: 1,
                subject_primary: 7,
                subject_role: 8,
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
        let result =
            unsafe { call_identity(request, idn.0.as_mut_ptr(), &mut |call| fake.run(call)) };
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
        assert!(unsafe {
            recover_with(
                &mut history,
                raw_buffer(),
                raw,
                identity_buffer(),
                idn.0.as_mut_ptr(),
                &mut |call| fake.run(call),
            )
        }
        .is_err());
        assert!(history.summary().is_none());
        assert_eq!(fake.events.last(), Some(&Close));
    }
}
fn mm_script(
    replies: &[(u64, MmSystemMemoryReply)],
    close_failure: bool,
) -> (Result<[RawHandle; 2], KernelCallError>, Vec<&'static str>) {
    let mut completed = 0;
    let mut events = Vec::new();
    let mut deadlines = [None, None];
    let result = acquire_with(0x1000, 0x2000, &mut |call| match decode_request(
        call.call() as u64,
        call.words(),
    )
    .unwrap()
    {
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
            if cap.target == credential_initial_handles()[CREDENTIAL_CLOCK_SLOT as usize] =>
        {
            events.push("clock");
            Ok(KernelCallSuccess { words: [100, 1, 0] })
        }
        DecodedKernelRequest::CapInvoke(cap)
            if cap.target
                == credential_initial_handles()[CREDENTIAL_MEMORY_CLIENT_SLOT as usize] =>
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
            if cap.target == invocation() && cap.control.operation() == META_OPERATION_CLOSE =>
        {
            events.push("close");
            if close_failure {
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
            } else {
                Ok(KernelCallSuccess { words: [0; 3] })
            }
        }
        other => panic!("unexpected {other:?}"),
    });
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
    assert!(acquire_with(0x1000, 0x1000, &mut |_| panic!("aliased page invoked MM")).is_err());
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
        assert!(unsafe {
            recover_with(
                &mut history,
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
        .is_err());
        assert_eq!(fake.events, [Clock, Snapshot]);
        assert!(idn.0.iter().all(|b| *b == 0));
        assert!(history.summary().is_none());
    }
}
