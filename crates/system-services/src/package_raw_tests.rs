//! Native Package raw-reader scripts with test-only typed handles.
extern crate std;

use super::*;
use crate::package_catalog;
use ed25519_dalek::{Signer, SigningKey};
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::build_provenance::{
    encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
    provenance_signing_key_id, BuildProvenanceError, BuildProvenanceView, TrustedProvenanceKey,
    BUILD_PROVENANCE_BYTES, BUILD_PROVENANCE_SIGNATURE_OFFSET,
};
use shared::kernel_abi::*;
use shared::package_manifest::{self, PackageManifest};
use shared::package_object_storage::{
    self, encode_index_page, IndexPage, ObjectVerifier, RootDescriptor, FRAGMENT_BYTES, IDS_PER_INDEX,
    INDEX_BYTES, MAX_READ_BYTES,
};
use shared::package_publication::{self as journal, JournalRecord};
use shared::package_record::{self, PackageRecord, RecordInput};
use shared::raw_store::{
    RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
use shared::raw_store_service::RawStoreServiceProtocolError;
use shared::startup_abi::{
    STARTUP_PROVENANCE_TRUST_HEADER_BYTES, STARTUP_PROVENANCE_TRUST_KEY_BYTES,
};
use std::{collections::BTreeMap, collections::VecDeque, vec, vec::Vec};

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
        0,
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
    Yield,
    Sleep,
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
    start_ends: Vec<AbsoluteDeadline>,
    end: Option<AbsoluteDeadline>,
    clocks: u64,
    clock_ticks: u64,
    sleep_woke_at: Option<u64>,
    sleeps: Vec<AbsoluteDeadline>,
    guard: Option<RawHandle>,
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
            start_ends: vec![],
            end: None,
            clocks: 0,
            clock_ticks: 0,
            sleep_woke_at: None,
            sleeps: vec![],
            guard: None,
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((event, KernelCallError::Kernel(status)));
    }
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        #[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
        let _pause = crate::package_heap_tests::Pause::new();
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let event = match decoded {
            DecodedKernelRequest::CurrentExecution(CurrentExecutionRequest::Yield) => Yield,
            DecodedKernelRequest::WaitControl(wait) => match wait.arguments {
                WaitArguments::One {
                    target,
                    interests,
                    expected,
                } => {
                    assert_eq!(
                        (target, interests, expected),
                        (INVOCATION, INVOCATION_TERMINAL, 0)
                    );
                    self.waits.push(wait.deadline);
                    Wait
                }
                WaitArguments::Many {
                    spec_count: 0,
                    spec_buffer,
                } => {
                    assert_eq!(spec_buffer, RawHandle::INVALID);
                    self.sleeps.push(wait.deadline);
                    self.sleep_woke_at = Some(wait.deadline.ticks);
                    self.clock_ticks = self.clock_ticks.max(wait.deadline.ticks);
                    Sleep
                }
                other => panic!("unexpected wait arguments {other:?}"),
            },
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (PROCESS, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER) => {
                    let request = self.responses.front().unwrap().request;
                    let expected = match self.guard {
                        Some(guard) => {
                            request.encode_buffer_descriptor_with_guard(cap.deadline, guard)
                        }
                        None => request.encode_buffer_descriptor(cap.deadline),
                    }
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
                    let request = self.responses.front().unwrap().request;
                    let expected = match self.guard {
                        Some(guard) => TrapCall::raw_store_service_invoke_start_guarded(
                            ENDPOINT,
                            request,
                            SNAPSHOT,
                            self.end.unwrap(),
                            guard,
                        ),
                        None => TrapCall::raw_store_service_invoke_start(
                            ENDPOINT,
                            request,
                            SNAPSHOT,
                            self.end.unwrap(),
                        ),
                    }
                    .unwrap();
                    assert_eq!(call, expected);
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
        if event == Start {
            self.start_ends.push(self.end.unwrap());
        }
        if self.faults.front().is_some_and(|(next, _)| *next == event) {
            return Err(self.faults.pop_front().unwrap().1);
        }
        let words = match event {
            Clock => {
                self.clocks += 1;
                self.clock_ticks += 100;
                [self.clock_ticks, 1, 1]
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
            SnapshotClose | Cancel | Close | Yield | Sleep => {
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
                    assert!(response.body.len() <= PACKAGE_RAW_READ_WINDOW_BYTES);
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
struct Page([u8; PACKAGE_RAW_READ_WINDOW_BYTES]);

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
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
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
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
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
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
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
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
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
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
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

fn catalog_object() -> (CatalogBinding, Vec<u8>) {
    let bytes = package_catalog::tests::catalog_bytes();
    let catalog = Catalog::parse(&bytes).unwrap();
    (CatalogBinding::for_catalog(STORE, &catalog).unwrap(), bytes)
}

fn catalog_chunk(expected: CatalogBinding, offset: u64, body: &[u8]) -> Response {
    response(
        Request::ReadObjectRange {
            object_id: words(expected.object_id()),
            object_offset: offset,
            requested_bytes: body.len() as u64,
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Success,
        [expected.byte_length(), body.len() as u64],
        body.to_vec(),
    )
}

fn read_catalog(
    expected: CatalogBinding,
    observed_store: [u8; 32],
    destination: &mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<usize, Error<ReadError>> {
    unsafe {
        read_catalog_with(
            expected,
            observed_store,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn catalog_binding_mismatch_or_short_destination_stops_before_any_call() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(owner, vec![catalog_chunk(expected, 0, &bytes)]);
    assert_eq!(
        read_catalog(expected, [0x66; 32], &mut dest, owner, &mut fake),
        Err(Error::Input)
    );
    assert!(fake.events.is_empty());
    assert!(dest.iter().all(|byte| *byte == 0xa5));
    let mut short = vec![0xa5; bytes.len() - 1];
    let mut fake = Fake::new(owner, vec![catalog_chunk(expected, 0, &bytes)]);
    assert_eq!(
        read_catalog(expected, STORE, &mut short, owner, &mut fake),
        Err(Error::Input)
    );
    assert!(fake.events.is_empty());
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(owner, vec![catalog_chunk(expected, 0, &bytes)]);
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, core::ptr::null(), &mut fake),
        Err(Error::Source(ReadError::Body))
    );
    assert!(fake.events.is_empty());
}

#[test]
fn catalog_object_is_copied_through_the_64k_owner_window_and_hashed() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len() + 8];
    let mut fake = Fake::new(owner, vec![catalog_chunk(expected, 0, &bytes)]);
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Ok(bytes.len())
    );
    assert_eq!(&dest[..bytes.len()], bytes);
    assert!(dest[bytes.len()..].iter().all(|byte| *byte == 0xa5));
    assert_eq!(fake.events.len(), 7);
    let verified = package_catalog::verify_published_catalog(
        expected,
        STORE,
        &dest[..bytes.len()],
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    assert_eq!(verified.commitment(), expected.commitment());
}

#[test]
fn catalog_object_spans_the_64k_owner_window() {
    let mut payload = vec![0; PACKAGE_RAW_READ_WINDOW_BYTES + 904];
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte = index as u8;
    }
    let expected =
        CatalogBinding::new(STORE, raw_id(&payload), payload.len() as u64, [3; 32]).unwrap();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; payload.len()];
    let mut fake = Fake::new(
        owner,
        vec![
            catalog_chunk(expected, 0, &payload[..PACKAGE_RAW_READ_WINDOW_BYTES]),
            catalog_chunk(
                expected,
                PACKAGE_RAW_READ_WINDOW_BYTES as u64,
                &payload[PACKAGE_RAW_READ_WINDOW_BYTES..],
            ),
        ],
    );
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Ok(payload.len())
    );
    assert_eq!(dest, payload);
    assert_eq!(fake.events.len(), 14);
}

#[test]
fn catalog_length_hash_and_missing_object_never_become_absence() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut wrong_total = catalog_chunk(expected, 0, &bytes);
    wrong_total.envelope.inline_words = [bytes.len() as u64 + 1, bytes.len() as u64];
    let mut fake = Fake::new(owner, vec![wrong_total]);
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Err(Error::Source(ReadError::Body))
    );
    let mut zero_copy = catalog_chunk(expected, 0, &bytes);
    zero_copy.envelope.inline_words = [bytes.len() as u64, 0];
    zero_copy.body.clear();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(owner, vec![zero_copy]);
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Err(Error::Source(ReadError::Protocol(
            RawStoreServiceProtocolError::NonCanonicalReply
        )))
    );
    assert!(dest.iter().all(|byte| *byte == 0xa5));
    let mut corrupt = bytes.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(owner, vec![catalog_chunk(expected, 0, &corrupt)]);
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Err(Error::Identity)
    );
    let mut fake = Fake::new(
        owner,
        vec![response(
            Request::ReadObjectRange {
                object_id: words(expected.object_id()),
                object_offset: 0,
                requested_bytes: bytes.len() as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::NotFound,
            [0, 0],
            vec![],
        )],
    );
    let mut dest = vec![0xa5; bytes.len()];
    assert_eq!(
        read_catalog(expected, STORE, &mut dest, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::NotFound)))
    );
    assert!(dest.iter().all(|byte| *byte == 0xa5));
}

fn published_revision_ref() -> Response {
    ref_response(journal::revision_ref_key([7; 32]), [0x33; 32], 100)
}

fn bind_catalog<'a>(
    expected: CatalogBinding,
    destination: &'a mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<crate::package_catalog::VerifiedCatalog<'a>, CatalogBindError> {
    unsafe {
        bind_published_catalog_with(
            expected,
            STORE,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn empty_journal_catalog_binds_from_independent_revision_refs() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(
        owner,
        vec![catalog_chunk(expected, 0, &bytes), published_revision_ref()],
    );
    let verified = bind_catalog(expected, &mut dest, owner, &mut fake).unwrap();
    assert_eq!(verified.commitment(), expected.commitment());
    assert_eq!(
        verified.catalog().forest().node(0).unwrap().revision(),
        [7; 32]
    );
    assert_eq!(fake.events.len(), 14);
}

#[test]
fn missing_revision_ref_is_unpublished_not_a_source_failure() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(
        owner,
        vec![
            catalog_chunk(expected, 0, &bytes),
            response(
                Request::ReadRef {
                    ref_key: words(journal::revision_ref_key([7; 32])),
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ),
        ],
    );
    assert!(matches!(
        bind_catalog(expected, &mut dest, owner, &mut fake),
        Err(CatalogBindError::Verify(
            crate::package_catalog::Error::Unpublished
        ))
    ));
}

#[test]
fn revision_ref_source_failure_is_not_unpublished() {
    let (expected, bytes) = catalog_object();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(
        owner,
        vec![
            catalog_chunk(expected, 0, &bytes),
            response(
                Request::ReadRef {
                    ref_key: words(journal::revision_ref_key([7; 32])),
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::Unavailable,
                [0, 0],
                vec![],
            ),
        ],
    );
    assert!(matches!(
        bind_catalog(expected, &mut dest, owner, &mut fake),
        Err(CatalogBindError::Read(Error::Source(ReadError::Provider(
            Status::Unavailable
        ))))
    ));
}

/// Immutable raw-object corpus for the mapping-walk scripts: the bytes stored under each raw
/// object ID plus the canonical index-page encoder. Not a fake durable publication adapter.
#[derive(Default, Clone)]
struct Storage(BTreeMap<[u8; 32], Vec<u8>>);

impl Storage {
    fn insert(&mut self, bytes: &[u8]) -> [u8; 32] {
        let id = raw_id(bytes);
        self.0.insert(id, bytes.to_vec());
        id
    }
    /// Store `bytes` as FRAGMENT_BYTES chunks plus their index pages and return the mapping that
    /// names them, exactly as the packaging joint storage tests do.
    fn map(&mut self, bytes: &[u8]) -> RootDescriptor {
        let fragments: Vec<_> = bytes
            .chunks(FRAGMENT_BYTES as usize)
            .map(|chunk| self.insert(chunk))
            .collect();
        let mut next = [0; 32];
        for (ordinal, ids) in fragments.chunks(IDS_PER_INDEX).enumerate().rev() {
            let mut page = [0; INDEX_BYTES];
            encode_index_page((ordinal * IDS_PER_INDEX) as u64, next, ids, &mut page).unwrap();
            next = self.insert(&page);
        }
        RootDescriptor::new(
            bytes.len() as u64,
            package_manifest::object_hash(bytes),
            next,
        )
        .unwrap()
    }
}

const CONSUMER_MANIFEST: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.manifest");
const CONSUMER_ELF: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.elf");
const ANSWER_CONTRACT: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/answer.contract");
const CONSUMER_ENTRY: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/consumer.entry-contract");
/// One real 512-byte SOSPROV1 attestation for the consumer manifest. Its payload revision is that
/// manifest's own revision digest, and its payload epoch is the fixture's own policy epoch, so
/// the mapping walk parses it instead of an opaque pattern.
const CONSUMER_PROVENANCE: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-provenance/consumer.provenance");

/// The real native-content corpus in manifest order. Its manifest object hashes are
/// `package_manifest::object_hash` of these exact payloads, so the storage mappings are honest
/// rather than a repeated-byte pattern that no stored byte could ever match.
fn native_content_objects<'a>(
    manifest: &PackageManifest<'_>,
    native_override: Option<&'a [u8]>,
) -> Vec<&'a [u8]> {
    let mut objects = if manifest.counts()[2] == 0 {
        vec![ANSWER_CONTRACT, CONSUMER_ELF]
    } else {
        vec![ANSWER_CONTRACT, CONSUMER_ELF, CONSUMER_ENTRY]
    };
    if let Some(native) = native_override {
        let index = (0..manifest.counts()[0])
            .find(|&index| {
                manifest.object(index).unwrap().kind == package_manifest::ObjectKind::NativeElf
            })
            .unwrap();
        objects[index] = native;
    }
    objects
}

/// Encode one honest winner record: the real consumer manifest, real index/fragment mappings and
/// the given provenance blob, which must be `attestation_count` concatenated 512-byte slots.
/// Negative tests pass a mutated or unparseable blob; the mapping still names exactly those
/// stored bytes, so only the new structural checks may refuse the record.
fn native_record_with(
    policy: &[u8],
    manifest_bytes: &[u8],
    content_objects: &[&[u8]],
    provenance: &[u8],
    attestation_count: u32,
) -> (Vec<u8>, Storage) {
    assert_eq!(
        provenance.len(),
        BUILD_PROVENANCE_BYTES * attestation_count as usize
    );
    let manifest = PackageManifest::parse(manifest_bytes).unwrap();
    assert_eq!(manifest.counts()[0], content_objects.len());
    let mut storage = Storage::default();
    let maps: Vec<_> = content_objects
        .iter()
        .map(|bytes| storage.map(bytes))
        .collect();
    let evidence = storage.map(provenance);
    let input = RecordInput {
        manifest: manifest_bytes,
        objects: &maps,
        policy_component: policy,
        attestation_count,
        provenance: evidence,
    };
    let mut output = vec![0; package_record::MAX_BYTES];
    let length = package_record::encode(&input, &mut output).unwrap();
    output.truncate(length);
    (output, storage)
}

/// The happy path stores the checked consumer fixture, never a zero or opaque blob.
fn native_record(policy: &[u8], attestation_count: u32) -> (Vec<u8>, Storage) {
    assert_eq!(attestation_count, 1);
    let manifest = PackageManifest::parse(CONSUMER_MANIFEST).unwrap();
    let objects = native_content_objects(&manifest, None);
    native_record_with(
        policy,
        CONSUMER_MANIFEST,
        &objects,
        CONSUMER_PROVENANCE,
        attestation_count,
    )
}

/// Script one whole record whose provenance blob is `provenance`, bind its one-node catalog and
/// run the current-trust check. The blob is mapped honestly to exactly those stored bytes, so
/// raw object IDs and mapping hashes are recomputed for every test input. Returns the check's
/// result, whether every scripted raw reply was consumed, and the mapping scratch after the walk.
fn check_native_provenance_with_policies(
    current_policy: &[u8],
    record_policy: &[u8],
    provenance: &[u8],
    attestation_count: u32,
) -> (Result<(), WinnerRecordError>, bool, Vec<u8>) {
    let manifest = PackageManifest::parse(CONSUMER_MANIFEST).unwrap();
    let objects = native_content_objects(&manifest, None);
    check_native_record_with(
        current_policy,
        record_policy,
        CONSUMER_MANIFEST,
        &objects,
        provenance,
        attestation_count,
    )
}

fn check_native_record_with(
    current_policy: &[u8],
    record_policy: &[u8],
    manifest: &[u8],
    objects: &[&[u8]],
    provenance: &[u8],
    attestation_count: u32,
) -> (Result<(), WinnerRecordError>, bool, Vec<u8>) {
    let (record, storage) = native_record_with(
        record_policy,
        manifest,
        objects,
        provenance,
        attestation_count,
    );
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    let mut fake = Fake::new(owner, vec![]);
    let (verified, _) = bind_native_winner(&record, &storage, &mut catalog_dest, owner, &mut fake);
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    let result = verify_records(
        current_policy,
        &verified,
        &mut destination,
        &mut scratch,
        owner,
        &mut fake,
    );
    let drained = fake.responses.is_empty();
    (result, drained, scratch)
}

fn check_native_provenance(
    policy: &[u8],
    provenance: &[u8],
    attestation_count: u32,
) -> (Result<(), WinnerRecordError>, bool, Vec<u8>) {
    check_native_provenance_with_policies(policy, policy, provenance, attestation_count)
}

const SECOND_CONSUMER_PROVENANCE: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-provenance/second-consumer.provenance");

/// A second valid SOSPROV1 slot for the same revision and signing key.
fn second_attestation() -> Vec<u8> {
    BuildProvenanceView::parse(SECOND_CONSUMER_PROVENANCE).unwrap();
    SECOND_CONSUMER_PROVENANCE.to_vec()
}

fn signed_alternate_attestation(ordinal: u8) -> Vec<u8> {
    let revision = PackageManifest::parse(CONSUMER_MANIFEST)
        .unwrap()
        .revision_digest();
    signed_alternate_attestation_for_revision(ordinal, revision)
}

fn signed_alternate_attestation_for_revision(ordinal: u8, revision: [u8; 32]) -> Vec<u8> {
    let signing = SigningKey::from_bytes(&ALTERNATE_PRIVATE_KEY);
    let mut payload = BuildProvenanceView::parse(CONSUMER_PROVENANCE)
        .unwrap()
        .payload();
    payload.build_environment_digest = [ordinal; 32];
    payload.package_revision_digest = revision;
    let prefix = encode_build_provenance_signed_prefix(
        payload,
        provenance_signing_key_id(ALTERNATE_PUBLIC_KEY),
    )
    .unwrap();
    encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes())
        .unwrap()
        .to_vec()
}

/// Script the exact raw replies one mapping walk needs, starting from `mapping`. The production
/// fill loop copies at most one 64 KiB owner window into the caller's scratch per Raw range.
/// The Fake asserts each request exactly, including the separate 4 KiB index-page reads.
/// `done` is false when the stored corpus cannot satisfy or advance the verifier, which is
/// exactly where the production walk stops.
fn mapping_responses(
    mapping: RootDescriptor,
    expected_length: u64,
    expected_hash: [u8; 32],
    storage: &Storage,
) -> (Vec<Response>, bool) {
    let mut responses = Vec::new();
    let Ok(mut verifier) = ObjectVerifier::new(&mapping, expected_length, expected_hash) else {
        // A length/hash claim mismatch fails in memory before any raw read.
        return (responses, true);
    };
    loop {
        let Some(request) = verifier.next_read().unwrap() else {
            return (responses, verifier.finish().is_ok());
        };
        let Some(object) = storage.0.get(&request.object_id) else {
            // The store cannot serve this ID: the next raw call is NotFound, never absence of
            // the mapping claim. Production fails there too, so the script ends here.
            responses.push(response(
                Request::ReadObjectRange {
                    object_id: words(request.object_id),
                    object_offset: request.offset,
                    requested_bytes: core::cmp::min(PACKAGE_RAW_READ_WINDOW_BYTES, request.bytes)
                        as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ));
            return (responses, false);
        };
        let start = request.offset as usize;
        let bytes = object
            .get(start..start + request.bytes)
            .expect("stored object covers its mapping range");
        for (window, chunk) in bytes.chunks(PACKAGE_RAW_READ_WINDOW_BYTES).enumerate() {
            responses.push(response(
                Request::ReadObjectRange {
                    object_id: words(request.object_id),
                    object_offset: request.offset + (window * PACKAGE_RAW_READ_WINDOW_BYTES) as u64,
                    requested_bytes: chunk.len() as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::Success,
                [object.len() as u64, chunk.len() as u64],
                chunk.to_vec(),
            ));
        }
        if verifier.accept_read(object.len() as u64, bytes).is_err() {
            return (responses, false);
        }
    }
}

/// Script one whole record mapping walk: every manifest object in order, then the provenance
/// blob. The script stops where the production walk stops.
fn record_mapping_responses(record: &PackageRecord<'_>, storage: &Storage) -> Vec<Response> {
    let manifest = record.manifest();
    let mut responses = Vec::new();
    for index in 0..manifest.counts()[0] {
        let object = manifest.object(index).unwrap();
        let (mut windows, done) = mapping_responses(
            record.object_mapping(index).unwrap(),
            object.byte_length,
            object.hash,
            storage,
        );
        responses.append(&mut windows);
        if !done {
            return responses;
        }
    }
    let provenance = record.provenance_mapping();
    let (mut windows, _) = mapping_responses(
        provenance,
        provenance.byte_length(),
        provenance.object_hash(),
        storage,
    );
    responses.append(&mut windows);
    responses
}

/// Script one honest winner record, bind its one-node catalog and leave the complete
/// record-read plus mapping-walk script queued. Returns the bound catalog and the number of
/// read replies the current-trust check is expected to consume.
fn bind_native_winner<'a>(
    record: &[u8],
    storage: &Storage,
    catalog_destination: &'a mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> (package_catalog::VerifiedCatalog<'a>, usize) {
    let parsed = PackageRecord::parse(record).unwrap();
    let revision = parsed.manifest().revision_digest();
    let record_id = raw_id(record);
    let catalog = catalog_with_revision(revision);
    assert!(catalog_destination.len() >= catalog.len());
    let mut script = object_chunks(record_id, record);
    let record_replies = script.len();
    let mapping_script = record_mapping_responses(&parsed, storage);
    let replies = record_replies + mapping_script.len();
    script.extend(mapping_script);
    fake.responses = script.into();
    let verified = bind_winner_catalog(
        revision,
        record_id,
        &catalog,
        catalog_destination,
        owner,
        fake,
    );
    assert_eq!(verified.publications().len(), 1);
    assert_eq!(verified.publications()[0].revision, revision);
    assert_eq!(verified.publications()[0].winner_record_id, record_id);
    (verified, replies)
}

// The winner record is encoded from the shared wire fixture plus dummy storage mappings: these
// tests fail on the record read, revision or policy, so their mappings are never walked.
const MANIFEST: &[u8] = include_bytes!("../../shared/tests/fixtures/package-manifest-v2.bin");
const RECORD_OBJECTS: [(u64, u8); 5] =
    [(17, 0x11), (1081, 0x22), (9, 0x33), (192, 0x55), (15, 0x44)];
const SELECTOR_EPOCH: u64 = 7;
const CONSUMER_BUILDER_PUBLIC_KEY: [u8; 32] =
    *include_bytes!("../../packaging/tests/fixtures/native-provenance/builder.pub");
// RFC 8032 test-vector public key. It is used only as a second valid roster member; its private
// key is not needed because no fixture attestation is signed by it.
const ALTERNATE_PUBLIC_KEY: [u8; 32] = [
    0xd7, 0x5a, 0x98, 0x01, 0x82, 0xb1, 0x0a, 0xb7, 0xd5, 0x4b, 0xfe, 0xd3, 0xc9, 0x64, 0x07, 0x3a,
    0x0e, 0xe1, 0x72, 0xf3, 0xda, 0xa6, 0x23, 0x25, 0xaf, 0x02, 0x1a, 0x68, 0xf7, 0x07, 0x51, 0x1a,
];
const ALTERNATE_PRIVATE_KEY: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

fn fixture_trusted_key() -> TrustedProvenanceKey {
    TrustedProvenanceKey::from_public_key(CONSUMER_BUILDER_PUBLIC_KEY).unwrap()
}

fn alternate_trusted_key() -> TrustedProvenanceKey {
    let signing = SigningKey::from_bytes(&ALTERNATE_PRIVATE_KEY);
    assert_eq!(signing.verifying_key().to_bytes(), ALTERNATE_PUBLIC_KEY);
    TrustedProvenanceKey::new(
        provenance_signing_key_id(ALTERNATE_PUBLIC_KEY),
        ALTERNATE_PUBLIC_KEY,
    )
    .unwrap()
}

fn policy_preimage(epoch: u64, keys: &[TrustedProvenanceKey]) -> Vec<u8> {
    let mut bytes = vec![
        0u8;
        STARTUP_PROVENANCE_TRUST_HEADER_BYTES
            + STARTUP_PROVENANCE_TRUST_KEY_BYTES * keys.len()
    ];
    bytes[..8].copy_from_slice(&epoch.to_le_bytes());
    bytes[8..12].copy_from_slice(&(keys.len() as u32).to_le_bytes());
    for (index, key) in keys.iter().enumerate() {
        let row = &mut bytes[STARTUP_PROVENANCE_TRUST_HEADER_BYTES
            + index * STARTUP_PROVENANCE_TRUST_KEY_BYTES
            ..STARTUP_PROVENANCE_TRUST_HEADER_BYTES
                + (index + 1) * STARTUP_PROVENANCE_TRUST_KEY_BYTES];
        row[..32].copy_from_slice(&key.key_id());
        row[32..].copy_from_slice(&key.public_key());
    }
    bytes
}

/// The sealed selector's provenance-trust preimage, hand-built independently of any record.
fn selector_policy_preimage() -> Vec<u8> {
    policy_preimage(SELECTOR_EPOCH, &[alternate_trusted_key()])
}

/// The fixture's own policy epoch, read through the same parser the mapping walk uses. The
/// fixture is never mutated to match a test epoch.
fn fixture_epoch() -> u64 {
    BuildProvenanceView::parse(CONSUMER_PROVENANCE)
        .unwrap()
        .payload()
        .trust_policy_epoch
}

/// The fixture's own signing key ID, read through the same parser the mapping walk uses. The
/// fixture is never mutated to match a test key.
fn fixture_signing_key_id() -> [u8; 32] {
    BuildProvenanceView::parse(CONSUMER_PROVENANCE)
        .unwrap()
        .signing_key_id()
}

/// The independent selector preimage for tests whose record stores the real fixture. Both the
/// signing key ID and public key come from the repository's real builder fixture.
fn fixture_policy_preimage() -> Vec<u8> {
    let trusted = fixture_trusted_key();
    assert_eq!(trusted.key_id(), fixture_signing_key_id());
    policy_preimage(fixture_epoch(), &[trusted])
}

fn alternate_policy_preimage() -> Vec<u8> {
    policy_preimage(fixture_epoch(), &[alternate_trusted_key()])
}

fn changed_fixture_epoch_policy_preimage() -> Vec<u8> {
    policy_preimage(fixture_epoch() + 1, &[fixture_trusted_key()])
}

/// A two-row current roster keeps both independently derived key IDs and public keys canonical.
fn two_row_fixture_policy_preimage() -> Vec<u8> {
    let fixture = fixture_trusted_key();
    let alternate = alternate_trusted_key();
    let keys = if alternate.key_id() < fixture.key_id() {
        [alternate, fixture]
    } else {
        [fixture, alternate]
    };
    policy_preimage(fixture_epoch(), &keys)
}

fn record_manifest_revision() -> [u8; 32] {
    PackageManifest::parse(MANIFEST).unwrap().revision_digest()
}

fn manifest_with_native_object(
    manifest_bytes: &[u8],
    native: &[u8],
    target_profile: Option<[u8; 32]>,
) -> Vec<u8> {
    let manifest = PackageManifest::parse(manifest_bytes).unwrap();
    let object_index = (0..manifest.counts()[0])
        .find(|&index| {
            manifest.object(index).unwrap().kind == package_manifest::ObjectKind::NativeElf
        })
        .unwrap();
    let executable_index = (0..manifest.counts()[1])
        .find(|&index| manifest.executable(index).unwrap().object == object_index as u32)
        .unwrap();
    let mut output = manifest_bytes.to_vec();
    let object_start =
        package_manifest::HEADER_BYTES + object_index * package_manifest::RECORD_BYTES[0];
    output[object_start + 8..object_start + 16]
        .copy_from_slice(&(native.len() as u64).to_le_bytes());
    output[object_start + 16..object_start + 48]
        .copy_from_slice(&package_manifest::object_hash(native));
    if let Some(target_profile) = target_profile {
        let executable_start = package_manifest::HEADER_BYTES
            + manifest.counts()[0] * package_manifest::RECORD_BYTES[0]
            + executable_index * package_manifest::RECORD_BYTES[1];
        output[executable_start + 8..executable_start + 40].copy_from_slice(&target_profile);
    }
    PackageManifest::parse(&output).unwrap();
    output
}

fn native_elf_with_wrong_target_profile() -> (Vec<u8>, [u8; 32]) {
    let mut native = CONSUMER_ELF.to_vec();
    let note = native
        .windows(shared::native_notes::ABI_MAGIC.len())
        .position(|bytes| bytes == shared::native_notes::ABI_MAGIC)
        .unwrap();
    let target_profile_offset = note + 16;
    native[target_profile_offset] ^= 1;
    let mut target_profile = [0; 32];
    target_profile.copy_from_slice(&native[target_profile_offset..target_profile_offset + 32]);
    (native, target_profile)
}

fn record_bytes(policy: &[u8]) -> Vec<u8> {
    let manifest = PackageManifest::parse(MANIFEST).unwrap();
    assert_eq!(manifest.counts()[0], RECORD_OBJECTS.len());
    let objects: Vec<_> = RECORD_OBJECTS
        .iter()
        .map(|(length, hash)| RootDescriptor::new(*length, [*hash; 32], [0xab; 32]).unwrap())
        .collect();
    // Only the length implied by attestation_count is checked here; the mapping is not read.
    let provenance =
        RootDescriptor::new(BUILD_PROVENANCE_BYTES as u64, [0xcd; 32], [0xef; 32]).unwrap();
    let input = RecordInput {
        manifest: MANIFEST,
        objects: &objects,
        policy_component: policy,
        attestation_count: 1,
        provenance,
    };
    let mut output = vec![0; package_record::MAX_BYTES];
    let length = package_record::encode(&input, &mut output).unwrap();
    output.truncate(length);
    output
}

/// One-action/one-node catalog naming `revision` as the forest winner revision.
fn catalog_with_revision(revision: [u8; 32]) -> Vec<u8> {
    let mut forest = Vec::new();
    forest.extend_from_slice(&1u16.to_le_bytes());
    forest.extend_from_slice(&0u16.to_le_bytes());
    forest.extend_from_slice(&1u16.to_le_bytes());
    forest.extend_from_slice(&revision);
    forest.extend_from_slice(&[0; 4]);
    let mut output = vec![0; 256];
    let length = shared::bootstrap_catalog::encode(
        &[shared::bootstrap_catalog::Action {
            name: "run",
            entry: 0,
            executable: 0,
        }],
        &forest,
        &mut output,
    )
    .unwrap();
    output.truncate(length);
    output
}

/// Script the raw replies for one complete object. The reader probes a full first page because
/// the catalog node carries no record length.
fn object_chunks(object_id: [u8; 32], object: &[u8]) -> Vec<Response> {
    let mut responses = Vec::new();
    let mut offset = 0;
    while offset < object.len() {
        let requested = if offset == 0 {
            PACKAGE_RAW_READ_WINDOW_BYTES
        } else {
            core::cmp::min(PACKAGE_RAW_READ_WINDOW_BYTES, object.len() - offset)
        };
        let copied = core::cmp::min(requested, object.len() - offset);
        responses.push(response(
            Request::ReadObjectRange {
                object_id: words(object_id),
                object_offset: offset as u64,
                requested_bytes: requested as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [object.len() as u64, copied as u64],
            object[offset..offset + copied].to_vec(),
        ));
        offset += copied;
    }
    responses
}

fn read_object(
    object_id: [u8; 32],
    destination: &mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<usize, Error<ReadError>> {
    unsafe {
        read_object_with(
            object_id,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

fn verify_records(
    policy: &[u8],
    verified: &package_catalog::VerifiedCatalog<'_>,
    destination: &mut [u8],
    scratch: &mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<(), WinnerRecordError> {
    unsafe {
        verify_winner_records_with(
            policy,
            verified,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            scratch,
            &mut |call| fake.run(call),
        )
    }
}

/// Bind a one-node catalog whose winner Ref names `record_id`, leaving the record script queued.
fn bind_winner_catalog<'a>(
    revision: [u8; 32],
    record_id: [u8; 32],
    catalog_bytes: &[u8],
    destination: &'a mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> package_catalog::VerifiedCatalog<'a> {
    let expected =
        CatalogBinding::for_catalog(STORE, &Catalog::parse(catalog_bytes).unwrap()).unwrap();
    let mut script = vec![
        catalog_chunk(expected, 0, catalog_bytes),
        ref_response(journal::revision_ref_key(revision), record_id, 100),
    ];
    script.extend(fake.responses.drain(..));
    fake.responses = script.into();
    let verified = bind_catalog(expected, destination, owner, fake).unwrap();
    assert_eq!(verified.publications().len(), 1);
    verified
}

fn journal_bytes(input: &journal::RecordInput) -> Vec<u8> {
    let mut bytes = vec![0; journal::BYTES];
    journal::encode(input, &mut bytes).unwrap();
    bytes
}

/// A durable Prepare followed by its terminal result. `index_id/index_sequence` are the exact
/// successful revision Ref fact for Published/Existing; its sequence is an anchor generation,
/// while `head_sequence` below is the later journal Head generation.
fn history_records(
    terminal: journal::Phase,
    candidate: [u8; 32],
    revision: [u8; 32],
    candidate_bytes: u64,
    observed_winner: [u8; 32],
    observed_winner_sequence: u64,
    publication_sequence: u64,
) -> Vec<Vec<u8>> {
    assert!(matches!(
        terminal,
        journal::Phase::Published | journal::Phase::Existing
    ));
    let prepare = journal::RecordInput {
        phase: journal::Phase::Prepare,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0x71; 32],
        candidate_record: candidate,
        package_revision: revision,
        candidate_bytes,
        observed_winner,
        observed_winner_sequence,
        publication_sequence: 0,
    };
    let prepare_bytes = journal_bytes(&prepare);
    let terminal_input = journal::RecordInput {
        phase: terminal,
        sequence: 2,
        previous: raw_id(&prepare_bytes),
        publication_sequence,
        ..prepare
    };
    vec![prepare_bytes, journal_bytes(&terminal_input)]
}

fn current_prepare(candidate: [u8; 32], revision: [u8; 32], candidate_bytes: u64) -> Vec<Vec<u8>> {
    current_prepare_observing(candidate, revision, candidate_bytes, [0; 32], 0)
}

fn current_prepare_observing(
    candidate: [u8; 32],
    revision: [u8; 32],
    candidate_bytes: u64,
    observed_winner: [u8; 32],
    observed_winner_sequence: u64,
) -> Vec<Vec<u8>> {
    vec![journal_bytes(&journal::RecordInput {
        phase: journal::Phase::Prepare,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0x72; 32],
        candidate_record: candidate,
        package_revision: revision,
        candidate_bytes,
        observed_winner,
        observed_winner_sequence,
        publication_sequence: 0,
    })]
}

fn journal_object_response(record: &[u8]) -> Response {
    response(
        Request::ReadObjectRange {
            object_id: words(raw_id(record)),
            object_offset: 0,
            requested_bytes: journal::BYTES as u64,
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Success,
        [journal::BYTES as u64; 2],
        record.to_vec(),
    )
}

/// Script exact journal reads/index observations first, then leave caller-provided package reads
/// for `verify_history_records_with`. A missing current index is an explicit NotFound, never a
/// script panic or an implicit empty response.
fn history_script(
    records_oldest_first: &[Vec<u8>],
    head_sequence: u64,
    current_index: Option<([u8; 32], u64)>,
    later_reads: Vec<Response>,
) -> Vec<Response> {
    assert!(!records_oldest_first.is_empty());
    let latest = JournalRecord::parse(records_oldest_first.last().unwrap()).unwrap();
    let mut responses = vec![response(
        Request::DescribeSession {
            buffer_offset: 0,
            buffer: BUFFER,
        },
        Status::Success,
        [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
        session().to_le_bytes().to_vec(),
    )];
    responses.push(ref_response(
        journal::journal_head_key(),
        raw_id(records_oldest_first.last().unwrap()),
        head_sequence,
    ));
    for record in records_oldest_first.iter().rev() {
        responses.push(journal_object_response(record));
    }
    let input = latest.input();
    let key = journal::revision_ref_key(input.package_revision);
    responses.push(match current_index {
        Some((id, sequence)) => ref_response(key, id, sequence),
        None => response(
            Request::ReadRef {
                ref_key: words(key),
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::NotFound,
            [0, 0],
            vec![],
        ),
    });
    // Recovery re-reads immutable indexes for older terminal records, but not old Prepare rows.
    for record in records_oldest_first[..records_oldest_first.len() - 1]
        .iter()
        .rev()
    {
        let old = JournalRecord::parse(record).unwrap().input();
        if matches!(
            old.phase,
            journal::Phase::Published | journal::Phase::Existing
        ) {
            let (id, sequence) = if old.phase == journal::Phase::Published {
                (old.candidate_record, old.publication_sequence)
            } else {
                (old.observed_winner, old.publication_sequence)
            };
            responses.push(ref_response(
                journal::revision_ref_key(old.package_revision),
                id,
                sequence,
            ));
        }
    }
    responses.extend(later_reads);
    responses
}

unsafe fn verify_history(
    history: &mut RecoveredJournal,
    owner: *const u8,
    fake: &mut Fake,
    destination: &mut [u8],
    scratch: &mut [u8],
) -> Result<(), WinnerRecordError> {
    unsafe {
        verify_history_records_with(
            history,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            destination,
            scratch,
            &mut |call| fake.run(call),
        )
    }
}

fn check_current_catalog(
    record: &[u8],
    storage: &Storage,
    policy: &[u8],
) -> Result<(), WinnerRecordError> {
    let parsed = PackageRecord::parse(record).unwrap();
    let revision = parsed.manifest().revision_digest();
    let record_id = raw_id(record);
    let catalog = catalog_with_revision(revision);
    let mut package_reads = object_chunks(record_id, record);
    package_reads.extend(record_mapping_responses(&parsed, storage));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_destination = vec![0xa5; 4096];
    let mut fake = Fake::new(owner, package_reads);
    let verified = bind_winner_catalog(
        revision,
        record_id,
        &catalog,
        &mut catalog_destination,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    let result = verify_records(
        policy,
        &verified,
        &mut destination,
        &mut scratch,
        owner,
        &mut fake,
    );
    assert!(fake.responses.is_empty());
    result
}

#[test]
fn history_published_non_catalog_checks_its_own_complete_closure_and_invalidates_on_missing_child()
{
    let policy = fixture_policy_preimage();
    let (record, mut storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let revision_b = parsed.manifest().revision_digest();
    // First establish that B is independently valid as a complete current catalog winner.
    assert_eq!(check_current_catalog(&record, &storage, &policy), Ok(()));
    let catalog_a_bytes = catalog_with_revision([0xa1; 32]);
    let catalog_a = Catalog::parse(&catalog_a_bytes).unwrap();
    assert_ne!(catalog_a.forest().node(0).unwrap().revision(), revision_b);

    let candidate = raw_id(&record);
    let rows = history_records(
        journal::Phase::Published,
        candidate,
        revision_b,
        record.len() as u64,
        [0; 32],
        0,
        100,
    );
    let first_index = parsed.object_mapping(0).unwrap().first_index();
    assert!(storage.0.remove(&first_index).is_some());
    let mut later = object_chunks(candidate, &record);
    later.extend(record_mapping_responses(&parsed, &storage));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((candidate, 100)), later),
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        },
        Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
            Status::NotFound
        ))))
    );
    assert_eq!(history.head(), Err(Error::NotRecovered));
    assert!(fake.responses.is_empty());
}

#[test]
fn history_complete_record_ignores_current_trust_but_current_catalog_gate_rechecks_it() {
    let historical_policy = fixture_policy_preimage();
    let (record, storage) = native_record(&historical_policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let candidate = raw_id(&record);
    let revision = parsed.manifest().revision_digest();
    let mut later = object_chunks(candidate, &record);
    later.extend(record_mapping_responses(&parsed, &storage));
    let rows = history_records(
        journal::Phase::Published,
        candidate,
        revision,
        record.len() as u64,
        [0; 32],
        0,
        100,
    );
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((candidate, 100)), later),
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        },
        Ok(())
    );
    assert_eq!(
        history.head().unwrap().unwrap().record.phase,
        journal::Phase::Published
    );
    assert!(fake.responses.is_empty());

    assert_eq!(
        check_current_catalog(&record, &storage, &alternate_policy_preimage()),
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::UnknownSigningKey
        ))
    );
    assert_eq!(
        check_current_catalog(&record, &storage, &changed_fixture_epoch_policy_preimage()),
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::TrustPolicyEpochMismatch
        ))
    );
}

#[test]
fn history_existing_reads_exact_candidate_then_observed_winner_and_checks_winner_closure() {
    let winner_policy = fixture_policy_preimage();
    let (winner, storage) = native_record(&winner_policy, 1);
    let candidate_policy = alternate_policy_preimage();
    let (candidate_record, _) = native_record(&candidate_policy, 1);
    let winner_id = raw_id(&winner);
    let candidate_id = raw_id(&candidate_record);
    assert_ne!(winner_id, candidate_id);
    let revision = PackageRecord::parse(&winner)
        .unwrap()
        .manifest()
        .revision_digest();
    let rows = history_records(
        journal::Phase::Existing,
        candidate_id,
        revision,
        candidate_record.len() as u64,
        winner_id,
        50,
        50,
    );
    let parsed_winner = PackageRecord::parse(&winner).unwrap();
    let mut later = object_chunks(candidate_id, &candidate_record);
    later.extend(object_chunks(winner_id, &winner));
    later.extend(record_mapping_responses(&parsed_winner, &storage));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((winner_id, 50)), later),
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        },
        Ok(())
    );
    assert!(fake.responses.is_empty());
}

#[test]
fn history_current_prepare_observing_existing_checks_candidate_and_winner_closure() {
    let policy = fixture_policy_preimage();
    let (winner, storage) = native_record(&policy, 1);
    let (candidate_record, _) = native_record(&alternate_policy_preimage(), 1);
    let winner_id = raw_id(&winner);
    let candidate_id = raw_id(&candidate_record);
    let parsed_winner = PackageRecord::parse(&winner).unwrap();
    let revision = parsed_winner.manifest().revision_digest();
    let rows = current_prepare_observing(
        candidate_id,
        revision,
        candidate_record.len() as u64,
        winner_id,
        50,
    );
    let mut later = object_chunks(candidate_id, &candidate_record);
    later.extend(object_chunks(winner_id, &winner));
    later.extend(record_mapping_responses(&parsed_winner, &storage));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((winner_id, 50)), later),
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    assert_eq!(
        history.head().unwrap().unwrap().observed_phase,
        journal::Phase::Existing
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        },
        Ok(())
    );
    assert!(fake.responses.is_empty());
}

#[test]
fn history_published_and_existing_reject_missing_roots_and_fragments() {
    let policy = fixture_policy_preimage();
    let (winner, storage_template) = native_record(&policy, 1);
    let (different_candidate, _) = native_record(&alternate_policy_preimage(), 1);
    let winner_id = raw_id(&winner);
    let parsed_winner = PackageRecord::parse(&winner).unwrap();
    let revision = parsed_winner.manifest().revision_digest();

    for terminal in [journal::Phase::Published, journal::Phase::Existing] {
        let (candidate, candidate_bytes) = if terminal == journal::Phase::Published {
            (&winner, winner.len() as u64)
        } else {
            (&different_candidate, different_candidate.len() as u64)
        };
        let candidate_id = raw_id(candidate);
        for missing_fragment in [false, true] {
            let mut storage = storage_template.clone();
            let missing_id = if missing_fragment {
                raw_id(CONSUMER_ELF)
            } else {
                parsed_winner.object_mapping(0).unwrap().first_index()
            };
            assert!(storage.0.remove(&missing_id).is_some());
            let rows = history_records(
                terminal,
                candidate_id,
                revision,
                candidate_bytes,
                if terminal == journal::Phase::Existing {
                    winner_id
                } else {
                    [0; 32]
                },
                if terminal == journal::Phase::Existing {
                    50
                } else {
                    0
                },
                50,
            );
            let mut later = object_chunks(candidate_id, candidate);
            if terminal == journal::Phase::Existing {
                later.extend(object_chunks(winner_id, &winner));
            }
            later.extend(record_mapping_responses(&parsed_winner, &storage));
            let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
            let owner = page.0.as_mut_ptr();
            let mut fake = Fake::new(
                owner,
                history_script(&rows, 1000, Some((winner_id, 50)), later),
            );
            let mut history = RecoveredJournal::new();
            assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
            let mut destination = vec![0xa5; package_record::MAX_BYTES];
            let mut scratch = vec![0xa5; MAX_READ_BYTES];
            assert!(matches!(
                unsafe {
                    verify_history(
                        &mut history,
                        owner,
                        &mut fake,
                        &mut destination,
                        &mut scratch,
                    )
                },
                Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
                    Status::NotFound
                ))))
            ));
            assert_eq!(history.head(), Err(Error::NotRecovered));
            assert!(fake.responses.is_empty());
        }
    }
}

#[test]
fn history_current_published_prepare_requires_closure_and_not_published_prepare_reads_no_children()
{
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let candidate = raw_id(&record);
    let revision = parsed.manifest().revision_digest();

    let rows = current_prepare(candidate, revision, record.len() as u64);
    let mut later = object_chunks(candidate, &record);
    later.extend(record_mapping_responses(&parsed, &storage));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    // A revision Ref published after its current Prepare Head must be strictly newer.
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((candidate, 1001)), later),
    );
    let mut history = RecoveredJournal::new();
    assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
    assert_eq!(
        history.head().unwrap().unwrap().observed_phase,
        journal::Phase::Published
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        },
        Ok(())
    );
    assert!(fake.responses.is_empty());

    let pending = current_prepare(candidate, revision, record.len() as u64);
    let mut pending_fake = Fake::new(owner, history_script(&pending, 1000, None, vec![]));
    let mut pending_history = RecoveredJournal::new();
    assert_eq!(
        recover(&mut pending_history, owner, &mut pending_fake),
        Ok(session())
    );
    assert_eq!(
        pending_history.head().unwrap().unwrap().observed_phase,
        journal::Phase::NotPublished
    );
    assert_eq!(
        unsafe {
            verify_history(
                &mut pending_history,
                owner,
                &mut pending_fake,
                &mut destination,
                &mut scratch,
            )
        },
        Ok(())
    );
    assert!(pending_fake.responses.is_empty());
    assert_eq!(pending_fake.events.len(), 28);
}

#[test]
fn history_rejects_wrong_candidate_length_revision_hash_and_explicit_source_failure() {
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let candidate = raw_id(&record);
    let revision = parsed.manifest().revision_digest();
    let cases = [
        (record.len() as u64 + 1, revision, false, false),
        (record.len() as u64, [0x91; 32], false, false),
        (record.len() as u64, revision, true, false),
        (record.len() as u64, revision, false, true),
    ];
    for (claimed_length, claimed_revision, missing_source, bad_hash) in cases {
        let rows = current_prepare(candidate, claimed_revision, claimed_length);
        let later = if missing_source {
            vec![response(
                Request::ReadObjectRange {
                    object_id: words(candidate),
                    object_offset: 0,
                    requested_bytes: PACKAGE_RAW_READ_WINDOW_BYTES as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::NotFound,
                [0, 0],
                vec![],
            )]
        } else {
            let provided = if bad_hash {
                let mut corrupt = record.clone();
                corrupt[0] ^= 1;
                object_chunks(candidate, &corrupt)
            } else {
                object_chunks(candidate, &record)
            };
            let mut replies = provided;
            if claimed_length == record.len() as u64 && claimed_revision == revision && !bad_hash {
                replies.extend(record_mapping_responses(&parsed, &storage));
            }
            replies
        };
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(
            owner,
            history_script(&rows, 1000, Some((candidate, 1001)), later),
        );
        let mut history = RecoveredJournal::new();
        assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
        let mut destination = vec![0xa5; package_record::MAX_BYTES];
        let mut scratch = vec![0xa5; MAX_READ_BYTES];
        let result = unsafe {
            verify_history(
                &mut history,
                owner,
                &mut fake,
                &mut destination,
                &mut scratch,
            )
        };
        let expected = if missing_source {
            WinnerRecordError::Read(Error::Source(ReadError::Provider(Status::NotFound)))
        } else if bad_hash {
            WinnerRecordError::Read(Error::Identity)
        } else if claimed_length != record.len() as u64 {
            WinnerRecordError::Read(Error::ObjectLength)
        } else {
            WinnerRecordError::Revision
        };
        assert_eq!(result, Err(expected));
        assert_eq!(history.head(), Err(Error::NotRecovered));
        assert!(fake.responses.is_empty());
    }
}

#[path = "package_raw_durable_tests.rs"]
mod durable_tests;

#[test]
fn winner_records_match_the_bound_revision_policy_and_own_storage_mappings() {
    let manifest = PackageManifest::parse(CONSUMER_MANIFEST).unwrap();
    // The record stores the real fixture, so the independent selector preimage carries the
    // fixture's own epoch: the mapping walk parses and compares every payload epoch.
    let policy = fixture_policy_preimage();
    // The independent roster now carries the fixture's own key ID, so membership succeeds and
    // only the payload revision/epoch comparisons can refuse this blob.
    assert!(policy[STARTUP_PROVENANCE_TRUST_HEADER_BYTES..]
        .chunks_exact(STARTUP_PROVENANCE_TRUST_KEY_BYTES)
        .any(|row| row[..32] == fixture_signing_key_id()));
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    assert_eq!(
        parsed.manifest().revision_digest(),
        manifest.revision_digest()
    );
    assert_eq!(
        BuildProvenanceView::parse(CONSUMER_PROVENANCE)
            .unwrap()
            .payload()
            .package_revision_digest,
        parsed.manifest().revision_digest()
    );
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    let mut fake = Fake::new(owner, vec![]);
    // The real corpus objects are each smaller than FRAGMENT_BYTES, so the script is one
    // INDEX_BYTES page per object and per provenance blob, plus ceil(bytes / 64KiB) owner-window
    // copies per fragment. Raw requests remain bounded by the existing 64KiB transfer limit.
    let object_count = manifest.counts()[0];
    let expected_windows = object_count
        + 1
        + (0..object_count)
            .map(|index| {
                (manifest.object(index).unwrap().byte_length as usize)
                    .div_ceil(PACKAGE_RAW_READ_WINDOW_BYTES)
            })
            .sum::<usize>()
        + BUILD_PROVENANCE_BYTES.div_ceil(PACKAGE_RAW_READ_WINDOW_BYTES);
    assert_eq!(
        record_mapping_responses(&parsed, &storage).len(),
        expected_windows
    );
    assert!(expected_windows > object_count + 1);
    let (verified, replies) =
        bind_native_winner(&record, &storage, &mut catalog_dest, owner, &mut fake);
    assert_eq!(replies, 1 + expected_windows);
    let bind_events = fake.events.len();
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Ok(())
    );
    assert!(fake.responses.is_empty());
    // Every raw call of the record read and the mapping walk completed: Clock, Snapshot, Start,
    // SnapshotClose, Wait, Take, Close.
    assert_eq!(fake.events.len() - bind_events, 7 * replies);
    assert_eq!(&destination[..record.len()], &record[..]);
    assert!(destination[record.len()..].iter().all(|byte| *byte == 0xa5));
    // The walk ends on the 512-byte provenance fragment, so that prefix of the scratch was
    // overwritten last with the parsed fixture itself, and nothing ever wrote past the largest
    // single request. Complete object copies are retained separately for the Native gate.
    let largest_request = (0..object_count)
        .map(|index| manifest.object(index).unwrap().byte_length as usize)
        .chain([INDEX_BYTES, BUILD_PROVENANCE_BYTES])
        .max()
        .unwrap();
    assert_eq!(&scratch[..BUILD_PROVENANCE_BYTES], CONSUMER_PROVENANCE);
    assert!(scratch[largest_request..].iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_self_consistent_invalid_elf_winner_is_refused_by_profile_gate() {
    let policy = alternate_policy_preimage();
    let mut invalid_elf = CONSUMER_ELF.to_vec();
    invalid_elf[..4].copy_from_slice(b"NOPE");
    let manifest = manifest_with_native_object(CONSUMER_MANIFEST, &invalid_elf, None);
    let parsed = PackageManifest::parse(&manifest).unwrap();
    let objects = native_content_objects(&parsed, Some(&invalid_elf));
    let provenance = signed_alternate_attestation_for_revision(1, parsed.revision_digest());
    let (result, drained, _) =
        check_native_record_with(&policy, &policy, &manifest, &objects, &provenance, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Profile(
            package_native_core::native_profile::Error::Contents(
                package_native_core::native_elf::Error::MalformedElf,
            ),
        ))
    );
    assert!(drained);
}

#[test]
fn a_self_consistent_wrong_native_profile_note_is_refused() {
    let policy = alternate_policy_preimage();
    let (invalid_elf, target_profile) = native_elf_with_wrong_target_profile();
    let manifest =
        manifest_with_native_object(CONSUMER_MANIFEST, &invalid_elf, Some(target_profile));
    let parsed = PackageManifest::parse(&manifest).unwrap();
    let objects = native_content_objects(&parsed, Some(&invalid_elf));
    let provenance = signed_alternate_attestation_for_revision(2, parsed.revision_digest());
    let (result, drained, _) =
        check_native_record_with(&policy, &policy, &manifest, &objects, &provenance, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Profile(
            package_native_core::native_profile::Error::Declaration(
                shared::native_profile::Error::Target,
            ),
        ))
    );
    assert!(drained);
}

#[test]
fn a_missing_index_page_or_fragment_is_a_source_failure_never_absence() {
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    for missing in [
        parsed.object_mapping(0).unwrap().first_index(),
        raw_id(CONSUMER_ELF),
    ] {
        let mut damaged = storage.clone();
        assert!(damaged.0.remove(&missing).is_some());
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut catalog_dest = vec![0xa5; 4096];
        let mut fake = Fake::new(owner, vec![]);
        let (verified, _) =
            bind_native_winner(&record, &damaged, &mut catalog_dest, owner, &mut fake);
        let mut destination = vec![0xa5; package_record::MAX_BYTES];
        let mut scratch = vec![0xa5; MAX_READ_BYTES];
        assert_eq!(
            verify_records(
                &policy,
                &verified,
                &mut destination,
                &mut scratch,
                owner,
                &mut fake
            ),
            Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
                Status::NotFound
            ))))
        );
        // The record itself was read and parsed: the failure is storage, not absence.
        assert_eq!(&destination[..record.len()], &record[..]);
    }
}

#[test]
fn stored_fragment_bytes_that_do_not_hash_to_their_raw_id_are_refused() {
    let policy = fixture_policy_preimage();
    let (record, mut storage) = native_record(&policy, 1);
    // The honest index page still names the ELF fragment, but the store now serves different
    // bytes under that exact raw ID.
    storage.0.get_mut(&raw_id(CONSUMER_ELF)).unwrap()[0] ^= 1;
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    let mut fake = Fake::new(owner, vec![]);
    let (verified, _) = bind_native_winner(&record, &storage, &mut catalog_dest, owner, &mut fake);
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Storage(
            package_object_storage::Error::Identity
        ))
    );
}

#[test]
fn a_record_mapping_that_disagrees_with_its_manifest_is_refused_before_any_read() {
    let policy = fixture_policy_preimage();
    let (record, _) = native_record(&policy, 1);
    let mut damaged = record.clone();
    // One object-mapping hash byte no longer equals the manifest's own object claim.
    let mapping_hash = package_record::HEADER_BYTES + CONSUMER_MANIFEST.len() + 96 + 24;
    damaged[mapping_hash] ^= 1;
    let damaged_id = raw_id(&damaged);
    let revision = PackageManifest::parse(CONSUMER_MANIFEST)
        .unwrap()
        .revision_digest();
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    // Only the record read is scripted: a mapping read would be an unscripted raw request.
    let mut fake = Fake::new(owner, object_chunks(damaged_id, &damaged));
    let verified = bind_winner_catalog(
        revision,
        damaged_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Record(package_record::Error::Mapping))
    );
    assert!(fake.responses.is_empty());
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_provenance_mapping_that_does_not_match_the_attestation_count_is_refused() {
    let policy = fixture_policy_preimage();
    let (record, _) = native_record(&policy, 1);
    let mut damaged = record.clone();
    // The shared record codec already requires byte_length == attestation_count * 512, so this
    // shape is refused by the parser before any mapping is streamed; the explicit recheck in
    // verify_winner_records_with stays as defense in depth for a future codec change.
    let length_offset = damaged.len() - 96 + 16;
    damaged[length_offset..length_offset + 8]
        .copy_from_slice(&(BUILD_PROVENANCE_BYTES as u64 - 1).to_le_bytes());
    let damaged_id = raw_id(&damaged);
    let revision = PackageManifest::parse(CONSUMER_MANIFEST)
        .unwrap()
        .revision_digest();
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    let mut fake = Fake::new(owner, object_chunks(damaged_id, &damaged));
    let verified = bind_winner_catalog(
        revision,
        damaged_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Record(package_record::Error::Mapping))
    );
    assert!(fake.responses.is_empty());
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_nonzero_bad_signature_is_refused_after_self_consistent_raw_mapping() {
    let policy = fixture_policy_preimage();
    let mut forged = CONSUMER_PROVENANCE.to_vec();
    forged[BUILD_PROVENANCE_SIGNATURE_OFFSET] ^= 1;
    let (result, drained, scratch) = check_native_provenance(&policy, &forged, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::SignatureMismatch
        ))
    );
    assert!(drained);
    assert_eq!(&scratch[..BUILD_PROVENANCE_BYTES], &forged[..]);
}

#[test]
fn unparseable_provenance_bytes_that_hash_to_their_mapping_are_refused() {
    let zero = [0u8; BUILD_PROVENANCE_BYTES];
    let policy = fixture_policy_preimage();
    let (result, drained, scratch) = check_native_provenance(&policy, &zero, 1);
    // The all-zero blob is stored under its own honest object ID, so the mapping walk accepts it;
    // only parsing the slot as SOSPROV1 refuses the record.
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::InvalidMagic
        ))
    );
    // The refusal happened on the last mapping window: the whole record and blob were streamed.
    assert!(drained);
    assert_eq!(&scratch[..BUILD_PROVENANCE_BYTES], &zero[..]);
}

#[test]
fn a_provenance_payload_for_another_revision_is_refused() {
    let revision = PackageManifest::parse(CONSUMER_MANIFEST)
        .unwrap()
        .revision_digest();
    let mut forged = CONSUMER_PROVENANCE.to_vec();
    // Offset 24 is the payload's package revision; the digest stays non-zero and parse succeeds.
    forged[24..56].copy_from_slice(&[0x5a; 32]);
    assert_ne!([0x5a; 32], revision);
    assert_eq!(
        BuildProvenanceView::parse(&forged)
            .unwrap()
            .payload()
            .package_revision_digest,
        [0x5a; 32]
    );
    let policy = fixture_policy_preimage();
    let (result, drained, _) = check_native_provenance(&policy, &forged, 1);
    assert_eq!(result, Err(WinnerRecordError::Revision));
    assert!(drained);
}

#[test]
fn a_provenance_payload_from_another_policy_epoch_is_refused() {
    let epoch = fixture_epoch();
    let mut forged = CONSUMER_PROVENANCE.to_vec();
    // Offset 16 is the payload's trust policy epoch; offset 8..16 (version/size/algorithm/flags)
    // and the reserved bytes stay exactly as the fixture has them.
    forged[16..24].copy_from_slice(&(epoch + 1).to_le_bytes());
    assert_eq!(
        BuildProvenanceView::parse(&forged)
            .unwrap()
            .payload()
            .trust_policy_epoch,
        epoch + 1
    );
    // The independent selector preimage keeps the fixture's own epoch.
    let policy = fixture_policy_preimage();
    let (result, drained, _) = check_native_provenance(&policy, &forged, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::TrustPolicyEpochMismatch
        ))
    );
    assert!(drained);
}

/// A historical one-key record is refused when that signing key is absent from the independent
/// current selector roster, even though its stored snapshot still names the old key.
#[test]
fn a_provenance_key_id_absent_from_the_selector_roster_is_refused() {
    assert_ne!(alternate_trusted_key().key_id(), fixture_signing_key_id());
    let historical = fixture_policy_preimage();
    let current = alternate_policy_preimage();
    let (result, drained, scratch) =
        check_native_provenance_with_policies(&current, &historical, CONSUMER_PROVENANCE, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::UnknownSigningKey
        ))
    );
    // Refused on the last provenance window, after parse, revision and epoch all succeeded and
    // the whole record plus blob were streamed.
    assert!(drained);
    assert_eq!(&scratch[..BUILD_PROVENANCE_BYTES], CONSUMER_PROVENANCE);
}

#[test]
fn selector_roster_rejects_a_public_key_that_does_not_match_its_key_id() {
    let historical = fixture_policy_preimage();
    let mut current = historical.clone();
    current[48] ^= 1;
    let (result, drained, scratch) =
        check_native_provenance_with_policies(&current, &historical, CONSUMER_PROVENANCE, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::InvalidTrustRoster
        ))
    );
    assert!(!drained);
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

/// A historical single-key record remains valid when current trust adds a second key. The fixture
/// key may be in either canonical roster row; current trust must use both rows.
#[test]
fn an_old_single_key_record_survives_current_roster_addition() {
    let historical = fixture_policy_preimage();
    let current = two_row_fixture_policy_preimage();
    let (result, drained, _) =
        check_native_provenance_with_policies(&current, &historical, CONSUMER_PROVENANCE, 1);
    assert_eq!(result, Ok(()));
    assert!(drained);
}

#[test]
fn an_old_record_fails_when_current_trust_epoch_changes() {
    let historical = fixture_policy_preimage();
    let current = changed_fixture_epoch_policy_preimage();
    let (result, drained, _) =
        check_native_provenance_with_policies(&current, &historical, CONSUMER_PROVENANCE, 1);
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::TrustPolicyEpochMismatch
        ))
    );
    assert!(drained);
}

#[test]
fn provenance_slots_must_be_strictly_increasing_in_full_lexical_order() {
    let second = second_attestation();
    let (first, last) = if CONSUMER_PROVENANCE < second.as_slice() {
        (CONSUMER_PROVENANCE, second.as_slice())
    } else {
        (second.as_slice(), CONSUMER_PROVENANCE)
    };
    let ordered: Vec<u8> = [first, last].concat();
    let reversed: Vec<u8> = [last, first].concat();
    let duplicate: Vec<u8> = [first, first].concat();
    let policy = fixture_policy_preimage();
    let (result, drained, scratch) = check_native_provenance(&policy, &ordered, 2);
    assert_eq!(result, Ok(()));
    assert!(drained);
    // The last 1024-byte window holds both parsed slots; the second slot is the greater one.
    assert_eq!(&scratch[..ordered.len()], &ordered[..]);
    for descending in [reversed, duplicate] {
        let (result, drained, _) = check_native_provenance(&policy, &descending, 2);
        assert_eq!(result, Err(WinnerRecordError::AttestationOrder));
        assert!(drained);
    }
}

#[test]
fn a_provenance_fragment_as_wide_as_an_index_page_is_still_parsed() {
    // Eight slots make a 4096-byte blob: one fragment whose single read request carries exactly
    // INDEX_BYTES bytes and object_bytes. The walk recognises fragment-ID pages by position, so
    // this window is parsed instead of being skipped as if it were a page.
    let slots: Vec<Vec<u8>> = (1..=8u8).map(signed_alternate_attestation).collect();
    let blob: Vec<u8> = slots.iter().flat_map(|slot| slot.iter().copied()).collect();
    assert_eq!(blob.len(), INDEX_BYTES);
    let policy = two_row_fixture_policy_preimage();
    let (result, drained, scratch) = check_native_provenance(&policy, &blob, 8);
    assert_eq!(result, Ok(()));
    assert!(drained);
    assert_eq!(&scratch[..INDEX_BYTES], &blob[..]);
}

#[test]
fn a_mapping_that_disagrees_with_its_caller_is_refused_before_any_read() {
    let mut storage = Storage::default();
    let mapping = storage.map(ANSWER_CONTRACT);
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    let mut idle = Fake::new(core::ptr::null_mut(), vec![]);
    for (length, hash) in [
        (mapping.byte_length() + 1, mapping.object_hash()),
        (mapping.byte_length(), [0x5a; 32]),
    ] {
        let mut call = |call: TrapCall| unsafe { idle.run(call) };
        // SAFETY: the owner window is never reached: ObjectVerifier::new rejects the length or
        // hash claim in memory, so the null page is never dereferenced.
        let result = unsafe {
            check_mapping_with(
                &mapping,
                length,
                hash,
                &mut scratch,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                core::ptr::null(),
                12345,
                None,
                &mut call,
                &mut |_, _| Ok(()),
            )
        };
        assert_eq!(
            result,
            Err(WinnerRecordError::Storage(
                package_object_storage::Error::Identity
            ))
        );
    }
    assert!(idle.events.is_empty());
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn window_replies_that_disagree_with_the_mapping_are_refused() {
    let mut storage = Storage::default();
    let mapping = storage.map(ANSWER_CONTRACT);
    let script = || {
        mapping_responses(
            mapping,
            mapping.byte_length(),
            mapping.object_hash(),
            &storage,
        )
        .0
    };
    for (total, copied, expected) in [
        // A canonical reply that redefines the object length is refused before accept_read: the
        // store may not change how long the record's mapping claims its object is.
        (
            RAW_STORE_PAGE_BYTES as u64 - 1,
            RAW_STORE_PAGE_BYTES as u64 - 1,
            WinnerRecordError::Read(Error::Source(ReadError::Body)),
        ),
        // This first reply is the verifier's physical 4KiB index-page read, independent of
        // the larger owner mapping. Short index-page copies fail at the Raw reply codec.
        (
            RAW_STORE_PAGE_BYTES as u64,
            RAW_STORE_PAGE_BYTES as u64 - 1,
            WinnerRecordError::Read(Error::Source(ReadError::Protocol(
                RawStoreServiceProtocolError::NonCanonicalReply,
            ))),
        ),
    ] {
        let mut damaged = script();
        damaged[0].envelope.inline_words = [total, copied];
        damaged[0].body.truncate(copied as usize);
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(owner, damaged);
        let mut scratch = vec![0xa5; MAX_READ_BYTES];
        let result = unsafe {
            check_mapping_with(
                &mapping,
                mapping.byte_length(),
                mapping.object_hash(),
                &mut scratch,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                12345,
                None,
                &mut |call| fake.run(call),
                &mut |_, _| Ok(()),
            )
        };
        assert_eq!(result, Err(expected));
    }
}

#[test]
fn mapping_windows_assemble_a_multi_fragment_object_through_one_64k_owner_window() {
    let mut payload = vec![0; FRAGMENT_BYTES as usize + MAX_READ_BYTES + 37];
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte = (index * 31) as u8;
    }
    let mut storage = Storage::default();
    let mapping = storage.map(&payload);
    let (script, done) = mapping_responses(
        mapping,
        mapping.byte_length(),
        mapping.object_hash(),
        &storage,
    );
    assert!(done);
    // One index page for the two fragments, then 64KiB owner-window copies: four
    // ranges for the 256KiB fragment, one 64KiB range, and the 37-byte remainder.
    let windows = |bytes: usize| bytes.div_ceil(PACKAGE_RAW_READ_WINDOW_BYTES);
    assert_eq!(windows(FRAGMENT_BYTES as usize), 4);
    assert_eq!(
        script.len(),
        1 + windows(FRAGMENT_BYTES as usize)
            + windows(MAX_READ_BYTES)
            + windows(payload.len() - FRAGMENT_BYTES as usize - MAX_READ_BYTES)
    );
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, script);
    let mut scratch = vec![0xa5; MAX_READ_BYTES + 17];
    let result = unsafe {
        check_mapping_with(
            &mapping,
            mapping.byte_length(),
            mapping.object_hash(),
            &mut scratch,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            12345,
            None,
            &mut |call| fake.run(call),
            &mut |_, _| Ok(()),
        )
    };
    assert_eq!(result, Ok(()));
    assert!(fake.responses.is_empty());
    // The last 37-byte request leaves its tail at the front of the scratch, and no window ever
    // wrote past MAX_READ_BYTES: the same 64KiB buffer was reused instead of accumulating the
    // object in the heap.
    assert_eq!(scratch[..37], payload[payload.len() - 37..]);
    assert!(scratch[MAX_READ_BYTES..].iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_record_for_a_different_revision_is_refused() {
    let policy = selector_policy_preimage();
    let record = record_bytes(&policy);
    let record_id = raw_id(&record);
    let revision = [0x77; 32];
    assert_ne!(revision, record_manifest_revision());
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; catalog.len()];
    let mut fake = Fake::new(owner, object_chunks(record_id, &record));
    let verified = bind_winner_catalog(
        revision,
        record_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Revision)
    );
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_missing_winner_record_is_a_source_failure_not_an_empty_catalog() {
    let revision = record_manifest_revision();
    let policy = selector_policy_preimage();
    let record = record_bytes(&policy);
    let record_id = raw_id(&record);
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; catalog.len()];
    let mut fake = Fake::new(
        owner,
        vec![response(
            Request::ReadObjectRange {
                object_id: words(record_id),
                object_offset: 0,
                requested_bytes: PACKAGE_RAW_READ_WINDOW_BYTES as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::NotFound,
            [0, 0],
            vec![],
        )],
    );
    let verified = bind_winner_catalog(
        revision,
        record_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
            Status::NotFound
        ))))
    );
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn a_winner_object_that_does_not_hash_to_its_node_id_is_refused() {
    let revision = record_manifest_revision();
    let policy = selector_policy_preimage();
    let record = record_bytes(&policy);
    let record_id = raw_id(&record);
    let other_id = [0x99; 32];
    assert_ne!(other_id, record_id);
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; catalog.len()];
    let mut fake = Fake::new(owner, object_chunks(other_id, &record));
    let verified = bind_winner_catalog(
        revision,
        other_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut fake
        ),
        Err(WinnerRecordError::Read(Error::Identity))
    );
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn winner_record_length_bounds_and_scratch_are_checked_before_copying() {
    let revision = record_manifest_revision();
    let policy = selector_policy_preimage();
    let record = record_bytes(&policy);
    let record_id = raw_id(&record);
    let catalog = catalog_with_revision(revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; catalog.len()];
    let mut fake = Fake::new(owner, vec![]);
    let verified = bind_winner_catalog(
        revision,
        record_id,
        &catalog,
        &mut catalog_dest,
        owner,
        &mut fake,
    );

    // A destination that cannot hold the largest record fails before any raw call.
    let mut short = vec![0xa5; package_record::MAX_BYTES - 1];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    let mut idle = Fake::new(owner, vec![]);
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut short,
            &mut scratch,
            owner,
            &mut idle
        ),
        Err(WinnerRecordError::Read(Error::Input))
    );
    assert!(idle.events.is_empty());
    assert!(short.iter().all(|byte| *byte == 0xa5));

    // A mapping scratch one byte short of MAX_READ_BYTES fails before any raw call too.
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut short_scratch = vec![0xa5; MAX_READ_BYTES - 1];
    let mut idle = Fake::new(owner, vec![]);
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut short_scratch,
            owner,
            &mut idle
        ),
        Err(WinnerRecordError::Read(Error::Input))
    );
    assert!(idle.events.is_empty());
    assert!(short_scratch.iter().all(|byte| *byte == 0xa5));
    assert!(destination.iter().all(|byte| *byte == 0xa5));

    // Zero total and a total beyond the record ceiling are body failures; a copy larger than the
    // request never even decodes as a canonical raw reply.
    for (total, copied, expected) in [
        (
            0,
            0,
            WinnerRecordError::Read(Error::Source(ReadError::Body)),
        ),
        (
            package_record::MAX_BYTES as u64 + 1,
            PACKAGE_RAW_READ_WINDOW_BYTES as u64,
            WinnerRecordError::Read(Error::Source(ReadError::Body)),
        ),
        (
            record.len() as u64,
            PACKAGE_RAW_READ_WINDOW_BYTES as u64 + 1,
            WinnerRecordError::Read(Error::Source(ReadError::Protocol(
                RawStoreServiceProtocolError::NonCanonicalReply,
            ))),
        ),
    ] {
        let mut script = object_chunks(record_id, &record);
        script[0].envelope.inline_words = [total, copied];
        let mut fake = Fake::new(owner, script);
        let mut destination = vec![0xa5; package_record::MAX_BYTES];
        let mut scratch = vec![0xa5; MAX_READ_BYTES];
        assert_eq!(
            verify_records(
                &policy,
                &verified,
                &mut destination,
                &mut scratch,
                owner,
                &mut fake
            ),
            Err(expected)
        );
        assert!(destination.iter().all(|byte| *byte == 0xa5));
        assert!(scratch.iter().all(|byte| *byte == 0xa5));
    }

    // An absent or unaligned owner window stops before any raw call.
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    let mut idle = Fake::new(owner, vec![]);
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            1 as *const u8,
            &mut idle
        ),
        Err(WinnerRecordError::Read(Error::Source(ReadError::Body)))
    );
    assert!(idle.events.is_empty());
    assert!(destination.iter().all(|byte| *byte == 0xa5));
    assert!(scratch.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn winner_object_bytes_span_the_64k_owner_window() {
    let mut payload = vec![0; PACKAGE_RAW_READ_WINDOW_BYTES + 904];
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte = index as u8;
    }
    let object_id = raw_id(&payload);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut fake = Fake::new(owner, object_chunks(object_id, &payload));
    assert_eq!(
        read_object(object_id, &mut destination, owner, &mut fake),
        Ok(payload.len())
    );
    assert_eq!(&destination[..payload.len()], &payload[..]);
    assert!(destination[payload.len()..]
        .iter()
        .all(|byte| *byte == 0xa5));
    assert!(fake.responses.is_empty());

    // Identity covers the whole object, not just the first window. The scratch keeps the copied
    // bytes, so only the Ok result may be treated as a verified record.
    let mut fake = Fake::new(owner, object_chunks([0x5a; 32], &payload));
    let mut wrong = vec![0xa5; package_record::MAX_BYTES];
    assert_eq!(
        read_object([0x5a; 32], &mut wrong, owner, &mut fake),
        Err(Error::Identity)
    );
}

#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
#[test]
fn current_native_winner_records_use_the_real_native_heap() {
    use crate::package_heap_tests::{snapshot, with_native};
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let revision = parsed.manifest().revision_digest();
    let record_id = raw_id(&record);
    let catalog = catalog_with_revision(revision);
    assert_eq!(catalog.len(), 146);
    let binding = CatalogBinding::for_catalog(STORE, &Catalog::parse(&catalog).unwrap()).unwrap();
    let rows = history_records(
        journal::Phase::Published,
        record_id,
        revision,
        record.len() as u64,
        [0; 32],
        0,
        100,
    );
    let mut later = vec![
        catalog_chunk(binding, 0, &catalog),
        ref_response(journal::revision_ref_key(revision), record_id, 100),
    ];
    // One historical closure, then the same winner checked against current trust.
    for _ in 0..2 {
        later.extend(object_chunks(record_id, &record));
        later.extend(record_mapping_responses(&parsed, &storage));
    }
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        history_script(&rows, 1000, Some((record_id, 100)), later),
    );
    let mut history = RecoveredJournal::new();
    // SAFETY: only Copy measurements leave this scope; all Native-backed values drop inside it.
    let measured = unsafe {
        with_native(|| {
            let mut catalog_destination = vec![0u8; catalog.len()];
            assert_eq!(recover(&mut history, owner, &mut fake), Ok(session()));
            let verified =
                bind_catalog(binding, &mut catalog_destination, owner, &mut fake).unwrap();
            let mut destination = vec![0u8; package_record::MAX_BYTES];
            let mut scratch = vec![0u8; MAX_READ_BYTES];
            let explicit = snapshot();
            assert_eq!(
                verify_history(
                    &mut history,
                    owner,
                    &mut fake,
                    &mut destination,
                    &mut scratch,
                ),
                Ok(())
            );
            let historical = snapshot();
            assert_eq!(
                verify_records(
                    &policy,
                    &verified,
                    &mut destination,
                    &mut scratch,
                    owner,
                    &mut fake
                ),
                Ok(())
            );
            assert!(fake.responses.is_empty());
            let checked = snapshot();
            drop(scratch);
            drop(destination);
            let retained = snapshot();
            drop(verified);
            drop(catalog_destination);
            [explicit, historical, checked, retained, snapshot()]
        })
    };
    let [explicit, historical, checked, retained, empty] = measured;
    std::println!("PACKAGE_NATIVE_HEAP_PROBE explicit={:?} historical={:?} checked={:?} retained={:?} empty={:?}",
        measured[0], measured[1], measured[2], measured[3], measured[4]);
    // Validate Copy measurements after leaving the allocator scope.
    assert_eq!(explicit.live, 3);
    assert_eq!(explicit.committed, 8 * 32768);
    assert_eq!(explicit.requested, 221_682);
    assert_eq!(explicit.allocated, 229_568);
    assert_eq!(checked.live, 3);
    assert_eq!(historical.committed, explicit.committed);
    assert_eq!(historical.allocations, explicit.allocations);
    assert_eq!(checked.allocations, 33);
    // Keep the original 2527-byte auxiliary allowance after accounting for this producer's
    // complete ELF payload; physical commitment and allocator occupancy stay exact below.
    assert!(checked.peak_requested <= explicit.requested + CONSUMER_ELF.len() + 2527);
    // The current 31,752-byte full ELF Vec occupies NativeHeap's 32,768-byte class. Keep the old auxiliary
    // occupancy residual and the exact peak check; request/commit limits stay separate below.
    assert_eq!(checked.peak_allocated, explicit.allocated + 32_768 + 2_688);
    assert_eq!(checked.committed, explicit.committed);
    assert_eq!(checked.peak_committed, 18 * 32768);
    assert_eq!(retained.live, 1);
    assert_eq!(retained.requested, catalog.len());
    assert_eq!(retained.committed, 32768);
    assert_eq!(retained.peak_committed, checked.peak_committed);
    assert_eq!(empty.live, 0);
    assert_eq!(empty.requested, 0);
    assert_eq!(empty.allocated, 0);
    assert_eq!(empty.committed, 0);
}

#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
#[path = "package_provision_heap_tests.rs"]
mod provision_heap_tests;

fn query_publication(record: &[u8]) -> shared::package_catalog_service::NodePublication {
    shared::package_catalog_service::NodePublication {
        revision: PackageRecord::parse(record)
            .unwrap()
            .manifest()
            .revision_digest(),
        winner_record_id: raw_id(record),
        ref_sequence: 100,
    }
}

fn query_script_for(
    record: &[u8],
    storage: &Storage,
    request: shared::package_catalog_service::Request,
) -> Vec<Response> {
    let publication = query_publication(record);
    let mut script = vec![
        response(
            Request::DescribeSession {
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
            session().to_le_bytes().to_vec(),
        ),
        ref_response(
            revision_ref_key(publication.revision),
            publication.winner_record_id,
            100,
        ),
    ];
    script.extend(object_chunks(publication.winner_record_id, record));
    if let Some((mapping, offset, length)) = query_mapping_range(record, request) {
        script.extend(admitted_mapping_range_responses(
            mapping, offset, length, storage,
        ));
    }
    script
}

fn query_mapping_range(
    record: &[u8],
    request: shared::package_catalog_service::Request,
) -> Option<(RootDescriptor, u64, u64)> {
    use shared::package_catalog_service::Request as P;
    let parsed = PackageRecord::parse(record).unwrap();
    let (mapping, offset, requested) = match request {
        P::ReadRecordRange { .. } => return None,
        P::ReadContentRange {
            object_index,
            content_offset,
            requested_bytes,
            ..
        } => (
            parsed.object_mapping(object_index as usize).unwrap(),
            content_offset,
            requested_bytes,
        ),
        P::AcquireSource { object_index, .. } => {
            let mapping = parsed.object_mapping(object_index as usize).unwrap();
            (mapping, 0, mapping.byte_length())
        }
        P::ReadProvenanceRange {
            provenance_offset,
            requested_bytes,
            ..
        } => (
            parsed.provenance_mapping(),
            provenance_offset,
            requested_bytes,
        ),
        _ => panic!("not a package range request"),
    };
    Some((
        mapping,
        offset,
        requested.min(mapping.byte_length().saturating_sub(offset)),
    ))
}

/// Script only the index pages needed to reach the requested range and the intersecting
/// fragments. This mirrors the admitted-range reader; it intentionally does not script other
/// content mappings or provenance.
fn admitted_mapping_range_responses(
    mapping: RootDescriptor,
    offset: u64,
    length: u64,
    storage: &Storage,
) -> Vec<Response> {
    let mut responses = Vec::new();
    let mut index_id = mapping.first_index();
    let mut first_fragment = 0;
    let mut copied = 0usize;
    while copied < length as usize {
        let Some(index_bytes) = storage.0.get(&index_id) else {
            responses.push(response(
                Request::ReadObjectRange {
                    object_id: words(index_id),
                    object_offset: 0,
                    requested_bytes: INDEX_BYTES as u64,
                    buffer_offset: 0,
                    buffer: BUFFER,
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ));
            return responses;
        };
        responses.push(response(
            Request::ReadObjectRange {
                object_id: words(index_id),
                object_offset: 0,
                requested_bytes: INDEX_BYTES as u64,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [index_bytes.len() as u64, INDEX_BYTES as u64],
            index_bytes.clone(),
        ));
        let index = IndexPage::parse(index_bytes).unwrap();
        assert_eq!(index.first_fragment(), first_fragment);
        for slot in 0..index.fragment_count() {
            let fragment_start = (first_fragment + slot as u64) * FRAGMENT_BYTES;
            let at = offset + copied as u64;
            if at >= fragment_start + FRAGMENT_BYTES {
                continue;
            }
            let fragment_bytes = FRAGMENT_BYTES.min(mapping.byte_length() - fragment_start);
            let within = at - fragment_start;
            let available = fragment_bytes - within;
            let count = (length as usize - copied).min(available as usize);
            let fragment_id = index.fragment(slot).unwrap();
            let Some(fragment) = storage.0.get(&fragment_id) else {
                let chunk = count.min(PACKAGE_RAW_READ_WINDOW_BYTES);
                responses.push(response(
                    Request::ReadObjectRange {
                        object_id: words(fragment_id),
                        object_offset: within,
                        requested_bytes: chunk as u64,
                        buffer_offset: 0,
                        buffer: BUFFER,
                    },
                    Status::NotFound,
                    [0, 0],
                    vec![],
                ));
                return responses;
            };
            let mut fragment_copied = 0usize;
            while fragment_copied < count {
                let chunk = (count - fragment_copied).min(PACKAGE_RAW_READ_WINDOW_BYTES);
                let request_offset = within as usize + fragment_copied;
                let body = fragment
                    .get(request_offset..request_offset + chunk)
                    .unwrap_or_else(|| fragment.get(request_offset..).unwrap())
                    .to_vec();
                responses.push(response(
                    Request::ReadObjectRange {
                        object_id: words(fragment_id),
                        object_offset: request_offset as u64,
                        requested_bytes: chunk as u64,
                        buffer_offset: 0,
                        buffer: BUFFER,
                    },
                    Status::Success,
                    [fragment_bytes, body.len() as u64],
                    body.clone(),
                ));
                fragment_copied += body.len();
                copied += body.len();
                if body.len() != chunk {
                    return responses;
                }
            }
            if copied == length as usize {
                return responses;
            }
        }
        first_fragment += index.fragment_count() as u64;
        index_id = index.next_index();
    }
    responses
}

fn mapping_raw_ids(mapping: RootDescriptor, storage: &Storage) -> Vec<[u8; 32]> {
    let mut ids = Vec::new();
    let mut index_id = mapping.first_index();
    while index_id != [0; 32] {
        ids.push(index_id);
        let index = IndexPage::parse(storage.0.get(&index_id).unwrap()).unwrap();
        for slot in 0..index.fragment_count() {
            ids.push(index.fragment(slot).unwrap());
        }
        index_id = index.next_index();
    }
    ids
}

fn query_range(
    record: &[u8],
    policy: &[u8],
    request: shared::package_catalog_service::Request,
    end: AbsoluteDeadline,
    owner: *const u8,
    fake: &mut Fake,
    output: &mut [u8],
) -> Result<(u64, usize), WinnerRecordError> {
    query_verified_range(record, policy, request, end, owner, fake, output)
        .map(|checked| (checked.total, checked.copied))
}

fn query_verified_range(
    record: &[u8],
    policy: &[u8],
    request: shared::package_catalog_service::Request,
    end: AbsoluteDeadline,
    owner: *const u8,
    fake: &mut Fake,
    output: &mut [u8],
) -> Result<VerifiedPackageRead, WinnerRecordError> {
    let mut destination = vec![0; package_record::MAX_BYTES];
    let mut scratch = vec![0; MAX_READ_BYTES];
    unsafe {
        read_package_range_with(
            STORE,
            policy,
            query_publication(record),
            request,
            end,
            None,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            10_000,
            &mut destination,
            &mut scratch,
            output,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
fn checked_source_entry_drop_stays_inside_the_original_native_heap_query() {
    use crate::package_heap_tests::{set_query_binding, snapshot, with_native};
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let publication = query_publication(&record);
    let request = P::AcquireSource {
        revision: publication.revision,
        object_index: 1,
    };
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut script = query_script_for(&record, &storage, request);
    script.push(ref_response(
        revision_ref_key(publication.revision),
        publication.winner_record_id,
        publication.ref_sequence,
    ));
    let mut fake = Fake::new(owner, script);
    // Only copied measurements leave the real Native allocator scope. The selected complete
    // object is destroyed by the exact helper called by the production Package Entry.
    let measured = unsafe {
        with_native(|| {
            // The real Entry has a completed heap reservation and long-lived scratch before Ready.
            let warm = vec![0_u8; 16];
            set_query_binding(Some((
                AbsoluteDeadline::new(100_000, 1),
                RawHandle::new(6, 1, HandleType::Reply).unwrap(),
            )))
            .unwrap();
            let mut output = [0; 16];
            let checked = query_verified_range(
                &record,
                &policy,
                request,
                AbsoluteDeadline::new(100_000, 1),
                owner,
                &mut fake,
                &mut output,
            )
            .unwrap();
            let held = snapshot();
            assert_eq!(held.live, 2);
            assert!(checked.object.as_ref().unwrap().bytes().len() > checked.copied);
            // Late Buffer and Reply do not allocate or alter the held checked content.
            let after_terminal = snapshot();
            crate::package_runtime::finish_query_custody(
                checked.object,
                true,
                false,
                &mut |binding| {
                    assert!(binding.is_none());
                    let dropped = snapshot();
                    assert_eq!(dropped.live, 1);
                    assert_eq!(dropped.committed, held.committed);
                    assert_eq!(dropped.decommits, held.decommits);
                    set_query_binding(binding).map_err(|_| KernelCallError::NonCanonicalSuccess)
                },
                Err(KernelCallError::Kernel(KernelStatus::Cancelled)),
            )
            .unwrap_err();
            let cleared = snapshot();
            assert_eq!(cleared.live, 1);
            assert_eq!(cleared.committed, held.committed);
            assert_eq!(cleared.decommits, held.decommits);
            drop(warm);
            [held, after_terminal, cleared, cleared, snapshot()]
        })
    };
    assert_eq!(measured[0].live, 2);
    assert_eq!(measured[4].live, 0);
    assert!(fake.responses.is_empty());
}

#[test]
#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
fn source_reply_unknown_keeps_original_query_guard_for_fatal_cleanup() {
    let source = VerifiedPackageObject {
        publication: shared::package_catalog_service::NodePublication {
            revision: [1; 32],
            winner_record_id: [2; 32],
            ref_sequence: 1,
        },
        trust_epoch: 1,
        content: CheckedContent {
            index: 0,
            kind: package_manifest::ObjectKind::Content,
            hash: [3; 32],
            bytes: Vec::new(),
        },
    };
    let error = KernelCallError::UnknownKernelStatus(u64::MAX);
    let mut clears = 0;
    assert_eq!(
        crate::package_runtime::finish_query_custody(
            Some(source),
            true,
            true,
            &mut |_| {
                clears += 1;
                Ok(())
            },
            Err(error),
        ),
        Err(error)
    );
    assert_eq!(clears, 0);
}

#[test]
fn content_range_reads_only_the_requested_bytes_without_retaining_an_object() {
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let publication = query_publication(&record);
    let object = parsed.manifest().object(1).unwrap();
    let expected = native_content_objects(parsed.manifest(), None)[1];
    let request = P::ReadContentRange {
        revision: publication.revision,
        object_index: 1,
        content_offset: 3,
        requested_bytes: 13,
        buffer_offset: 0,
        buffer: BUFFER,
    };
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut script = query_script_for(&record, &storage, request);
    script.push(ref_response(
        revision_ref_key(publication.revision),
        publication.winner_record_id,
        publication.ref_sequence,
    ));
    let reads = script.len();
    let mut fake = Fake::new(owner, script);
    let mut output = [0xa5; 16];
    let checked = query_verified_range(
        &record,
        &policy,
        request,
        AbsoluteDeadline::new(100_000, 1),
        owner,
        &mut fake,
        &mut output,
    )
    .unwrap();
    assert_eq!((checked.total, checked.copied), (object.byte_length, 13));
    assert!(checked.object.is_none());
    assert_eq!(&output[..13], &expected[3..16]);
    assert!(output[13..].iter().all(|byte| *byte == 0xa5));
    assert!(fake.responses.is_empty());
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        reads
    );
    drop(fake);
    // Both transferred/read staging windows can change without changing the owned object.
    page.0.fill(0x33);
    output.fill(0x55);
    assert_eq!(object.byte_length as usize, expected.len());
}

#[test]
fn source_acquisition_retains_only_the_complete_current_winner() {
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let publication = query_publication(&record);
    let request = P::AcquireSource {
        revision: publication.revision,
        object_index: 1,
    };
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    for changed_ref in [false, true] {
        let mut script = query_script_for(&record, &storage, request);
        script.push(ref_response(
            revision_ref_key(publication.revision),
            publication.winner_record_id,
            publication.ref_sequence + u64::from(changed_ref),
        ));
        let mut fake = Fake::new(page.0.as_mut_ptr(), script);
        let mut output = [0xa5; 1];
        let checked = query_verified_range(
            &record,
            &policy,
            request,
            AbsoluteDeadline::new(100_000, 1),
            page.0.as_ptr(),
            &mut fake,
            &mut output,
        );
        assert_eq!(output, [0xa5]);
        assert!(fake.responses.is_empty());
        if changed_ref {
            assert!(matches!(
                checked,
                Err(WinnerRecordError::Read(Error::Source(ReadError::Body)))
            ));
        } else {
            let checked = checked.unwrap();
            let source = checked.object.unwrap();
            let selected = PackageRecord::parse(&record)
                .unwrap()
                .manifest()
                .object(1)
                .unwrap();
            assert_eq!((checked.total, checked.copied), (selected.byte_length, 0));
            assert_eq!(source.bytes().len() as u64, selected.byte_length);
            assert_eq!(source.hash(), selected.hash);
            assert_eq!(source.publication(), publication);
            assert_eq!((source.object_index(), source.trust_epoch()), (1, 1));
        }
    }
}

/// Finite Host object for a cross-consumer binding test after its full Native/profile/proof
/// check. Publication and private allocation here do not establish a real Raw winner or Source.
#[cfg(feature = "c4-memory-import")]
pub(crate) fn source_object_fixture(
    binding: shared::sealed_object::ContentBinding,
    bytes: &[u8],
) -> VerifiedPackageObject {
    assert_eq!(binding.byte_length, bytes.len() as u64);
    assert_eq!(
        binding.object_hash,
        shared::package_manifest::object_hash(bytes)
    );
    VerifiedPackageObject {
        publication: binding.publication,
        trust_epoch: binding.trust_epoch,
        content: CheckedContent {
            index: binding.object_index,
            kind: binding.kind,
            hash: binding.object_hash,
            bytes: bytes.to_vec(),
        },
    }
}

// Finite Host wire probe only. The synthetic Content object below does not establish trust,
// physical MM/cache custody or Guest acceptance; the full winner gate is tested separately.
#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
struct SourceProducerProbe {
    page: *const u8,
    descriptor: Vec<u8>,
    binding: Option<shared::sealed_object::ContentBinding>,
    request: Option<shared::memory_service::MmSourceFactoryRequest>,
    starts: Vec<u64>,
    writes: usize,
    fail_operation: Option<OperationId>,
    fail_close: bool,
    takes: usize,
}

#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
impl SourceProducerProbe {
    fn execute(
        &mut self,
        mm: &mut crate::package_runtime::tests::CatalogHeapMm,
        call: TrapCall,
    ) -> Result<KernelCallSuccess, KernelCallError> {
        use shared::memory_service::{MmSourceFactoryRequest as S, MmSourceFactoryState as State};
        let binding_handle = RawHandle::new(10, 1, HandleType::Buffer).unwrap();
        let source = RawHandle::new(12, 1, HandleType::Source).unwrap();
        if let DecodedKernelRequest::CapInvoke(cap) =
            decode_request(call.call() as u64, call.words()).unwrap()
        {
            if cap.target
                == shared::system_boot::package_initial_handles()
                    [shared::system_boot::PACKAGE_PROCESS_SELF_SLOT as usize]
            {
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    )
                };
                self.binding = Some(shared::sealed_object::ContentBinding::decode(bytes).unwrap());
                return Ok(KernelCallSuccess {
                    words: [binding_handle.raw(), bytes.len() as u64, 0],
                });
            }
            if cap.target == mm.process {
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        cap.inline_words[0] as *const u8,
                        cap.inline_words[1] as usize,
                    )
                };
                self.descriptor.clear();
                self.descriptor.extend_from_slice(bytes);
                let header =
                    InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
                assert_eq!(
                    header.own_guard(),
                    Some(RawHandle::new(6, 1, HandleType::Reply).unwrap())
                );
                return Ok(KernelCallSuccess {
                    words: [mm.snapshot.raw(), bytes.len() as u64, 0],
                });
            }
            if cap.target == mm.endpoint {
                assert_eq!(cap.descriptor, mm.snapshot);
                let header = InvocationDescriptorHeader::from_le_bytes(
                    self.descriptor[..32].try_into().unwrap(),
                );
                let request =
                    shared::memory_service::MmSystemMemoryRequestId::new(cap.inline_words[0])
                        .unwrap();
                self.starts.push(request.raw());
                let attachment = if header.attachment_count == 1 {
                    let at = header.attachments_offset as usize;
                    let a = HandleAttachment::from_le_bytes(
                        self.descriptor[at..at + 40].try_into().unwrap(),
                    );
                    assert_eq!((a.rights, a.transfer_mode, a.operation_budget_ceiling), (BUFFER_RIGHT_READ, TransferMode::Borrow as u8,
                        u64::from(cap.control.operation() == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE)));
                    assert_eq!(
                        (a.deadline_ticks, a.deadline_epoch),
                        (cap.deadline.ticks, cap.deadline.clock_epoch)
                    );
                    Some(a.handle)
                } else {
                    None
                };
                let value = match cap.control.operation() {
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE => {
                        assert_eq!(attachment, Some(binding_handle));
                        assert_eq!(cap.inline_words[1], 4097);
                        S::Begin {
                            request,
                            byte_length: 4097,
                            binding: binding_handle,
                        }
                    }
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE => {
                        let index = u64::from_le_bytes(self.descriptor[32..40].try_into().unwrap());
                        assert_eq!(index as usize, self.writes);
                        assert_eq!(&self.descriptor[40..48], &[0; 8]);
                        assert_eq!(
                            attachment,
                            Some(RawHandle::new(11, 1, HandleType::Buffer).unwrap())
                        );
                        let bytes = unsafe { core::slice::from_raw_parts(self.page, 4096) };
                        let count = if index == 0 { 4096 } else { 1 };
                        assert!(bytes[..count].iter().all(|byte| *byte == 0x64));
                        assert!(bytes[count..].iter().all(|byte| *byte == 0));
                        self.writes += 1;
                        S::Write {
                            request,
                            operation: cap.inline_words[1],
                            page_index: index,
                            buffer_offset: 0,
                            buffer: attachment.unwrap(),
                        }
                    }
                    shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE => {
                        assert_eq!(self.writes, 2);
                        assert_eq!(attachment, None);
                        S::Seal {
                            request,
                            operation: cap.inline_words[1],
                        }
                    }
                    _ => panic!("unexpected Source producer operation"),
                };
                if !matches!(value, S::Begin { .. }) {
                    assert_eq!(cap.inline_words[1], 0x719);
                }
                self.request = Some(value);
                return Ok(KernelCallSuccess {
                    words: [mm.invocation.raw(), 0, 0],
                });
            }
            if cap.target == mm.invocation
                && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT
            {
                if self.fail_operation == self.request.map(S::operation) {
                    return Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable));
                }
                self.takes += 1;
                let sealed = matches!(self.request, Some(S::Seal { .. }));
                let reply = shared::memory_service::MmSystemMemoryReply::SourceFactory {
                    operation: 0x719,
                    state: if sealed {
                        State::Sealed
                    } else {
                        State::Building
                    },
                    source: sealed.then_some(source),
                };
                let mut envelope = InvocationResultEnvelope {
                    transport_status: KernelStatus::Success,
                    provider_status: reply.provider_status() as u32,
                    delivery_status: KernelStatus::Success,
                    result_attachment_count: u8::from(sealed),
                    delivered_attachment_count: u8::from(sealed),
                    inline_words: reply.inline_words(),
                    attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                };
                if sealed {
                    envelope.attachments[0] = source;
                }
                let out = unsafe {
                    core::slice::from_raw_parts_mut(
                        cap.inline_words[0] as *mut u8,
                        cap.inline_words[1] as usize,
                    )
                };
                return Ok(KernelCallSuccess {
                    words: [envelope.encode(out).unwrap() as u64, 0, 0],
                });
            }
            if cap.target == mm.invocation
                && cap.control.operation() == META_OPERATION_CLOSE
                && self.fail_close
            {
                return Err(KernelCallError::Kernel(KernelStatus::AuditUnavailable));
            }
        }
        mm.execute(call)
    }
}

#[cfg(all(feature = "c4-memory-import", not(target_os = "scriptos")))]
#[test]
fn source_producer_preserves_native_allocation_and_pending_custody() {
    use crate::package_heap_tests::{set_query_binding, snapshot, with_heap, with_native};
    use shared::memory_service::*;
    let end = AbsoluteDeadline::new(100_000, 1);
    for (fail_operation, fail_close) in [
        (None, false),
        (Some(MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE), false),
        (Some(MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE), false),
        (Some(MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE), false),
        (None, true),
    ] {
        let mut page = Page([0xa5; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let mut probe = SourceProducerProbe {
            page: page.0.as_ptr(),
            descriptor: Vec::new(),
            binding: None,
            request: None,
            starts: Vec::new(),
            writes: 0,
            fail_operation,
            fail_close,
            takes: 0,
        };
        unsafe {
            with_native(|| {
                let warm = vec![0_u8; 16];
                set_query_binding(Some((
                    end,
                    RawHandle::new(6, 1, HandleType::Reply).unwrap(),
                )))
                .unwrap();
                let object = VerifiedPackageObject {
                    publication: shared::package_catalog_service::NodePublication {
                        revision: [1; 32],
                        winner_record_id: [2; 32],
                        ref_sequence: 1,
                    },
                    trust_epoch: 1,
                    content: CheckedContent {
                        index: 0,
                        kind: package_manifest::ObjectKind::Content,
                        hash: [3; 32],
                        bytes: vec![0x64; 4097],
                    },
                };
                let held = snapshot();
                let next = with_heap(|_, mm| mm.starts.last().copied().unwrap() + 1);
                let result = with_heap(|heap, mm| {
                    crate::package_runtime::produce_source_with(
                        heap,
                        STORE,
                        &object,
                        RawHandle::new(11, 1, HandleType::Buffer).unwrap(),
                        page.0.as_mut_ptr(),
                        end,
                        &mut |call| probe.execute(mm, call),
                    )
                });
                let after = snapshot();
                assert_eq!(
                    (after.live, after.committed, after.decommits),
                    (held.live, held.committed, held.decommits)
                );
                assert_eq!(object.bytes(), &[0x64; 4097]);
                if fail_operation.is_some() || fail_close {
                    assert!(result.is_err());
                    with_heap(|heap, mm| {
                        let pending = heap.pending_request().unwrap();
                        assert_eq!(
                            pending,
                            MmSystemMemoryRequest::SourceFactory(probe.request.unwrap())
                        );
                        assert!(!heap.query_is_quiescent());
                        assert!(heap.set_query_binding(None).is_err());
                        let starts = probe.starts.len();
                        let takes = probe.takes;
                        probe.fail_operation = None;
                        probe.fail_close = false;
                        crate::bootstrap_heap::finish_pending_reporting(heap, &mut |call| {
                            probe.execute(mm, call)
                        })
                        .unwrap();
                        assert_eq!(probe.starts.len(), starts);
                        if fail_close {
                            assert_eq!(probe.takes, takes);
                        }
                        assert!(heap.query_is_quiescent());
                    });
                } else {
                    assert_eq!(
                        result.unwrap(),
                        RawHandle::new(12, 1, HandleType::Source).unwrap()
                    );
                    assert_eq!(probe.starts, [next, next + 1, next + 2, next + 3]);
                }
                let binding = probe.binding.unwrap();
                assert_eq!(
                    (
                        binding.store_id,
                        binding.byte_length,
                        binding.maximum_permissions
                    ),
                    (STORE, 4097, 1)
                );
                drop(object);
                let dropped = snapshot();
                assert_eq!(dropped.live, 1);
                assert_eq!(dropped.decommits, held.decommits);
                set_query_binding(None).unwrap();
                drop(warm);
                [held, after, dropped, dropped, snapshot()]
            });
        }
    }
}

#[test]
fn package_ranges_read_only_the_record_or_requested_mapping_after_ready_admission() {
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    let publication = query_publication(&record);
    let objects = native_content_objects(parsed.manifest(), None);
    let end = AbsoluteDeadline::new(100_000, 1);
    for (request, selected) in [
        (
            P::ReadRecordRange {
                revision: publication.revision,
                record_offset: 3,
                requested_bytes: 13,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            record.as_slice(),
        ),
        (
            P::ReadContentRange {
                revision: publication.revision,
                object_index: 1,
                content_offset: 3,
                requested_bytes: 13,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            objects[1],
        ),
        (
            P::ReadProvenanceRange {
                revision: publication.revision,
                provenance_offset: 3,
                requested_bytes: 13,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            CONSUMER_PROVENANCE,
        ),
    ] {
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        // Each query reads the winner record and only the mapping intersecting its range.
        let mut script = query_script_for(&record, &storage, request);
        script.push(ref_response(
            revision_ref_key(publication.revision),
            publication.winner_record_id,
            100,
        ));
        let count = script.len();
        let mut fake = Fake::new(owner, script);
        let mut output = [0xa5; 32];
        assert_eq!(
            query_range(
                &record,
                &policy,
                request,
                end,
                owner,
                &mut fake,
                &mut output
            ),
            Ok((selected.len() as u64, 13))
        );
        assert_eq!(&output[..13], &selected[3..16]);
        assert!(output[13..].iter().all(|b| *b == 0xa5));
        assert!(fake.responses.is_empty());
        assert_eq!(fake.events.iter().filter(|e| **e == Start).count(), count);
        assert!(fake
            .waits
            .iter()
            .all(|d| d.clock_epoch == end.clock_epoch && d.ticks <= end.ticks));
    }
}

#[test]
fn admitted_content_ranges_match_full_verified_bytes_across_fragment_boundaries() {
    let mut payload = vec![0; (FRAGMENT_BYTES * 2 + 37) as usize];
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte = index.wrapping_mul(31) as u8;
    }
    let mut storage = Storage::default();
    let mapping = storage.map(&payload);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut full = vec![0; payload.len()];
    let mut scratch = vec![0; MAX_READ_BYTES];
    let (responses, complete) = mapping_responses(
        mapping,
        mapping.byte_length(),
        mapping.object_hash(),
        &storage,
    );
    assert!(complete);
    let mut full_fake = Fake::new(owner, responses);
    unsafe {
        check_mapping_with(
            &mapping,
            mapping.byte_length(),
            mapping.object_hash(),
            &mut scratch,
            PROCESS,
            CLOCK,
            ENDPOINT,
            BUFFER,
            owner,
            10_000,
            None,
            &mut |call| full_fake.run(call),
            &mut |offset, bytes| {
                if let Some(offset) = offset {
                    let start = offset as usize;
                    full[start..start + bytes.len()].copy_from_slice(bytes);
                }
                Ok(())
            },
        )
    }
    .unwrap();
    assert!(full_fake.responses.is_empty());
    assert_eq!(full, payload);

    for (offset, length) in [
        (0, 17),
        (FRAGMENT_BYTES - 3, 11),
        (mapping.byte_length() - 9, 9),
        (0, mapping.byte_length()),
    ] {
        let script = admitted_mapping_range_responses(mapping, offset, length, &storage);
        let target_ids = mapping_raw_ids(mapping, &storage);
        for response in &script {
            if let Request::ReadObjectRange { object_id, .. } = response.request {
                assert!(target_ids.iter().any(|target| object_id == words(*target)));
            }
        }
        let mut fake = Fake::new(owner, script);
        let mut output = vec![0xa5; length as usize + 3];
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
            guard: None,
        };
        unsafe {
            read_admitted_mapping_range_with(
                &mapping,
                offset,
                &mut output[..length as usize],
                &mut scratch,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                10_000,
                &mut budget,
                &mut |call| fake.run(call),
            )
        }
        .unwrap();
        let start = offset as usize;
        assert_eq!(
            &output[..length as usize],
            &full[start..start + length as usize]
        );
        assert!(output[length as usize..].iter().all(|byte| *byte == 0xa5));
        assert!(fake.responses.is_empty());
    }
}

#[test]
fn data_only_published_record_serves_each_range_from_the_same_verified_publication() {
    use shared::package_catalog_service::Request as P;
    use shared::package_manifest::{ManifestInput, Object, ObjectKind};
    use shared::package_requirements::{PackageContentRequirements, PackageVersion};
    use shared::package_service_requirements::PackageServiceRequirements;

    let mut first = vec![0; FRAGMENT_BYTES as usize + 13];
    for (index, byte) in first.iter_mut().enumerate() {
        *byte = index.wrapping_mul(17) as u8;
    }
    let second = b"second content object";
    let mut content_table = [0; shared::package_requirements::HEADER_BYTES];
    let content_table_len = shared::package_requirements::encode(&[], &mut content_table).unwrap();
    let content_requirements = PackageContentRequirements::parse(
        &content_table[..content_table_len],
    )
    .unwrap();
    let mut service_table = [0; shared::package_service_requirements::HEADER_BYTES];
    let service_table_len =
        shared::package_service_requirements::encode(&[], &mut service_table).unwrap();
    let service_requirements = PackageServiceRequirements::parse(
        &service_table[..service_table_len],
    )
    .unwrap();

    let objects = [
        Object {
            path: "data/a.bin",
            kind: ObjectKind::Content,
            byte_length: first.len() as u64,
            hash: package_manifest::object_hash(&first),
        },
        Object {
            path: "data/b.bin",
            kind: ObjectKind::Content,
            byte_length: second.len() as u64,
            hash: package_manifest::object_hash(second),
        },
    ];
    let manifest_input = ManifestInput {
        package_id: [0x91; 32],
        version: PackageVersion::new(1, 0, 0),
        objects: &objects,
        executables: &[],
        entries: &[],
        exports: &[],
        interfaces: &[],
        states: &[],
        aliases: &[],
        content: &content_requirements,
        services: &service_requirements,
    };
    let mut manifest_bytes = vec![0; package_manifest::MAX_BYTES];
    let manifest_len = package_manifest::encode(&manifest_input, &mut manifest_bytes).unwrap();
    manifest_bytes.truncate(manifest_len);
    let revision = PackageManifest::parse(&manifest_bytes)
        .unwrap()
        .revision_digest();

    let policy = alternate_policy_preimage();
    let provenance = signed_alternate_attestation_for_revision(1, revision);
    let mut storage = Storage::default();
    let mappings = [storage.map(&first), storage.map(second)];
    let provenance_mapping = storage.map(&provenance);
    let input = RecordInput {
        manifest: &manifest_bytes,
        objects: &mappings,
        policy_component: &policy,
        attestation_count: 1,
        provenance: provenance_mapping,
    };
    let mut record = vec![0; package_record::MAX_BYTES];
    let record_len = package_record::encode(&input, &mut record).unwrap();
    record.truncate(record_len);
    let publication = query_publication(&record);

    // Model Package's complete pre-Ready admission before querying the same winner publication.
    let mut ready_page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut catalog_destination = vec![0xa5; 4096];
    let mut ready_fake = Fake::new(ready_page.0.as_mut_ptr(), vec![]);
    let (verified, _) = bind_native_winner(
        &record,
        &storage,
        &mut catalog_destination,
        ready_page.0.as_ptr(),
        &mut ready_fake,
    );
    let mut record_scratch = vec![0xa5; package_record::MAX_BYTES];
    let mut mapping_scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut record_scratch,
            &mut mapping_scratch,
            ready_page.0.as_ptr(),
            &mut ready_fake,
        ),
        Ok(())
    );
    assert!(ready_fake.responses.is_empty());
    assert_eq!(verified.publications()[0], publication);

    let cases = [
        (
            P::ReadRecordRange {
                revision,
                record_offset: 7,
                requested_bytes: 23,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            record.as_slice(),
            7u64,
            23usize,
        ),
        (
            P::ReadContentRange {
                revision,
                object_index: 0,
                content_offset: FRAGMENT_BYTES - 5,
                requested_bytes: 13,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            first.as_slice(),
            FRAGMENT_BYTES - 5,
            13usize,
        ),
        (
            P::ReadProvenanceRange {
                revision,
                provenance_offset: 9,
                requested_bytes: 19,
                buffer_offset: 0,
                buffer: BUFFER,
            },
            provenance.as_slice(),
            9u64,
            19usize,
        ),
        (
            P::AcquireSource {
                revision,
                object_index: 0,
            },
            first.as_slice(),
            0u64,
            0usize,
        ),
    ];
    for (request, selected, offset, copied) in cases {
        let mut script = query_script_for(&record, &storage, request);
        script.push(ref_response(
            revision_ref_key(revision),
            publication.winner_record_id,
            publication.ref_sequence,
        ));
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(owner, script);
        let mut output = vec![0xa5; copied.max(1)];
        let checked = query_verified_range(
            &record,
            &policy,
            request,
            AbsoluteDeadline::new(100_000, 1),
            owner,
            &mut fake,
            &mut output,
        )
        .unwrap();
        assert_eq!(checked.total, selected.len() as u64);
        assert_eq!(checked.copied, copied);
        assert!(fake.responses.is_empty());
        if matches!(request, P::AcquireSource { .. }) {
            let source = checked.object.unwrap();
            assert_eq!(source.publication(), publication);
            assert_eq!(source.object_index(), 0);
            assert_eq!(source.bytes(), first.as_slice());
            assert_eq!(output, [0xa5]);
        } else {
            assert!(checked.object.is_none());
            let start = offset as usize;
            assert_eq!(&output[..copied], &selected[start..start + copied]);
            assert!(output[copied..].iter().all(|byte| *byte == 0xa5));
        }
    }

    let drifted_request = P::ReadContentRange {
        revision,
        object_index: 0,
        content_offset: 0,
        requested_bytes: 4,
        buffer_offset: 0,
        buffer: BUFFER,
    };
    let mut script = query_script_for(&record, &storage, drifted_request);
    script.push(ref_response(
        revision_ref_key(revision),
        publication.winner_record_id,
        publication.ref_sequence + 1,
    ));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, script);
    let mut output = [0xa5; 4];
    assert_eq!(
        query_verified_range(
            &record,
            &policy,
            drifted_request,
            AbsoluteDeadline::new(100_000, 1),
            owner,
            &mut fake,
            &mut output,
        ).err(),
        Some(WinnerRecordError::Read(Error::Source(ReadError::Body)))
    );
    assert!(fake.responses.is_empty());
}

#[test]
fn admitted_range_reports_missing_or_short_target_storage() {
    let payload = b"range-read target payload";
    let mut original_storage = Storage::default();
    let mapping = original_storage.map(payload);
    let first_fragment = IndexPage::parse(original_storage.0.get(&mapping.first_index()).unwrap())
        .unwrap()
        .fragment(0)
        .unwrap();
    let cases = [
        (
            {
                let mut storage = original_storage.clone();
                storage.0.remove(&mapping.first_index());
                storage
            },
            WinnerRecordError::Read(Error::Source(ReadError::Provider(Status::NotFound))),
        ),
        (
            {
                let mut storage = original_storage.clone();
                storage.0.get_mut(&first_fragment).unwrap().truncate(1);
                storage
            },
            WinnerRecordError::Read(Error::Source(ReadError::Protocol(
                RawStoreServiceProtocolError::NonCanonicalReply,
            ))),
        ),
    ];
    for (storage, expected) in cases {
        let script = admitted_mapping_range_responses(mapping, 0, 2, &storage);
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(owner, script);
        let mut output = [0xa5; 2];
        let mut scratch = vec![0xa5; MAX_READ_BYTES];
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
            guard: None,
        };
        assert_eq!(
            unsafe {
                read_admitted_mapping_range_with(
                    &mapping,
                    0,
                    &mut output,
                    &mut scratch,
                    PROCESS,
                    CLOCK,
                    ENDPOINT,
                    BUFFER,
                    owner,
                    10_000,
                    &mut budget,
                    &mut |call| fake.run(call),
                )
            },
            Err(expected)
        );
    }
}

#[test]
fn ready_full_verification_rejects_corrupt_native_suffix() {
    let policy = fixture_policy_preimage();
    let (record, mut storage) = native_record(&policy, 1);
    let parsed = PackageRecord::parse(&record).unwrap();
    // Corrupt the last payload byte behind its original raw ID and full object hash. Ready's
    // full admission must reject this even though a later query may request only a prefix.
    let mapping = parsed.object_mapping(1).unwrap();
    let index = IndexPage::parse(storage.0.get(&mapping.first_index()).unwrap()).unwrap();
    let fragment = index.fragment(index.fragment_count() - 1).unwrap();
    let payload = storage.0.get_mut(&fragment).unwrap();
    *payload.last_mut().unwrap() ^= 1;
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut catalog_dest = vec![0xa5; 4096];
    let mut bind_fake = Fake::new(owner, vec![]);
    let (verified, _) = bind_native_winner(
        &record,
        &storage,
        &mut catalog_dest,
        owner,
        &mut bind_fake,
    );
    let mut destination = vec![0xa5; package_record::MAX_BYTES];
    let mut scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut destination,
            &mut scratch,
            owner,
            &mut bind_fake,
        ),
        Err(WinnerRecordError::Storage(
            package_object_storage::Error::Identity
        ))
    );
    assert!(bind_fake.responses.is_empty());

}

#[test]
fn query_last_ref_must_still_be_the_approved_publication_for_every_range_kind() {
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let (record, storage) = native_record(&policy, 1);
    let publication = query_publication(&record);
    let parsed = PackageRecord::parse(&record).unwrap();
    let cases = [
        P::ReadRecordRange {
            revision: publication.revision,
            record_offset: 0,
            requested_bytes: 1,
            buffer_offset: 0,
            buffer: BUFFER,
        },
        P::ReadContentRange {
            revision: publication.revision,
            object_index: 1,
            content_offset: 0,
            requested_bytes: 1,
            buffer_offset: 0,
            buffer: BUFFER,
        },
        P::ReadProvenanceRange {
            revision: publication.revision,
            provenance_offset: 0,
            requested_bytes: 1,
            buffer_offset: 0,
            buffer: BUFFER,
        },
    ];
    assert!(parsed.object_mapping(1).is_some());
    for request in cases {
        let mut script = query_script_for(&record, &storage, request);
        script.push(ref_response(
            revision_ref_key(publication.revision),
            publication.winner_record_id,
            101,
        ));
        let calls = script.len();
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(owner, script);
        let mut output = [0xa5; 1];
        assert_eq!(
            query_range(
                &record,
                &policy,
                request,
                AbsoluteDeadline::new(100_000, 1),
                owner,
                &mut fake,
                &mut output,
            ),
            Err(WinnerRecordError::Read(Error::Source(ReadError::Body)))
        );
        // Private staging may already contain the requested bytes when the final Ref drifts.
        // The runtime's late Describe and success-only copyout gate protects the external Buffer.
        assert!(fake.responses.is_empty());
        assert_eq!(fake.events.iter().filter(|e| **e == Start).count(), calls);
    }
}

#[test]
fn ready_full_verification_rejects_bad_provenance_before_range_queries() {
    use shared::package_catalog_service::Request as P;
    let policy = fixture_policy_preimage();
    let manifest = PackageManifest::parse(CONSUMER_MANIFEST).unwrap();
    let objects = native_content_objects(&manifest, None);
    let request = |revision| P::ReadProvenanceRange {
        revision,
        provenance_offset: 0,
        requested_bytes: 1,
        buffer_offset: 0,
        buffer: BUFFER,
    };

    // Corrupt only the last signature byte, outside the requested first byte. The record and
    // object mappings are rebuilt honestly around those bytes; full admission must reject it
    // before Package reaches Ready.
    let mut forged = CONSUMER_PROVENANCE.to_vec();
    forged[BUILD_PROVENANCE_SIGNATURE_OFFSET + 63] ^= 1;
    let (result, drained, _) = check_native_record_with(
        &policy,
        &policy,
        CONSUMER_MANIFEST,
        &objects,
        &forged,
        1,
    );
    assert_eq!(
        result,
        Err(WinnerRecordError::Provenance(
            BuildProvenanceError::SignatureMismatch
        ))
    );
    assert!(drained);

    // Two valid attestations in descending lexical order are likewise rejected before Ready.
    let second = second_attestation();
    let (first, last) = if CONSUMER_PROVENANCE < second.as_slice() {
        (CONSUMER_PROVENANCE, second.as_slice())
    } else {
        (second.as_slice(), CONSUMER_PROVENANCE)
    };
    let reversed: Vec<u8> = [last, first].concat();
    let (result, drained, _) = check_native_record_with(
        &policy,
        &policy,
        CONSUMER_MANIFEST,
        &objects,
        &reversed,
        2,
    );
    assert_eq!(result, Err(WinnerRecordError::AttestationOrder));
    assert!(drained);

    // A valid publication query reads only its requested provenance range; startup has already
    // run the complete signature/order gate above.
    let (valid_record, valid_storage) = native_record(&policy, 1);
    let valid_publication = query_publication(&valid_record);
    let mut ready_page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut catalog_destination = vec![0xa5; 4096];
    let mut ready_fake = Fake::new(ready_page.0.as_mut_ptr(), vec![]);
    let (verified, _) = bind_native_winner(
        &valid_record,
        &valid_storage,
        &mut catalog_destination,
        ready_page.0.as_ptr(),
        &mut ready_fake,
    );
    let mut record_scratch = vec![0xa5; package_record::MAX_BYTES];
    let mut mapping_scratch = vec![0xa5; MAX_READ_BYTES];
    assert_eq!(
        verify_records(
            &policy,
            &verified,
            &mut record_scratch,
            &mut mapping_scratch,
            ready_page.0.as_ptr(),
            &mut ready_fake,
        ),
        Ok(())
    );
    assert!(ready_fake.responses.is_empty());
    assert_eq!(verified.publications()[0], valid_publication);
    let valid_request = request(valid_publication.revision);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        query_script_for(&valid_record, &valid_storage, valid_request),
    );
    let mut output = [0xa5; 1];
    assert_eq!(
        query_range(
            &valid_record,
            &policy,
            valid_request,
            AbsoluteDeadline::new(100_000, 1),
            owner,
            &mut fake,
            &mut output,
        ),
        Ok((CONSUMER_PROVENANCE.len() as u64, 1))
    );
    assert_eq!(output[0], CONSUMER_PROVENANCE[0]);
    assert!(fake.responses.is_empty());
}

#[test]
fn raw_query_count_epoch_and_expiry_stop_before_a_new_business_call() {
    for (remaining, end, expected, clock_calls) in [
        (0, AbsoluteDeadline::new(500, 1), ReadError::Capacity, 0),
        (
            1,
            AbsoluteDeadline::new(100, 1),
            ReadError::OuterDeadline(KernelStatus::DeadlineExceeded),
            1,
        ),
        (
            1,
            AbsoluteDeadline::new(500, 2),
            ReadError::OuterDeadline(KernelStatus::ClockEpochMismatch),
            1,
        ),
    ] {
        let mut fake = Fake::new(core::ptr::null_mut(), vec![]);
        let mut budget = ContentQueryBudget {
            end,
            remaining,
            guard: None,
        };
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                1000,
                Request::DescribeSession {
                    buffer_offset: 0,
                    buffer: BUFFER
                },
                Some(&mut budget),
                &mut |call| unsafe { fake.run(call) }
            ),
            Err(expected)
        );
        assert_eq!(fake.events, vec![Clock; clock_calls]);
        assert_eq!(budget.remaining, remaining);
    }
}

#[test]
fn independent_query_provenance_cap_precedes_all_mapping_reads() {
    let manifest = PackageManifest::parse(GEN165_CREDENTIAL_MANIFEST).unwrap();
    let objects: Vec<_> = (0..manifest.counts()[0])
        .map(|index| {
            let object = manifest.object(index).unwrap();
            RootDescriptor::new(object.byte_length, object.hash, [0xabu8; 32]).unwrap()
        })
        .collect();
    let oversized = GEN165_CREDENTIAL_PROVENANCE.repeat(129);
    let provenance = RootDescriptor::new(
        oversized.len() as u64,
        package_manifest::object_hash(&oversized),
        [0xcdu8; 32],
    )
    .unwrap();
    let input = RecordInput {
        manifest: GEN165_CREDENTIAL_MANIFEST,
        objects: &objects,
        policy_component: &fixture_policy_preimage(),
        attestation_count: 129,
        provenance,
    };
    let mut encoded = vec![0; package_record::MAX_BYTES];
    let length = package_record::encode(&input, &mut encoded).unwrap();
    encoded.truncate(length);
    assert_eq!(
        check_query_closure(&PackageRecord::parse(&encoded).unwrap()),
        Err(WinnerRecordError::Capacity)
    );
}

const GEN165_CREDENTIAL_MANIFEST: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/credential-m1-gen165.manifest");
const GEN165_CREDENTIAL_PROVENANCE: &[u8] = include_bytes!(
    "../../packaging/tests/fixtures/native-provenance/credential-m1-gen165.provenance"
);

#[test]
fn gen165_signed_credential_closure_fits_the_package_byte_admission() {
    let manifest = PackageManifest::parse(GEN165_CREDENTIAL_MANIFEST).unwrap();
    let objects: Vec<_> = (0..manifest.counts()[0])
        .map(|index| {
            let object = manifest.object(index).unwrap();
            RootDescriptor::new(object.byte_length, object.hash, [0xabu8; 32]).unwrap()
        })
        .collect();
    let provenance = RootDescriptor::new(
        GEN165_CREDENTIAL_PROVENANCE.len() as u64,
        package_manifest::object_hash(GEN165_CREDENTIAL_PROVENANCE),
        [0xcdu8; 32],
    )
    .unwrap();
    let input = RecordInput {
        manifest: GEN165_CREDENTIAL_MANIFEST,
        objects: &objects,
        policy_component: &fixture_policy_preimage(),
        attestation_count: (GEN165_CREDENTIAL_PROVENANCE.len() / BUILD_PROVENANCE_BYTES) as u32,
        provenance,
    };
    let mut encoded = vec![0; package_record::MAX_BYTES];
    let length = package_record::encode(&input, &mut encoded).unwrap();
    encoded.truncate(length);
    let record = PackageRecord::parse(&encoded).unwrap();
    let closure = GEN165_CREDENTIAL_PROVENANCE.len() as u64
        + (0..manifest.counts()[0])
            .map(|index| manifest.object(index).unwrap().byte_length)
            .sum::<u64>();
    assert_eq!(closure, 294_935);
    assert_eq!(record.provenance_mapping().byte_length(), 512);
    assert_eq!(check_query_closure(&record), Ok(()));
}

#[test]
fn the_last_raw_query_allowance_is_consumed_once_without_resetting_outer_end() {
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![response(
            Request::DescribeSession {
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
            session().to_le_bytes().to_vec(),
        )],
    );
    let end = AbsoluteDeadline::new(500, 1);
    let mut budget = ContentQueryBudget {
        end,
        remaining: 1,
        guard: None,
    };
    let request = Request::DescribeSession {
        buffer_offset: 0,
        buffer: BUFFER,
    };
    assert!(raw_query_call(
        PROCESS,
        CLOCK,
        ENDPOINT,
        1000,
        request,
        Some(&mut budget),
        &mut |call| unsafe { fake.run(call) }
    )
    .is_ok());
    assert_eq!(budget.remaining, 0);
    assert_eq!(fake.waits, vec![end]);
    let completed = fake.events.len();
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            1000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) }
        ),
        Err(ReadError::Capacity)
    );
    assert_eq!(fake.events.len(), completed);
}

fn storage_budget_range_request() -> Request {
    Request::ReadObjectRange {
        object_id: words([0x44; 32]),
        object_offset: 0,
        requested_bytes: 1,
        buffer_offset: 0,
        buffer: BUFFER,
    }
}

#[test]
fn package_query_real_invocation_ceiling_exhausts_after_2048_starts() {
    use shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS;

    let request = Request::DescribeSession {
        buffer_offset: 0,
        buffer: BUFFER,
    };
    let make_response = || {
        response(
            request,
            Status::Success,
            [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
            session().to_le_bytes().to_vec(),
        )
    };
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        (0..PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS)
            .map(|_| make_response())
            .collect(),
    );
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(1_000_000_000, 1),
        remaining: PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
        guard: None,
    };
    for _ in 0..PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS {
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                10,
                request,
                Some(&mut budget),
                &mut |call| unsafe { fake.run(call) }
            )
            .unwrap()
            .status(),
            Status::Success
        );
    }
    assert_eq!(budget.remaining, 0);
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS as usize
    );
    let event_count = fake.events.len();
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            10,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) }
        ),
        Err(ReadError::Capacity)
    );
    assert_eq!(fake.events.len(), event_count);
    assert!(fake.responses.is_empty());
}

#[test]
fn package_query_snapshot_failure_does_not_consume_a_raw_start() {
    let request = storage_budget_range_request();
    let mut fake = Fake::new(
        core::ptr::null_mut(),
        vec![response(request, Status::Success, [1, 1], vec![0x5a])],
    );
    fake.fail(Snapshot, KernelStatus::ResourceExhausted);
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(100_000, 1),
        remaining: 1,
        guard: None,
    };
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            100,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) }
        ),
        Err(ReadError::Kernel(KernelCallError::Kernel(
            KernelStatus::ResourceExhausted
        )))
    );
    assert_eq!(budget.remaining, 1);
    assert_eq!(fake.events, vec![Clock, Snapshot]);
}

#[test]
fn package_query_counts_one_successful_raw_start_and_preserves_deadline() {
    use shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS;

    let request = storage_budget_range_request();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![response(
            request,
            Status::Success,
            [256 * 1024, 1],
            vec![0x7a],
        )],
    );
    let end = AbsoluteDeadline::new(100_000, 1);
    let mut budget = ContentQueryBudget {
        end,
        remaining: PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
        guard: None,
    };
    let reply = raw_query_call(
        PROCESS,
        CLOCK,
        ENDPOINT,
        10_000,
        request,
        Some(&mut budget),
        &mut |call| unsafe { fake.run(call) },
    )
    .unwrap();
    assert_eq!(reply.inline_words(), [256 * 1024, 1]);
    assert_eq!(
        budget.remaining,
        PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS - 1
    );
    assert_eq!(budget.end, end);
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        1
    );
}

#[test]
fn package_query_accumulates_actual_raw_starts_and_preserves_outer_deadline() {
    use shared::system_boot::PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS;

    let session_request = Request::DescribeSession {
        buffer_offset: 0,
        buffer: BUFFER,
    };
    let ref_key = journal::revision_ref_key(REVISION);
    let reference = Request::ReadRef {
        ref_key: words(ref_key),
        buffer_offset: 0,
        buffer: BUFFER,
    };
    let range = storage_budget_range_request();
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![
            response(
                session_request,
                Status::Success,
                [2000, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
                session().to_le_bytes().to_vec(),
            ),
            ref_response(ref_key, CANDIDATE, 100),
            response(range, Status::Success, [1, 1], vec![0x5a]),
            ref_response(ref_key, CANDIDATE, 100),
        ],
    );
    let end = AbsoluteDeadline::new(450, 1);
    let mut budget = ContentQueryBudget {
        end,
        remaining: PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS,
        guard: None,
    };
    for request in [session_request, reference, range, reference] {
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                10_000,
                request,
                Some(&mut budget),
                &mut |call| unsafe { fake.run(call) }
            )
            .unwrap()
            .status(),
            Status::Success
        );
    }
    assert_eq!(budget.end, end);
    assert_eq!(
        budget.remaining,
        PACKAGE_CONTENT_QUERY_MAX_STORAGE_INVOCATIONS - 4
    );
    assert_eq!(fake.waits, vec![end; 4]);
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        4
    );
    assert!(fake.responses.is_empty());
}

#[test]
fn package_query_zero_remaining_rejects_before_clock_or_custody_calls() {
    for request in [
        storage_budget_range_request(),
        Request::ReadRef {
            ref_key: words(REVISION),
            buffer_offset: 0,
            buffer: BUFFER,
        },
    ] {
        let mut fake = Fake::new(core::ptr::null_mut(), vec![]);
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: 0,
            guard: None,
        };
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                10_000,
                request,
                Some(&mut budget),
                &mut |call| unsafe { fake.run(call) }
            ),
            Err(ReadError::Capacity)
        );
        assert_eq!(budget.remaining, 0);
        assert!(fake.events.is_empty());
    }
}

#[test]
fn package_query_start_attempt_count_is_not_refunded_by_failures() {
    let request = storage_budget_range_request();
    for status in [Status::NotFound, Status::Success] {
        let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let (words, body) = if status == Status::NotFound {
            ([0, 0], vec![])
        } else {
            ([1, 0], vec![])
        };
        let mut fake = Fake::new(
            page.0.as_mut_ptr(),
            vec![response(request, status, words, body)],
        );
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: 500,
            guard: None,
        };
        let result = raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            10_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) },
        );
        if status == Status::NotFound {
            assert_eq!(result.unwrap().status(), Status::NotFound);
        } else {
            assert_eq!(
                result,
                Err(ReadError::Protocol(
                    RawStoreServiceProtocolError::NonCanonicalReply
                ))
            );
        }
        assert_eq!(budget.remaining, 499);
        assert_eq!(
            fake.events.iter().filter(|event| **event == Start).count(),
            1
        );
    }

    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut close_failure = Fake::new(
        page.0.as_mut_ptr(),
        vec![response(request, Status::Success, [1, 1], vec![0x5a])],
    );
    close_failure.fail(SnapshotClose, KernelStatus::ResourceExhausted);
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(100_000, 1),
        remaining: 500,
        guard: None,
    };
    assert!(matches!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            10_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { close_failure.run(call) }
        ),
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    ));
    assert_eq!(budget.remaining, 499);
}

fn storage_budget_ref_request() -> Request {
    Request::ReadRef {
        ref_key: words(REVISION),
        buffer_offset: 0,
        buffer: BUFFER,
    }
}

#[test]
fn package_query_raw_start_refusal_keeps_one_start_cost_and_same_logical_end() {
    let request = storage_budget_ref_request();
    let mut page = Page([0x5a; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    fake.fail(Start, KernelStatus::WouldBlock);
    let outer = AbsoluteDeadline::new(100_000, 1);
    // One refused Raw Start plus one successful Raw Start.
    let mut budget = ContentQueryBudget {
        end: outer,
        remaining: 2,
        guard: None,
    };
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            150,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) },
        )
        .unwrap()
        .status(),
        Status::Success
    );
    assert_eq!(budget.remaining, 0);
    assert_eq!(budget.end, outer);
    assert_eq!(fake.end, Some(AbsoluteDeadline::new(250, 1)));
    assert_eq!(fake.waits, vec![AbsoluteDeadline::new(250, 1)]);
    assert_eq!(
        fake.events,
        vec![
            Clock,
            Snapshot,
            Start,
            SnapshotClose,
            Yield,
            Clock,
            Snapshot,
            Start,
            SnapshotClose,
            Wait,
            Take,
            Close,
        ]
    );
    assert!(fake.active.is_none() && fake.responses.is_empty());
}

#[test]
fn package_bootstrap_waits_after_known_unstarted_start_refusal() {
    let request = storage_budget_ref_request();

    // The original one-shot helper classifies Start WouldBlock as a known refusal only after
    // descriptor Close succeeds; it does not wait or create another Invocation.
    let mut old = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    old.fail(Start, KernelStatus::WouldBlock);
    assert_eq!(
        unsafe {
            crate::boot_invocation::raw_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                shared::system_boot::PACKAGE_RAW_REQUEST_WINDOW_TICKS,
                request,
                &mut |call| old.run(call),
            )
        },
        Err(ReadError::StartRefused(KernelStatus::WouldBlock)),
    );
    assert_eq!(old.events, vec![Clock, Snapshot, Start, SnapshotClose]);
    assert!(old.active.is_none());
    assert_eq!(old.responses.len(), 1);

    // Bootstrap uses that same absolute end, sleeps to a real wake tick, then retries the
    // unstarted request. The next Start is accepted and completed normally.
    let mut retry = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    retry.fail(Start, KernelStatus::WouldBlock);
    retry.fail(Sleep, KernelStatus::DeadlineExceeded);
    let reply = unsafe {
        bootstrap_raw_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            shared::system_boot::PACKAGE_RAW_REQUEST_WINDOW_TICKS,
            request,
            &mut |call| retry.run(call),
        )
    }
    .unwrap();
    assert_eq!(reply.status(), Status::Success);
    let end = AbsoluteDeadline::new(
        100 + shared::system_boot::PACKAGE_RAW_REQUEST_WINDOW_TICKS,
        1,
    );
    assert_eq!(retry.end, Some(end));
    assert_eq!(retry.start_ends, vec![end, end]);
    assert_eq!(
        retry.sleeps,
        vec![AbsoluteDeadline::new(
            200 + shared::system_boot::PACKAGE_IDLE_SLEEP_TICKS,
            1
        )]
    );
    assert_eq!(
        retry.events,
        vec![
            Clock,
            Snapshot,
            Start,
            SnapshotClose,
            Clock,
            Sleep,
            Clock,
            Snapshot,
            Start,
            SnapshotClose,
            Wait,
            Take,
            Close
        ]
    );
    assert_eq!(
        retry.sleep_woke_at,
        Some(200 + shared::system_boot::PACKAGE_IDLE_SLEEP_TICKS)
    );
    assert!(retry.active.is_none() && retry.responses.is_empty());

    // Unknown descriptor custody after a refused Start cannot enter the retry loop.
    let mut close_unknown = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    close_unknown.fail(Start, KernelStatus::WouldBlock);
    close_unknown.fail(SnapshotClose, KernelStatus::WouldBlock);
    assert_eq!(
        unsafe {
            bootstrap_raw_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                shared::system_boot::PACKAGE_RAW_REQUEST_WINDOW_TICKS,
                request,
                &mut |call| close_unknown.run(call),
            )
        },
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    );
    assert_eq!(
        close_unknown.events,
        vec![Clock, Snapshot, Start, SnapshotClose]
    );
    assert_eq!(close_unknown.start_ends.len(), 1);
    assert!(close_unknown.sleeps.is_empty() && close_unknown.active.is_none());

    // If the same sleep is clipped to the original end, the resumed clock prevents a stale
    // descriptor or Start at/after that deadline.
    let mut clipped = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    clipped.fail(Start, KernelStatus::WouldBlock);
    clipped.fail(Sleep, KernelStatus::DeadlineExceeded);
    assert_eq!(
        unsafe {
            bootstrap_raw_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                shared::system_boot::PACKAGE_IDLE_SLEEP_TICKS,
                request,
                &mut |call| clipped.run(call),
            )
        },
        Err(ReadError::OuterDeadline(KernelStatus::DeadlineExceeded))
    );
    let clipped_end = AbsoluteDeadline::new(100 + shared::system_boot::PACKAGE_IDLE_SLEEP_TICKS, 1);
    assert_eq!(clipped.end, Some(clipped_end));
    assert_eq!(clipped.sleeps, vec![clipped_end]);
    assert_eq!(
        clipped.events,
        vec![Clock, Snapshot, Start, SnapshotClose, Clock, Sleep, Clock]
    );
    assert_eq!(clipped.start_ends, vec![clipped_end]);
    assert_eq!(clipped.responses.len(), 1);
    assert!(clipped.active.is_none());

    // Once Start is accepted, terminal WouldBlock is an unknown result, not an admission retry.
    let mut accepted = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    accepted.fail(Wait, KernelStatus::WouldBlock);
    assert_eq!(
        unsafe {
            bootstrap_raw_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                shared::system_boot::PACKAGE_RAW_REQUEST_WINDOW_TICKS,
                request,
                &mut |call| accepted.run(call),
            )
        },
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    );
    assert_eq!(
        accepted.events,
        vec![Clock, Snapshot, Start, SnapshotClose, Wait, Close]
    );
    assert_eq!(accepted.start_ends.len(), 1);
    assert!(accepted.sleeps.is_empty() && accepted.active.is_none());
}

#[test]
fn package_query_raw_fourth_attempt_success_counts_each_actual_start() {
    let request = storage_budget_range_request();
    let mut page = Page([0x5a; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![response(request, Status::Success, [1, 1], vec![0x7a])],
    );
    for _ in 0..3 {
        fake.fail(Start, KernelStatus::WouldBlock);
    }
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(100_000, 1),
        remaining: 4,
        guard: None,
    };
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            1_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) },
        )
        .unwrap()
        .inline_words(),
        [1, 1]
    );
    assert_eq!(budget.remaining, 0);
    assert_eq!(fake.end, Some(AbsoluteDeadline::new(1_100, 1)));
    assert_eq!(fake.waits, vec![AbsoluteDeadline::new(1_100, 1)]);
    for (event, count) in [
        (Start, 4),
        (SnapshotClose, 4),
        (Yield, 3),
        (Take, 1),
        (Close, 1),
    ] {
        assert_eq!(fake.events.iter().filter(|e| **e == event).count(), count);
    }
    assert!(fake.active.is_none() && fake.responses.is_empty());
}

#[test]
fn package_query_raw_four_refusals_have_no_invocation_or_tail_yield() {
    let request = storage_budget_ref_request();
    let mut page = Page([0x5a; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let mut fake = Fake::new(
        page.0.as_mut_ptr(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    for _ in 0..4 {
        fake.fail(Start, KernelStatus::WouldBlock);
    }
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(100_000, 1),
        remaining: 4,
        guard: None,
    };
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            1_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) },
        ),
        Err(ReadError::StartRefused(KernelStatus::WouldBlock))
    );
    assert_eq!(budget.remaining, 0);
    for (event, count) in [(Start, 4), (SnapshotClose, 4), (Yield, 3), (Clock, 4)] {
        assert_eq!(fake.events.iter().filter(|e| **e == event).count(), count);
    }
    assert_eq!(fake.events.last(), Some(&SnapshotClose));
    assert!(!fake
        .events
        .iter()
        .any(|e| matches!(e, Wait | Take | Close | Cancel)));
    assert!(fake.active.is_none());
    assert_eq!(fake.responses.len(), 1);
    assert!(page.0.iter().all(|b| *b == 0x5a));
}

#[test]
fn package_query_raw_retry_capacity_stops_before_yield_clock_or_custody() {
    let request = storage_budget_ref_request();
    let mut fake = Fake::new(
        core::ptr::null_mut(),
        vec![ref_response(REVISION, CANDIDATE, 100)],
    );
    fake.fail(Start, KernelStatus::WouldBlock);
    let mut budget = ContentQueryBudget {
        end: AbsoluteDeadline::new(100_000, 1),
        remaining: 1,
        guard: None,
    };
    assert_eq!(
        raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            1_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe { fake.run(call) },
        ),
        Err(ReadError::Capacity)
    );
    assert_eq!(budget.remaining, 0);
    assert_eq!(fake.events, vec![Clock, Snapshot, Start, SnapshotClose]);
    assert!(fake.active.is_none());
}

#[test]
fn package_query_raw_retry_clock_does_not_reset_end_or_epoch() {
    for (retry_clock, error) in [
        ([250, 1, 1], KernelStatus::DeadlineExceeded),
        ([200, 2, 1], KernelStatus::ClockEpochMismatch),
    ] {
        let request = storage_budget_ref_request();
        let mut fake = Fake::new(
            core::ptr::null_mut(),
            vec![ref_response(REVISION, CANDIDATE, 100)],
        );
        fake.fail(Start, KernelStatus::WouldBlock);
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: 2,
            guard: None,
        };
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                150,
                request,
                Some(&mut budget),
                &mut |call| unsafe {
                    let result = fake.run(call)?;
                    Ok(
                        if call == TrapCall::clock_now(CLOCK).unwrap() && fake.clocks == 2 {
                            KernelCallSuccess { words: retry_clock }
                        } else {
                            result
                        },
                    )
                },
            ),
            Err(ReadError::OuterDeadline(error))
        );
        assert_eq!(budget.remaining, 1);
        assert_eq!(
            fake.events,
            vec![Clock, Snapshot, Start, SnapshotClose, Yield, Clock]
        );
        assert_eq!(fake.end, Some(AbsoluteDeadline::new(250, 1)));
        assert!(fake.active.is_none());
    }
}

#[test]
fn package_query_raw_start_close_or_yield_uncertainty_stops_retry() {
    for (event, noncanonical) in [
        (SnapshotClose, false),
        (Yield, false),
        (Yield, true),
        (Clock, false),
    ] {
        let request = storage_budget_ref_request();
        let mut fake = Fake::new(
            core::ptr::null_mut(),
            vec![ref_response(REVISION, CANDIDATE, 100)],
        );
        fake.fail(Start, KernelStatus::WouldBlock);
        if !noncanonical {
            fake.fail(event, KernelStatus::ResourceExhausted);
        }
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: 2,
            guard: None,
        };
        let result = raw_query_call(
            PROCESS,
            CLOCK,
            ENDPOINT,
            1_000,
            request,
            Some(&mut budget),
            &mut |call| unsafe {
                let result = fake.run(call)?;
                Ok(if noncanonical && call == TrapCall::yield_now() {
                    KernelCallSuccess { words: [1, 0, 0] }
                } else {
                    result
                })
            },
        );
        assert_eq!(
            result,
            Err(ReadError::Kernel(
                if event == SnapshotClose || noncanonical {
                    KernelCallError::NonCanonicalSuccess
                } else {
                    KernelCallError::Kernel(KernelStatus::ResourceExhausted)
                }
            ))
        );
        assert_eq!(budget.remaining, 1);
        assert_eq!(fake.events.iter().filter(|e| **e == Start).count(), 1);
        assert_eq!(fake.events.last(), Some(&event));
        assert!(fake.active.is_none());
    }
}

#[test]
fn package_query_raw_retries_neither_other_start_refusals_nor_terminal_wouldblock() {
    for (event, status, expected) in [
        (
            Start,
            KernelStatus::ResourceExhausted,
            ReadError::StartRefused(KernelStatus::ResourceExhausted),
        ),
        (
            Wait,
            KernelStatus::WouldBlock,
            ReadError::Kernel(KernelCallError::NonCanonicalSuccess),
        ),
        (
            Close,
            KernelStatus::WouldBlock,
            ReadError::Kernel(KernelCallError::NonCanonicalSuccess),
        ),
    ] {
        let request = storage_budget_ref_request();
        let mut fake = Fake::new(
            core::ptr::null_mut(),
            vec![ref_response(REVISION, CANDIDATE, 100)],
        );
        fake.fail(event, status);
        let mut budget = ContentQueryBudget {
            end: AbsoluteDeadline::new(100_000, 1),
            remaining: 2,
            guard: None,
        };
        assert_eq!(
            raw_query_call(
                PROCESS,
                CLOCK,
                ENDPOINT,
                1_000,
                request,
                Some(&mut budget),
                &mut |call| unsafe { fake.run(call) },
            ),
            Err(expected)
        );
        assert_eq!(budget.remaining, 1);
        assert_eq!(fake.events.iter().filter(|e| **e == Start).count(), 1);
        assert!(!fake.events.contains(&Yield));
    }
}
