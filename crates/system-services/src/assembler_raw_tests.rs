//! Native assembler domain-4 reader scripts with test-only typed handles.
extern crate std;

use super::*;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::bootstrap_preparation::{self as preparation, PreparationRecord, HEADER_BYTES};
use shared::kernel_abi::*;
use shared::raw_store::{
    RAW_STORE_MINIMUM_CAPACITY_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreProviderStatus as Status, RawStoreRefObservation,
    RawStoreServiceReply, RAW_STORE_REF_OBSERVATION_BYTES,
};
use shared::{
    boot_native_source::BootNativeSourceSelection,
    native_action::{DeploymentRealm, NativeActionReference},
    resource_policy::ResourceLimits,
    startup_abi::EntryContractId,
};
use std::{collections::VecDeque, format, vec, vec::Vec};

#[test]
fn initial_blueprint_uses_the_original_raw_window_and_exact_object_ids() {
    use shared::blueprint_selection::{encode_configuration, SelectionRecord, SELECTION_BYTES};
    use shared::native_action::NativeTargetReference;

    let assembly_id = [0x10; 32];
    let source_id = [0x20; 32];
    let target = NativeTargetReference {
        assembly_object_id: assembly_id,
        action: NativeActionReference {
            source_object_id: source_id,
            realm: DeploymentRealm::System,
            name: "loader",
        },
    };
    let mut configuration = vec![0; 1024];
    let length = encode_configuration(
        1,
        2,
        target,
        &[assembly_id, source_id],
        b"graph",
        &mut configuration,
    )
    .unwrap();
    configuration.truncate(length);
    let configuration_id = shared::raw_store::raw_store_object_id(&configuration);
    let selection = SelectionRecord {
        store_id: STORE,
        workspace_id: 1,
        next_configuration_object_id: configuration_id,
        last_usable_object_id: None,
    };
    let mut selection_bytes = [0; SELECTION_BYTES];
    selection.encode_into(&mut selection_bytes).unwrap();
    let selection_id = shared::raw_store::raw_store_object_id(&selection_bytes);
    let locator = shared::startup_abi::InitialBlueprintSelectionObjectId::new(selection_id).unwrap();
    let responses = vec![
        session_response(),
        object_chunk(selection_id, 0, SELECTION_BYTES as u64, SELECTION_BYTES as u64, &selection_bytes),
        object_chunk(configuration_id, 0, 1024, length as u64, &configuration),
    ];
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, responses);
    fake.fail(Start, KernelStatus::WouldBlock);
    let mut scratch = vec![0; 1024];
    let initial = unsafe {
        read_initial_blueprint_with(
            STORE,
            1,
            locator,
            buffer(),
            owner,
            &mut scratch,
            |_| true,
            &mut |call| fake.run(call),
        )
    }
    .unwrap();
    assert_eq!(initial.selection, selection);
    assert_eq!(initial.configuration.as_bytes(), configuration);
    assert!(fake.responses.is_empty() && fake.active.is_none());
    assert_eq!(fake.events.iter().filter(|&&event| event == Sleep).count(), 1);
    assert_eq!(fake.events.iter().filter(|&&event| event == Start).count(), 4);
    assert_eq!(fake.events.iter().filter(|&&event| event == Snapshot).count(), 4);
    assert_eq!(fake.events.iter().filter(|&&event| event == SnapshotClose).count(), 4);
    assert_eq!(fake.events.iter().filter(|&&event| event == Take).count(), 3);
    assert_eq!(fake.events.iter().filter(|&&event| event == Close).count(), 3);
}

#[test]
fn initial_blueprint_rejects_wrong_session_before_reading_the_locator() {
    let locator = shared::startup_abi::InitialBlueprintSelectionObjectId::new([0x33; 32]).unwrap();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, vec![session_response()]);
    let mut scratch = vec![0; 1024];
    let result = unsafe {
        read_initial_blueprint_with(
            [0x44; 32],
            1,
            locator,
            buffer(),
            owner,
            &mut scratch,
            |_| true,
            &mut |call| fake.run(call),
        )
    };
    assert!(matches!(result, Err(assembler_blueprint::Error::Input)));
    assert!(fake.responses.is_empty() && fake.active.is_none());
}

#[test]
fn assembly_complete_publication_requires_mm_clear_and_final_clock() {
    for failure in 0..5 {
        let (selection, candidate, responses, published) = assembly::tests::publication_script();
        let responses = responses
            .into_iter()
            .map(|(request, reply, body)| {
                response(request, reply.status(), reply.inline_words(), body)
            })
            .collect();
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut fake = Fake::new(owner, responses);
        let mut scratch = vec![0; shared::package_record::MAX_BYTES];
        let mut bindings = vec![];
        let mut final_clocks = 0;
        let end = AbsoluteDeadline {
            ticks: 100 + ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            clock_epoch: 1,
            reserved: 0,
        };
        let result = unsafe {
            assembly::persist_with(
                STORE,
                selection,
                &candidate,
                buffer(),
                owner,
                &mut scratch,
                32,
                &mut |deadline| {
                    bindings.push(deadline);
                    if deadline.is_none() && failure == 1 {
                        Err(KernelCallError::Kernel(KernelStatus::WrongState))
                    } else {
                        Ok(())
                    }
                },
                &mut |call| {
                    let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                    if let DecodedKernelRequest::CapInvoke(cap) = decoded {
                        let handles = assembler_initial_handles();
                        if cap.target == handles[ASSEMBLER_RAW_CLIENT_SLOT as usize] {
                            assert_eq!(cap.deadline, end);
                        }
                        if cap.target == handles[ASSEMBLER_CLOCK_SLOT as usize]
                            && cap.control.operation() == CLOCK_OPERATION_NOW
                            && fake.responses.is_empty()
                            && fake.active.is_none()
                        {
                            final_clocks += 1;
                            if failure == 4 {
                                return Err(KernelCallError::Kernel(KernelStatus::WrongState));
                            }
                            return Ok(KernelCallSuccess {
                                words: [
                                    if failure == 2 { end.ticks } else { 100 },
                                    if failure == 3 { 2 } else { 1 },
                                    0,
                                ],
                            });
                        }
                    }
                    fake.run(call)
                },
            )
        };
        let expected = match failure {
            0 => Ok(published),
            1 => Err(assembly::Error::Memory(KernelCallError::Kernel(
                KernelStatus::WrongState,
            ))),
            2 | 3 => Err(assembly::Error::Raw(ReadError::OuterDeadline(
                if failure == 2 {
                    KernelStatus::DeadlineExceeded
                } else {
                    KernelStatus::ClockEpochMismatch
                },
            ))),
            4 => Err(assembly::Error::Raw(ReadError::Kernel(
                KernelCallError::Kernel(KernelStatus::WrongState),
            ))),
            _ => unreachable!(),
        };
        assert_eq!(result, expected, "failure {failure}");
        assert_eq!(bindings, [Some(end), None]);
        assert!(fake.responses.is_empty() && fake.active.is_none());
        assert_eq!(final_clocks, usize::from(failure != 1));
    }
}

#[test]
fn assembly_outer_expiry_starts_no_raw_call_and_clears_original_mm_binding() {
    let (selection, candidate) = assembly::tests::candidate();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, vec![session_response()]);
    let mut scratch = vec![0; shared::package_record::MAX_BYTES];
    let mut clocks = 0;
    let mut bindings = vec![];
    let result = unsafe {
        assembly::persist_with(
            STORE,
            selection,
            &candidate,
            buffer(),
            owner,
            &mut scratch,
            32,
            &mut |end| {
                bindings.push(end);
                Ok(())
            },
            &mut |call| {
                let decoded = decode_request(call.call() as u64, call.words()).unwrap();
                if matches!(decoded, DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == assembler_initial_handles()[ASSEMBLER_CLOCK_SLOT as usize]
                        && cap.control.operation() == CLOCK_OPERATION_NOW)
                {
                    clocks += 1;
                    return Ok(KernelCallSuccess {
                        words: [
                            if clocks == 1 {
                                100
                            } else {
                                100 + ASSEMBLER_RAW_REQUEST_WINDOW_TICKS
                            },
                            1,
                            0,
                        ],
                    });
                }
                fake.run(call)
            },
        )
    };
    assert_eq!(
        result,
        Err(assembly::Error::Raw(ReadError::OuterDeadline(
            KernelStatus::DeadlineExceeded
        )))
    );
    assert!(fake.events.is_empty());
    assert_eq!(fake.responses.len(), 1);
    assert_eq!(bindings.len(), 2);
    assert!(bindings[0].is_some());
    assert_eq!(bindings[1], None);
}

#[test]
fn assembly_unknown_close_stops_before_observing_session_or_any_head() {
    let (selection, candidate) = assembly::tests::candidate();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, vec![session_response()]);
    fake.fail(Close, KernelStatus::WrongState);
    let mut scratch = vec![0; shared::package_record::MAX_BYTES];
    let mut bindings = vec![];
    let result = unsafe {
        assembly::persist_with(
            STORE,
            selection,
            &candidate,
            buffer(),
            owner,
            &mut scratch,
            32,
            &mut |end| {
                bindings.push(end);
                Ok(())
            },
            &mut |call| fake.run(call),
        )
    };
    assert_eq!(
        result,
        Err(assembly::Error::Raw(ReadError::Kernel(
            KernelCallError::NonCanonicalSuccess
        )))
    );
    assert_eq!(fake.events.iter().filter(|&&e| e == Start).count(), 1);
    assert_eq!(bindings.len(), 2);
    assert_eq!(bindings[1], None);
}

const STORE: [u8; 32] = [0x55; 32];
const HEAD_SEQUENCE: u64 = 1000;
const ANCHOR: u64 = 2000;

fn buffer() -> RawHandle {
    RawHandle::new(30, 1, HandleType::Buffer).unwrap()
}
fn snapshot() -> RawHandle {
    RawHandle::new(20, 1, HandleType::Buffer).unwrap()
}
fn invocation() -> RawHandle {
    RawHandle::new(21, 1, HandleType::Invocation).unwrap()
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
fn session_response() -> Response {
    response(
        Request::DescribeSession {
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::Success,
        [ANCHOR, RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
        session().to_le_bytes().to_vec(),
    )
}
fn ref_response(key: [u8; 32], id: [u8; 32], sequence: u64) -> Response {
    response(
        Request::ReadRef {
            ref_key: words(key),
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::Success,
        [sequence, RAW_STORE_REF_OBSERVATION_BYTES as u64],
        RawStoreRefObservation::new(id, sequence)
            .unwrap()
            .to_le_bytes()
            .to_vec(),
    )
}
fn object_chunk(id: [u8; 32], offset: u64, requested: u64, total: u64, body: &[u8]) -> Response {
    response(
        Request::ReadObjectRange {
            object_id: words(id),
            object_offset: offset,
            requested_bytes: requested,
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::Success,
        [total, body.len() as u64],
        body.to_vec(),
    )
}

fn source_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

fn boot_source() -> (BootNativeSourceSelection, Vec<u8>) {
    let limits = ResourceLimits {
        period_ns: 1_000,
        cpu_time_ns: 1_000,
        io_bytes: 0,
        virtual_pages: 8,
        preserve_pages: 8,
        resident_pages: 8,
        io_queue_entries: 0,
        processes: 1,
        threads: 1,
        handle_entries: 2,
        inbound_invocations: 0,
    };
    let owner = shared::workspace_policy::WorkspacePolicy {
        workspace: 1,
        isolation: shared::workspace_policy::WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: ResourceLimits {
            virtual_pages: 16,
            preserve_pages: 16,
            resident_pages: 16,
            ..limits
        },
    };
    let mut bytes = vec![0x6d; RAW_STORE_PAGE_BYTES * 2 + 37];
    bytes[..8].copy_from_slice(b"SOSWSEL2");
    owner.encode_into(&mut bytes[8..]).unwrap();
    let selection = BootNativeSourceSelection::new(
        owner,
        1,
        shared::raw_store::RawStoreDomainId::new(4).unwrap(),
        bytes.len() as u64,
        NativeActionReference {
            source_object_id: source_id(&bytes),
            realm: DeploymentRealm::System,
            name: "run",
        },
        EntryContractId::new([0x61; 16]).unwrap(),
        limits,
        [0x66; 32],
    )
    .unwrap();
    (selection, bytes)
}

fn source_responses(
    selection: BootNativeSourceSelection,
    object: &[u8],
    reported_total: u64,
) -> Vec<Response> {
    let object_id = selection.action().source_object_id;
    let mut responses = vec![
        session_response(),
        ref_response(selection.retention_ref_key(), object_id, HEAD_SEQUENCE),
    ];
    let mut offset = 0usize;
    while offset < object.len() {
        let chunk = core::cmp::min(RAW_STORE_PAGE_BYTES, object.len() - offset);
        responses.push(object_chunk(
            object_id,
            offset as u64,
            chunk as u64,
            reported_total,
            &object[offset..offset + chunk],
        ));
        offset += chunk;
    }
    responses
}

unsafe fn read_source(
    expected_store: [u8; 32],
    selection: BootNativeSourceSelection,
    destination: &mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<(), ReadError> {
    unsafe {
        read_boot_source_with(
            expected_store,
            selection,
            buffer(),
            owner,
            destination,
            &mut |call| fake.run(call),
        )
    }
}

fn golden_catalog() -> Vec<u8> {
    let mut bytes = Vec::from(*b"SOSBCAT1");
    bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
    bytes.extend_from_slice(&42u32.to_le_bytes());
    bytes.extend_from_slice(&146u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
    bytes.extend_from_slice(b"run");
    bytes.extend_from_slice(&[0; 61]);
    bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
    bytes.extend_from_slice(&[7; 32]);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

fn encoded_record(store: [u8; 32], catalog: &[u8]) -> (CatalogBinding, Vec<u8>) {
    let parsed = Catalog::parse(catalog).unwrap();
    let binding = CatalogBinding::for_catalog(store, &parsed).unwrap();
    let mut output = vec![0; HEADER_BYTES + catalog.len()];
    let n = preparation::encode(binding, catalog, &mut output).unwrap();
    output.truncate(n);
    (binding, output)
}

fn small_record() -> (CatalogBinding, Vec<u8>) {
    encoded_record(STORE, &golden_catalog())
}

fn large_catalog() -> Vec<u8> {
    let golden = golden_catalog();
    let count = shared::bootstrap_catalog::MAX_ACTIONS;
    let mut forest = Vec::from((count as u16).to_le_bytes());
    forest.extend_from_slice(&vec![0; count * 2]);
    forest.extend_from_slice(&golden[108..]);
    let names: Vec<_> = (0..count).map(|i| format!("a{i:02}")).collect();
    let actions: Vec<_> = names
        .iter()
        .map(|name| shared::bootstrap_catalog::Action {
            name,
            entry: 0,
            executable: 0,
        })
        .collect();
    let mut output = vec![0; shared::bootstrap_catalog::MAX_BYTES];
    let n = shared::bootstrap_catalog::encode(&actions, &forest, &mut output).unwrap();
    output.truncate(n);
    output
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Clock,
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
    faults: VecDeque<(Option<Request>, Event, KernelCallError)>,
    events: Vec<Event>,
}
impl Fake {
    fn new(owner: *mut u8, responses: Vec<Response>) -> Self {
        Self {
            owner,
            responses: responses.into(),
            active: None,
            faults: VecDeque::new(),
            events: Vec::new(),
        }
    }
    fn fail(&mut self, event: Event, status: KernelStatus) {
        self.faults
            .push_back((None, event, KernelCallError::Kernel(status)));
    }
    fn fail_request(&mut self, request: Request, event: Event, status: KernelStatus) {
        self.faults
            .push_back((Some(request), event, KernelCallError::Kernel(status)));
    }
    unsafe fn run(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
        let decoded = decode_request(call.call() as u64, call.words()).unwrap();
        let initial = assembler_initial_handles();
        let event = match decoded {
            DecodedKernelRequest::WaitControl(wait) => {
                if matches!(wait.arguments, WaitArguments::Many {
                    spec_count: 0,
                    spec_buffer,
                } if spec_buffer == RawHandle::INVALID) {
                    Sleep
                } else {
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
                    Snapshot
                }
                (target, _) if target == initial[ASSEMBLER_RAW_CLIENT_SLOT as usize] => {
                    let request = self.responses.front().unwrap().request;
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
        if self.faults.front().is_some_and(|(request, next, _)| {
            *next == event
                && request.is_none_or(|request| {
                    self.active
                        .as_ref()
                        .is_some_and(|response| response.request == request)
                })
        }) {
            return Err(self.faults.pop_front().unwrap().2);
        }
        if event == Sleep {
            return Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded));
        }
        let words = match event {
            Clock => [100, 1, 10_000_000],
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
                match response.request {
                    Request::WriteObjectChunk { chunk_bytes, .. } => {
                        assert!(!self.owner.is_null());
                        let observed =
                            core::slice::from_raw_parts(self.owner, chunk_bytes as usize);
                        assert_eq!(observed, response.body.as_slice());
                    }
                    _ if !response.body.is_empty() => {
                        assert!(!self.owner.is_null());
                        core::ptr::copy_nonoverlapping(
                            response.body.as_ptr(),
                            self.owner,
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
            Sleep => unreachable!(),
        };
        Ok(KernelCallSuccess { words })
    }
}

#[repr(align(4096))]
struct Page([u8; RAW_STORE_PAGE_BYTES]);

fn recover<'a>(
    expected_store: [u8; 32],
    destination: &'a mut [u8],
    owner: *const u8,
    fake: &mut Fake,
) -> Result<Option<RecoveredPreparation<'a>>, Error<ReadError>> {
    unsafe {
        recover_with(expected_store, buffer(), owner, destination, &mut |call| {
            fake.run(call)
        })
    }
}

#[test]
fn empty_head_is_verified_absence_and_does_not_read_objects() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = [0xa5; HEADER_BYTES];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            response(
                Request::ReadRef {
                    ref_key: words(preparation::head_key()),
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ),
        ],
    );
    assert!(recover(STORE, &mut dest, owner, &mut fake)
        .unwrap()
        .is_none());
    assert!(dest.iter().all(|&b| b == 0xa5));
    assert_eq!(fake.events.len(), 14);
    assert!(fake.responses.is_empty());
}

#[test]
fn recover_sleeps_only_after_a_proven_unstarted_raw_call() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = [0xa5; HEADER_BYTES];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            response(
                Request::ReadRef {
                    ref_key: words(preparation::head_key()),
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ),
        ],
    );
    fake.fail(Start, KernelStatus::WouldBlock);
    assert!(recover(STORE, &mut dest, owner, &mut fake).unwrap().is_none());
    assert_eq!(fake.events[..6], [Clock, Snapshot, Start, SnapshotClose, Clock, Sleep]);
    assert_eq!(fake.events.iter().filter(|&&event| event == Start).count(), 3);
    assert!(fake.responses.is_empty());
}

#[test]
fn present_head_recovers_the_named_record_through_the_owner_window() {
    let (binding, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; record.len() + 8];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), id, HEAD_SEQUENCE),
            object_chunk(id, 0, dest.len() as u64, record.len() as u64, &record),
        ],
    );
    let recovered = recover(STORE, &mut dest, owner, &mut fake)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.object_id, id);
    assert_eq!(recovered.ref_sequence, HEAD_SEQUENCE);
    assert_eq!(recovered.record.binding(), binding);
    assert_eq!(recovered.record.as_bytes(), record);
    assert!(dest[record.len()..].iter().all(|&b| b == 0xa5));
}

#[test]
fn record_larger_than_the_owner_page_is_copied_in_order() {
    let catalog = large_catalog();
    let (binding, record) = encoded_record(STORE, &catalog);
    assert!(record.len() > RAW_STORE_PAGE_BYTES);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; record.len()];
    let first = &record[..RAW_STORE_PAGE_BYTES];
    let rest = &record[RAW_STORE_PAGE_BYTES..];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), id, HEAD_SEQUENCE),
            object_chunk(
                id,
                0,
                RAW_STORE_PAGE_BYTES as u64,
                record.len() as u64,
                first,
            ),
            object_chunk(
                id,
                RAW_STORE_PAGE_BYTES as u64,
                rest.len() as u64,
                record.len() as u64,
                rest,
            ),
        ],
    );
    let recovered = recover(STORE, &mut dest, owner, &mut fake)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.record.binding(), binding);
    assert_eq!(dest, record);
    assert_eq!(fake.events.len(), 28);
}

#[test]
fn source_and_missing_object_are_not_absence() {
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = [0xa5; HEADER_BYTES];
    let mut fake = Fake::new(owner, vec![session_response()]);
    fake.fail(Wait, KernelStatus::DeadlineExceeded);
    assert!(matches!(
        recover(STORE, &mut dest, owner, &mut fake),
        Err(Error::Source(ReadError::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        ))))
    ));
    assert!(dest.iter().all(|&b| b == 0xa5));

    let id = [0x11; 32];
    let mut dest = [0xa5; HEADER_BYTES];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), id, HEAD_SEQUENCE),
            response(
                Request::ReadObjectRange {
                    object_id: words(id),
                    object_offset: 0,
                    requested_bytes: HEADER_BYTES as u64,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                Status::NotFound,
                [0, 0],
                vec![],
            ),
        ],
    );
    assert!(matches!(
        recover(STORE, &mut dest, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::NotFound)))
    ));
}

#[test]
fn unaligned_or_null_owner_stops_before_any_trap() {
    let mut dest = [0xa5; HEADER_BYTES];
    let mut events = Vec::new();
    assert!(matches!(
        unsafe {
            recover_with(STORE, buffer(), core::ptr::null(), &mut dest, &mut |_| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0; 3] })
            })
        },
        Err(Error::Source(ReadError::Body))
    ));
    assert!(matches!(
        unsafe {
            recover_with(STORE, buffer(), 1 as *const u8, &mut dest, &mut |_| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0; 3] })
            })
        },
        Err(Error::Source(ReadError::Body))
    ));
    assert!(events.is_empty());
}

#[test]
fn expected_store_mismatch_is_input_and_does_not_read_the_object() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut dest = vec![0xa5; record.len()];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), id, HEAD_SEQUENCE),
        ],
    );
    assert_eq!(
        recover([0x66; 32], &mut dest, owner, &mut fake).map(|_| ()),
        Err(Error::Input)
    );
    assert!(dest.iter().all(|&b| b == 0xa5));
    assert!(fake.responses.is_empty());
}

fn persist(
    expected_store: [u8; 32],
    expected_head: Option<([u8; 32], u64)>,
    record: &[u8],
    owner: *mut u8,
    fake: &mut Fake,
) -> Result<PersistedPreparation, Error<ReadError>> {
    unsafe {
        persist_with(
            expected_store,
            expected_head,
            record,
            buffer(),
            owner,
            &mut |call| fake.run(call),
        )
    }
}

fn missing_head() -> Response {
    response(
        Request::ReadRef {
            ref_key: words(preparation::head_key()),
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::NotFound,
        [0, 0],
        vec![],
    )
}

const PUT_OP: u64 = ANCHOR + 1;
const COMMIT_ANCHOR: u64 = ANCHOR + 1;
const CAS_OP: u64 = COMMIT_ANCHOR + 1;

fn begin_put(id: [u8; 32], total: u64) -> Response {
    response(
        Request::BeginObjectPut {
            operation_id: PUT_OP,
            expected_object_id: words(id),
            total_bytes: total,
        },
        Status::Success,
        [0, total],
        vec![],
    )
}

fn write_chunk(offset: u64, total: u64, body: &[u8]) -> Response {
    response(
        Request::WriteObjectChunk {
            operation_id: PUT_OP,
            object_offset: offset,
            chunk_bytes: body.len() as u64,
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::Success,
        [offset + body.len() as u64, total],
        body.to_vec(),
    )
}

fn commit_put(disposition: RawStoreCommitDisposition) -> Response {
    response(
        Request::CommitObjectPut {
            operation_id: PUT_OP,
        },
        Status::Success,
        [COMMIT_ANCHOR, disposition as u64],
        vec![],
    )
}

fn cas(expected_id: [u8; 32], expected_seq: u64, desired: [u8; 32], new_seq: u64) -> Response {
    response(
        Request::CompareExchangeRef {
            operation_id: CAS_OP,
            ref_key: words(preparation::head_key()),
            expected_object_id: words(expected_id),
            expected_ref_sequence: expected_seq,
            desired_object_id: words(desired),
        },
        Status::Success,
        [new_seq, new_seq],
        vec![],
    )
}

fn abort_put() -> Response {
    response(
        Request::AbortObjectPut {
            operation_id: PUT_OP,
        },
        Status::Success,
        [0, 0],
        vec![],
    )
}

#[test]
fn persist_absent_head_puts_then_cas_from_zero() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write_chunk(0, record.len() as u64, &record),
            commit_put(RawStoreCommitDisposition::New),
            cas([0; 32], 0, id, CAS_OP),
        ],
    );
    fake.fail(Start, KernelStatus::WouldBlock);
    let persisted = persist(STORE, None, &record, owner, &mut fake).unwrap();
    assert_eq!(persisted.object_id, id);
    assert_eq!(persisted.ref_sequence, CAS_OP);
    assert!(fake.responses.is_empty());
    assert_eq!(event_count(&fake, Sleep), 1);
    assert_eq!(event_count(&fake, Start), 7);
    assert_eq!(event_count(&fake, Take), 6);
    assert_eq!(event_count(&fake, SnapshotClose), event_count(&fake, Snapshot));
    assert_eq!(event_count(&fake, Close), 6);
}

#[test]
fn persist_reuses_head_that_already_names_the_same_record() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), id, HEAD_SEQUENCE),
        ],
    );
    let persisted = persist(STORE, Some((id, HEAD_SEQUENCE)), &record, owner, &mut fake).unwrap();
    assert_eq!(
        persisted,
        PersistedPreparation {
            object_id: id,
            ref_sequence: HEAD_SEQUENCE
        }
    );
    assert!(fake.responses.is_empty());
    assert_eq!(fake.events.len(), 14);
}

#[test]
fn persist_replaces_a_different_head_with_exact_cas() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let old = [0x11; 32];
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(preparation::head_key(), old, HEAD_SEQUENCE),
            begin_put(id, record.len() as u64),
            write_chunk(0, record.len() as u64, &record),
            commit_put(RawStoreCommitDisposition::Deduplicated),
            cas(old, HEAD_SEQUENCE, id, CAS_OP),
        ],
    );
    let persisted = persist(STORE, Some((old, HEAD_SEQUENCE)), &record, owner, &mut fake).unwrap();
    assert_eq!(persisted.object_id, id);
    assert_eq!(persisted.ref_sequence, CAS_OP);
}

#[test]
fn persist_pages_a_record_larger_than_the_owner_window() {
    let catalog = large_catalog();
    let (_, record) = encoded_record(STORE, &catalog);
    assert!(record.len() > RAW_STORE_PAGE_BYTES);
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let first = &record[..RAW_STORE_PAGE_BYTES];
    let rest = &record[RAW_STORE_PAGE_BYTES..];
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write_chunk(0, record.len() as u64, first),
            write_chunk(RAW_STORE_PAGE_BYTES as u64, record.len() as u64, rest),
            commit_put(RawStoreCommitDisposition::New),
            cas([0; 32], 0, id, CAS_OP),
        ],
    );
    assert_eq!(
        persist(STORE, None, &record, owner, &mut fake)
            .unwrap()
            .object_id,
        id
    );
}

#[test]
fn persist_write_failure_aborts_and_is_not_an_empty_domain() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            response(
                Request::WriteObjectChunk {
                    operation_id: PUT_OP,
                    object_offset: 0,
                    chunk_bytes: record.len() as u64,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                Status::Unavailable,
                [0, 0],
                record.clone(),
            ),
            abort_put(),
        ],
    );
    assert!(matches!(
        persist(STORE, None, &record, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::Unavailable)))
    ));
    assert!(fake.responses.is_empty());
}

#[test]
fn persist_write_rejected_after_begin_aborts_and_reports_write_status() {
    // §435 guest replay (asmkill on emu-fix433): BeginObjectPut succeeds, the
    // WriteObjectChunk reply envelope carries Provider(InvalidRequest) — the provider-side
    // rights expectation rejected the custody-matched Read|Write window — so the client
    // aborts the volatile put and reports the WRITE status. AbortObjectPut succeeds as
    // VolatileAborted and no CommitObjectPut or CompareExchangeRef is ever issued.
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            response(
                Request::WriteObjectChunk {
                    operation_id: PUT_OP,
                    object_offset: 0,
                    chunk_bytes: record.len() as u64,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                Status::InvalidRequest,
                [0, 0],
                record.clone(),
            ),
            abort_put(),
        ],
    );
    assert!(matches!(
        persist(STORE, None, &record, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::InvalidRequest)))
    ));
    assert!(fake.responses.is_empty());
    // DescribeSession, ReadRef, Begin, Write and Abort are the only service invokes; the
    // Fake panics on any unscripted Start, so this also pins the absent Commit/CAS.
    assert_eq!(
        fake.events.iter().filter(|event| **event == Start).count(),
        5
    );
}

#[test]
fn persist_cas_conflict_is_not_an_empty_domain() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write_chunk(0, record.len() as u64, &record),
            commit_put(RawStoreCommitDisposition::New),
            response(
                Request::CompareExchangeRef {
                    operation_id: CAS_OP,
                    ref_key: words(preparation::head_key()),
                    expected_object_id: words([0; 32]),
                    expected_ref_sequence: 0,
                    desired_object_id: words(id),
                },
                Status::Conflict,
                [0, 0],
                vec![],
            ),
        ],
    );
    assert!(matches!(
        persist(STORE, None, &record, owner, &mut fake),
        Err(Error::Source(ReadError::Provider(Status::Conflict)))
    ));
    assert!(fake.responses.is_empty());
}

#[test]
fn persist_rejects_wrong_store_before_any_trap() {
    let catalog = golden_catalog();
    let (_, record) = encoded_record([0x66; 32], &catalog);
    let mut events = Vec::new();
    assert_eq!(
        unsafe {
            persist_with(STORE, None, &record, buffer(), 4096 as *mut u8, &mut |_| {
                events.push("trap");
                Ok(KernelCallSuccess { words: [0; 3] })
            })
        }
        .map(|_| ()),
        Err(Error::Input)
    );
    assert!(events.is_empty());
}

#[test]
fn persist_unaligned_owner_stops_before_any_trap() {
    let (_, record) = small_record();
    let mut events = Vec::new();
    assert!(matches!(
        unsafe {
            persist_with(
                STORE,
                None,
                &record,
                buffer(),
                core::ptr::null_mut(),
                &mut |_| {
                    events.push("trap");
                    Ok(KernelCallSuccess { words: [0; 3] })
                },
            )
        },
        Err(Error::Source(ReadError::Body))
    ));
    assert!(events.is_empty());
}

#[test]
fn persist_rejects_head_changes_before_reuse_or_any_mutation() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let old = [0x11; 32];
    for (expected, observed) in [
        (None, Some((id, HEAD_SEQUENCE))),
        (Some((old, HEAD_SEQUENCE)), None),
        (Some((old, HEAD_SEQUENCE)), Some((id, HEAD_SEQUENCE))),
        (Some((id, HEAD_SEQUENCE)), Some((id, HEAD_SEQUENCE + 1))),
    ] {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let observed = match observed {
            None => missing_head(),
            Some((id, sequence)) => ref_response(preparation::head_key(), id, sequence),
        };
        let mut fake = Fake::new(owner, vec![session_response(), observed]);
        assert_eq!(
            persist(STORE, expected, &record, owner, &mut fake),
            Err(Error::HeadChanged)
        );
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
        assert_eq!(fake.events.len(), 14);
    }
}

fn event_count(fake: &Fake, expected: Event) -> usize {
    fake.events
        .iter()
        .filter(|&&event| event == expected)
        .count()
}

#[test]
fn boot_source_reads_exact_retained_object_in_owner_page_chunks() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len() + 11];
    let mut fake = Fake::new(
        owner,
        source_responses(selection, &source, source.len() as u64),
    );

    unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) }.unwrap();

    assert_eq!(&destination[..source.len()], source.as_slice());
    assert!(destination[source.len()..].iter().all(|&byte| byte == 0xa5));
    assert!(fake.responses.is_empty());
    assert_eq!(
        event_count(&fake, Start),
        2 + source.len().div_ceil(RAW_STORE_PAGE_BYTES)
    );
    assert_eq!(event_count(&fake, Take), event_count(&fake, Start));
}

#[test]
fn boot_source_retries_a_proven_unstarted_call_and_reads_the_same_source() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len() + 11];
    let mut fake = Fake::new(
        owner,
        source_responses(selection, &source, source.len() as u64),
    );
    fake.fail(Start, KernelStatus::WouldBlock);

    unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) }.unwrap();

    assert_eq!(&destination[..source.len()], source.as_slice());
    assert!(destination[source.len()..].iter().all(|&byte| byte == 0xa5));
    assert!(fake.responses.is_empty());
    assert_eq!(event_count(&fake, Sleep), 1);
    assert_eq!(
        event_count(&fake, Start),
        3 + source.len().div_ceil(RAW_STORE_PAGE_BYTES)
    );
    assert_eq!(
        event_count(&fake, SnapshotClose),
        event_count(&fake, Start)
    );
    assert_eq!(event_count(&fake, Take), event_count(&fake, Start) - 1);
}

#[test]
fn boot_source_does_not_retry_when_snapshot_close_is_unknown_after_would_block() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len()];
    let mut fake = Fake::new(
        owner,
        source_responses(selection, &source, source.len() as u64),
    );
    fake.fail(Start, KernelStatus::WouldBlock);
    fake.fail(SnapshotClose, KernelStatus::InvalidHandle);

    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) },
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    );
    assert_eq!(event_count(&fake, Sleep), 0);
    assert_eq!(event_count(&fake, Start), 1);
    assert_eq!(event_count(&fake, SnapshotClose), 1);
    assert_eq!(event_count(&fake, Take), 0);
    assert_eq!(fake.responses.len(), 1 + 1 + source.len().div_ceil(RAW_STORE_PAGE_BYTES));
    assert!(destination.iter().all(|&byte| byte == 0xa5));
}

#[test]
fn boot_source_rejects_a_different_full_owner_after_an_exact_retained_object_read() {
    let (base, source) = boot_source();
    let selection = BootNativeSourceSelection::new(
        shared::workspace_policy::WorkspacePolicy {
            assembler_deployment: "another-assembler",
            ..base.owner_policy()
        },
        base.workspace_generation(),
        base.domain(),
        base.source_bytes(),
        base.action(),
        base.entry_contract(),
        base.limits(),
        [0x66; 32],
    )
    .unwrap();
    // ObjectId, retention Ref and all range replies remain exact. Only the independent
    // expected owner differs, so byte authentication cannot stand in for owner matching.
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len()];
    let mut fake = Fake::new(
        owner,
        source_responses(selection, &source, source.len() as u64),
    );
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) },
        Err(ReadError::Body)
    );
    assert!(fake.responses.is_empty());
    assert_eq!(
        event_count(&fake, Start),
        2 + source.len().div_ceil(RAW_STORE_PAGE_BYTES)
    );
    assert_eq!(event_count(&fake, Take), event_count(&fake, Start));
}

#[test]
fn boot_source_rejects_wrong_store_and_invalid_retention_before_object_reads() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len()];
    let mut wrong_store = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(
                selection.retention_ref_key(),
                selection.action().source_object_id,
                HEAD_SEQUENCE,
            ),
        ],
    );
    assert_eq!(
        unsafe {
            read_source(
                [0x66; 32],
                selection,
                &mut destination,
                owner,
                &mut wrong_store,
            )
        },
        Err(ReadError::Body)
    );
    assert_eq!(wrong_store.responses.len(), 1);
    assert_eq!(event_count(&wrong_store, Start), 1);
    assert_eq!(destination, vec![0xa5; source.len()]);

    let missing = response(
        Request::ReadRef {
            ref_key: words(selection.retention_ref_key()),
            buffer_offset: 0,
            buffer: buffer(),
        },
        Status::NotFound,
        [0, 0],
        vec![],
    );
    let mut missing_ref = Fake::new(owner, vec![session_response(), missing]);
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut missing_ref) },
        Err(ReadError::Body)
    );
    assert!(missing_ref.responses.is_empty());
    assert_eq!(event_count(&missing_ref, Start), 2);

    let mut wrong_id = selection.action().source_object_id;
    wrong_id[0] ^= 1;
    let mut wrong_ref = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(selection.retention_ref_key(), wrong_id, HEAD_SEQUENCE),
        ],
    );
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut wrong_ref) },
        Err(ReadError::Body)
    );
    assert!(wrong_ref.responses.is_empty());
    assert_eq!(event_count(&wrong_ref, Start), 2);
}

#[test]
fn boot_source_rejects_truncated_length_drift_and_replacement_bytes() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len()];

    let truncated = &source[..source.len() - 1];
    let mut fake = Fake::new(
        owner,
        source_responses(selection, truncated, truncated.len() as u64),
    );
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) },
        Err(ReadError::Body)
    );
    assert!(fake.responses.is_empty());

    let mut fake = Fake::new(
        owner,
        source_responses(selection, &source, source.len() as u64 + 1),
    );
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) },
        Err(ReadError::Body)
    );
    assert_eq!(fake.responses.len(), 2); // The oversized first observation stops before later ranges.

    let mut replacement = source.clone();
    replacement[17] ^= 1;
    let mut fake = Fake::new(
        owner,
        source_responses(selection, &replacement, replacement.len() as u64),
    );
    assert_eq!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut fake) },
        Err(ReadError::Body)
    );
    assert!(fake.responses.is_empty());
}

#[test]
fn boot_source_terminal_and_custody_failures_do_not_read_or_continue_from_owner_page() {
    let (selection, source) = boot_source();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut destination = vec![0xa5; source.len()];

    let mut terminal = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(
                selection.retention_ref_key(),
                selection.action().source_object_id,
                HEAD_SEQUENCE,
            ),
        ],
    );
    terminal.fail(Wait, KernelStatus::InvalidHandle);
    assert!(matches!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut terminal) },
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    ));
    assert_eq!(event_count(&terminal, Start), 1);
    assert_eq!(event_count(&terminal, Take), 0);
    assert!(terminal.events.contains(&Close));
    assert_eq!(terminal.responses.len(), 1);
    assert!(page.0.iter().all(|&byte| byte == 0));
    assert!(destination.iter().all(|&byte| byte == 0xa5));

    let mut custody = Fake::new(
        owner,
        vec![
            session_response(),
            ref_response(
                selection.retention_ref_key(),
                selection.action().source_object_id,
                HEAD_SEQUENCE,
            ),
        ],
    );
    custody.fail(SnapshotClose, KernelStatus::InvalidHandle);
    assert!(matches!(
        unsafe { read_source(STORE, selection, &mut destination, owner, &mut custody) },
        Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess))
    ));
    assert_eq!(event_count(&custody, Start), 1);
    assert_eq!(event_count(&custody, Take), 1);
    assert_eq!(event_count(&custody, Close), 1);
    assert_eq!(custody.responses.len(), 1);
    assert!(destination.iter().all(|&byte| byte == 0xa5));
}

#[test]
fn unknown_mutation_effect_only_reaps_the_original_invocation() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    // Begin, Write, Commit and CAS may each complete before the caller observes a timeout.
    for target in 2..=5 {
        for fault in [Wait, SnapshotClose, Take, Close] {
            let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
            let owner = page.0.as_mut_ptr();
            let mut responses = vec![
                session_response(),
                missing_head(),
                begin_put(id, record.len() as u64),
                write_chunk(0, record.len() as u64, &record),
                commit_put(RawStoreCommitDisposition::New),
                cas([0; 32], 0, id, CAS_OP),
            ];
            let request = responses[target].request;
            if fault == SnapshotClose && request.descriptor_word_count() == 0 {
                continue;
            }
            responses.truncate(target + 1);
            let mut fake = Fake::new(owner, responses);
            let status = if fault == Wait {
                KernelStatus::DeadlineExceeded
            } else {
                KernelStatus::WrongState
            };
            fake.fail_request(request, fault, status);
            let error = if fault == Wait {
                KernelCallError::Kernel(KernelStatus::DeadlineExceeded)
            } else {
                KernelCallError::NonCanonicalSuccess
            };
            assert_eq!(
                persist(STORE, None, &record, owner, &mut fake),
                Err(Error::Source(ReadError::Kernel(error))),
                "{request:?} at {fault:?}"
            );
            assert!(fake.faults.is_empty());
            assert!(fake.responses.is_empty());
            assert_eq!(fake.events.last(), Some(&Close));
            assert_eq!(
                fake.events.iter().filter(|&&e| e == Cancel).count(),
                usize::from(fault == Wait)
            );
            if fault != Close {
                assert!(fake.active.is_none());
            }
        }
    }
}

#[test]
fn inconsistent_write_progress_cannot_abort_or_commit() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut write = write_chunk(0, record.len() as u64, &record);
    // Wire-valid monotone progress, but the provider reports a different stream length.
    write.envelope.inline_words[1] += 1;
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write,
        ],
    );
    assert_eq!(
        persist(STORE, None, &record, owner, &mut fake),
        Err(Error::Source(ReadError::Body))
    );
    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
}

#[test]
fn known_write_rejection_followed_by_unknown_abort_reports_the_cleanup_failure() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut write = write_chunk(0, record.len() as u64, &record);
    write.envelope = envelope(Status::Unavailable, [0, 0]);
    let abort = abort_put();
    let abort_request = abort.request;
    let mut fake = Fake::new(
        owner,
        vec![
            session_response(),
            missing_head(),
            begin_put(id, record.len() as u64),
            write,
            abort,
        ],
    );
    fake.fail_request(abort_request, Wait, KernelStatus::DeadlineExceeded);
    assert_eq!(
        persist(STORE, None, &record, owner, &mut fake),
        Err(Error::Source(ReadError::Kernel(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
        ))))
    );
    assert!(fake.responses.is_empty());
    assert!(fake.active.is_none());
}

#[test]
fn noncanonical_write_reply_cannot_trigger_another_mutation() {
    let (_, record) = small_record();
    let id = PreparationRecord::parse(&record).unwrap().raw_object_id();
    for transport_failure in [false, true] {
        let mut page = Page([0; RAW_STORE_PAGE_BYTES]);
        let owner = page.0.as_mut_ptr();
        let mut write = write_chunk(0, record.len() as u64, &record);
        if transport_failure {
            write.envelope.transport_status = KernelStatus::Cancelled;
            write.envelope.inline_words = [0, 0];
        } else {
            write.envelope.provider_status = u32::MAX;
        }
        let mut fake = Fake::new(
            owner,
            vec![
                session_response(),
                missing_head(),
                begin_put(id, record.len() as u64),
                write,
            ],
        );
        assert!(matches!(
            persist(STORE, None, &record, owner, &mut fake),
            Err(Error::Source(ReadError::Protocol(_)))
        ));
        assert!(fake.responses.is_empty());
        assert!(fake.active.is_none());
    }
}

#[cfg(all(feature = "c4-memory-import", feature = "package-verification"))]
mod completion_consume_tests {
use super::*;

#[derive(Clone, Copy)]
enum CompletionPmPending {
    Fetch,
    Confirm { sequence: u64, outcome: u64 },
}

fn completion_record_for_consume() -> [u8; shared::completion_record::COMPLETION_RECORD_BYTES] {
    use shared::completion_record::*;
    let process = CompletionObjectIdentity { kind: HandleType::Process, slot: 4, generation: 9 };
    let identity = CompletionExitIdentity { process, exit: 77 };
    let record = CompletionRecordObservation {
        identity,
        termination: CompletionTermination {
            identity, cause: CompletionCause::ExitDeclared, actor: CompletionActor::Kernel,
            status: 0, lifecycle_epoch: 3, address_space: Some((2, 3)), context: None,
            attachment_count: 0, attachments: [None; COMPLETION_ATTACHMENT_SLOTS],
        },
        finalized: CompletionFinalized { identity, threads_released: 1, handles_closed: 0 },
        handle_table_closure: CompletionHandleClosure {
            identity, pre_close_snapshot: [0; 32], post_close_snapshot: [0; 32], closed_handle_count: 0,
        },
        address_space_closure: CompletionAddressSpaceClosure {
            identity, lifecycle_epoch: 3, address_space: (2, 3), previous_generation: 1,
            outcome: CompletionAddressSpaceOutcome::Retired, asid: 0, root_index: 0,
            root_generation: 1, root_gpa: 0, target_harts: 0, closure_digest: [0; 32],
            initial_layout_seal_digest: [0; 32], page_set_digest: [0; 32],
            disposition_digest: [0; 32], vm_leaf_digest: [0; 32], resident_detach_digest: [0; 32],
            scrubbed_digest: [0; 32], leaf_count: 0, unique_page_count: 0, scrub_page_count: 0,
            retained_page_count: 0, remaining_attachment_count: 0, remaining_owner_count: 0,
            details: CompletionAddressSpaceDetails::Published {
                historic_owner: (1, 1), pending_count: 0, thread_set_digest: [0; 32],
                current_view_count: 0, current_view_digest: [0; 32], release_digest: [0; 32],
            },
        },
        ipc_closure: None, device_closure: None,
    };
    let mut bytes = [0; COMPLETION_RECORD_BYTES];
    record.encode_into(&mut bytes).unwrap();
    bytes
}

fn completion_not_found_ref(key: [u8; 32]) -> Response {
    response(Request::ReadRef { ref_key: words(key), buffer_offset: 0, buffer: buffer() },
        Status::NotFound, [0, 0], vec![])
}

fn completion_cas(key: [u8; 32], operation_id: u64, desired: [u8; 32], next: u64) -> Response {
    response(Request::CompareExchangeRef {
        operation_id, ref_key: words(key), expected_object_id: words([0; 32]),
        expected_ref_sequence: 0, desired_object_id: words(desired),
    }, Status::Success, [next, next], vec![])
}

fn completion_hold(call: TrapCall, error: KernelCallError) -> core::convert::Infallible {
    std::panic::panic_any(HeldCompletionCall { call, error })
}

#[derive(Debug)]
struct HeldCompletionCall { call: TrapCall, error: KernelCallError }

fn run_completion_consume_script(fail_first_raw_take: bool) -> bool {
    use shared::completion_record::{
        CompletionHistoryHeader, CompletionHistoryView, COMPLETION_HISTORY_BYTES,
    };
    use shared::kernel_abi::{BUFFER_OPERATION_READ_CONTROL, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER};
    use shared::process_service::{self as pm, FETCH_COMPLETION, CONFIRM_COMPLETION};

    const PM_SEQUENCE: u64 = 55;
    const BOOT_GENERATION: u64 = 7;
    const PM_OUTCOME: u64 = 0;
    let body = completion_record_for_consume();
    let ack = ProcessCompletionAckOutcome::Acknowledged;
    let history = CompletionHistoryHeader::new(STORE, None, BOOT_GENERATION, PM_SEQUENCE, ack).unwrap();
    let view = CompletionHistoryView::new(history, &body).unwrap();
    let mut frame = [0; COMPLETION_HISTORY_BYTES];
    view.encode_into(&mut frame).unwrap();
    let object_id = shared::raw_store::raw_store_object_id(&frame);
    let object_bytes = frame.to_vec();
    let frame_len = object_bytes.len() as u64;

    // The production order is: session/head preflight, ObjectPut, retention Ref, Head CAS.
    // Operation ids advance from the authenticated RawStore anchor after each confirmed result.
    let raw_responses = vec![
        session_response(),
        completion_not_found_ref(crate::assembler_completion::history_head_key()),
        begin_put(object_id, frame_len),
        write_chunk(0, frame_len, &object_bytes),
        commit_put(RawStoreCommitDisposition::New),
        completion_not_found_ref(crate::assembler_completion::history_retention_key(object_id)),
        completion_cas(crate::assembler_completion::history_retention_key(object_id), ANCHOR + 2, object_id, ANCHOR + 2),
        completion_cas(crate::assembler_completion::history_head_key(), ANCHOR + 3, object_id, ANCHOR + 3),
    ];
    let mut raw_page = Page([0; RAW_STORE_PAGE_BYTES]);
    let owner = raw_page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, raw_responses);
    let mut scratch = crate::assembler_completion::CompletionScratchPage::new();
    let pm_buffer = RawHandle::new(31, 1, HandleType::Buffer).unwrap();
    let pm_descriptor = RawHandle::new(32, 1, HandleType::Buffer).unwrap();
    let mut pending_pm = None;
    let mut active_offset = None;
    let mut fetched_offsets = Vec::new();
    let mut raw_starts = Vec::new();
    let mut confirm_count = 0usize;
    let mut confirm_descriptor_ok = false;
    let expected_digest = *blake3::hash(&body).as_bytes();
    let expected_descriptor = pm::encode_confirm_completion_descriptor(
        crate::boot_invocation::raw_words(expected_digest));
    assert_eq!(expected_descriptor.len(), 64);

    if fail_first_raw_take {
        fake.fail(Event::Take, KernelStatus::WrongState);
    }
    let mut execute = |call: TrapCall| unsafe {
            let decoded = decode_request(call.call() as u64, call.words()).unwrap();
            if let DecodedKernelRequest::CapInvoke(cap) = decoded {
                let pm_endpoint = assembler_pm_start_handle();
                if cap.target == pm_endpoint && cap.control.operation() == FETCH_COMPLETION {
                    assert_eq!(cap.control.inline_count(), 2);
                    assert_eq!(cap.control.attachment_count(), 0);
                    assert_eq!(cap.descriptor, RawHandle::INVALID);
                    let sequence = cap.inline_words[0];
                    let offset = cap.inline_words[1];
                    assert!(matches!(offset, 0 | 480 | 960));
                    assert_eq!(sequence, if offset == 0 { 0 } else { PM_SEQUENCE });
                    assert!(pending_pm.is_none());
                    fetched_offsets.push(offset);
                    active_offset = Some(offset);
                    pending_pm = Some(CompletionPmPending::Fetch);
                    return Ok(KernelCallSuccess { words: [invocation().raw(), 0, 0] });
                }
                if cap.target == pm_endpoint && cap.control.operation() == CONFIRM_COMPLETION {
                    assert_eq!(cap.control.inline_count(), 2);
                    assert_eq!(cap.control.attachment_count(), 0);
                    assert_eq!(cap.inline_words, [PM_SEQUENCE, PM_OUTCOME]);
                    assert_eq!(cap.descriptor, pm_descriptor);
                    assert!(confirm_descriptor_ok);
                    assert_eq!(fetched_offsets, [0, 480, 960]);
                    assert!(fake.responses.is_empty() && fake.active.is_none(),
                        "Confirm must follow all RawStore terminal/close calls");
                    assert!(matches!(raw_starts.last(), Some(Request::CompareExchangeRef { ref_key, desired_object_id, .. })
                        if *ref_key == words(crate::assembler_completion::history_head_key())
                            && *desired_object_id == words(object_id)));
                    confirm_count += 1;
                    pending_pm = Some(CompletionPmPending::Confirm { sequence: cap.inline_words[0], outcome: cap.inline_words[1] });
                    return Ok(KernelCallSuccess { words: [invocation().raw(), 0, 0] });
                }
                if cap.target == assembler_initial_handles()[ASSEMBLER_PROCESS_SELF_SLOT as usize]
                    && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
                    && cap.inline_words[1] == pm::CONFIRM_COMPLETION_DESCRIPTOR_BYTES as u64
                {
                    let bytes = core::slice::from_raw_parts(cap.inline_words[0] as *const u8, cap.inline_words[1] as usize);
                    if bytes == &expected_descriptor[..] {
                        confirm_descriptor_ok = true;
                        return Ok(KernelCallSuccess { words: [pm_descriptor.raw(), cap.inline_words[1], 0] });
                    }
                }
                if cap.target == pm_buffer && cap.control.operation() == BUFFER_OPERATION_READ_CONTROL {
                    let offset = cap.inline_words[1] >> 32;
                    let bytes = cap.inline_words[1] as u32 as usize;
                    assert_eq!(offset, 0, "each Snapshot contains one chunk starting at its own offset zero");
                    let body_offset = active_offset.unwrap();
                    assert_eq!(bytes, if body_offset == 960 { 320 } else { 480 });
                    core::ptr::copy_nonoverlapping(body.as_ptr().add(body_offset as usize), cap.inline_words[0] as *mut u8, bytes);
                    return Ok(KernelCallSuccess { words: [bytes as u64, 0, 0] });
                }
                if cap.target == pm_descriptor && cap.control.operation() == META_OPERATION_CLOSE {
                    return Ok(KernelCallSuccess { words: [0, 0, 0] });
                }
                if cap.target == pm_buffer && cap.control.operation() == META_OPERATION_CLOSE {
                    return Ok(KernelCallSuccess { words: [0, 0, 0] });
                }
                if cap.target == invocation() && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT
                    && pending_pm.is_some()
                {
                    let pending = pending_pm.unwrap();
                    let mut result = envelope(Status::Success, match pending {
                        CompletionPmPending::Fetch => {
                            assert!(active_offset.is_some());
                            [PM_SEQUENCE, PM_OUTCOME]
                        },
                        CompletionPmPending::Confirm { sequence, outcome } => [sequence, outcome],
                    });
                    if matches!(pending, CompletionPmPending::Fetch) {
                        result.result_attachment_count = 1;
                        result.delivered_attachment_count = 1;
                        result.attachments[0] = pm_buffer;
                    }
                    let output = core::slice::from_raw_parts_mut(cap.inline_words[0] as *mut u8, cap.inline_words[1] as usize);
                    let bytes = result.encode(output).unwrap();
                    return Ok(KernelCallSuccess { words: [bytes as u64, 0, 0] });
                }
                if cap.target == invocation() && cap.control.operation() == META_OPERATION_CLOSE
                    && pending_pm.is_some()
                {
                    pending_pm = None;
                    active_offset = None;
                    return Ok(KernelCallSuccess { words: [0, 0, 0] });
                }
                if cap.target == assembler_initial_handles()[ASSEMBLER_RAW_CLIENT_SLOT as usize]
                    && cap.control.mode() == InvokeMode::Start
                {
                    if let Some(response) = fake.responses.front() {
                        raw_starts.push(response.request);
                    }
                }
            }
            fake.run(call)
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        crate::assembler_completion::consume_one_with(STORE, BOOT_GENERATION, buffer(), owner,
            &mut scratch, completion_hold, &mut execute)
    }));
    drop(execute);
    if !fail_first_raw_take {
        assert_eq!(result.unwrap(), Ok(Some(crate::assembler_completion::ConfirmedCompletion {
            process: shared::completion_record::CompletionObjectIdentity {
                kind: HandleType::Process, slot: 4, generation: 9,
            },
            lifecycle_epoch: 3,
            exit: 77,
            cause: shared::completion_record::CompletionCause::ExitDeclared,
            status: 0,
            context: None,
        })));
        assert_eq!(confirm_count, 1);
        assert_eq!(fetched_offsets, [0, 480, 960]);
        assert!(fake.responses.is_empty() && fake.active.is_none());
        assert!(matches!(raw_starts.last(), Some(Request::CompareExchangeRef { ref_key, .. })
            if *ref_key == words(crate::assembler_completion::history_head_key())));
        true
    } else {
        let payload = result.expect_err("injected Raw TakeResult error must hold the original call");
        let held = payload.downcast_ref::<HeldCompletionCall>().expect("typed hold payload");
        assert_eq!(held.error, KernelCallError::Kernel(KernelStatus::WrongState));
        assert!(matches!(decode_request(held.call.call() as u64, held.call.words()),
            Ok(DecodedKernelRequest::CapInvoke(cap))
                if cap.target == invocation() && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT));
        assert_eq!(confirm_count, 0);
        assert_eq!(fetched_offsets, [0, 480, 960]);
        assert_eq!(raw_starts, [Request::DescribeSession { buffer_offset: 0, buffer: buffer() }]);
        assert_eq!(fake.active.as_ref().map(|response| response.request),
            Some(Request::DescribeSession { buffer_offset: 0, buffer: buffer() }));
        false
    }
}

#[test]
fn completion_consume_durably_writes_all_chunks_before_confirm_and_holds_unknown_raw_call() {
    assert!(run_completion_consume_script(false));
    assert!(!run_completion_consume_script(true));
}

}
