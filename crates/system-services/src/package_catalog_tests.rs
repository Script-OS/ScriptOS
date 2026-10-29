extern crate std;

use super::*;
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
use shared::kernel_abi::*;
use shared::package_catalog_service::{self as receipt, Observation};
use std::vec::Vec;

pub(crate) const STORE: [u8; 32] = [0x55; 32];
const REVISION: [u8; 32] = [7; 32];
const WINNER: [u8; 32] = [0x33; 32];
const REF_SEQUENCE: u64 = 100;

pub(crate) fn catalog_bytes() -> Vec<u8> {
    let mut bytes = Vec::from(*b"SOSBCAT1");
    bytes.extend_from_slice(&[1, 0, 32, 0, 1, 0, 0, 0]);
    bytes.extend_from_slice(&42u32.to_le_bytes());
    bytes.extend_from_slice(&146u32.to_le_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&[0, 0, 0, 0, 3, 0, 0, 0]);
    bytes.extend_from_slice(b"run");
    bytes.extend_from_slice(&[0; 61]);
    bytes.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
    bytes.extend_from_slice(&REVISION);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

pub(crate) fn observed_published_ref(revision: [u8; 32]) -> Option<([u8; 32], u64)> {
    (revision == REVISION).then_some((WINNER, REF_SEQUENCE))
}

#[test]
fn published_catalog_matches_machine_binding_and_revision_ref() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    assert_eq!(verified.commitment(), expected.commitment());
    assert_eq!(verified.catalog().action_count(), 1);
    assert_eq!(
        verified.catalog().forest().node(0).unwrap().revision(),
        REVISION
    );
}

#[test]
fn verified_catalog_exposes_one_publication_per_forest_node() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    assert_eq!(
        verified.publications().len(),
        verified.catalog().forest().node_count()
    );
    assert_eq!(verified.publications()[0].revision, REVISION);
    assert_eq!(verified.publications()[0].winner_record_id, WINNER);
    assert_eq!(verified.publications()[0].ref_sequence, REF_SEQUENCE);
}

#[test]
fn absent_revision_ref_does_not_satisfy_a_nonempty_catalog() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    assert!(matches!(
        verify_published_catalog(expected, STORE, &bytes, |_| None),
        Err(Error::Unpublished)
    ));
}

#[test]
fn empty_journal_cannot_negate_an_offline_published_catalog() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    let mut output = [0; receipt::MAX_OBSERVATION_BYTES];
    let written = encode_catalog_observation(expected, &verified, &mut output).unwrap();
    let observation = Observation::parse(expected, &output[..written]).unwrap();
    assert_eq!(observation.nodes[0].revision, REVISION);
    assert_eq!(observation.nodes[0].winner_record_id, WINNER);
    assert_eq!(observation.nodes[0].ref_sequence, REF_SEQUENCE);
}

#[test]
fn machine_catalog_observation_preserves_actions_sharing_package_nodes() {
    let bytes = include_bytes!("../../../machines/qemu-virt-m1-catalog.bin");
    let catalog = Catalog::parse(bytes).unwrap();
    assert!(catalog.action_count() > catalog.forest().node_count());
    let action_count = catalog.action_count();
    let node_count = catalog.forest().node_count();
    let expected = CatalogBinding::for_catalog(STORE, &catalog).unwrap();
    let verified = verify_published_catalog(expected, STORE, bytes, |revision| {
        Some((revision, REF_SEQUENCE))
    })
    .unwrap();
    let mut output = [0; receipt::MAX_OBSERVATION_BYTES];
    let written = encode_catalog_observation(expected, &verified, &mut output).unwrap();
    let observation = Observation::parse(expected, &output[..written]).unwrap();
    assert_eq!(usize::from(observation.action_count), action_count);
    assert_eq!(usize::from(observation.node_count), node_count);
    assert_eq!(
        written,
        receipt::OBSERVATION_HEADER_BYTES + node_count * receipt::NODE_BYTES
    );
}

#[test]
fn wrong_store_or_commitment_is_binding_not_publication() {
    let bytes = catalog_bytes();
    let catalog = Catalog::parse(&bytes).unwrap();
    let expected = CatalogBinding::for_catalog(STORE, &catalog).unwrap();
    assert!(matches!(
        verify_published_catalog(expected, [0x66; 32], &bytes, observed_published_ref),
        Err(Error::Catalog(shared::bootstrap_catalog::Error::Binding))
    ));
    let other = CatalogBinding::for_catalog([0x66; 32], &catalog).unwrap();
    assert!(matches!(
        verify_published_catalog(other, STORE, &bytes, observed_published_ref),
        Err(Error::Catalog(shared::bootstrap_catalog::Error::Binding))
    ));
}

#[test]
fn zero_or_max_ref_sequence_is_unpublished() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    for sequence in [0, u64::MAX] {
        assert!(matches!(
            verify_published_catalog(expected, STORE, &bytes, |_| Some((WINNER, sequence))),
            Err(Error::Unpublished)
        ));
    }
    assert!(matches!(
        verify_published_catalog(expected, STORE, &bytes, |_| Some(([0; 32], REF_SEQUENCE))),
        Err(Error::Unpublished)
    ));
}

#[test]
fn a_published_node_does_not_cover_a_different_catalog_revision() {
    let mut bytes = catalog_bytes();
    bytes[110] = 8;
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    assert!(matches!(
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref),
        Err(Error::Unpublished)
    ));
}

#[test]
fn published_catalog_encodes_a_receipt_bound_to_the_machine_expectation() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES + 1];
    let written = encode_catalog_observation(expected, &verified, &mut output).unwrap();
    assert_eq!(
        written,
        receipt::OBSERVATION_HEADER_BYTES + receipt::NODE_BYTES
    );
    assert!(output[written..].iter().all(|b| *b == 0xa5));
    let observation = Observation::parse(expected, &output[..written]).unwrap();
    assert_eq!(observation.store_id, STORE);
    assert_eq!(observation.commitment, expected.commitment());
    assert_eq!(observation.node_count, 1);
    assert_eq!(observation.action_count, 1);
    assert_eq!(observation.nodes[0].revision, REVISION);
    assert_eq!(observation.nodes[0].winner_record_id, WINNER);
    assert_eq!(observation.nodes[0].ref_sequence, REF_SEQUENCE);
    let other = CatalogBinding::for_catalog([0x66; 32], &Catalog::parse(&bytes).unwrap()).unwrap();
    assert_eq!(
        Observation::parse(other, &output[..written]),
        Err(receipt::Error::Binding)
    );
    assert!(matches!(
        encode_catalog_observation(expected, &verified, &mut [0; 16]),
        Err(Error::Observation(receipt::Error::Output))
    ));
}

fn policy() -> CallerPolicy {
    CallerPolicy::new(ProcessBootContextObservation::new(7, 8, 1).unwrap(), 11).unwrap()
}

fn catalog_request() -> receipt::Request {
    receipt::Request::DescribeCatalog {
        buffer_offset: 13,
        buffer: RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
    }
}

fn envelope(request: receipt::Request, role: u64) -> ReceivedInvocationEnvelope {
    let caller = ReceivedCallerIdentity {
        process_slot: role as u32,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 1,
        subject_primary: 7,
        subject_role: role,
        workspace_id: 1,
        package_instance_id: role + 100,
        issuer_revision: 7,
    };
    let mut words = [0; MAX_DESCRIPTOR_WORDS as usize];
    let descriptors = request.descriptor_words();
    let descriptor_count = request.descriptor_word_count() as usize;
    words[..descriptor_count].copy_from_slice(&descriptors[..descriptor_count]);
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    attachments[0] = request.buffer();
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: receipt::INTERFACE_REVISION,
        operation: request.operation(),
        inline_count: 0,
        descriptor_word_count: request.descriptor_word_count(),
        attachment_count: 1,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(1_000_000, 1),
        call_slot: 1,
        call_generation: 2,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: 12,
        endpoint_generation: 3,
        endpoint_epoch: 4,
        origin: caller,
        current_sender: caller,
        inline_words: [0; MAX_INLINE_WORDS as usize],
        descriptor_words: words,
        attachments,
    }
}

#[test]
fn caller_policy_rejects_zero_and_own_root_roles() {
    let context = ProcessBootContextObservation::new(7, 8, 1).unwrap();
    for role in [0, 8] {
        assert_eq!(
            CallerPolicy::new(context, role),
            Err(Error::InvalidCallerPolicy)
        );
    }
    assert!(CallerPolicy::new(context, 11).is_ok());
}

#[test]
fn only_the_assembler_role_may_describe_catalog() {
    let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES];
    assert_eq!(
        reply_to_received_request(policy(), envelope(catalog_request(), 10), None, &mut output),
        Err(Error::NotAuthorized)
    );
    assert_eq!(
        reply_to_received_request(policy(), envelope(catalog_request(), 12), None, &mut output),
        Err(Error::NotAuthorized)
    );
    let reply =
        reply_to_received_request(policy(), envelope(catalog_request(), 11), None, &mut output)
            .unwrap();
    assert_eq!(reply.status(), receipt::Status::Unavailable);
    assert_eq!(reply.inline_words(), [0, 0]);
    assert!(output.iter().all(|byte| *byte == 0xa5));
}

#[test]
fn authorized_assembler_receives_the_encoded_receipt_when_catalog_is_bound() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES];
    let reply = reply_to_received_request(
        policy(),
        envelope(catalog_request(), 11),
        Some((expected, &verified)),
        &mut output,
    )
    .unwrap();
    let written = receipt::OBSERVATION_HEADER_BYTES + receipt::NODE_BYTES;
    assert_eq!(reply.status(), receipt::Status::Success);
    assert_eq!(reply.inline_words(), [written as u64, 0]);
    let observation = Observation::parse(expected, &output[..written]).unwrap();
    assert_eq!(observation.commitment, expected.commitment());
    assert_eq!(observation.nodes[0].winner_record_id, WINNER);
    assert!(output[written..].iter().all(|b| *b == 0xa5));
    let mut denied = [0xa5; receipt::MAX_OBSERVATION_BYTES];
    assert_eq!(
        reply_to_received_request(
            policy(),
            envelope(catalog_request(), 10),
            Some((expected, &verified)),
            &mut denied,
        ),
        Err(Error::NotAuthorized)
    );
    assert!(denied.iter().all(|byte| *byte == 0xa5));
}

fn range_request(offset: u64, requested: u64) -> receipt::Request {
    receipt::Request::ReadCatalogRange {
        catalog_offset: offset,
        requested_bytes: requested,
        buffer_offset: 13,
        buffer: RawHandle::new(1, 1, HandleType::Buffer).unwrap(),
    }
}

#[test]
fn m1_peer_assembler_reads_approved_packages_and_acquires_source_with_exact_machine_pair() {
    use shared::boot_policy::{M1RawStoreCallerBinding, M1RawStorePolicyProfile,
        M1RawStoreRootBuildProfile, M1_RAW_STORE_CALLERS};
    let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[index],
        domain: shared::raw_store::RawStoreDomainId::new(index as u64 + 1).unwrap(),
        operation_mask: 1,
    });
    let profile = M1RawStoreRootBuildProfile::new(
        M1RawStorePolicyProfile::new(&rows).unwrap(), 77, 83, 8, 11, 22, 104,
    ).unwrap();
    let peer_policy = CallerPolicy::new_m1(
        ProcessBootContextObservation::new(7, 8, 1).unwrap(), profile,
    ).unwrap();
    let remote = |request| {
        let mut received = envelope(request, 104);
        received.origin.workspace_id = 22;
        received.origin.subject_primary = 9;
        received.origin.issuer_revision = 9;
        received.current_sender = received.origin;
        received
    };
    assert_eq!(policy().authorize(remote(catalog_request())), Err(Error::NotAuthorized));
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified = verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    for request in [catalog_request(), range_request(32, 8)] {
        let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES];
        let reply = reply_to_received_request(peer_policy, remote(request),
            Some((expected, &verified)), &mut output).unwrap();
        assert_eq!(reply.status(), receipt::Status::Success);
        if matches!(request, receipt::Request::DescribeCatalog { .. }) {
            let observation = Observation::parse(expected, &output[..reply.inline_words()[0] as usize]).unwrap();
            assert_eq!(observation.nodes[0].winner_record_id, WINNER);
        } else {
            assert_eq!(reply.inline_words(), [bytes.len() as u64, 8]);
            assert_eq!(&output[..8], &bytes[32..40]);
        }
    }
    for change in 0..7 {
        let mut wrong = remote(catalog_request());
        match change {
            0 => wrong.origin.workspace_id += 1,
            1 => wrong.origin.subject_role += 1,
            2 => {
                wrong.origin.subject_kind = ReceivedSubjectKind::User;
                wrong.origin.issuer_kind = ReceivedIssuerKind::Assembler;
                wrong.origin.subject_role = 0;
            }
            3 => { wrong.delegated = true; wrong.delegation_depth = 1; }
            4 => wrong.expects_reply = false,
            5 => wrong.origin.issuer_revision += 1,
            _ => wrong.current_sender.package_instance_id += 1,
        }
        if change != 6 { wrong.current_sender = wrong.origin; }
        let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES];
        assert!(reply_to_received_request(peer_policy, wrong,
            Some((expected, &verified)), &mut output).is_err(), "drift {change}");
        assert!(output.iter().all(|byte| *byte == 0xa5));
    }
    for operation in [receipt::READ_RECORD_RANGE, receipt::READ_CONTENT_RANGE,
        receipt::READ_PROVENANCE_RANGE] {
        let component = component_request(operation, REVISION);
        assert_eq!(peer_policy.authorize(remote(component)), Ok(component));
        assert_eq!(peer_policy.authorize(envelope(component, 11)), Ok(component));
    }
    let acquire = receipt::Request::AcquireSource { revision: REVISION, object_index: 0 };
    let mut received_acquire = remote(acquire);
    received_acquire.attachment_count = 0;
    assert!(received_acquire.is_well_formed());
    assert_eq!(peer_policy.authorize(received_acquire), Ok(acquire));
    assert_eq!(policy().authorize(received_acquire), Err(Error::NotAuthorized));
}

fn component_request(operation: OperationId, revision: [u8; 32]) -> receipt::Request {
    let buffer = RawHandle::new(1, 1, HandleType::Buffer).unwrap();
    match operation {
        receipt::READ_RECORD_RANGE => receipt::Request::ReadRecordRange {
            revision,
            record_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        receipt::READ_CONTENT_RANGE => receipt::Request::ReadContentRange {
            revision,
            object_index: 0,
            content_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        receipt::READ_PROVENANCE_RANGE => receipt::Request::ReadProvenanceRange {
            revision,
            provenance_offset: 2,
            requested_bytes: 4,
            buffer_offset: 13,
            buffer,
        },
        _ => panic!("not a Package component range operation"),
    }
}

#[test]
fn authorized_assembler_reads_only_the_bound_catalog_range() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    let mut output = [0xa5; receipt::WINDOW_BYTES];
    let reply = reply_to_received_request(
        policy(),
        envelope(range_request(0, bytes.len() as u64), 11),
        Some((expected, &verified)),
        &mut output,
    )
    .unwrap();
    assert_eq!(reply.status(), receipt::Status::Success);
    assert_eq!(
        reply.inline_words(),
        [bytes.len() as u64, bytes.len() as u64]
    );
    assert_eq!(&output[..bytes.len()], bytes);
    assert!(output[bytes.len()..].iter().all(|&b| b == 0xa5));

    let mut second = [0xa5; receipt::WINDOW_BYTES];
    let reply = reply_to_received_request(
        policy(),
        envelope(range_request(32, 8), 11),
        Some((expected, &verified)),
        &mut second,
    )
    .unwrap();
    assert_eq!(reply.inline_words(), [bytes.len() as u64, 8]);
    assert_eq!(&second[..8], &bytes[32..40]);

    let mut past = [0xa5; receipt::WINDOW_BYTES];
    let reply = reply_to_received_request(
        policy(),
        envelope(range_request(bytes.len() as u64, 1), 11),
        Some((expected, &verified)),
        &mut past,
    )
    .unwrap();
    assert_eq!(reply.status(), receipt::Status::InvalidRequest);
    assert_eq!(reply.inline_words(), [0, 0]);
    assert!(past.iter().all(|&b| b == 0xa5));
}

#[test]
fn catalog_range_without_a_bound_catalog_is_unavailable() {
    let mut output = [0xa5; receipt::WINDOW_BYTES];
    let reply = reply_to_received_request(
        policy(),
        envelope(range_request(0, 32), 11),
        None,
        &mut output,
    )
    .unwrap();
    assert_eq!(reply.status(), receipt::Status::Unavailable);
    assert!(output.iter().all(|&b| b == 0xa5));
}

#[test]
fn component_ranges_decode_but_the_catalog_only_reply_path_never_serves_them() {
    let bytes = catalog_bytes();
    let expected = CatalogBinding::for_catalog(STORE, &Catalog::parse(&bytes).unwrap()).unwrap();
    let verified =
        verify_published_catalog(expected, STORE, &bytes, observed_published_ref).unwrap();
    for (operation, descriptor_words) in [
        (receipt::READ_RECORD_RANGE, 7),
        (receipt::READ_CONTENT_RANGE, 8),
        (receipt::READ_PROVENANCE_RANGE, 7),
    ] {
        let request = component_request(operation, REVISION);
        assert_eq!(request.operation(), operation);
        assert_eq!(request.descriptor_word_count(), descriptor_words);
        assert_eq!(policy().authorize(envelope(request, 11)), Ok(request));

        let mut output = [0xa5; receipt::WINDOW_BYTES];
        let reply = reply_to_received_request(
            policy(),
            envelope(request, 11),
            Some((expected, &verified)),
            &mut output,
        )
        .unwrap();
        assert_eq!(reply.status(), receipt::Status::Unavailable);
        assert_eq!(reply.inline_words(), [0, 0]);
        assert!(output.iter().all(|&byte| byte == 0xa5));
    }
}

#[test]
fn stale_or_different_caller_context_is_not_authorized() {
    let mut output = [0xa5; receipt::MAX_OBSERVATION_BYTES];
    let request = catalog_request();
    let mutations: [fn(&mut ReceivedInvocationEnvelope); 5] = [
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.subject_primary = 8;
            e.origin.issuer_revision = 8;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.workspace_id = 2;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.origin.subject_kind = ReceivedSubjectKind::User;
            e.origin.issuer_kind = ReceivedIssuerKind::Assembler;
            e.origin.subject_role = 0;
            e.current_sender = e.origin;
        },
        |e: &mut ReceivedInvocationEnvelope| {
            e.delegated = true;
            e.delegation_depth = 1;
        },
        |e: &mut ReceivedInvocationEnvelope| e.current_sender.package_instance_id = 999,
    ];
    for mutate in mutations {
        let mut received = envelope(request, 11);
        mutate(&mut received);
        assert!(received.is_well_formed());
        assert_eq!(
            reply_to_received_request(policy(), received, None, &mut output),
            Err(Error::NotAuthorized)
        );
    }
    assert!(output.iter().all(|byte| *byte == 0xa5));
}
