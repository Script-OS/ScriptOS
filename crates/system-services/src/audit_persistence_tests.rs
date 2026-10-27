//! Original Raw request/reply model for the Audit batch publication boundaries.
//! This does not simulate device Flush or certify a Native custody/guest run.
extern crate std;

use super::*;
use shared::audit_record::{InvocationAuditRecord, INVOCATION_AUDIT_RECORD_BYTES};
use shared::kernel_abi::*;
use shared::kernel_abi::{ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind};
use shared::raw_store::{
    raw_store_object_id, RawStoreDomainId, RawStoreSessionState, RAW_STORE_MINIMUM_CAPACITY_BYTES,
    RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreProviderStatus as Status, RawStoreRefObservation,
};
use std::{vec, vec::Vec};

const STORE: [u8; 32] = [0x53; 32];
const DOMAIN: u64 = 5;
const WORKSPACE: u64 = 7;
const ROLE: u64 = 9;
const BOOT: u64 = 11;
const BASE_ANCHOR: u64 = 100;

fn buffer() -> RawHandle {
    RawHandle::new(30, 1, HandleType::Buffer).unwrap()
}

fn stream(session_sequence: u64) -> Stream {
    Stream {
        store_id: STORE,
        domain: DOMAIN,
        workspace: WORKSPACE,
        audit_role: ROLE,
        boot_generation: BOOT,
        raw_session_sequence: session_sequence,
    }
}

fn session_with_remaining(
    anchor: u64,
    session_sequence: u64,
    remaining: u64,
) -> RawStoreSessionObservation {
    RawStoreSessionObservation::new(
        RawStoreSessionState::RecoveredOpen,
        RAW_STORE_PAGE_BYTES as u32,
        STORE,
        RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
        RAW_STORE_MINIMUM_CAPACITY_BYTES,
        RAW_STORE_PAGE_BYTES as u64,
        anchor,
        session_sequence,
        1,
        1,
        [1; 32],
        [2; 32],
        [3; 32],
        [4; 32],
        1,
        1,
        remaining,
    )
    .unwrap()
}

fn session(anchor: u64, session_sequence: u64) -> RawStoreSessionObservation {
    let capacity = RAW_STORE_MINIMUM_CAPACITY_BYTES;
    session_with_remaining(
        anchor,
        session_sequence,
        audit_batch_physical_floor(capacity).unwrap(),
    )
}

fn identity() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 1,
        process_generation: 1,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: 3,
        workspace_id: 1,
        package_instance_id: 2,
        issuer_revision: 7,
    }
}

fn encoded_record(sequence: u64) -> [u8; INVOCATION_AUDIT_RECORD_BYTES] {
    let caller = identity();
    let event = InvocationAuditRecord {
        event_clock_epoch: 1,
        event_sequence: sequence,
        call_slot: 1,
        call_generation: 1,
        origin: caller,
        current_sender: caller,
        caller_table_digest: [1; 32],
        invocation_grant_digest: [2; 32],
        delegation_depth: 0,
        delegation_limit: 0,
        parent_call: None,
        delegation_chain_digest: [3; 32],
        charge_owner: caller,
        reservation_cpu_ticks: 1,
        reservation_resident_pages: 0,
        reservation_io_bytes: 0,
        reservation_io_queue_entries: 0,
        audit_trace_clock_epoch: 1,
        audit_trace_sequence: sequence,
        context_deadline: AbsoluteDeadline::new(1, 100),
        revocation_authority: 0,
        revocation_epoch: 0,
        provider: caller,
        endpoint_kind: HandleType::Endpoint,
        endpoint_slot: 4,
        endpoint_generation: 1,
        endpoint_epoch: 1,
        provider_package_instance_id: [2, 0],
        provider_workspace_id: [1, 0],
        interface_id: [1, 2],
        interface_revision: 1,
        operation_id: 2,
        operation_set_id: 3,
        invocation_policy_id: 4,
        policy_set_digest: [4; 32],
        operation_units: 1,
        mode: InvokeMode::Start,
        request_attachment_count: 0,
        result_attachment_count: 0,
        received_at: None,
        dispatched_at: AbsoluteDeadline::new(1, 1),
        terminal_at: AbsoluteDeadline::new(1, 2),
        transport: KernelStatus::Success,
        provider_status: 0,
    };
    let mut bytes = [0; INVOCATION_AUDIT_RECORD_BYTES];
    event.encode_into(&mut bytes).unwrap();
    bytes
}

fn batch(
    stream: Stream,
    previous: Option<([u8; 32], u64)>,
    base_cut: u64,
    delivered: u32,
    withdrawn: u32,
) -> Vec<u8> {
    let records = (0..delivered)
        .map(|index| encoded_record(base_cut + u64::from(index) + 1))
        .collect::<Vec<_>>()
        .concat();
    let header = Header {
        stream,
        previous,
        base_cut,
        cut: base_cut + u64::from(delivered) + u64::from(withdrawn),
        delivered,
        withdrawn,
    };
    let mut bytes = vec![0; audit_checkpoint::HEADER_BYTES + records.len()];
    let (header_bytes, payload) = bytes.split_at_mut(audit_checkpoint::HEADER_BYTES);
    payload.copy_from_slice(&records);
    header
        .encode_into(header_bytes.try_into().unwrap(), payload)
        .unwrap();
    bytes
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

fn words_ref(raw: [u64; 4]) -> [u8; 32] {
    let mut id = [0; 32];
    for (index, word) in raw.into_iter().enumerate() {
        id[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    id
}

#[repr(align(4096))]
struct Window([u8; M1_AUDIT_RAW_WINDOW_BYTES]);

#[derive(Clone, Copy)]
enum ReadReplyFault {
    /// A self-consistent Raw total that may disagree with the immutable batch header.
    Total(u64),
    /// Raw inline words passed to the original request-bound decoder, for invalid short/long reads.
    Words([u64; 2]),
}

fn decode_wire_reply(
    request: Request,
    status: Status,
    inline_words: [u64; 2],
) -> Result<RawStoreServiceReply, RawCallError> {
    let envelope = InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status: status as u32,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words,
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    };
    let mut encoded = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
    let n = envelope.encode(&mut encoded).unwrap();
    let decoded = InvocationResultEnvelope::decode(&encoded[..n]).unwrap();
    RawStoreServiceReply::decode(request, decoded).map_err(RawCallError::Protocol)
}

struct Fake {
    owner: *mut u8,
    observed_session: RawStoreSessionObservation,
    /// A successful durable Ref value; mutation happens only after a successful CAS.
    durable_ref: Option<([u8; 32], u64)>,
    volatile_object: Option<(u64, [u8; 32], usize, Vec<u8>)>,
    durable_objects: Vec<([u8; 32], Vec<u8>)>,
    requests: Vec<Request>,
    fail_at: Option<usize>,
    cas_conflict: bool,
    read_range_index: usize,
    read_reply_fault: Option<(usize, ReadReplyFault)>,
}

impl Fake {
    fn new(owner: *mut u8, session_sequence: u64) -> Self {
        Self {
            owner,
            observed_session: session(BASE_ANCHOR, session_sequence),
            durable_ref: None,
            volatile_object: None,
            durable_objects: Vec::new(),
            requests: Vec::new(),
            fail_at: None,
            cas_conflict: false,
            read_range_index: 0,
            read_reply_fault: None,
        }
    }

    fn with_head(mut self, id: [u8; 32], sequence: u64) -> Self {
        self.durable_ref = Some((id, sequence));
        self
    }

    fn call(&mut self, request: Request) -> Result<RawStoreServiceReply, RawCallError> {
        let index = self.requests.len();
        self.requests.push(request);
        if self.fail_at == Some(index) {
            return Err(RawCallError::Kernel(
                runtime_native::trap::KernelCallError::NonCanonicalSuccess,
            ));
        }

        let reply = match request {
            Request::DescribeSession { .. } => {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        self.observed_session.to_le_bytes().as_ptr(),
                        self.owner,
                        RAW_STORE_SESSION_OBSERVATION_BYTES,
                    )
                };
                RawStoreServiceReply::describe_session(self.observed_session.anchor_generation())
                    .unwrap()
            }
            Request::ReadRef { ref_key, .. } => {
                assert_eq!(ref_key, words(audit_checkpoint::head_key()));
                match self.durable_ref {
                    Some((id, sequence)) => {
                        let bytes = RawStoreRefObservation::new(id, sequence)
                            .unwrap()
                            .to_le_bytes();
                        unsafe {
                            core::ptr::copy_nonoverlapping(bytes.as_ptr(), self.owner, bytes.len())
                        };
                        RawStoreServiceReply::read_ref(sequence).unwrap()
                    }
                    None => RawStoreServiceReply::failure(request.operation(), Status::NotFound)
                        .unwrap(),
                }
            }
            Request::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                ..
            } => {
                let range_index = self.read_range_index;
                self.read_range_index += 1;
                let id = words_ref(object_id);
                let object = self
                    .durable_objects
                    .iter()
                    .find(|(candidate, _)| *candidate == id)
                    .unwrap();
                let start = object_offset as usize;
                let fault = self
                    .read_reply_fault
                    .filter(|(fault_range, _)| *fault_range == range_index)
                    .map(|(_, fault)| fault);
                let total = match fault {
                    Some(ReadReplyFault::Total(total)) => total,
                    _ => object.1.len() as u64,
                };
                let exact_copy = total.saturating_sub(object_offset).min(requested_bytes);
                let inline_words = match fault {
                    Some(ReadReplyFault::Words(words)) => words,
                    _ => [total, exact_copy],
                };
                // Invalid overread replies are rejected before recover can read this page. Bound the
                // fake's physical copy to bytes actually present in its object.
                let copy_len = (inline_words[1] as usize)
                    .min(object.1.len().saturating_sub(start))
                    .min(M1_AUDIT_RAW_WINDOW_BYTES);
                if copy_len != 0 {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            object.1[start..start + copy_len].as_ptr(),
                            self.owner,
                            copy_len,
                        )
                    };
                }
                match fault {
                    Some(ReadReplyFault::Words(words)) => {
                        return decode_wire_reply(request, Status::Success, words);
                    }
                    _ => RawStoreServiceReply::read_object_range(inline_words[0], inline_words[1])
                        .unwrap(),
                }
            }

            Request::BeginObjectPut {
                operation_id,
                expected_object_id,
                total_bytes,
            } => {
                let id = words_ref(expected_object_id);
                self.volatile_object = Some((operation_id, id, total_bytes as usize, Vec::new()));
                RawStoreServiceReply::object_put_progress(request.operation(), 0, total_bytes)
                    .unwrap()
            }
            Request::WriteObjectChunk {
                operation_id,
                object_offset,
                chunk_bytes,
                ..
            } => {
                let staging = self.volatile_object.as_mut().unwrap();
                assert_eq!(staging.0, operation_id);
                assert_eq!(staging.3.len() as u64, object_offset);
                let chunk =
                    unsafe { core::slice::from_raw_parts(self.owner, chunk_bytes as usize) };
                staging.3.extend_from_slice(chunk);
                RawStoreServiceReply::object_put_progress(
                    request.operation(),
                    staging.3.len() as u64,
                    staging.2 as u64,
                )
                .unwrap()
            }
            Request::CommitObjectPut { operation_id } => {
                let (staging_op, id, total, bytes) = self.volatile_object.take().unwrap();
                assert_eq!(operation_id, staging_op);
                assert_eq!(bytes.len(), total);
                assert_eq!(raw_store_object_id(&bytes), id);
                self.durable_objects.push((id, bytes));
                let commit_anchor = operation_id + 1;
                self.observed_session =
                    session(commit_anchor, self.observed_session.session_sequence());
                RawStoreServiceReply::object_put_committed(
                    commit_anchor,
                    RawStoreCommitDisposition::New,
                )
                .unwrap()
            }
            Request::AbortObjectPut { .. } => RawStoreServiceReply::object_put_aborted(),
            Request::CompareExchangeRef {
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
                ..
            } => {
                let expected_id = words_ref(expected_object_id);
                let desired_id = words_ref(desired_object_id);
                let actual = self.durable_ref;
                let expected =
                    (expected_ref_sequence != 0).then_some((expected_id, expected_ref_sequence));
                if self.cas_conflict || actual != expected {
                    RawStoreServiceReply::failure(request.operation(), Status::Conflict).unwrap()
                } else {
                    let new_sequence = request.inline_words()[0] + 1;
                    self.durable_ref = Some((desired_id, new_sequence));
                    self.observed_session =
                        session(new_sequence, self.observed_session.session_sequence());
                    RawStoreServiceReply::ref_compared_exchange(new_sequence, new_sequence).unwrap()
                }
            }
            _ => panic!("unexpected request in Audit persistence fake: {request:?}"),
        };

        decode_wire_reply(request, reply.status(), reply.inline_words())
    }
}

unsafe fn persist_with(
    stream: Stream,
    previous: Option<Head>,
    bytes: &[u8],
    page: &mut Window,
    fake: &mut Fake,
) -> Result<Committed, Error> {
    unsafe {
        let observed = preseal_session(
            stream,
            previous,
            buffer(),
            page.0.as_mut_ptr(),
            &mut |r| fake.call(r),
        )?;
        persist(
            stream,
            previous,
            observed,
            bytes,
            buffer(),
            page.0.as_mut_ptr(),
            &mut |r| fake.call(r),
        )
    }
}

#[test]
fn preseal_requires_complete_physical_batch_without_publishing_a_head() {
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
    let floor = audit_batch_physical_floor(RAW_STORE_MINIMUM_CAPACITY_BYTES).unwrap();
    fake.observed_session = session_with_remaining(BASE_ANCHOR, 1, floor - RAW_STORE_PAGE_BYTES as u64);
    let result = unsafe { preseal_session(stream(1), None, buffer(), page.0.as_mut_ptr(),
        &mut |request| fake.call(request)) };
    assert_eq!(result, Err(Error::PhysicalCapacity));
    assert_eq!(fake.requests.len(), 1);
    assert!(matches!(fake.requests[0], Request::DescribeSession { .. }));
    assert!(fake.durable_objects.is_empty());
    assert!(fake.durable_ref.is_none());

    fake.observed_session = session_with_remaining(BASE_ANCHOR, 1, floor);
    assert!(unsafe { preseal_session(stream(1), None, buffer(), page.0.as_mut_ptr(),
        &mut |request| fake.call(request)) }.is_ok());
    assert_eq!(fake.requests.len(), 2);
}

unsafe fn recover_with(page: &Window, fake: &mut Fake) -> Result<Recovered, Error> {
    unsafe {
        recover(
            RawStoreDomainId::new(DOMAIN).unwrap(),
            WORKSPACE,
            ROLE,
            BOOT + 1,
            buffer(),
            page.0.as_ptr(),
            &mut |r| fake.call(r),
        )
    }
}

#[test]
fn withdrawn_only_batch_uses_original_durable_commit_and_exact_head() {
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
    let bytes = batch(stream(1), None, 0, 0, 7);
    let id = raw_store_object_id(&bytes);
    let committed = unsafe { persist_with(stream(1), None, &bytes, &mut page, &mut fake) }.unwrap();
    assert_eq!(committed.head().reference(), (id, BASE_ANCHOR + 4));
    assert_eq!(committed.prefix().delivered, 0);
    assert_eq!(committed.prefix().withdrawn, 7);
    assert!(fake.volatile_object.is_none());
    assert_eq!(fake.durable_objects, vec![(id, bytes.clone())]);
    assert_eq!(fake.durable_ref, Some((id, BASE_ANCHOR + 4)));
    assert_eq!(
        fake.requests
            .iter()
            .filter(|r| matches!(r, Request::ReadObjectRange { .. }))
            .count(),
        0
    );
    let begin_ids: Vec<_> = fake
        .requests
        .iter()
        .filter_map(|r| {
            if let Request::BeginObjectPut { operation_id, .. } = r {
                Some(*operation_id)
            } else {
                None
            }
        })
        .collect();
    let chunk_ids: Vec<_> = fake
        .requests
        .iter()
        .filter_map(|r| {
            if let Request::WriteObjectChunk { operation_id, .. } = r {
                Some(*operation_id)
            } else {
                None
            }
        })
        .collect();
    let commit_ids: Vec<_> = fake
        .requests
        .iter()
        .filter_map(|r| {
            if let Request::CommitObjectPut { operation_id } = r {
                Some(*operation_id)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(begin_ids.len(), 1);
    assert_eq!(chunk_ids, begin_ids);
    assert_eq!(commit_ids, begin_ids);
}

#[test]
fn every_unknown_effect_request_failure_stops_without_retry_abort_cas_or_ack_token() {
    let bytes = batch(stream(1), None, 0, 1, 1);
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut baseline = Fake::new(page.0.as_mut_ptr(), 1);
    unsafe { persist_with(stream(1), None, &bytes, &mut page, &mut baseline) }.unwrap();
    let operation_count = baseline.requests.len();

    for fail_at in 0..operation_count {
        let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
        let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
        fake.fail_at = Some(fail_at);
        assert!(unsafe { persist_with(stream(1), None, &bytes, &mut page, &mut fake) }.is_err());
        assert_eq!(
            fake.requests.len(),
            fail_at + 1,
            "failure at request {fail_at}"
        );
        assert!(
            !fake
                .requests
                .iter()
                .any(|r| matches!(r, Request::AbortObjectPut { .. })),
            "failure at request {fail_at}"
        );
        assert!(
            fake.requests
                .iter()
                .filter(|r| matches!(r, Request::CompareExchangeRef { .. }))
                .count()
                <= 1,
            "failure at request {fail_at}"
        );
    }
}

#[test]
fn cas_conflict_and_final_head_drift_leave_objects_unreferenced() {
    let bytes = batch(stream(1), None, 0, 1, 0);
    let id = raw_store_object_id(&bytes);
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut conflict = Fake::new(page.0.as_mut_ptr(), 1);
    conflict.cas_conflict = true;
    assert!(unsafe { persist_with(stream(1), None, &bytes, &mut page, &mut conflict) }.is_err());
    assert_eq!(conflict.durable_objects, vec![(id, bytes.clone())]);
    assert!(conflict.durable_ref.is_none());

    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut drift = Fake::new(page.0.as_mut_ptr(), 1);
    // The test driver below mutates the Ref just after the successful CAS acknowledgement is
    // observed and before the persistence code's final Ref read. A caller wrapper models that.
    let mut changed = false;
    let result = unsafe {
        let observed = preseal_session(stream(1), None, buffer(), page.0.as_mut_ptr(),
            &mut |request| drift.call(request)).unwrap();
        persist(
            stream(1),
            None,
            observed,
            &bytes,
            buffer(),
            page.0.as_mut_ptr(),
            &mut |request| {
                if changed && matches!(request, Request::ReadRef { .. }) {
                    drift.durable_ref = Some(([0x77; 32], BASE_ANCHOR + 5));
                }
                let reply = drift.call(request)?;
                if matches!(request, Request::CompareExchangeRef { .. }) {
                    changed = true;
                }
                Ok(reply)
            },
        )
    };
    assert!(matches!(result, Err(Error::HeadChanged)));
    assert_eq!(drift.durable_objects, vec![(id, bytes)]);
    assert_eq!(drift.durable_ref, Some(([0x77; 32], BASE_ANCHOR + 5)));
}

#[test]
fn recovery_ignores_orphans_checks_exact_object_and_mount_scope_and_accepts_lost_ack() {
    let prior_stream = stream(1);
    let bytes = batch(prior_stream, None, 0, 1, 1);
    let id = raw_store_object_id(&bytes);
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut orphan = Fake::new(page.0.as_mut_ptr(), 2);
    orphan.durable_objects.push((id, bytes.clone()));
    let fresh = unsafe { recover_with(&page, &mut orphan) }.unwrap();
    assert!(fresh.head.is_none(), "durable orphan has no Head authority");

    // Apply the durable CAS, then lose its response at the old caller boundary.
    let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
    let lost_ack = unsafe {
        let observed = preseal_session(stream(1), None, buffer(), page.0.as_mut_ptr(),
            &mut |request| fake.call(request)).unwrap();
        persist(
            stream(1),
            None,
            observed,
            &bytes,
            buffer(),
            page.0.as_mut_ptr(),
            &mut |request| {
                let reply = fake.call(request)?;
                if matches!(request, Request::CompareExchangeRef { .. }) {
                    return Err(RawCallError::Kernel(
                        runtime_native::trap::KernelCallError::NonCanonicalSuccess,
                    ));
                }
                Ok(reply)
            },
        )
    };
    assert!(lost_ack.is_err());
    assert_eq!(fake.durable_ref, Some((id, BASE_ANCHOR + 4)));
    fake.observed_session = session(BASE_ANCHOR + 5, 2);
    // The new Raw mount recovers the prior batch and carries only the exact validated Head.
    let recovered = unsafe { recover_with(&page, &mut fake) }.unwrap();
    let head = recovered.head.unwrap();
    assert_eq!(head.reference(), (id, BASE_ANCHOR + 4));
    assert_eq!(head.header(), Batch::parse(&bytes).unwrap().header());
    assert_eq!(recovered.stream.raw_session_sequence, 2);
    assert_eq!(recovered.stream.boot_generation, BOOT + 1);

    for candidate in [
        {
            let mut b = bytes.clone();
            b[48..56].copy_from_slice(&(DOMAIN + 1).to_le_bytes());
            b
        },
        {
            let mut b = bytes.clone();
            b[56..64].copy_from_slice(&(WORKSPACE + 1).to_le_bytes());
            b
        },
        {
            let mut b = bytes.clone();
            b[64..72].copy_from_slice(&(ROLE + 1).to_le_bytes());
            b
        },
        {
            let mut b = bytes.clone();
            b[80..88].copy_from_slice(&2u64.to_le_bytes());
            b
        },
        {
            let mut b = bytes.clone();
            b[80..88].copy_from_slice(&3u64.to_le_bytes());
            b
        },
    ] {
        // Scope/session edits produce a different raw object hash; store the exact changed bytes
        // under their actual digest so the rejection exercises header scope and mount ordering.
        let bad_id = raw_store_object_id(&candidate);
        let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
        let mut bad = Fake::new(page.0.as_mut_ptr(), 2).with_head(bad_id, BASE_ANCHOR + 4);
        bad.durable_objects.push((bad_id, candidate));
        assert!(unsafe { recover_with(&page, &mut bad) }.is_err());
    }

    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut wrong_hash = Fake::new(page.0.as_mut_ptr(), 2).with_head(id, BASE_ANCHOR + 4);
    let mut valid_but_different = bytes;
    valid_but_different[72..80].copy_from_slice(&(BOOT + 1).to_le_bytes());
    assert!(Batch::parse(&valid_but_different).is_ok());
    wrong_hash.durable_objects.push((id, valid_but_different));
    assert!(unsafe { recover_with(&page, &mut wrong_hash) }.is_err());
}

#[test]
fn subsequent_batch_uses_previous_cut_and_new_stream_restarts_at_zero() {
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
    let first = batch(stream(1), None, 0, 2, 3);
    let first_commit =
        unsafe { persist_with(stream(1), None, &first, &mut page, &mut fake) }.unwrap();
    let second = batch(
        stream(1),
        Some(first_commit.head().reference()),
        first_commit.prefix().cut,
        1,
        0,
    );
    let second_commit = unsafe {
        persist_with(
            stream(1),
            Some(first_commit.head()),
            &second,
            &mut page,
            &mut fake,
        )
    }
    .unwrap();
    assert_eq!(second_commit.prefix().base_cut, 5);
    assert_eq!(second_commit.prefix().cut, 6);

    // New mount stream may publish after the exact old Head only with base cut zero.
    let mut next_fake = Fake::new(page.0.as_mut_ptr(), 2).with_head(
        second_commit.head().reference().0,
        second_commit.head().reference().1,
    );
    next_fake.observed_session = session(second_commit.head().reference().1 + 1, 2);
    let reset = batch(stream(2), Some(second_commit.head().reference()), 0, 0, 4);
    let reset_commit = unsafe {
        persist_with(
            stream(2),
            Some(second_commit.head()),
            &reset,
            &mut page,
            &mut next_fake,
        )
    }
    .unwrap();
    assert_eq!(reset_commit.prefix().base_cut, 0);
    assert_eq!(reset_commit.prefix().cut, 4);
    let wrong = batch(stream(2), Some(reset_commit.head().reference()), 5, 0, 1);
    assert_eq!(
        unsafe {
            persist_with(
                stream(2),
                Some(reset_commit.head()),
                &wrong,
                &mut page,
                &mut next_fake,
            )
        }
        .unwrap_err(),
        Error::Input
    );
}

#[test]
fn maximum_batch_streams_through_one_window_and_recovers_on_new_mount() {
    let bytes = batch(stream(1), None, 0, audit_checkpoint::MAX_RECORDS as u32, 0);
    assert_eq!(bytes.len(), 261_936);
    assert!(bytes.len() > M1_AUDIT_RAW_WINDOW_BYTES);
    assert!(bytes.len() > RAW_STORE_PAGE_BYTES);
    let id = raw_store_object_id(&bytes);
    let mut page = Window([0xa5; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(page.0.as_mut_ptr(), 1);
    let committed = unsafe { persist_with(stream(1), None, &bytes, &mut page, &mut fake) }.unwrap();
    assert_eq!(committed.head().reference().0, id);
    assert_eq!(fake.durable_objects, vec![(id, bytes.clone())]);
    assert_eq!(
        fake.requests
            .iter()
            .filter(|r| matches!(r, Request::WriteObjectChunk { .. }))
            .count(),
        bytes.len().div_ceil(M1_AUDIT_RAW_WINDOW_BYTES)
    );
    assert_eq!(
        fake.requests
            .iter()
            .filter(|r| matches!(r, Request::ReadObjectRange { .. }))
            .count(),
        0
    );
    fake.observed_session = session(fake.observed_session.anchor_generation() + 1, 2);
    let recovered = unsafe { recover_with(&page, &mut fake) }.unwrap();
    assert_eq!(
        recovered.head.unwrap().reference(),
        committed.head().reference()
    );
    assert_eq!(
        fake.requests
            .iter()
            .filter(|r| matches!(r, Request::ReadObjectRange { .. }))
            .count(),
        bytes.len().div_ceil(M1_AUDIT_RAW_WINDOW_BYTES)
    );
    let chunks = bytes.len().div_ceil(M1_AUDIT_RAW_WINDOW_BYTES);
    let mut expected_window = bytes[(chunks - 2) * M1_AUDIT_RAW_WINDOW_BYTES
        ..(chunks - 1) * M1_AUDIT_RAW_WINDOW_BYTES].to_vec();
    let last = &bytes[(chunks - 1) * M1_AUDIT_RAW_WINDOW_BYTES..];
    expected_window[..last.len()].copy_from_slice(last);
    assert_eq!(&page.0[last.len()..], &expected_window[last.len()..]);
    let begin_id = fake
        .requests
        .iter()
        .find_map(|r| {
            if let Request::BeginObjectPut { operation_id, .. } = r {
                Some(*operation_id)
            } else {
                None
            }
        })
        .unwrap();
    assert!(fake
        .requests
        .iter()
        .filter_map(
            |r| if let Request::WriteObjectChunk { operation_id, .. } = r {
                Some(*operation_id)
            } else {
                None
            }
        )
        .all(|id| id == begin_id));
    assert!(fake
        .requests
        .iter()
        .any(|r| matches!(r, Request::CompareExchangeRef { .. })));
}

fn assert_recovery_rejected_without_write_or_followup(
    result: Result<Recovered, Error>,
    fake: &Fake,
    expected_ranges: usize,
) {
    assert!(result.is_err());
    assert_eq!(fake.read_range_index, expected_ranges);
    assert_eq!(
        fake.requests
            .iter()
            .filter(|request| matches!(request, Request::ReadObjectRange { .. }))
            .count(),
        expected_ranges
    );
    assert_eq!(
        fake.requests
            .iter()
            .filter(|request| matches!(request, Request::ReadRef { .. }))
            .count(),
        1,
        "failed batch validation must not issue the final Head-stability read"
    );
    assert!(!fake.requests.iter().any(|request| matches!(
        request,
        Request::BeginObjectPut { .. }
            | Request::WriteObjectChunk { .. }
            | Request::CommitObjectPut { .. }
            | Request::AbortObjectPut { .. }
            | Request::CompareExchangeRef { .. }
    )));
}

#[test]
fn recovery_rejects_canonical_header_and_raw_total_mismatches() {
    let valid = batch(stream(1), None, 0, 9, 2);
    let id = raw_store_object_id(&valid);

    // Canonical range metadata and a full copied body, but the object header's declared total
    // disagrees with the exact RawStore object length.
    let mut malformed_header = valid.clone();
    malformed_header[12..16].copy_from_slice(&((valid.len() as u32) + 1).to_le_bytes());
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut header_fake = Fake::new(page.0.as_mut_ptr(), 2).with_head(id, BASE_ANCHOR);
    header_fake.durable_objects.push((id, malformed_header));
    let result = unsafe { recover_with(&page, &mut header_fake) };
    assert_recovery_rejected_without_write_or_followup(result, &header_fake, 1);

    // The Raw reply is individually canonical for its reported total. The complete batch
    // header must still agree with that total before any Head-stability read.
    let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut total_fake = Fake::new(page.0.as_mut_ptr(), 2).with_head(id, BASE_ANCHOR);
    total_fake.durable_objects.push((id, valid.clone()));
    total_fake.read_reply_fault = Some((0, ReadReplyFault::Total(valid.len() as u64 - 100)));
    let result = unsafe { recover_with(&page, &mut total_fake) };
    assert_recovery_rejected_without_write_or_followup(result, &total_fake, 1);
}

#[test]
fn recovery_short_and_overread_window_replies_fail_the_original_protocol_decoder() {
    let valid = batch(stream(1), None, 0, 9, 2);
    let id = raw_store_object_id(&valid);
    for copied in [valid.len() as u64 - 1, valid.len() as u64 + 1] {
        let mut page = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
        let mut fake = Fake::new(page.0.as_mut_ptr(), 2).with_head(id, BASE_ANCHOR);
        fake.durable_objects.push((id, valid.clone()));
        fake.read_reply_fault = Some((0, ReadReplyFault::Words([valid.len() as u64, copied])));
        let result = unsafe { recover_with(&page, &mut fake) };
        assert!(matches!(
            result,
            Err(Error::Source(RawCallError::Protocol(
                shared::raw_store_service::RawStoreServiceProtocolError::NonCanonicalReply
            )))
        ));
        // Short/overread counts are request-shape protocol errors. They never become a fake
        // RawStoreServiceReply and recover cannot inspect the page or issue more operations.
        assert_recovery_rejected_without_write_or_followup(result, &fake, 1);
    }
}

#[test]
fn recovery_checks_complete_window_tail_and_exact_object_id_before_final_ref() {
    let valid = batch(stream(1), None, 0, audit_checkpoint::MAX_RECORDS as u32, 0);
    let id = raw_store_object_id(&valid);
    let mut corrupted = valid.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    let mut window = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(window.0.as_mut_ptr(), 2).with_head(id, BASE_ANCHOR);
    fake.durable_objects.push((id, corrupted));
    let result = unsafe { recover_with(&window, &mut fake) };
    assert_recovery_rejected_without_write_or_followup(result, &fake, audit_checkpoint::MAX_BYTES.div_ceil(M1_AUDIT_RAW_WINDOW_BYTES));

    // A fully canonical batch does not authorize another claimed Raw ObjectID.
    let wrong_id = [0x91; 32];
    let mut window = Window([0; M1_AUDIT_RAW_WINDOW_BYTES]);
    let mut fake = Fake::new(window.0.as_mut_ptr(), 2).with_head(wrong_id, BASE_ANCHOR);
    fake.durable_objects.push((wrong_id, valid));
    let result = unsafe { recover_with(&window, &mut fake) };
    assert!(matches!(result, Err(Error::Source(RawCallError::Body))));
    assert_recovery_rejected_without_write_or_followup(result, &fake, audit_checkpoint::MAX_BYTES.div_ceil(M1_AUDIT_RAW_WINDOW_BYTES));
}

#[test]
fn delivered_completion_order_never_skips_an_earlier_pending_sequence() {
    let mut records = [encoded_record(2), encoded_record(3)];
    assert_eq!(select_prefix(&mut records, 0, 0), Ok(None));
    let mut records = [encoded_record(2), encoded_record(3), encoded_record(1)];
    assert_eq!(select_prefix(&mut records, 0, 1), Ok(Some((1, 1))));
    assert_eq!(
        records,
        [encoded_record(1), encoded_record(2), encoded_record(3)]
    );
    assert_eq!(select_prefix(&mut records[1..], 1, 3), Ok(Some((3, 2))));
}

#[test]
fn selection_caps_payload_without_discarding_delivered_suffix_or_withdrawn_holes() {
    let limit = audit_checkpoint::MAX_RECORDS;
    let mut records = (1..=limit as u64 + 1).rev().map(encoded_record).collect::<Vec<_>>();
    assert_eq!(select_prefix(&mut records, 0, limit as u64 + 1), Ok(Some((limit as u64, limit))));
    assert_eq!(records[limit], encoded_record(limit as u64 + 1));
    let mut holes = [encoded_record(3), encoded_record(7)];
    assert_eq!(select_prefix(&mut holes, 0, 5), Ok(Some((5, 1))));
    assert_eq!(holes[1], encoded_record(7));
    assert_eq!(select_prefix(&mut [], 0, 8), Ok(Some((8, 0))));
    assert!(select_prefix(&mut [encoded_record(2), encoded_record(2)], 0, 2).is_err());
    assert!(select_prefix(&mut [encoded_record(2)], 2, 3).is_err());
    assert!(select_prefix(&mut [], 3, 2).is_err());
}

#[test]
fn invoke_collecting_drains_three_batches_rearms_sequences_and_replays_exact_wait_one() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, pack_wait_observation, DecodedKernelRequest, HandleType, InvokeMode,
        WaitArguments, WaitSpec, AUDIT_STREAM_READABLE, INVOCATION_TERMINAL, META_OPERATION_CLOSE,
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    };
    use shared::system_boot::{audit_process_self_handle, audit_stream_handle};

    let invocation = RawHandle::new(42, 3, HandleType::Invocation).unwrap();
    let deadline = AbsoluteDeadline::new(900, 7);
    let original = TrapCall::wait_invocation_terminal(invocation, 7, deadline).unwrap();
    let sealed_prefix = encoded_record(900);
    let sentinel = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
    let mut spool = [sentinel; 5];
    spool[0] = sealed_prefix;
    let (prefix, tail) = spool.split_at_mut(1);
    let mut drained = 0usize;
    let mut audit_sequence = 50u64;
    let batches = [
        encoded_record(901),
        encoded_record(902),
        encoded_record(903),
    ];
    let wait_observations = [
        (1u32, 100u64, AUDIT_STREAM_READABLE),
        (1u32, 101u64, AUDIT_STREAM_READABLE),
        (1u32, 102u64, 0), // legal spurious wake: source sequence advanced, level cleared
        (1u32, 103u64, AUDIT_STREAM_READABLE),
        (0u32, 17u64, INVOCATION_TERMINAL),
    ];
    let expected_audit_sequences = [50u64, 100, 101, 102, 103];
    let mut active_batch: Option<usize> = None;
    let mut batch_consumed = [false; 3];
    let mut wait_many_index = 0usize;
    let mut wait_one_calls = Vec::new();
    let mut snapshot_bytes = Vec::<[u8; WaitSpec::BYTE_LEN * 2]>::new();
    let mut snapshot_handles = Vec::new();
    let mut closed_handles = Vec::new();
    let mut live_snapshot: Option<(RawHandle, [u8; WaitSpec::BYTE_LEN * 2])> = None;

    let result = super::invoke_collecting(
        original,
        tail,
        &mut drained,
        &mut audit_sequence,
        &mut false,
        &mut |call| {
            let decoded = decode_request(call.call() as u64, call.words())
                .expect("helper must issue only canonical public TrapCalls");
            match decoded {
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == audit_stream_handle()
                        && request.control.operation()
                            == shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN =>
                {
                    let Some(batch_index) = active_batch else {
                        return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                    };
                    if batch_consumed[batch_index] {
                        return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                    }
                    let output = request.inline_words[0] as *mut u8;
                    // SAFETY: the helper supplies a writable slot in the borrowed tail; this
                    // closure models only the public synchronous Drain copy into that address.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            batches[batch_index].as_ptr(),
                            output,
                            INVOCATION_AUDIT_RECORD_BYTES,
                        );
                    }
                    batch_consumed[batch_index] = true;
                    Ok(KernelCallSuccess {
                        words: [INVOCATION_AUDIT_RECORD_BYTES as u64, 0, 0],
                    })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == audit_process_self_handle()
                        && request.control.operation()
                            == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
                {
                    assert_eq!(request.control.mode(), InvokeMode::Blocking);
                    assert_eq!(request.control.inline_count(), 2);
                    assert_eq!(request.control.attachment_count(), 0);
                    assert_eq!(request.deadline, deadline);
                    let byte_count = request.inline_words[1] as usize;
                    assert_eq!(byte_count, WaitSpec::BYTE_LEN * 2);
                    let source = request.inline_words[0] as *const u8;
                    let mut copied = [0u8; WaitSpec::BYTE_LEN * 2];
                    // SAFETY: SnapshotControlBuffer synchronously copies this live caller range;
                    // this fake copies the public bytes before returning its Buffer handle.
                    unsafe {
                        core::ptr::copy_nonoverlapping(source, copied.as_mut_ptr(), copied.len());
                    }
                    let first =
                        WaitSpec::from_le_bytes(copied[..WaitSpec::BYTE_LEN].try_into().unwrap());
                    let second =
                        WaitSpec::from_le_bytes(copied[WaitSpec::BYTE_LEN..].try_into().unwrap());
                    assert_eq!(
                        first,
                        WaitSpec {
                            target: invocation,
                            interests: INVOCATION_TERMINAL,
                            flags: 0,
                            expected: 7,
                            user_key: 0,
                        }
                    );
                    assert_eq!(
                        second,
                        WaitSpec {
                            target: audit_stream_handle(),
                            interests: AUDIT_STREAM_READABLE,
                            flags: 0,
                            expected: expected_audit_sequences[snapshot_bytes.len()],
                            user_key: 1,
                        }
                    );
                    let handle =
                        RawHandle::new(80 + snapshot_bytes.len() as u32, 1, HandleType::Buffer)
                            .unwrap();
                    snapshot_bytes.push(copied);
                    snapshot_handles.push(handle);
                    live_snapshot = Some((handle, copied));
                    Ok(KernelCallSuccess {
                        words: [handle.raw(), byte_count as u64, 0],
                    })
                }
                DecodedKernelRequest::WaitControl(wait) => match wait.arguments {
                    WaitArguments::Many {
                        spec_count: 2,
                        spec_buffer,
                    } => {
                        assert_eq!(wait.deadline, deadline);
                        let (live_handle, copied) = live_snapshot.expect("snapshot must be live");
                        assert_eq!(spec_buffer, live_handle);
                        assert_eq!(snapshot_handles[wait_many_index], live_handle);
                        // The WaitMany receives the kernel-created immutable snapshot handle.
                        // The captured bytes above are the modeled synchronous input copy.
                        let observed = wait_observations[wait_many_index];
                        let result = KernelCallSuccess {
                            words: [
                                u64::from(observed.0),
                                observed.1,
                                pack_wait_observation(observed.0, observed.2),
                            ],
                        };
                        if wait_many_index < 3 {
                            active_batch = Some(wait_many_index);
                        } else {
                            active_batch = None;
                        }
                        let _ = copied;
                        wait_many_index += 1;
                        Ok(result)
                    }
                    WaitArguments::One {
                        target,
                        interests,
                        expected,
                    } => {
                        assert_eq!(call, original, "original WaitOne bytes/deadline changed");
                        assert_eq!(
                            (target, interests, expected),
                            (invocation, INVOCATION_TERMINAL, 7)
                        );
                        wait_one_calls.push(call);
                        Ok(KernelCallSuccess {
                            words: [0, 17, pack_wait_observation(0, INVOCATION_TERMINAL)],
                        })
                    }
                    _ => panic!("unexpected WaitControl arguments"),
                },
                DecodedKernelRequest::CapInvoke(request)
                    if request.control.operation() == META_OPERATION_CLOSE =>
                {
                    assert_eq!(request.deadline, AbsoluteDeadline::new(0, 0));
                    let (handle, _) = live_snapshot.take().expect("snapshot must close once");
                    assert_eq!(request.target, handle);
                    closed_handles.push(handle);
                    Ok(KernelCallSuccess { words: [0, 0, 0] })
                }
                other => {
                    panic!("unexpected request; helper must not Start a new Invocation: {other:?}")
                }
            }
        },
    );

    assert_eq!(
        result,
        Ok(KernelCallSuccess {
            words: [0, 17, pack_wait_observation(0, INVOCATION_TERMINAL)]
        })
    );
    assert_eq!(wait_many_index, 5);
    assert_eq!(drained, 3);
    assert_eq!(audit_sequence, 103);
    assert_eq!(wait_one_calls, [original]);
    assert_eq!(snapshot_bytes.len(), 5);
    assert_eq!(closed_handles, snapshot_handles);
    assert!(live_snapshot.is_none());
    assert_eq!(prefix[0], sealed_prefix);
    assert_eq!(tail[0], batches[0]);
    assert_eq!(tail[1], batches[1]);
    assert_eq!(tail[2], batches[2]);
    assert_eq!(tail[3], sentinel);
}

#[test]
fn invoke_collecting_full_tail_fails_before_overwriting_or_waiting() {
    use runtime_native::trap::{KernelCallError, TrapCall};
    use shared::kernel_abi::{decode_request, DecodedKernelRequest, HandleType};

    let invocation = RawHandle::new(43, 2, HandleType::Invocation).unwrap();
    let call =
        TrapCall::wait_invocation_terminal(invocation, 4, AbsoluteDeadline::new(500, 2)).unwrap();
    let sealed_prefix = encoded_record(900);
    let sentinel = [0xa5; INVOCATION_AUDIT_RECORD_BYTES];
    let mut spool = [sealed_prefix, sentinel];
    let (prefix, tail) = spool.split_at_mut(1);
    let mut drained = tail.len();
    let mut audit_sequence = 4;
    let mut calls = 0;
    let error = super::invoke_collecting(
        call,
        tail,
        &mut drained,
        &mut audit_sequence,
        &mut false,
        &mut |request| {
            calls += 1;
            assert!(matches!(
                decode_request(request.call() as u64, request.words()),
                Ok(DecodedKernelRequest::CapInvoke(_))
            ));
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        },
    );
    assert_eq!(
        error,
        Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
    );
    assert_eq!(
        calls, 0,
        "no drain output slot exists, so no output write is possible"
    );
    assert_eq!(drained, 1);
    assert_eq!(audit_sequence, 4);
    assert_eq!(prefix[0], sealed_prefix);
    assert_eq!(tail[0], sentinel);
}

#[test]
fn invoke_collecting_wait_error_closes_snapshot_and_does_not_replay_wait_one() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, DecodedKernelRequest, HandleType, WaitArguments, META_OPERATION_CLOSE,
        PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    };
    use shared::system_boot::{audit_process_self_handle, audit_stream_handle};

    let invocation = RawHandle::new(44, 1, HandleType::Invocation).unwrap();
    let deadline = AbsoluteDeadline::new(700, 3);
    let original = TrapCall::wait_invocation_terminal(invocation, 8, deadline).unwrap();
    let snapshot = RawHandle::new(90, 1, HandleType::Buffer).unwrap();
    let mut tail = [[0x5a; INVOCATION_AUDIT_RECORD_BYTES]; 1];
    let before = tail[0];
    let mut drained = 0;
    let mut audit_sequence = 1;
    let mut snapshot_count = 0;
    let mut close_count = 0;
    let mut wait_one_count = 0;
    let mut saw_timeout = false;
    let error = super::invoke_collecting(
        original,
        &mut tail,
        &mut drained,
        &mut audit_sequence,
        &mut false,
        &mut |call| match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CapInvoke(request)
                if request.target == audit_stream_handle()
                    && request.control.operation() == AUDIT_STREAM_OPERATION_DRAIN =>
            {
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            }
            DecodedKernelRequest::CapInvoke(request)
                if request.target == audit_process_self_handle()
                    && request.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
            {
                snapshot_count += 1;
                Ok(KernelCallSuccess {
                    words: [snapshot.raw(), (WaitSpec::BYTE_LEN * 2) as u64, 0],
                })
            }
            DecodedKernelRequest::WaitControl(wait) => match wait.arguments {
                WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                } => {
                    assert_eq!(spec_buffer, snapshot);
                    assert_eq!(wait.deadline, deadline);
                    saw_timeout = true;
                    Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
                }
                WaitArguments::One { .. } => {
                    wait_one_count += 1;
                    Ok(KernelCallSuccess {
                        words: [0, 8, pack_wait_observation(0, INVOCATION_TERMINAL)],
                    })
                }
                _ => unreachable!(),
            },
            DecodedKernelRequest::CapInvoke(request)
                if request.target == snapshot
                    && request.control.operation() == META_OPERATION_CLOSE =>
            {
                close_count += 1;
                Ok(KernelCallSuccess { words: [0, 0, 0] })
            }
            other => panic!("unexpected call in timeout case: {other:?}"),
        },
    );
    assert_eq!(
        error,
        Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
    );
    assert!(saw_timeout);
    assert_eq!(snapshot_count, 1);
    assert_eq!(close_count, 1);
    assert_eq!(
        wait_one_count, 0,
        "timeout must return to the existing invocation cleanup owner"
    );
    assert_eq!(tail[0], before);
    assert_eq!(drained, 0);
}

#[test]
fn invoke_collecting_close_failure_rejects_even_terminal_observation() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, pack_wait_observation, DecodedKernelRequest, HandleType, WaitArguments,
        INVOCATION_TERMINAL, META_OPERATION_CLOSE, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    };
    use shared::system_boot::{audit_process_self_handle, audit_stream_handle};

    let invocation = RawHandle::new(45, 1, HandleType::Invocation).unwrap();
    let deadline = AbsoluteDeadline::new(701, 3);
    let original = TrapCall::wait_invocation_terminal(invocation, 9, deadline).unwrap();
    let snapshot = RawHandle::new(91, 1, HandleType::Buffer).unwrap();
    let mut tail = [[0x6b; INVOCATION_AUDIT_RECORD_BYTES]; 1];
    let before = tail[0];
    let mut drained = 0;
    let mut audit_sequence = 1;
    let mut close_count = 0;
    let mut wait_one_count = 0;
    let error = super::invoke_collecting(
        original,
        &mut tail,
        &mut drained,
        &mut audit_sequence,
        &mut false,
        &mut |call| match decode_request(call.call() as u64, call.words()).unwrap() {
            DecodedKernelRequest::CapInvoke(request)
                if request.target == audit_stream_handle()
                    && request.control.operation()
                        == shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN =>
            {
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            }
            DecodedKernelRequest::CapInvoke(request)
                if request.target == audit_process_self_handle()
                    && request.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
            {
                Ok(KernelCallSuccess {
                    words: [snapshot.raw(), (WaitSpec::BYTE_LEN * 2) as u64, 0],
                })
            }
            DecodedKernelRequest::WaitControl(wait) => match wait.arguments {
                WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                } => {
                    assert_eq!(spec_buffer, snapshot);
                    assert_eq!(wait.deadline, deadline);
                    Ok(KernelCallSuccess {
                        words: [0, 22, pack_wait_observation(0, INVOCATION_TERMINAL)],
                    })
                }
                WaitArguments::One { .. } => {
                    wait_one_count += 1;
                    Ok(KernelCallSuccess {
                        words: [0, 22, pack_wait_observation(0, INVOCATION_TERMINAL)],
                    })
                }
                _ => unreachable!(),
            },
            DecodedKernelRequest::CapInvoke(request)
                if request.target == snapshot
                    && request.control.operation() == META_OPERATION_CLOSE =>
            {
                close_count += 1;
                // Canonical success is [0,0,0]. This models a malformed positive payload.
                Ok(KernelCallSuccess { words: [1, 0, 0] })
            }
            other => panic!("unexpected call in close-failure case: {other:?}"),
        },
    );
    assert_eq!(error, Err(KernelCallError::NonCanonicalSuccess));
    assert_eq!(close_count, 1);
    assert_eq!(
        wait_one_count, 0,
        "terminal observation is not accepted if Close fails"
    );
    assert_eq!(tail[0], before);
    assert_eq!(drained, 0);
}

#[test]
fn call_raw_four_read_object_range_start_wouldblocks_drain_only_before_first_three_yields() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, AbsoluteDeadline, DecodedKernelRequest, HandleType, InvokeMode,
        KernelStatus, RawHandle, AUDIT_STREAM_RECORD_BYTES, CLOCK_OPERATION_NOW,
        META_OPERATION_CLOSE, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    };
    use shared::system_boot::{
        audit_stream_handle, m1_audit_initial_handles, AUDIT_BOOT_CLOCK_SLOT,
        AUDIT_PROCESS_SELF_SLOT, M1_AUDIT_CALL_DEADLINE_TICKS, M1_AUDIT_RAW_CLIENT_SLOT,
    };

    struct ReadRetryScript {
        request: Request,
        deadline: AbsoluteDeadline,
        live_snapshot: Option<RawHandle>,
        snapshots: usize,
        closes: usize,
        starts: usize,
        yields: usize,
        drains_this_yield: u8,
        drain_records: usize,
        drain_empty: usize,
        clock_calls: usize,
        close_error: bool,
        events: Vec<&'static str>,
    }
    impl ReadRetryScript {
        fn respond(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
            let decoded = decode_request(call.call() as u64, call.words())
                .expect("all calls are canonical public TrapCalls");
            match decoded {
                DecodedKernelRequest::CapInvoke(request)
                    if request.target
                        == m1_audit_initial_handles()[AUDIT_BOOT_CLOCK_SLOT as usize]
                        && request.control.operation() == CLOCK_OPERATION_NOW =>
                {
                    self.clock_calls += 1;
                    self.events.push("clock");
                    assert_eq!(call, TrapCall::clock_now(request.target).unwrap());
                    Ok(KernelCallSuccess { words: [100, 1, 1] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target
                        == m1_audit_initial_handles()[AUDIT_PROCESS_SELF_SLOT as usize]
                        && request.control.operation()
                            == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
                {
                    assert_eq!(request.deadline, self.deadline);
                    let byte_count = request.inline_words[1];
                    assert_eq!(
                        byte_count, 128,
                        "ReadObjectRange has the canonical 128-byte descriptor"
                    );
                    let encoded = self
                        .request
                        .encode_buffer_descriptor(self.deadline)
                        .unwrap();
                    assert_eq!(encoded.as_bytes().len(), 128);
                    let mut copied = [0u8; 128];
                    // SAFETY: SnapshotControlBuffer synchronously consumes this descriptor. The
                    // test copies its public input bytes before returning the immutable Buffer.
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            request.inline_words[0] as *const u8,
                            copied.as_mut_ptr(),
                            copied.len(),
                        );
                    }
                    assert_eq!(copied.as_slice(), encoded.as_bytes());
                    assert!(self.live_snapshot.is_none());
                    let handle =
                        RawHandle::new(100 + self.snapshots as u32, 1, HandleType::Buffer).unwrap();
                    self.snapshots += 1;
                    self.live_snapshot = Some(handle);
                    self.events.push("snapshot128");
                    Ok(KernelCallSuccess {
                        words: [handle.raw(), byte_count, 0],
                    })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.control.mode() == InvokeMode::Start
                        && request.target
                            == m1_audit_initial_handles()[M1_AUDIT_RAW_CLIENT_SLOT as usize] =>
                {
                    assert_eq!(request.control.operation(), self.request.operation());
                    assert_eq!(request.control.inline_count(), self.request.inline_count());
                    assert_eq!(
                        request.control.attachment_count(),
                        self.request.attachment_count()
                    );
                    assert_eq!(request.deadline, self.deadline);
                    assert_eq!(request.inline_words, self.request.inline_words());
                    assert_eq!(
                        request.descriptor,
                        self.live_snapshot.expect("snapshot precedes Start")
                    );
                    self.starts += 1;
                    self.events.push("start-wouldblock");
                    Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.control.operation() == META_OPERATION_CLOSE =>
                {
                    let live = self
                        .live_snapshot
                        .take()
                        .expect("descriptor closes once after each Start");
                    assert_eq!(request.target, live);
                    self.closes += 1;
                    self.events.push("descriptor-close");
                    if self.close_error {
                        return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
                    }
                    Ok(KernelCallSuccess { words: [0, 0, 0] })
                }
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == audit_stream_handle()
                        && request.control.operation()
                            == shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN =>
                {
                    assert_eq!(request.inline_words[1], AUDIT_STREAM_RECORD_BYTES);
                    if self.drains_this_yield == 0 {
                        assert!(self.yields < 3, "the fourth Start refusal must not Drain");
                        let record = encoded_record(1200 + self.yields as u64);
                        // SAFETY: Drain receives the live, exclusive output slot lent by the
                        // collector tail; this fake models its synchronous public copyout.
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                record.as_ptr(),
                                request.inline_words[0] as *mut u8,
                                INVOCATION_AUDIT_RECORD_BYTES,
                            );
                        }
                        self.drains_this_yield = 1;
                        self.drain_records += 1;
                        self.events.push("drain-record");
                        Ok(KernelCallSuccess {
                            words: [AUDIT_STREAM_RECORD_BYTES, 0, 0],
                        })
                    } else {
                        self.drains_this_yield = 0;
                        self.drain_empty += 1;
                        self.events.push("drain-wouldblock");
                        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                    }
                }
                DecodedKernelRequest::CurrentExecution(
                    shared::kernel_abi::CurrentExecutionRequest::Yield,
                ) => {
                    assert!(
                        self.live_snapshot.is_none(),
                        "descriptor Close precedes retry Yield"
                    );
                    assert_eq!(self.drains_this_yield, 0);
                    assert!(self.yields < 3, "no fifth Start and no trailing Yield");
                    self.yields += 1;
                    self.events.push("yield");
                    Ok(KernelCallSuccess { words: [0, 0, 0] })
                }
                other => panic!("unexpected typed call: {other:?}"),
            }
        }
    }

    for close_error in [false, true] {
        let request = Request::ReadObjectRange {
            object_id: [0x31, 0x32, 0x33, 0x34],
            object_offset: 0,
            requested_bytes: 64,
            buffer_offset: 0,
            buffer: RawHandle::new(55, 1, HandleType::Buffer).unwrap(),
        };
        let deadline = AbsoluteDeadline::new(100 + M1_AUDIT_CALL_DEADLINE_TICKS, 1);
        let mut script = ReadRetryScript {
            request,
            deadline,
            live_snapshot: None,
            snapshots: 0,
            closes: 0,
            starts: 0,
            yields: 0,
            drains_this_yield: 0,
            drain_records: 0,
            drain_empty: 0,
            clock_calls: 0,
            close_error,
            events: Vec::new(),
        };
        let prefix = encoded_record(1199);
        let mut spool = [[0xa5; INVOCATION_AUDIT_RECORD_BYTES]; 9];
        spool[0] = prefix;
        let mut used = 1usize;
        let mut readiness = 17u64;
        let mut start_refused = false;
        let result = super::call_raw(request, &mut |call| {
            let mut newly_drained = 0usize;
            let output = super::invoke_collecting(
                call,
                &mut spool[used..],
                &mut newly_drained,
                &mut readiness,
                &mut start_refused,
                &mut |inner| script.respond(inner),
            );
            used += newly_drained;
            output
        });
        if close_error {
            assert_eq!(
                result,
                Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess))
            );
            assert_eq!(
                script.events,
                [
                    "clock",
                    "snapshot128",
                    "start-wouldblock",
                    "descriptor-close"
                ]
            );
            assert_eq!(
                (
                    script.clock_calls,
                    script.snapshots,
                    script.starts,
                    script.closes
                ),
                (1, 1, 1, 1)
            );
            assert_eq!((script.yields, script.drain_records, used), (0, 0, 1));
            assert_eq!(spool[0], prefix);
            assert_eq!(&spool[1..], &[[0xa5; INVOCATION_AUDIT_RECORD_BYTES]; 8]);
            continue;
        }
        assert_eq!(
            result,
            Err(RawCallError::StartRefused(KernelStatus::WouldBlock))
        );
        assert_eq!(
            (
                script.clock_calls,
                script.snapshots,
                script.starts,
                script.closes
            ),
            (1, 4, 4, 4)
        );
        assert_eq!(
            (script.yields, script.drain_records, script.drain_empty),
            (3, 3, 3)
        );
        assert_eq!(used, 4);
        assert_eq!(spool[0], prefix, "the sealed prefix remains untouched");
        assert_eq!(
            &spool[1..4],
            &[
                encoded_record(1200),
                encoded_record(1201),
                encoded_record(1202)
            ]
        );
        assert_eq!(&spool[4..], &[[0xa5; INVOCATION_AUDIT_RECORD_BYTES]; 5]);
        let mut expected = vec!["clock"];
        for _ in 0..3 {
            expected.extend([
                "snapshot128",
                "start-wouldblock",
                "descriptor-close",
                "drain-record",
                "drain-wouldblock",
                "yield",
            ]);
        }
        expected.extend(["snapshot128", "start-wouldblock", "descriptor-close"]);
        assert_eq!(script.events, expected);
    }
}

#[test]
fn start_refusal_latch_is_typed_endpoint_scoped_and_a_new_start_clears_it() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{AbsoluteDeadline, HandleType, KernelStatus, RawHandle};
    use shared::memory_service::{MmSystemMemoryRequest, MmSystemMemoryRequestId};
    use shared::system_boot::{
        m1_audit_initial_handles, M1_AUDIT_MEMORY_CLIENT_SLOT, M1_AUDIT_RAW_CLIENT_SLOT,
        M1_AUDIT_RAW_PROFILE_KEY,
    };

    let handles = m1_audit_initial_handles();
    let end = AbsoluteDeadline::new(900, 1);
    let raw_request = Request::ReadObjectRange {
        object_id: [1, 2, 3, 4],
        object_offset: 0,
        requested_bytes: 1,
        buffer_offset: 0,
        buffer: RawHandle::new(71, 1, HandleType::Buffer).unwrap(),
    };
    let raw_start = TrapCall::raw_store_service_invoke_start(
        handles[M1_AUDIT_RAW_CLIENT_SLOT as usize],
        raw_request,
        RawHandle::new(71, 1, HandleType::Buffer).unwrap(),
        end,
    )
    .unwrap();
    let mm_start = TrapCall::mm_system_memory_invoke_start(
        handles[M1_AUDIT_MEMORY_CLIENT_SLOT as usize],
        MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request: MmSystemMemoryRequestId::new(1).unwrap(),
            profile_key: M1_AUDIT_RAW_PROFILE_KEY,
        },
        RawHandle::INVALID,
        end,
    )
    .unwrap();
    let wrong_endpoint = TrapCall::raw_store_service_invoke_start(
        RawHandle::new(900, 1, HandleType::Endpoint).unwrap(),
        raw_request,
        RawHandle::new(71, 1, HandleType::Buffer).unwrap(),
        end,
    )
    .unwrap();

    let mut tail = [[0x5a; INVOCATION_AUDIT_RECORD_BYTES]; 3];
    let mut drained = 0usize;
    let mut sequence = 4u64;
    let mut refused = false;
    let mut seen = Vec::new();
    let mut run_start = |call, latch: &mut bool, answer| {
        super::invoke_collecting(
            call,
            &mut tail,
            &mut drained,
            &mut sequence,
            latch,
            &mut |issued| {
                seen.push(issued);
                answer
            },
        )
    };
    assert_eq!(
        run_start(
            raw_start,
            &mut refused,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        ),
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
    );
    assert!(
        refused,
        "the exact sealed Raw initial endpoint may set the latch"
    );
    assert_eq!(
        run_start(
            mm_start,
            &mut refused,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        ),
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
    );
    assert!(
        refused,
        "the exact sealed MM initial endpoint may set the latch"
    );

    // A canonical successful next Start clears the previous refusal before the callback. The
    // provider's Pending result is delivered later by its Invocation; the following Yield must
    // not reuse the old refusal and must not add a Drain.
    let invocation = RawHandle::new(72, 1, HandleType::Invocation).unwrap();
    assert_eq!(
        run_start(
            raw_start,
            &mut refused,
            Ok(KernelCallSuccess {
                words: [invocation.raw(), 0, 0]
            })
        ),
        Ok(KernelCallSuccess {
            words: [invocation.raw(), 0, 0]
        })
    );
    assert!(!refused);
    assert_eq!(
        run_start(
            TrapCall::yield_now(),
            &mut refused,
            Ok(KernelCallSuccess { words: [0, 0, 0] })
        ),
        Ok(KernelCallSuccess { words: [0, 0, 0] })
    );

    refused = true; // model stale state from a preceding logical call
    assert_eq!(
        run_start(
            wrong_endpoint,
            &mut refused,
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        ),
        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
    );
    assert!(
        !refused,
        "same status from an unapproved endpoint is not an Audit Start refusal"
    );
    refused = true;
    assert_eq!(
        run_start(
            raw_start,
            &mut refused,
            Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
        ),
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
    );
    assert!(
        !refused,
        "other Start errors clear and do not set the latch"
    );
    refused = true;
    assert_eq!(
        run_start(
            raw_start,
            &mut refused,
            Ok(KernelCallSuccess { words: [0, 0, 0] })
        ),
        Ok(KernelCallSuccess { words: [0, 0, 0] })
    );
    assert!(
        !refused,
        "a noncanonical typed Start success is not a refusal"
    );
    assert_eq!(seen[3], TrapCall::yield_now());
    assert_eq!(seen.len(), 7, "no stale Drain before the Yield");
}

#[test]
fn refused_start_retry_yield_error_is_returned_once_without_retry() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{AbsoluteDeadline, HandleType, KernelStatus, RawHandle};
    use shared::system_boot::{m1_audit_initial_handles, M1_AUDIT_RAW_CLIENT_SLOT};

    let request = Request::ReadObjectRange {
        object_id: [1, 2, 3, 4],
        object_offset: 0,
        requested_bytes: 1,
        buffer_offset: 0,
        buffer: RawHandle::new(81, 1, HandleType::Buffer).unwrap(),
    };
    let start = TrapCall::raw_store_service_invoke_start(
        m1_audit_initial_handles()[M1_AUDIT_RAW_CLIENT_SLOT as usize],
        request,
        RawHandle::new(81, 1, HandleType::Buffer).unwrap(),
        AbsoluteDeadline::new(800, 1),
    )
    .unwrap();
    let mut tail = [[0x7c; INVOCATION_AUDIT_RECORD_BYTES]; 2];
    let mut drained = 0usize;
    let mut sequence = 9u64;
    let mut refused = false;
    let mut events = Vec::new();
    let _ = super::invoke_collecting(
        start,
        &mut tail,
        &mut drained,
        &mut sequence,
        &mut refused,
        &mut |call| {
            events.push("start");
            assert_eq!(call, start);
            Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
        },
    );
    assert!(refused);
    let error = super::invoke_collecting(
        TrapCall::yield_now(),
        &mut tail,
        &mut drained,
        &mut sequence,
        &mut refused,
        &mut |call| match shared::kernel_abi::decode_request(call.call() as u64, call.words())
            .unwrap()
        {
            shared::kernel_abi::DecodedKernelRequest::CapInvoke(request)
                if request.target == shared::system_boot::audit_stream_handle()
                    && request.control.operation()
                        == shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN =>
            {
                events.push("drain");
                Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
            }
            shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
                shared::kernel_abi::CurrentExecutionRequest::Yield,
            ) => {
                events.push("yield");
                Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
            }
            other => panic!("unexpected request {other:?}"),
        },
    );
    assert_eq!(
        error,
        Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
    );
    assert_eq!(events, ["start", "drain", "yield"]);
    assert!(
        !refused,
        "one retry Yield consumes the latch even when Yield fails"
    );
    assert_eq!(drained, 0);
}

#[test]
fn full_tail_and_partial_drain_error_preserve_only_completed_records() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, DecodedKernelRequest, KernelStatus, AUDIT_STREAM_RECORD_BYTES,
    };
    use shared::system_boot::audit_stream_handle;

    let mut sequence = 2u64;
    let mut refused = true;
    let mut full = [[0x91; INVOCATION_AUDIT_RECORD_BYTES]; 1];
    let mut count = 1usize;
    let mut calls = 0;
    let error = super::invoke_collecting(
        TrapCall::yield_now(),
        &mut full,
        &mut count,
        &mut sequence,
        &mut refused,
        &mut |_| {
            calls += 1;
            panic!("full tail must fail before DRAIN/Yield");
        },
    );
    assert_eq!(
        error,
        Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
    );
    assert_eq!(
        (calls, count, full[0]),
        (0, 1, [0x91; INVOCATION_AUDIT_RECORD_BYTES])
    );

    let record = encoded_record(903);
    let mut tail = [[0x92; INVOCATION_AUDIT_RECORD_BYTES]; 2];
    let mut count = 0usize;
    refused = true;
    let mut events = Vec::new();
    let mut drain_calls = 0usize;
    let error = super::invoke_collecting(
        TrapCall::yield_now(),
        &mut tail,
        &mut count,
        &mut sequence,
        &mut refused,
        &mut |call| {
            match decode_request(call.call() as u64, call.words()).unwrap() {
                DecodedKernelRequest::CapInvoke(request)
                    if request.target == audit_stream_handle()
                        && request.control.operation()
                            == shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN =>
                {
                    events.push("drain");
                    if drain_calls == 0 {
                        drain_calls += 1;
                        // SAFETY: canonical synchronous Drain output into the borrowed first slot.
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                record.as_ptr(),
                                request.inline_words[0] as *mut u8,
                                INVOCATION_AUDIT_RECORD_BYTES,
                            );
                        }
                        Ok(KernelCallSuccess {
                            words: [AUDIT_STREAM_RECORD_BYTES, 0, 0],
                        })
                    } else {
                        drain_calls += 1;
                        Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
                    }
                }
                other => {
                    events.push("unexpected");
                    panic!("no Yield after Drain error: {other:?}")
                }
            }
        },
    );
    assert_eq!(
        error,
        Err(KernelCallError::Kernel(KernelStatus::OperationDenied))
    );
    assert_eq!(events, ["drain", "drain"]);
    assert_eq!(count, 1);
    assert_eq!(tail[0], record);
    assert_eq!(tail[1], [0x92; INVOCATION_AUDIT_RECORD_BYTES]);
}

#[test]
fn recovery_raw_retries_fifth_start_after_close_and_sleep() {
    use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
    use shared::kernel_abi::{
        decode_request, AbsoluteDeadline, DecodedKernelRequest, HandleType, InvokeMode,
        KernelStatus, RawHandle, WaitArguments, CLOCK_OPERATION_NOW, INVOCATION_OPERATION_TAKE_RESULT,
        INVOCATION_TERMINAL, META_OPERATION_CLOSE, PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
    };
    use shared::system_boot::{
        m1_audit_initial_handles, AUDIT_BOOT_CLOCK_SLOT, AUDIT_PROCESS_SELF_SLOT,
        M1_AUDIT_CALL_DEADLINE_TICKS, M1_AUDIT_RAW_CLIENT_SLOT,
    };

    struct Script {
        request: Request,
        end: AbsoluteDeadline,
        invocation: RawHandle,
        descriptor: Option<RawHandle>,
        fail_close: bool,
        starts: usize,
        snapshots: usize,
        closes: usize,
        clocks: usize,
        sleeps: usize,
        yields: usize,
        ticks: u64,
        events: Vec<&'static str>,
        start_ends: Vec<AbsoluteDeadline>,
    }
    impl Script {
        unsafe fn respond(&mut self, call: TrapCall) -> Result<KernelCallSuccess, KernelCallError> {
            let decoded = decode_request(call.call() as u64, call.words()).unwrap();
            let handles = m1_audit_initial_handles();
            let event = match decoded {
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[AUDIT_BOOT_CLOCK_SLOT as usize]
                        && cap.control.operation() == CLOCK_OPERATION_NOW => "clock",
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[AUDIT_PROCESS_SELF_SLOT as usize]
                        && cap.control.operation() == PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
                {
                    assert_eq!(cap.deadline, self.end);
                    let encoded = self.request.encode_buffer_descriptor(self.end).unwrap();
                    assert_eq!(cap.inline_words[1] as usize, encoded.as_bytes().len());
                    let bytes = core::slice::from_raw_parts(cap.inline_words[0] as *const u8, encoded.as_bytes().len());
                    assert_eq!(bytes, encoded.as_bytes());
                    assert!(self.descriptor.is_none());
                    "snapshot"
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == handles[M1_AUDIT_RAW_CLIENT_SLOT as usize]
                        && cap.control.mode() == InvokeMode::Start =>
                {
                    assert_eq!(cap.control.operation(), self.request.operation());
                    assert_eq!(cap.deadline, self.end);
                    assert_eq!(cap.inline_words, self.request.inline_words());
                    assert_eq!(cap.descriptor, self.descriptor.unwrap());
                    "start"
                }
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.control.operation() == META_OPERATION_CLOSE
                        && self.descriptor == Some(cap.target) => "descriptor-close",
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == self.invocation
                        && cap.control.operation() == INVOCATION_OPERATION_TAKE_RESULT => "take",
                DecodedKernelRequest::CapInvoke(cap)
                    if cap.target == self.invocation
                        && cap.control.operation() == META_OPERATION_CLOSE => "invocation-close",
                DecodedKernelRequest::WaitControl(wait) => match wait.arguments {
                    WaitArguments::Many { spec_count: 0, spec_buffer }
                        if spec_buffer == RawHandle::INVALID => "sleep",
                    WaitArguments::One { target, interests, expected }
                        if target == self.invocation
                            && interests == INVOCATION_TERMINAL
                            && expected == 0 => "wait",
                    other => panic!("unexpected wait args: {other:?}"),
                },
                DecodedKernelRequest::CurrentExecution(_) => "yield",
                other => panic!("unexpected raw call: {other:?}"),
            };
            self.events.push(event);
            match event {
                "clock" => {
                    self.clocks += 1;
                    self.ticks += 100;
                    Ok(KernelCallSuccess { words: [self.ticks, 1, 1] })
                }
                "snapshot" => {
                    let DecodedKernelRequest::CapInvoke(cap) = decoded else { unreachable!() };
                    let handle = RawHandle::new(100 + self.snapshots as u32, 1, HandleType::Buffer).unwrap();
                    self.snapshots += 1;
                    self.descriptor = Some(handle);
                    Ok(KernelCallSuccess { words: [handle.raw(), cap.inline_words[1], 0] })
                }
                "start" => {
                    let DecodedKernelRequest::CapInvoke(cap) = decoded else { unreachable!() };
                    self.starts += 1;
                    self.start_ends.push(cap.deadline);
                    if self.starts < 5 {
                        Err(KernelCallError::Kernel(KernelStatus::WouldBlock))
                    } else {
                        Ok(KernelCallSuccess { words: [self.invocation.raw(), 0, 0] })
                    }
                }
                "descriptor-close" => {
                    self.closes += 1;
                    self.descriptor = None;
                    if self.fail_close { Err(KernelCallError::Kernel(KernelStatus::WouldBlock)) }
                    else { Ok(KernelCallSuccess { words: [0; 3] }) }
                }
                "sleep" => {
                    assert!(self.descriptor.is_none(), "successful Close precedes Sleep");
                    let DecodedKernelRequest::WaitControl(wait) = decoded else { unreachable!() };
                    assert_eq!(wait.deadline.clock_epoch, self.end.clock_epoch);
                    self.sleeps += 1;
                    self.ticks = self.ticks.max(wait.deadline.ticks);
                    Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
                }
                "wait" => Ok(KernelCallSuccess { words: [0, 1, shared::kernel_abi::pack_wait_observation(0, INVOCATION_TERMINAL)] }),
                "take" => {
                    let DecodedKernelRequest::CapInvoke(cap) = decoded else { unreachable!() };
                    let envelope = InvocationResultEnvelope {
                        transport_status: KernelStatus::Success,
                        provider_status: Status::NotFound as u32,
                        delivery_status: KernelStatus::Success,
                        result_attachment_count: 0,
                        delivered_attachment_count: 0,
                        inline_words: [0; 2],
                        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                    };
                    let out = core::slice::from_raw_parts_mut(cap.inline_words[0] as *mut u8, cap.inline_words[1] as usize);
                    let bytes = envelope.encode(out).unwrap();
                    Ok(KernelCallSuccess { words: [bytes as u64, 0, 0] })
                }
                "invocation-close" => Ok(KernelCallSuccess { words: [0; 3] }),
                "yield" => { self.yields += 1; Ok(KernelCallSuccess { words: [0; 3] }) }
                other => panic!("unexpected event {other}"),
            }
        }
    }

    let request = Request::ReadRef { ref_key: [0x44; 4], buffer_offset: 0, buffer: buffer() };
    let end = AbsoluteDeadline::new(100 + M1_AUDIT_CALL_DEADLINE_TICKS, 1);
    let make = |fail_close| Script {
        request, end, invocation: RawHandle::new(120, 1, HandleType::Invocation).unwrap(),
        descriptor: None, fail_close, starts: 0, snapshots: 0, closes: 0, clocks: 0,
        sleeps: 0, yields: 0, ticks: 0, events: Vec::new(), start_ends: Vec::new(),
    };
    let mut script = make(false);
    let reply = super::call_raw_during_recovery(request, &mut |call| unsafe { script.respond(call) }).unwrap();
    assert_eq!(reply.status(), Status::NotFound);
    assert_eq!((script.starts, script.snapshots, script.closes, script.sleeps, script.yields), (5, 5, 5, 4, 0));
    assert_eq!(script.start_ends, vec![end; 5]);
    let mut expected = vec!["clock"];
    for attempt in 0..5 {
        expected.extend(["snapshot", "start", "descriptor-close"]);
        if attempt < 4 { expected.extend(["clock", "sleep", "clock"]); }
    }
    expected.extend(["wait", "take", "invocation-close"]);
    assert_eq!(script.events, expected);

    let mut unknown_close = make(true);
    assert_eq!(super::call_raw_during_recovery(request, &mut |call| unsafe { unknown_close.respond(call) }),
        Err(RawCallError::Kernel(runtime_native::trap::KernelCallError::NonCanonicalSuccess)));
    assert_eq!((unknown_close.starts, unknown_close.closes, unknown_close.sleeps, unknown_close.yields), (1, 1, 0, 0));
    assert_eq!(unknown_close.events, ["clock", "snapshot", "start", "descriptor-close"]);

    // The recovery Sleep also returns control through the original collecting callback.
    // A refused Start must drain its unused tail before sleeping, without touching a prefix.
    let sleep = TrapCall::sleep_until(AbsoluteDeadline::new(800, 1)).unwrap();
    let mut tail = [[0x5a; INVOCATION_AUDIT_RECORD_BYTES]; 1];
    let mut drained = 0;
    let mut sequence = 0;
    let mut refused = true;
    let mut events = Vec::new();
    assert_eq!(super::invoke_collecting(sleep, &mut tail, &mut drained, &mut sequence, &mut refused,
        &mut |call| {
            if call == sleep { events.push("sleep"); }
            else {
                let DecodedKernelRequest::CapInvoke(cap) = decode_request(call.call() as u64, call.words()).unwrap() else { panic!("expected Drain") };
                assert_eq!(cap.target, shared::system_boot::audit_stream_handle());
                assert_eq!(cap.control.operation(), shared::kernel_abi::AUDIT_STREAM_OPERATION_DRAIN);
                events.push("drain");
                return Err(KernelCallError::Kernel(KernelStatus::WouldBlock));
            }
            Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded))
        }), Err(KernelCallError::Kernel(KernelStatus::DeadlineExceeded)));
    assert_eq!(events, ["drain", "sleep"]);
    assert!(!refused);
    assert_eq!(drained, 0);
    assert_eq!(tail, [[0x5a; INVOCATION_AUDIT_RECORD_BYTES]; 1]);
}
