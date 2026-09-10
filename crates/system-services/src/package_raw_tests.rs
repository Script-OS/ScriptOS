//! Native Package raw-reader scripts with test-only typed handles.
extern crate std;

use super::*;
use shared::kernel_abi::*;
use shared::package_publication as journal;
use shared::raw_store::{
    RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
use std::{collections::VecDeque, vec, vec::Vec};

const STORE: [u8; 32] = [0x55; 32];
const REVISION: [u8; 32] = [0x22; 32];
const CANDIDATE: [u8; 32] = [0x33; 32];
const PROCESS: RawHandle = RawHandle::new(71, 1, HandleType::Process).unwrap();
const CLOCK: RawHandle = RawHandle::new(72, 1, HandleType::Clock).unwrap();
const ENDPOINT: RawHandle = RawHandle::new(73, 1, HandleType::Endpoint).unwrap();
const BUFFER: RawHandle = RawHandle::new(74, 1, HandleType::Buffer).unwrap();
const SNAPSHOT: RawHandle = RawHandle::new(75, 1, HandleType::Buffer).unwrap();
const INVOCATION: RawHandle = RawHandle::new(76, 1, HandleType::Invocation).unwrap();

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn envelope(status: Status, inline_words: [u64; 2]) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words,
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}
fn session() -> RawStoreSessionObservation {
    RawStoreSessionObservation::new(
        shared::raw_store::RawStoreSessionState::RecoveredOpen,
        4096,
        STORE,
        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_MINIMUM_CAPACITY_BYTES,
        RAW_STORE_PAGE_BYTES as u64,
        2000,
        2,
        1,
        1,
        [1; 32],
        [2; 32],
        [3; 32],
        [4; 32],
        1,
        1,
    )
    .unwrap()
}
fn response(request: Request, status: Status, words: [u64; 2], body: Vec<u8>) -> Response {
    Response {
        request,
        envelope: envelope(status, words),
        body,
    }
}
fn ref_response(key: [u8; 32], id: [u8; 32], sequence: u64) -> Response {
    response(
        Request::ReadRef {
            ref_key: words(key),
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Success,
        [sequence, RAW_STORE_REF_OBSERVATION_BYTES as u64],
        RawStoreRefObservation::new(id, sequence)
            .unwrap()
            .to_le_bytes()
            .to_vec(),
    )
}
fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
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
    end: Option<AbsoluteDeadline>,
    clocks: u64,
}
impl Fake {
    fn new(owner: *mut u8, responses: Vec<Response>) -> Self {
        Self {
            owner,
            responses: responses.into(),
            active: None,
            faults: VecDeque::new(),
            events: vec![],
            waits: vec![],
            end: None,
            clocks: 0,
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let event = match decoded {
            DecodedKernelRequest::WaitControl(wait) => {
                assert_eq!(
                    wait.arguments,
                    WaitArguments::One {
                        target: INVOCATION,
                        interests: INVOCATION_TERMINAL,
                        expected: 0
                    }
                );
                self.waits.push(wait.deadline);
                Wait
            }
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (PROCESS, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) => {
                    let expected = self
                        .responses
                        .front()
                        .unwrap()
                        .request
                        .encode_buffer_descriptor(cap.deadline)
                        .unwrap();
                    let b = core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    );
                    assert_eq!(b, expected.as_bytes());
                    self.end = Some(cap.deadline);
                    Snapshot
                }
                (CLOCK, CLOCK_OPERATION_NOW) => Clock,
                (ENDPOINT, _) => {
                    assert_eq!(
                        call,
                        TrapCall::raw_store_service_invoke_start(
                            ENDPOINT,
                            self.responses.front().unwrap().request,
                            SNAPSHOT,
                            self.end.unwrap()
                        )
                        .unwrap()
                    );
                    Start
                }
                (SNAPSHOT, META_OPERATION_CLOSE) => SnapshotClose,
                (INVOCATION, INVOCATION_OPERATION_CANCEL) => Cancel,
                (INVOCATION, INVOCATION_OPERATION_TAKE_RESULT) => Take,
                (INVOCATION, META_OPERATION_CLOSE) => Close,
                _ => panic!("unexpected request {cap:?}"),
            },
            _ => panic!("unexpected kernel request {decoded:?}"),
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
            SnapshotClose | Cancel | Close => {
                if event == Close {
                    self.active = None;
                }
                [0, 0, 0]
            }
            Wait => [0, 1, pack_wait_observation(0, INVOCATION_TERMINAL)],
            Take => {
                let DecodedKernelRequest::CapInvoke(cap) = decoded else {
                    unreachable!()
                };
                let response = self.active.as_ref().unwrap();
                let out = core::slice::from_raw_parts_mut(
                    cap.inline_words[0] as *mut u8,
                    cap.inline_words[1] as usize,
                );
                let n = response.envelope.encode(out).unwrap();
                if !response.body.is_empty() && !self.owner.is_null() {
                    core::ptr::copy_nonoverlapping(
                        response.body.as_ptr(),
                        self.owner,
                        response.body.len(),
                    );
                }
                [n as u64, 0, 0]
            }
        };
        Ok(KernelCallSuccess { words })
    }
}
#[repr(align(4096))]
struct Page([u8; RAW_STORE_PAGE_BYTES]);

fn records() -> (
    [u8; journal::BYTES],
    [u8; journal::BYTES],
    [u8; 32],
    [u8; 32],
) {
    let base = journal::RecordInput {
        phase: journal::Phase::Prepare,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [7; 32],
        candidate_record: CANDIDATE,
        package_revision: REVISION,
        candidate_bytes: shared::package_record::HEADER_BYTES as u64,
        observed_winner: [0; 32],
        observed_winner_sequence: 0,
        publication_sequence: 0,
    };
    let mut prepare = [0; journal::BYTES];
    journal::encode(&base, &mut prepare).unwrap();
    let mut published = base;
    published.phase = journal::Phase::Published;
    published.sequence = 2;
    published.previous = raw_id(&prepare);
    published.publication_sequence = 100;
    let mut publication = [0; journal::BYTES];
    journal::encode(&published, &mut publication).unwrap();
    (prepare, publication, raw_id(&prepare), raw_id(&publication))
}
fn valid_script() -> Vec<Response> {
    let (prepare, published, prepare_id, published_id) = records();
    vec![
        response(
            Request::DescribeSession {
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
            session().to_le_bytes().to_vec(),
        ),
        ref_response(journal::journal_head_key(), published_id, 1000),
        response(
            Request::ReadObjectRange {
                object_id: words(published_id),
                object_offset: 0,
                requested_bytes: journal::BYTES as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [journal::BYTES as u64; 2],
            published.to_vec(),
        ),
        response(
            Request::ReadObjectRange {
                object_id: words(prepare_id),
                object_offset: 0,
                requested_bytes: journal::BYTES as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [journal::BYTES as u64; 2],
            prepare.to_vec(),
        ),
        ref_response(journal::revision_ref_key(REVISION), CANDIDATE, 100),
    ]
}
fn recover(
    history: &mut RecoveredJournal,
    owner: *const u8,
    fake: &mut Fake,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    unsafe {
        recover_with(
            history,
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
fn empty_head_is_recovered_without_a_synthetic_package_store() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            response(
                Request::DescribeSession {
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::Success,
                [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
                session().to_le_bytes().to_vec(),
            ),
            response(
                Request::ReadRef {
                    ref_key: words(journal::journal_head_key()),
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ),
        ],
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    assert_eq!(history.head(), Ok(None));
}

#[test]
fn recovers_original_chain_and_keeps_anchor_distinct_from_journal_ordinals() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, valid_script());
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    let head = history.head().unwrap().unwrap();
    assert_eq!(
        (
            head.ref_sequence,
            head.record.sequence,
            head.record.publication_sequence
        ),
        (1000, 2, 100)
    );
    assert_eq!(head.index, Some((CANDIDATE, 100)));
    assert_eq!(fake.events.len(), 35); // five original raw calls, each Clock/Snapshot/Start/Close/Wait/Take/Close
    assert!(fake.responses.is_empty());
}

#[test]
fn pending_prepare_with_absent_index_remains_pending() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut script = valid_script();
    let (_, _, prepare_id, _) = records();
    script[1] = ref_response(journal::journal_head_key(), prepare_id, 1000);
    script.remove(2);
    let request = script[3].request;
    script[3] = response(request, Status::NotFound, [0, 0], vec![]);
    let mut fake = Fake::new(owner, script);
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    let head = history.head().unwrap().unwrap();
    assert_eq!(head.record.phase, journal::Phase::Prepare);
    assert_eq!(head.observed_phase, journal::Phase::NotPublished);
    assert_eq!(head.index, None);
    assert!(fake.responses.is_empty());
    assert_eq!(fake.events.len(), 28);
}

#[test]
fn invalid_owner_geometry_or_zero_budget_stops_before_any_call() {
    let mut history = RecoveredJournal::new();
    for (owner, ticks) in [
        (core::ptr::null(), 12345),
        (4097 as *const u8, 12345),
        (4096 as *const u8, 0),
    ] {
        history
            .recover(
                STORE,
                2000,
                Ok::<_, ()>(None),
                0,
                |_, _| unreachable!(),
                |_| unreachable!(),
            )
            .unwrap();
        let result = unsafe {
            recover_with(
                &mut history,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                ticks,
                &mut |_| unreachable!("invalid input must not invoke the kernel"),
            )
        };
        assert_eq!(result, Err(Error::Source(ReadError::Body)));
        assert_eq!(history.head(), Err(Error::NotRecovered));
    }
}

#[test]
fn malformed_raw_bindings_revoke_previous_observation() {
    for which in 0..5 {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut script = valid_script();
        match which {
            0 => script[0].envelope.inline_words[0] = 1999,
            1 => script[1].body[48] ^= 1,
            2 => script[2].envelope.inline_words = [255, 255],
            3 => script[2].body[136] ^= 1,
            _ => {
                let mut changed = script[2].body.clone();
                changed[56] ^= 1;
                let id = raw_id(&changed);
                script[1] = ref_response(journal::journal_head_key(), id, 1000);
                script[2].request = Request::ReadObjectRange {
                    object_id: words(id),
                    object_offset: 0,
                    requested_bytes: journal::BYTES as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                };
                script[2].body = changed;
            }
        }
        let mut fake = Fake::new(owner, script);
        let mut history = RecoveredJournal::new();
        history
            .recover(
                STORE,
                2000,
                Ok::<_, ()>(None),
                1,
                |_, _| unreachable!(),
                |_| unreachable!(),
            )
            .unwrap();
        let expected = match which {
            2 => Error::ObjectLength,
            _ => Error::Source(ReadError::Body),
        };
        if which >= 3 {
            assert_eq!(
                recover(&mut history, owner, &mut fake),
                Err(Error::Identity)
            );
        } else {
            assert_eq!(recover(&mut history, owner, &mut fake), Err(expected));
        }
        assert_eq!(history.head(), Err(Error::NotRecovered));
    }
}

#[test]
fn only_not_found_is_absence_and_missing_objects_remain_failures() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut unavailable = valid_script();
    unavailable[1] = response(
        Request::ReadRef {
            ref_key: words(journal::journal_head_key()),
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Unavailable,
        [0, 0],
        vec![],
    );
    let mut fake = Fake::new(owner, unavailable);
    let mut history = RecoveredJournal::new();
    assert_eq!(
        recover(&mut history, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::Unavailable)))
    );
    let mut index_unavailable = valid_script();
    index_unavailable[4] = response(
        Request::ReadRef {
            ref_key: words(journal::revision_ref_key(REVISION)),
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Unavailable,
        [0, 0],
        vec![],
    );
    let mut fake = Fake::new(owner, index_unavailable);
    assert_eq!(
        recover(&mut history, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::Unavailable)))
    );
    let mut index_missing = valid_script();
    index_missing[4] = response(
        Request::ReadRef {
            ref_key: words(journal::revision_ref_key(REVISION)),
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::NotFound,
        [0, 0],
        vec![],
    );
    let mut fake = Fake::new(owner, index_missing);
    assert_eq!(recover(&mut history, owner, &mut fake), Err(Error::Index));
    let mut missing = valid_script();
    let request = missing[2].request;
    missing[2] = response(request, Status::NotFound, [0, 0], vec![]);
    let mut fake = Fake::new(owner, missing);
    assert_eq!(
        recover(&mut history, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::NotFound)))
    );
}

#[test]
fn timeout_reaps_same_invocation_and_terminal_failures_never_read_owner() {
    let sentinel = RAW_STORE_PAGE_BYTES as *const u8;
    let mut history = RecoveredJournal::new();
    let mut fake = Fake::new(core::ptr::null_mut(), valid_script());
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    assert_eq!(
        recover(&mut history, sentinel, &mut fake),
        Err(Error::Source(ReadError::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        ))))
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
    assert_eq!(
        fake.waits,
        [
            AbsoluteDeadline::new(12445, 1),
            AbsoluteDeadline::new(12545, 1)
        ]
    );
    assert_eq!(history.head(), Err(Error::NotRecovered));
    for event in [SnapshotClose, Take, Close] {
        let mut fake = Fake::new(core::ptr::null_mut(), valid_script());
        fake.fail(event, KernelStatus::WrongState);
        let mut state = RecoveredJournal::new();
        assert_eq!(
            recover(&mut state, sentinel, &mut fake),
            Err(Error::Source(ReadError::Kernel(
                KernelCallError::NonCanonicalSuccess
            )))
        );
        assert_eq!(fake.events.last(), Some(&Close));
        assert_eq!(state.head(), Err(Error::NotRecovered));
    }
}
