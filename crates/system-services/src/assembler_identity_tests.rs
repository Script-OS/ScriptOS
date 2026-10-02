//! Typed DescribeRecovery scripts with test-only handles. No assembler Entry or ResolveCreation.
extern crate std;

use super::*;
use shared::identity_service as identity;
use shared::kernel_abi::*;
use std::{collections::VecDeque, vec, vec::Vec};

const STORE: [u8; 32] = [0x55; 32];
const PROCESS: RawHandle = RawHandle::new(71, 1, HandleType::Process).unwrap();
const CLOCK: RawHandle = RawHandle::new(72, 1, HandleType::Clock).unwrap();
const ENDPOINT: RawHandle = RawHandle::new(73, 1, HandleType::Endpoint).unwrap();
const BUFFER: RawHandle = RawHandle::new(74, 1, HandleType::Buffer).unwrap();
const SNAPSHOT: RawHandle = RawHandle::new(75, 1, HandleType::Buffer).unwrap();
const INVOCATION: RawHandle = RawHandle::new(76, 1, HandleType::Invocation).unwrap();

fn envelope(status: identity::Status, bytes: u64) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: [bytes, 0],
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}

fn request() -> identity::Request {
    identity::Request {
        query: identity::Query::DescribeRecovery,
        buffer_offset: 0,
        buffer: BUFFER,
    }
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
    /// Kernel-intrinsic LaunchAuthority handles observed on any decoded request. Recovery
    /// observation must never create or touch one; tests assert this stays zero.
    launch_authority_uses: u32,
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
            launch_authority_uses: 0,
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        if let DecodedKernelRequest::CapInvoke(cap) = &decoded {
            let is_launch_authority = |handle: RawHandle| {
                handle
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::LaunchAuthority)
            };
            if is_launch_authority(cap.target) || is_launch_authority(cap.descriptor) {
                self.launch_authority_uses += 1;
            }
        }
        let event = match decoded {
            DecodedKernelRequest::WaitControl(wait) => {
                assert_eq!(
                    wait.arguments,
                    WaitArguments::One {
                        target: INVOCATION,
                        interests: INVOCATION_TERMINAL,
                        expected: 0,
                    }
                );
                self.waits.push(wait.deadline);
                Wait
            }
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (CLOCK, CLOCK_OPERATION_NOW) => Clock,
                (PROCESS, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) => {
                    assert_eq!(cap.inline_words[0], self.owner as u64);
                    let mut encoded = [0; identity::MAX_DESCRIPTOR_BYTES];
                    let n = request()
                        .encode_descriptor(cap.deadline, &mut encoded)
                        .unwrap();
                    let bytes = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(bytes, &encoded[..n]);
                    self.snapshot_end = Some(cap.deadline);
                    Snapshot
                }
                (ENDPOINT, _) => {
                    assert_eq!(cap.control.operation(), identity::DESCRIBE_RECOVERY);
                    assert_eq!(
                        call,
                        TrapCall::endpoint_invoke_start(
                            ENDPOINT,
                            request().operation(),
                            0,
                            [0; 2],
                            SNAPSHOT,
                            1,
                            self.snapshot_end.unwrap(),
                        )
                        .unwrap()
                    );
                    assert!(
                        core::slice::from_raw_parts(self.owner, PAGE_BYTES)
                            .iter()
                            .all(|byte| *byte == 0),
                        "descriptor bytes must be erased before transfer"
                    );
                    Start
                }
                (SNAPSHOT, META_OPERATION_CLOSE) => SnapshotClose,
                (INVOCATION, INVOCATION_OPERATION_CANCEL) => Cancel,
                (INVOCATION, INVOCATION_OPERATION_TAKE_RESULT) => Take,
                (INVOCATION, META_OPERATION_CLOSE) => Close,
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
                [self.clocks * 100, 1, 0]
            }
            Snapshot => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                [SNAPSHOT.raw(), cap.inline_words[1], 0]
            }
            Start => {
                self.active = self.responses.pop_front();
                [INVOCATION.raw(), 0, 0]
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
                if !response.body.is_empty() && !self.owner.is_null() {
                    core::ptr::copy_nonoverlapping(
                        response.body.as_ptr(),
                        self.owner,
                        response.body.len(),
                    );
                }
                [n as u64, 0, 0]
            }
            SnapshotClose | Cancel | Close => {
                if event == Close {
                    self.active = None;
                }
                [0, 0, 0]
            }
        };
        Ok(KernelCallSuccess { words })
    }
}

#[repr(align(4096))]
struct Page([u8; PAGE_BYTES]);

fn encode(observation: identity::Observation<'_>) -> Vec<u8> {
    let mut output = vec![0; identity::OBSERVATION_HEADER_BYTES];
    let written = observation.encode(&mut output).unwrap();
    output.truncate(written);
    output
}

fn empty_library() -> Vec<u8> {
    encode(identity::Observation {
        store_id: STORE,
        head: None,
        sequence: 0,
        created_users: 0,
        entry: None,
    })
}

fn occupied_library() -> Vec<u8> {
    encode(identity::Observation {
        store_id: STORE,
        head: Some([1; 32]),
        sequence: 2,
        created_users: 1,
        entry: None,
    })
}

fn describe(
    expected_store: [u8; 32],
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<DescribedRecovery, Error> {
    unsafe {
        describe_recovery_with(
            expected_store,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn unaligned_owner_or_zero_ticks_stops_before_any_call() {
    let body = empty_library();
    let mut page = Page([0; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Success, body.len() as u64),
            body,
        }],
    );
    assert_eq!(
        describe(STORE, core::ptr::null_mut(), &mut fake),
        Err(Error::Body)
    );
    assert!(fake.events.is_empty());
    let mut fake = Fake::new(1 as *mut u8, vec![]);
    assert_eq!(describe(STORE, 1 as *mut u8, &mut fake), Err(Error::Body));
    assert!(fake.events.is_empty());
    let mut events = Vec::new();
    let result = unsafe {
        describe_recovery_with(
            STORE,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            0,
            &mut |_call| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            },
        )
    };
    assert_eq!(result, Err(Error::Body));
    assert!(events.is_empty());
}

#[test]
fn empty_library_is_rebound_to_the_independent_expected_store() {
    let body = empty_library();
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Success, body.len() as u64),
            body,
        }],
    );
    let observation = describe(STORE, owner, &mut fake).unwrap();
    assert_eq!(
        observation,
        DescribedRecovery {
            store_id: STORE,
            head: None,
            sequence: 0,
            created_users: 0,
        }
    );
    assert_eq!(fake.events.len(), 7);
    // The recovery observation path mints no LaunchAuthority.
    assert_eq!(fake.launch_authority_uses, 0);
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Success, empty_library().len() as u64),
            body: empty_library(),
        }],
    );
    assert_eq!(
        describe([0x66; 32], owner, &mut fake),
        Err(Error::Protocol(identity::Error::Binding))
    );
}

#[test]
fn occupied_library_is_observed_without_resolve_or_user_creation() {
    let body = occupied_library();
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Success, body.len() as u64),
            body,
        }],
    );
    let observation = describe(STORE, owner, &mut fake).unwrap();
    assert_eq!(observation.created_users, 1);
    assert_eq!(observation.head, Some([1; 32]));
    assert_eq!(observation.sequence, 2);
    // Observing an occupied library mints no LaunchAuthority either.
    assert_eq!(fake.launch_authority_uses, 0);
}

#[test]
fn unavailable_is_not_an_empty_library_even_when_the_window_holds_a_header() {
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Unavailable, 0),
            body: empty_library(),
        }],
    );
    assert_eq!(
        describe(STORE, owner, &mut fake),
        Err(Error::Provider(identity::Status::Unavailable))
    );
    assert_eq!(fake.events.len(), 7);
}

#[test]
fn not_authorized_does_not_parse_the_owner_window() {
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::NotAuthorized, 0),
            body: empty_library(),
        }],
    );
    assert_eq!(
        describe(STORE, owner, &mut fake),
        Err(Error::Provider(identity::Status::NotAuthorized))
    );
}

#[test]
fn timeout_reaps_the_same_invocation_and_does_not_parse_the_owner() {
    let body = empty_library();
    let mut page = Page([0xa5; PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            envelope: envelope(identity::Status::Success, body.len() as u64),
            body,
        }],
    );
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    assert_eq!(
        describe(STORE, owner, &mut fake),
        Err(Error::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert_eq!(
        &fake.events[..],
        &[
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
}
