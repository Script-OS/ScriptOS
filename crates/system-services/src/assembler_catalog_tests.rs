//! Typed DescribeCatalog scripts with test-only handles. No assembler Entry or selector claim.
extern crate std;

use super::*;
use crate::package_catalog;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::kernel_abi::*;
use shared::package_catalog_service as receipt;
use std::{collections::VecDeque, vec, vec::Vec};

const PROCESS: RawHandle = RawHandle::new(71, 1, HandleType::Process).unwrap();
const CLOCK: RawHandle = RawHandle::new(72, 1, HandleType::Clock).unwrap();
const ENDPOINT: RawHandle = RawHandle::new(73, 1, HandleType::Endpoint).unwrap();
const BUFFER: RawHandle = RawHandle::new(74, 1, HandleType::Buffer).unwrap();
const SNAPSHOT: RawHandle = RawHandle::new(75, 1, HandleType::Buffer).unwrap();
const INVOCATION: RawHandle = RawHandle::new(76, 1, HandleType::Invocation).unwrap();

fn envelope(status: receipt::Status, bytes: u64) -> InvocationResultEnvelope {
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

fn request() -> receipt::Request {
    receipt::Request::DescribeCatalog {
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
    request: receipt::Request,
    envelope: InvocationResultEnvelope,
    body: Vec<u8>,
}

struct Fake {
    owner: *mut u8,
    expected: receipt::Request,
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
        Self::with_request(owner, request(), responses)
    }
    fn with_request(owner: *mut u8, expected: receipt::Request, responses: Vec<Response>) -> Self {
        Self {
            owner,
            expected,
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
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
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
                    self.expected = self.responses.front().unwrap().request;
                    let mut encoded = [0; receipt::MAX_DESCRIPTOR_BYTES];
                    let n = self
                        .expected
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
                    assert_eq!(
                        call,
                        TrapCall::endpoint_invoke_start(
                            ENDPOINT,
                            self.expected.operation(),
                            0,
                            [0; 2],
                            SNAPSHOT,
                            1,
                            self.snapshot_end.unwrap(),
                        )
                        .unwrap()
                    );
                    assert!(
                        core::slice::from_raw_parts(self.owner, WINDOW_BYTES)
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
struct Page([u8; WINDOW_BYTES]);

fn receipt_bytes() -> (CatalogBinding, Vec<u8>) {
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
    let mut output = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let written =
        package_catalog::encode_catalog_observation(expected, &verified, &mut output).unwrap();
    output.truncate(written);
    (expected, output)
}

fn describe(
    expected: CatalogBinding,
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<Observation, Error> {
    unsafe {
        describe_catalog_with(
            expected,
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
    let (expected, body) = receipt_bytes();
    let mut page = Page([0; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    assert_eq!(
        describe(expected, core::ptr::null_mut(), &mut fake),
        Err(Error::Body)
    );
    assert!(fake.events.is_empty());
    let mut fake = Fake::new(1 as *mut u8, vec![]);
    assert_eq!(
        describe(expected, 1 as *mut u8, &mut fake),
        Err(Error::Body)
    );
    assert!(fake.events.is_empty());
    let mut events = Vec::new();
    let result = unsafe {
        describe_catalog_with(
            expected,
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
fn authorized_success_is_rebound_to_the_independent_expected_binding() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body: body.clone(),
        }],
    );
    let observation = describe(expected, owner, &mut fake).unwrap();
    assert_eq!(observation.store_id, expected.store_id());
    assert_eq!(observation.object_id, expected.object_id());
    assert_eq!(observation.commitment, expected.commitment());
    assert_eq!(observation.byte_length, expected.byte_length());
    assert_eq!(observation.node_count, 1);
    assert_eq!(fake.events.len(), 7);
    let other = CatalogBinding::for_catalog(
        [0x66; 32],
        &Catalog::parse(&package_catalog::tests::catalog_bytes()).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    assert_eq!(
        describe(other, owner, &mut fake),
        Err(Error::Protocol(receipt::Error::Binding))
    );
}

#[test]
fn unavailable_is_not_success_even_when_the_window_holds_a_receipt() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Unavailable, 0),
            body,
        }],
    );
    assert_eq!(
        describe(expected, owner, &mut fake),
        Err(Error::Provider(receipt::Status::Unavailable))
    );
    assert_eq!(fake.events.len(), 7);
}

#[test]
fn not_authorized_does_not_parse_the_owner_window() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::NotAuthorized, 0),
            body,
        }],
    );
    assert_eq!(
        describe(expected, owner, &mut fake),
        Err(Error::Provider(receipt::Status::NotAuthorized))
    );
}

#[test]
fn timeout_reaps_the_same_invocation_and_does_not_parse_the_owner() {
    let (expected, body) = receipt_bytes();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: request(),
            envelope: envelope(receipt::Status::Success, body.len() as u64),
            body,
        }],
    );
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    assert_eq!(
        describe(expected, owner, &mut fake),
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

fn range_request(offset: u64, requested: u64) -> receipt::Request {
    receipt::Request::ReadCatalogRange {
        catalog_offset: offset,
        requested_bytes: requested,
        buffer_offset: 0,
        buffer: BUFFER,
    }
}

fn range_response(request: receipt::Request, total: u64, body: Vec<u8>) -> Response {
    let mut envelope = envelope(receipt::Status::Success, total);
    envelope.inline_words = [total, body.len() as u64];
    Response {
        request,
        envelope,
        body,
    }
}

fn read_range(
    expected: CatalogBinding,
    destination: &mut [u8],
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<usize, Error> {
    unsafe {
        read_catalog_range_with(
            expected,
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
fn catalog_range_copies_the_bound_object_through_the_owner_window() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len() + 8];
    let mut fake = Fake::new(
        owner,
        vec![range_response(
            range_request(0, bytes.len() as u64),
            bytes.len() as u64,
            bytes.clone(),
        )],
    );
    assert_eq!(
        read_range(expected, &mut dest, owner, &mut fake).unwrap(),
        bytes.len()
    );
    assert_eq!(&dest[..bytes.len()], bytes);
    assert!(dest[bytes.len()..].iter().all(|&b| b == 0xa5));
}

#[test]
fn catalog_range_unavailable_is_not_an_empty_catalog() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut page = Page([0xa5; WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; bytes.len()];
    let mut fake = Fake::new(
        owner,
        vec![Response {
            request: range_request(0, bytes.len() as u64),
            envelope: envelope(receipt::Status::Unavailable, 0),
            body: vec![],
        }],
    );
    assert_eq!(
        read_range(expected, &mut dest, owner, &mut fake),
        Err(Error::Provider(receipt::Status::Unavailable))
    );
    assert!(dest.iter().all(|&b| b == 0xa5));
}

#[test]
fn short_destination_or_unaligned_owner_stops_before_any_trap() {
    let bytes = package_catalog::tests::catalog_bytes();
    let expected = CatalogBinding::for_catalog(
        package_catalog::tests::STORE,
        &Catalog::parse(&bytes).unwrap(),
    )
    .unwrap();
    let mut dest = vec![0xa5; bytes.len() - 1];
    let mut events = Vec::new();
    assert_eq!(
        unsafe {
            read_catalog_range_with(
                expected,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                4096 as *mut u8,
                12345,
                &mut dest,
                &mut |_| {
                    events.push("trap");
                    Ok(KernelCallSuccess { words: [0; 3] })
                },
            )
        },
        Err(Error::Body)
    );
    assert!(events.is_empty());
    assert!(dest.iter().all(|&b| b == 0xa5));
}
