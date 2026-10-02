//! Native assembler pre-Ready scripts with test-only typed handles.
extern crate std;

use super::*;
use crate::package_catalog;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::bootstrap_preparation::{self as preparation, PreparationRecord, HEADER_BYTES};
use shared::identity_service as identity;
use shared::kernel_abi::*;
use shared::package_catalog_service as receipt;
use shared::raw_store::{
    RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreEndpointRequest as RawRequest, RawStoreProviderStatus,
    RawStoreRefObservation, RawStoreSessionObservation, RAW_STORE_REF_OBSERVATION_BYTES,
    RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use std::{collections::VecDeque, vec, vec::Vec};

const STORE: [u8; 32] = package_catalog::tests::STORE;
const HEAD_SEQUENCE: u64 = 1000;
const ANCHOR: u64 = 2000;
const PUT_OP: u64 = ANCHOR + 1;
const COMMIT_ANCHOR: u64 = ANCHOR + 1;
const CAS_OP: u64 = COMMIT_ANCHOR + 1;

fn catalog_buffer() -> RawHandle {
    RawHandle::new(30, 1, HandleType::Buffer).unwrap()
}
fn identity_buffer() -> RawHandle {
    RawHandle::new(31, 1, HandleType::Buffer).unwrap()
}
fn raw_buffer() -> RawHandle {
    RawHandle::new(32, 1, HandleType::Buffer).unwrap()
}
fn snapshot() -> RawHandle {
    RawHandle::new(20, 1, HandleType::Buffer).unwrap()
}
fn invocation() -> RawHandle {
    RawHandle::new(21, 1, HandleType::Invocation).unwrap()
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

fn raw_envelope(
    status: RawStoreProviderStatus,
    inline_words: [u64; 2],
) -> InvocationResultEnvelope {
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

fn identity_envelope(status: identity::Status, bytes: u64) -> InvocationResultEnvelope {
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

fn catalog_envelope(status: receipt::Status, words: [u64; 2]) -> InvocationResultEnvelope {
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
        STORE,
        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_MINIMUM_CAPACITY_BYTES,
        RAW_STORE_PAGE_BYTES as u64,
        ANCHOR,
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

fn empty_identity() -> Vec<u8> {
    let mut output = vec![0; identity::OBSERVATION_HEADER_BYTES];
    let written = identity::Observation {
        store_id: STORE,
        head: None,
        sequence: 0,
        created_users: 0,
        entry: None,
    }
    .encode(&mut output)
    .unwrap();
    output.truncate(written);
    output
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Identity,
    Catalog,
    Raw,
}

struct Response {
    kind: Kind,
    raw: Option<RawRequest>,
    catalog: Option<receipt::Request>,
    envelope: InvocationResultEnvelope,
    body: Vec<u8>,
}

fn identity_ok() -> Response {
    let body = empty_identity();
    Response {
        kind: Kind::Identity,
        raw: None,
        catalog: None,
        envelope: identity_envelope(identity::Status::Success, body.len() as u64),
        body,
    }
}

fn identity_unavailable() -> Response {
    Response {
        kind: Kind::Identity,
        raw: None,
        catalog: None,
        envelope: identity_envelope(identity::Status::Unavailable, 0),
        body: vec![],
    }
}

fn catalog_range(_expected: CatalogBinding, bytes: &[u8]) -> Response {
    let request = receipt::Request::ReadCatalogRange {
        catalog_offset: 0,
        requested_bytes: bytes.len() as u64,
        buffer_offset: 0,
        buffer: catalog_buffer(),
    };
    Response {
        kind: Kind::Catalog,
        raw: None,
        catalog: Some(request),
        envelope: catalog_envelope(
            receipt::Status::Success,
            [bytes.len() as u64, bytes.len() as u64],
        ),
        body: bytes.to_vec(),
    }
}

fn catalog_description(expected: CatalogBinding, bytes: &[u8]) -> Response {
    let verified = package_catalog::verify_published_catalog(
        expected,
        STORE,
        bytes,
        package_catalog::tests::observed_published_ref,
    )
    .unwrap();
    let mut body = vec![0; receipt::MAX_OBSERVATION_BYTES];
    let n = package_catalog::encode_catalog_observation(expected, &verified, &mut body).unwrap();
    body.truncate(n);
    Response {
        kind: Kind::Catalog,
        raw: None,
        catalog: Some(receipt::Request::DescribeCatalog {
            buffer_offset: 0,
            buffer: catalog_buffer(),
        }),
        envelope: catalog_envelope(receipt::Status::Success, [n as u64, 0]),
        body,
    }
}

fn raw_response(
    request: RawRequest,
    status: RawStoreProviderStatus,
    words: [u64; 2],
    body: Vec<u8>,
) -> Response {
    Response {
        kind: Kind::Raw,
        raw: Some(request),
        catalog: None,
        envelope: raw_envelope(status, words),
        body,
    }
}

fn session_response() -> Response {
    raw_response(
        RawRequest::DescribeSession {
            buffer_offset: 0,
            buffer: raw_buffer(),
        },
        RawStoreProviderStatus::Success,
        [ANCHOR, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
        session().to_le_bytes().to_vec(),
    )
}

fn missing_head() -> Response {
    raw_response(
        RawRequest::ReadRef {
            ref_key: words(preparation::head_key()),
            buffer_offset: 0,
            buffer: raw_buffer(),
        },
        RawStoreProviderStatus::NotFound,
        [0, 0],
        vec![],
    )
}

fn ref_response(id: [u8; 32], sequence: u64) -> Response {
    raw_response(
        RawRequest::ReadRef {
            ref_key: words(preparation::head_key()),
            buffer_offset: 0,
            buffer: raw_buffer(),
        },
        RawStoreProviderStatus::Success,
        [sequence, RAW_STORE_REF_OBSERVATION_BYTES as u64],
        RawStoreRefObservation::new(id, sequence)
            .unwrap()
            .to_le_bytes()
            .to_vec(),
    )
}

fn object_chunk(id: [u8; 32], offset: u64, requested: u64, total: u64, body: &[u8]) -> Response {
    raw_response(
        RawRequest::ReadObjectRange {
            object_id: words(id),
            object_offset: offset,
            requested_bytes: requested,
            buffer_offset: 0,
            buffer: raw_buffer(),
        },
        RawStoreProviderStatus::Success,
        [total, body.len() as u64],
        body.to_vec(),
    )
}

fn begin_put(id: [u8; 32], total: u64) -> Response {
    raw_response(
        RawRequest::BeginObjectPut {
            operation_id: PUT_OP,
            expected_object_id: words(id),
            total_bytes: total,
        },
        RawStoreProviderStatus::Success,
        [0, total],
        vec![],
    )
}

fn write_chunk(offset: u64, total: u64, body: &[u8]) -> Response {
    raw_response(
        RawRequest::WriteObjectChunk {
            operation_id: PUT_OP,
            object_offset: offset,
            chunk_bytes: body.len() as u64,
            buffer_offset: 0,
            buffer: raw_buffer(),
        },
        RawStoreProviderStatus::Success,
        [offset + body.len() as u64, total],
        body.to_vec(),
    )
}

fn commit_put() -> Response {
    raw_response(
        RawRequest::CommitObjectPut {
            operation_id: PUT_OP,
        },
        RawStoreProviderStatus::Success,
        [COMMIT_ANCHOR, RawStoreCommitDisposition::New as u64],
        vec![],
    )
}

fn cas(expected_id: [u8; 32], expected_seq: u64, desired: [u8; 32]) -> Response {
    raw_response(
        RawRequest::CompareExchangeRef {
            operation_id: CAS_OP,
            ref_key: words(preparation::head_key()),
            expected_object_id: words(expected_id),
            expected_ref_sequence: expected_seq,
            desired_object_id: words(desired),
        },
        RawStoreProviderStatus::Success,
        [CAS_OP, CAS_OP],
        vec![],
    )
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

struct Fake {
    identity_page: *mut u8,
    catalog_page: *mut u8,
    raw_page: *mut u8,
    responses: VecDeque<Response>,
    active: Option<Response>,
    events: Vec<Event>,
    /// Kernel-intrinsic LaunchAuthority handles observed on any decoded request. The restore
    /// path must never create or touch one; tests assert this stays zero.
    launch_authority_uses: u32,
}

impl Fake {
    fn new(
        identity_page: *mut u8,
        catalog_page: *mut u8,
        raw_page: *mut u8,
        responses: Vec<Response>,
    ) -> Self {
        Self {
            identity_page,
            catalog_page,
            raw_page,
            responses: responses.into(),
            active: None,
            events: Vec::new(),
            launch_authority_uses: 0,
        }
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
        let initial = assembler_initial_handles();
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
                Wait
            }
            DecodedKernelRequest::CapInvoke(cap) => match (cap.target, cap.control.operation()) {
                (target, CLOCK_OPERATION_NOW)
                    if target == initial[ASSEMBLER_CLOCK_SLOT as usize] =>
                {
                    Clock
                }
                (target, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER)
                    if target == initial[ASSEMBLER_PROCESS_SELF_SLOT as usize] =>
                {
                    let next = self.responses.front().unwrap();
                    let addr = cap.inline_words[0];
                    match next.kind {
                        Kind::Identity => assert_eq!(addr, self.identity_page as u64),
                        Kind::Catalog => assert_eq!(addr, self.catalog_page as u64),
                        Kind::Raw => {
                            let expected = next
                                .raw
                                .unwrap()
                                .encode_buffer_descriptor(cap.deadline)
                                .unwrap();
                            let bytes = core::slice::from_raw_parts(
                                addr as *const u8,
                                cap.inline_words[1] as usize,
                            );
                            assert_eq!(bytes, expected.as_bytes());
                        }
                    }
                    Snapshot
                }
                (target, _) if target == initial[ASSEMBLER_IDENTITY_CLIENT_SLOT as usize] => {
                    assert_eq!(self.responses.front().unwrap().kind, Kind::Identity);
                    Start
                }
                (target, _) if target == initial[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize] => {
                    let next = self.responses.front().unwrap();
                    assert_eq!(next.kind, Kind::Catalog);
                    assert_eq!(
                        call,
                        TrapCall::endpoint_invoke_start(
                            initial[ASSEMBLER_PACKAGE_CLIENT_SLOT as usize],
                            next.catalog.unwrap().operation(),
                            0,
                            [0; 2],
                            snapshot(),
                            1,
                            cap.deadline,
                        )
                        .unwrap()
                    );
                    Start
                }
                (target, _) if target == initial[ASSEMBLER_RAW_CLIENT_SLOT as usize] => {
                    let request = self.responses.front().unwrap().raw.unwrap();
                    let descriptor = if request.descriptor_word_count() != 0
                        || request.attachment_count() != 0
                    {
                        snapshot()
                    } else {
                        RawHandle::INVALID
                    };
                    assert_eq!(
                        call,
                        TrapCall::raw_store_service_invoke_start(
                            initial[ASSEMBLER_RAW_CLIENT_SLOT as usize],
                            request,
                            descriptor,
                            cap.deadline,
                        )
                        .unwrap()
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
        let words = match event {
            Clock => [100, 1, 0],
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
                match (response.kind, response.raw) {
                    (Kind::Raw, Some(RawRequest::WriteObjectChunk { chunk_bytes, .. })) => {
                        let observed =
                            core::slice::from_raw_parts(self.raw_page, chunk_bytes as usize);
                        assert_eq!(observed, response.body.as_slice());
                    }
                    (Kind::Identity, _) if !response.body.is_empty() => {
                        core::ptr::copy_nonoverlapping(
                            response.body.as_ptr(),
                            self.identity_page,
                            response.body.len(),
                        );
                    }
                    (Kind::Catalog, _) if !response.body.is_empty() => {
                        core::ptr::copy_nonoverlapping(
                            response.body.as_ptr(),
                            self.catalog_page,
                            response.body.len(),
                        );
                    }
                    (Kind::Raw, _) if !response.body.is_empty() => {
                        core::ptr::copy_nonoverlapping(
                            response.body.as_ptr(),
                            self.raw_page,
                            response.body.len(),
                        );
                    }
                    _ => {}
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
#[repr(align(4096))]
struct CatalogPage([u8; receipt::WINDOW_BYTES]);

fn expected_binding() -> (CatalogBinding, Vec<u8>) {
    let bytes = package_catalog::tests::catalog_bytes();
    let parsed = Catalog::parse(&bytes).unwrap();
    (CatalogBinding::for_catalog(STORE, &parsed).unwrap(), bytes)
}

fn encoded_record(binding: CatalogBinding, catalog: &[u8]) -> Vec<u8> {
    let mut output = vec![0; HEADER_BYTES + catalog.len()];
    let n = preparation::encode(binding, catalog, &mut output).unwrap();
    output.truncate(n);
    output
}

fn prepare(
    expected: CatalogBinding,
    destination: &mut [u8],
    identity: *mut u8,
    catalog: *mut u8,
    raw: *mut u8,
    fake: &mut Fake,
) -> Result<PersistedPreparation, Error> {
    unsafe {
        prepare_with(
            expected,
            catalog_buffer(),
            catalog,
            identity_buffer(),
            identity,
            raw_buffer(),
            raw,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

#[test]
fn empty_head_reads_catalog_then_puts_and_cas() {
    let (expected, catalog) = expected_binding();
    let record = encoded_record(expected, &catalog);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut identity = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut catalog_page = CatalogPage([0; receipt::WINDOW_BYTES]);
    let mut raw = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut dest = vec![0xa5; MAX_BYTES];
    let mut fake = Fake::new(
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        vec![
            identity_ok(),
            session_response(),
            missing_head(),
            catalog_description(expected, &catalog),
            catalog_range(expected, &catalog),
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write_chunk(0, record.len() as u64, &record),
            commit_put(),
            cas([0; 32], 0, id),
        ],
    );
    let persisted = prepare(
        expected,
        &mut dest,
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        &mut fake,
    )
    .unwrap();
    assert_eq!(persisted.object_id, id);
    assert_eq!(persisted.ref_sequence, CAS_OP);
    assert!(fake.responses.is_empty());
    // The restore path mints no LaunchAuthority: no kernel-intrinsic launch object
    // is created or exercised while recovering and persisting the preparation.
    assert_eq!(fake.launch_authority_uses, 0);
}

#[test]
fn matching_head_reuses_without_object_put() {
    let (expected, catalog) = expected_binding();
    let record = encoded_record(expected, &catalog);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut identity = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut catalog_page = CatalogPage([0; receipt::WINDOW_BYTES]);
    let mut raw = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut dest = vec![0xa5; MAX_BYTES];
    let mut fake = Fake::new(
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        vec![
            identity_ok(),
            session_response(),
            ref_response(id, HEAD_SEQUENCE),
            object_chunk(
                id,
                0,
                RAW_STORE_PAGE_BYTES as u64,
                record.len() as u64,
                &record,
            ),
            catalog_description(expected, &catalog),
            catalog_range(expected, &catalog),
            session_response(),
            ref_response(id, HEAD_SEQUENCE),
        ],
    );
    let persisted = prepare(
        expected,
        &mut dest,
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        &mut fake,
    )
    .unwrap();
    assert_eq!(
        persisted,
        PersistedPreparation {
            object_id: id,
            ref_sequence: HEAD_SEQUENCE
        }
    );
    assert!(fake.responses.is_empty());
    // Reusing the persisted head must not touch a LaunchAuthority either.
    assert_eq!(fake.launch_authority_uses, 0);
}

#[test]
fn identity_unavailable_stops_before_recover() {
    let (expected, _) = expected_binding();
    let mut identity = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut catalog_page = CatalogPage([0; receipt::WINDOW_BYTES]);
    let mut raw = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut dest = vec![0xa5; MAX_BYTES];
    let mut fake = Fake::new(
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        vec![identity_unavailable()],
    );
    assert!(matches!(
        prepare(
            expected,
            &mut dest,
            identity.0.as_mut_ptr(),
            catalog_page.0.as_mut_ptr(),
            raw.0.as_mut_ptr(),
            &mut fake
        ),
        Err(Error::Identity(assembler_identity::Error::Provider(
            identity::Status::Unavailable
        )))
    ));
    assert!(dest.iter().all(|&b| b == 0xa5));
    assert!(fake.responses.is_empty());
}

#[test]
fn short_destination_stops_before_any_trap() {
    let (expected, _) = expected_binding();
    let mut dest = vec![0xa5; MAX_BYTES - 1];
    let mut events = Vec::new();
    assert_eq!(
        unsafe {
            prepare_with(
                expected,
                catalog_buffer(),
                4096 as *mut u8,
                identity_buffer(),
                8192 as *mut u8,
                raw_buffer(),
                12288 as *mut u8,
                &mut dest,
                &mut |_| {
                    events.push("trap");
                    Ok(KernelCallSuccess { words: [0; 3] })
                },
            )
        },
        Err(Error::Input)
    );
    assert!(events.is_empty());
}

#[test]
fn catalog_unavailable_or_mismatched_receipt_cannot_reach_persistence() {
    let (expected, catalog) = expected_binding();
    for case in 0..4 {
        let mut identity = Page([0; RAW_STORE_PAGE_BYTES]);
        let mut catalog_page = CatalogPage([0; receipt::WINDOW_BYTES]);
        let mut raw = Page([0; RAW_STORE_PAGE_BYTES]);
        let mut dest = vec![0xa5; MAX_BYTES];
        let mut description = catalog_description(expected, &catalog);
        let mut responses = vec![identity_ok(), session_response(), missing_head()];
        let expected_error = match case {
            0 => {
                description.envelope = catalog_envelope(receipt::Status::Unavailable, [0, 0]);
                assembler_catalog::Error::Provider(receipt::Status::Unavailable)
            }
            1 => {
                description.body[80] ^= 1;
                assembler_catalog::Error::Protocol(receipt::Error::Binding)
            }
            2 => {
                // Well-formed receipt with the right header but the wrong exact revision.
                description.body[receipt::OBSERVATION_HEADER_BYTES] ^= 1;
                assembler_catalog::Error::Protocol(receipt::Error::Binding)
            }
            _ => {
                // The same revision twice is wire-valid but not this one-node catalog.
                let mut observation =
                    receipt::Observation::parse(expected, &description.body).unwrap();
                observation.node_count = 2;
                observation.nodes[1] = observation.nodes[0];
                description.body.resize(receipt::MAX_OBSERVATION_BYTES, 0);
                let n = observation.encode(&mut description.body).unwrap();
                description.body.truncate(n);
                description.envelope = catalog_envelope(receipt::Status::Success, [n as u64, 0]);
                assembler_catalog::Error::Protocol(receipt::Error::Binding)
            }
        };
        responses.push(description);
        if case >= 2 {
            responses.push(catalog_range(expected, &catalog));
        }
        let mut fake = Fake::new(
            identity.0.as_mut_ptr(),
            catalog_page.0.as_mut_ptr(),
            raw.0.as_mut_ptr(),
            responses,
        );
        assert_eq!(
            prepare(
                expected,
                &mut dest,
                identity.0.as_mut_ptr(),
                catalog_page.0.as_mut_ptr(),
                raw.0.as_mut_ptr(),
                &mut fake,
            ),
            Err(Error::Catalog(expected_error)),
            "case {case}"
        );
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
    }
}

#[test]
fn newly_present_head_cannot_replace_the_verified_absence() {
    let (expected, catalog) = expected_binding();
    let record = encoded_record(expected, &catalog);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut identity = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut catalog_page = CatalogPage([0; receipt::WINDOW_BYTES]);
    let mut raw = Page([0; RAW_STORE_PAGE_BYTES]);
    let mut dest = vec![0xa5; MAX_BYTES];
    let mut fake = Fake::new(
        identity.0.as_mut_ptr(),
        catalog_page.0.as_mut_ptr(),
        raw.0.as_mut_ptr(),
        vec![
            identity_ok(),
            session_response(),
            missing_head(),
            catalog_description(expected, &catalog),
            catalog_range(expected, &catalog),
            session_response(),
            ref_response(id, HEAD_SEQUENCE),
        ],
    );
    assert_eq!(
        prepare(
            expected,
            &mut dest,
            identity.0.as_mut_ptr(),
            catalog_page.0.as_mut_ptr(),
            raw.0.as_mut_ptr(),
            &mut fake
        ),
        Err(Error::Persist(assembler_raw::Error::HeadChanged))
    );
    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
}
