use shared::bootstrap_catalog::{CatalogBinding, MAX_ACTIONS};
use shared::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS,
    MAX_INLINE_WORDS,
};
use shared::package_catalog_service::{
    Error, Observation, Reply, Request, Status, DESCRIBE_CATALOG, INTERFACE_ID, INTERFACE_REVISION,
    MAX_DESCRIPTOR_BYTES, MAX_OBSERVATION_BYTES, NODE_BYTES, OBSERVATION_HEADER_BYTES,
    OPERATION_SET_ID, READ_CATALOG_RANGE, READ_CONTENT_RANGE, READ_PROVENANCE_RANGE,
    READ_RECORD_RANGE, WINDOW_BYTES,
};

fn buffer() -> RawHandle {
    RawHandle::new(7, 3, HandleType::Buffer).unwrap()
}

fn identity(generation: u32) -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 1,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::User,
        issuer_kind: ReceivedIssuerKind::Assembler,
        workspace_generation: generation,
        subject_primary: 9,
        subject_role: 0,
        workspace_id: 4,
        package_instance_id: 5,
        issuer_revision: 6,
    }
}

fn envelope(operation: OperationId, words: u8, offset: u64) -> ReceivedInvocationEnvelope {
    let mut descriptor = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
    descriptor[0] = offset;
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: INTERFACE_REVISION,
        operation,
        inline_count: 0,
        descriptor_word_count: words,
        attachment_count: 1,
        delegation_depth: 0,
        deadline: AbsoluteDeadline::new(10, 1),
        call_slot: 1,
        call_generation: 1,
        audit_trace_epoch: 1,
        audit_trace_sequence: 1,
        endpoint_slot: 1,
        endpoint_generation: 1,
        endpoint_epoch: 1,
        origin: identity(3),
        current_sender: identity(3),
        inline_words: [0; MAX_INLINE_WORDS as usize],
        descriptor_words: descriptor,
        attachments: [
            buffer(),
            RawHandle::INVALID,
            RawHandle::INVALID,
            RawHandle::INVALID,
            RawHandle::INVALID,
            RawHandle::INVALID,
            RawHandle::INVALID,
            RawHandle::INVALID,
        ],
    }
}

fn result(provider_status: u32, bytes: u64) -> InvocationResultEnvelope {
    InvocationResultEnvelope {
        transport_status: KernelStatus::Success,
        provider_status,
        delivery_status: KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: [bytes, 0],
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}

fn expected() -> CatalogBinding {
    CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
}

fn observation() -> Observation {
    let mut nodes = observation_nodes();
    nodes[0] = shared::package_catalog_service::NodePublication {
        revision: [7; 32],
        winner_record_id: [9; 32],
        ref_sequence: 100,
    };
    Observation {
        store_id: [1; 32],
        object_id: [2; 32],
        commitment: [3; 32],
        byte_length: 146,
        action_count: 1,
        node_count: 1,
        nodes,
    }
}

fn observation_nodes() -> [shared::package_catalog_service::NodePublication; 64] {
    [shared::package_catalog_service::NodePublication {
        revision: [0; 32],
        winner_record_id: [0; 32],
        ref_sequence: 0,
    }; 64]
}

#[test]
fn request_requires_direct_describe_and_one_buffer() {
    let describe = envelope(DESCRIBE_CATALOG, 1, 0x20);
    let request = Request::decode(describe).unwrap();
    assert_eq!(request.operation(), DESCRIBE_CATALOG);
    assert_eq!(request.buffer_offset(), 0x20);
    assert_eq!(request.window_bytes(), WINDOW_BYTES as u64);

    let mut drift = describe;
    drift.current_sender.workspace_generation = 4;
    assert_eq!(Request::decode(drift), Err(Error::Shape));
    let mut delegated = describe;
    delegated.delegated = true;
    delegated.delegation_depth = 1;
    assert_eq!(Request::decode(delegated), Err(Error::Shape));
    let mut no_reply = describe;
    no_reply.expects_reply = false;
    assert_eq!(Request::decode(no_reply), Err(Error::Shape));
    let mut revision = describe;
    revision.interface_revision = 1;
    assert_eq!(Request::decode(revision), Err(Error::Shape));
    let mut unknown = describe;
    unknown.operation = OperationId(7);
    assert_eq!(Request::decode(unknown), Err(Error::Operation));
    let mut extra_words = describe;
    extra_words.descriptor_word_count = 2;
    assert_eq!(Request::decode(extra_words), Err(Error::Shape));
    let mut inline = describe;
    inline.inline_count = 1;
    assert_eq!(Request::decode(inline), Err(Error::Shape));
}

#[test]
fn request_canonicality_rejects_non_buffer_and_offset_overflow() {
    let mut bad = envelope(DESCRIBE_CATALOG, 1, 0);
    bad.attachments[0] = RawHandle::new(8, 1, HandleType::File).unwrap();
    assert_eq!(Request::decode(bad), Err(Error::Shape));
    let overflow = envelope(DESCRIBE_CATALOG, 1, u64::MAX);
    assert_eq!(Request::decode(overflow), Err(Error::Shape));
    let mut tail = envelope(DESCRIBE_CATALOG, 1, 0);
    tail.descriptor_words[1] = 1;
    assert_eq!(Request::decode(tail), Err(Error::Shape));
    let req = Request::DescribeCatalog {
        buffer_offset: 0,
        buffer: buffer(),
    };
    let edge = Request::DescribeCatalog {
        buffer_offset: u64::MAX - req.window_bytes(),
        buffer: buffer(),
    };
    assert!(edge.is_canonical());
    let overflow = Request::DescribeCatalog {
        buffer_offset: u64::MAX - req.window_bytes() + 1,
        buffer: buffer(),
    };
    assert!(!overflow.is_canonical());
}

#[test]
fn descriptor_wire_shape_and_output_atomicity_are_strict() {
    let request = Request::DescribeCatalog {
        buffer_offset: 0x40,
        buffer: buffer(),
    };
    let deadline = AbsoluteDeadline::new(99, 7);
    let mut output = [0xa5; 256];
    let len = request.encode_descriptor(deadline, &mut output).unwrap();
    assert_eq!(len, 80);
    let header = InvocationDescriptorHeader::from_le_bytes(output[..32].try_into().unwrap());
    assert_eq!(header.abi_revision, KERNEL_ABI_REVISION);
    assert_eq!(
        (
            header.word_count,
            header.attachment_count,
            header.attachments_offset,
            header.total_bytes as usize
        ),
        (1, 1, 40, 80)
    );
    assert_eq!(&output[32..40], &0x40u64.to_le_bytes());
    let attachment = HandleAttachment::from_le_bytes(output[40..80].try_into().unwrap());
    assert_eq!(attachment.handle, buffer());
    assert_eq!(attachment.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
    assert_eq!(attachment.transfer_mode, TransferMode::Borrow as u8);
    assert_eq!(attachment.deadline_ticks, 99);
    assert_eq!(attachment.deadline_epoch, 7);
    assert_eq!(attachment.operation_budget_ceiling, 1);
    assert_eq!(attachment.delegation_depth, 0);
    assert!(output[80..].iter().all(|b| *b == 0xa5));

    let before = output;
    assert_eq!(
        request.encode_descriptor(deadline, &mut output[..79]),
        Err(Error::Output)
    );
    assert_eq!(output, before);
    let invalid = Request::DescribeCatalog {
        buffer_offset: u64::MAX,
        buffer: request.buffer(),
    };
    assert_eq!(
        invalid.encode_descriptor(deadline, &mut output),
        Err(Error::Shape)
    );
    assert_eq!(output, before);
}

#[test]
fn reply_success_lengths_and_provider_errors_are_canonical() {
    let request = Request::DescribeCatalog {
        buffer_offset: 0,
        buffer: buffer(),
    };
    let one = (OBSERVATION_HEADER_BYTES + NODE_BYTES) as u64;
    assert_eq!(
        Reply::decode(request, result(0, one)).unwrap().status(),
        Status::Success
    );
    assert_eq!(
        Reply::decode(request, result(0, MAX_OBSERVATION_BYTES as u64))
            .unwrap()
            .status(),
        Status::Success
    );
    for bytes in [
        0,
        (OBSERVATION_HEADER_BYTES as u64),
        one + 1,
        MAX_OBSERVATION_BYTES as u64 + 1,
    ] {
        assert_eq!(Reply::decode(request, result(0, bytes)), Err(Error::Shape));
    }
    assert_eq!(Reply::decode(request, result(3, 0)), Err(Error::Shape));
    for status in [1, 2, 4, 5] {
        assert!(Reply::decode(request, result(status, 0)).is_ok());
        assert_eq!(Reply::decode(request, result(status, 1)), Err(Error::Shape));
    }
}

#[test]
fn reply_transport_delivery_and_attachment_shapes_are_strict() {
    let request = Request::DescribeCatalog {
        buffer_offset: 0,
        buffer: buffer(),
    };
    let one = (OBSERVATION_HEADER_BYTES + NODE_BYTES) as u64;
    let mut transport = result(0, one);
    transport.transport_status = KernelStatus::Cancelled;
    transport.inline_words = [0, 0];
    assert_eq!(
        Reply::decode(request, transport),
        Err(Error::Transport(KernelStatus::Cancelled))
    );
    let mut delivery = result(0, one);
    delivery.delivery_status = KernelStatus::Cancelled;
    delivery.result_attachment_count = 1;
    assert_eq!(
        Reply::decode(request, delivery),
        Err(Error::Delivery(KernelStatus::Cancelled))
    );
    let mut attachment = result(0, one);
    attachment.result_attachment_count = 1;
    attachment.delivered_attachment_count = 1;
    attachment.attachments[0] = buffer();
    assert_eq!(Reply::decode(request, attachment), Err(Error::Shape));
    let mut words = result(0, one);
    words.inline_words[1] = 1;
    assert_eq!(Reply::decode(request, words), Err(Error::Shape));
}

#[test]
fn observation_roundtrip_binds_independent_catalog_expectation() {
    let mut output = [0xa5; MAX_OBSERVATION_BYTES + 8];
    let written = observation().encode(&mut output).unwrap();
    assert_eq!(written, OBSERVATION_HEADER_BYTES + NODE_BYTES);
    assert!(output[written..].iter().all(|b| *b == 0xa5));
    let parsed = Observation::parse(expected(), &output[..written]).unwrap();
    assert_eq!(parsed.store_id, [1; 32]);
    assert_eq!(parsed.object_id, [2; 32]);
    assert_eq!(parsed.commitment, [3; 32]);
    assert_eq!(parsed.byte_length, 146);
    assert_eq!(parsed.node_count, 1);
    assert_eq!(parsed.nodes[0].revision, [7; 32]);
    assert_eq!(parsed.nodes[0].winner_record_id, [9; 32]);
    assert_eq!(parsed.nodes[0].ref_sequence, 100);
    assert_eq!(
        Observation::parse(
            CatalogBinding::new([9; 32], [2; 32], 146, [3; 32]).unwrap(),
            &output[..written]
        ),
        Err(Error::Binding)
    );
}

#[test]
fn observation_roundtrips_maximum_actions_sharing_one_node() {
    let mut shared_node = observation();
    shared_node.action_count = MAX_ACTIONS as u16;

    let mut output = [0xa5; MAX_OBSERVATION_BYTES];
    let written = shared_node.encode(&mut output).unwrap();
    assert_eq!(written, OBSERVATION_HEADER_BYTES + NODE_BYTES);
    let parsed = Observation::parse(expected(), &output[..written]).unwrap();
    assert_eq!(parsed.action_count, MAX_ACTIONS as u16);
    assert_eq!(parsed.node_count, 1);
    assert_eq!(parsed.nodes[0], shared_node.nodes[0]);

    for action_count in [0, (MAX_ACTIONS + 1) as u16] {
        let mut invalid = shared_node;
        invalid.action_count = action_count;
        assert_eq!(invalid.encode(&mut output), Err(Error::Observation));

        let mut malformed = output;
        malformed[122..124].copy_from_slice(&action_count.to_le_bytes());
        assert_eq!(
            Observation::parse(expected(), &malformed[..written]),
            Err(Error::Observation)
        );
    }
}

#[test]
fn observation_rejects_zero_winner_and_header_drift() {
    let mut bad = observation();
    bad.nodes[0].winner_record_id = [0; 32];
    assert_eq!(
        bad.encode(&mut [0; MAX_OBSERVATION_BYTES]),
        Err(Error::Observation)
    );
    bad = observation();
    bad.nodes[0].ref_sequence = 0;
    assert_eq!(
        bad.encode(&mut [0; MAX_OBSERVATION_BYTES]),
        Err(Error::Observation)
    );
    bad.nodes[0].ref_sequence = u64::MAX;
    assert_eq!(
        bad.encode(&mut [0; MAX_OBSERVATION_BYTES]),
        Err(Error::Observation)
    );
    let mut output = [0; MAX_OBSERVATION_BYTES];
    let written = observation().encode(&mut output).unwrap();
    output[8] = 2;
    assert_eq!(
        Observation::parse(expected(), &output[..written]),
        Err(Error::Observation)
    );
}

fn range_envelope(offset: u64, requested: u64, buffer_offset: u64) -> ReceivedInvocationEnvelope {
    let mut envelope = envelope(READ_CATALOG_RANGE, 3, offset);
    envelope.descriptor_words[1] = requested;
    envelope.descriptor_words[2] = buffer_offset;
    envelope
}

fn result_words(status: u32, words: [u64; 2]) -> InvocationResultEnvelope {
    let mut envelope = result(status, words[0]);
    envelope.inline_words = words;
    envelope
}

#[test]
fn range_request_is_bound_catalog_bytes_not_a_raw_object_id() {
    let request = Request::decode(range_envelope(32, 64, 0)).unwrap();
    assert_eq!(request.operation(), READ_CATALOG_RANGE);
    assert_eq!(request.window_bytes(), 64);
    assert_eq!(
        request,
        Request::ReadCatalogRange {
            catalog_offset: 32,
            requested_bytes: 64,
            buffer_offset: 0,
            buffer: buffer(),
        }
    );
    assert_eq!(
        Request::decode(envelope(READ_CATALOG_RANGE, 1, 0)),
        Err(Error::Shape)
    );
    assert_eq!(Request::decode(range_envelope(0, 0, 0)), Err(Error::Shape));
    assert_eq!(
        Request::decode(range_envelope(0, WINDOW_BYTES as u64 + 1, 0)),
        Err(Error::Shape)
    );
    assert_eq!(
        Request::decode(range_envelope(
            shared::bootstrap_catalog::MAX_BYTES as u64,
            1,
            0
        )),
        Err(Error::Shape)
    );
}

#[test]
fn range_descriptor_uses_three_words_and_the_same_borrowed_buffer() {
    let request = Request::ReadCatalogRange {
        catalog_offset: 8,
        requested_bytes: 16,
        buffer_offset: 0x40,
        buffer: buffer(),
    };
    let deadline = AbsoluteDeadline::new(99, 7);
    let mut output = [0xa5; 256];
    let len = request.encode_descriptor(deadline, &mut output).unwrap();
    assert_eq!(len, 96);
    let header = InvocationDescriptorHeader::from_le_bytes(output[..32].try_into().unwrap());
    assert_eq!(
        (
            header.word_count,
            header.attachment_count,
            header.attachments_offset,
            header.total_bytes as usize
        ),
        (3, 1, 56, 96)
    );
    assert_eq!(&output[32..40], &8u64.to_le_bytes());
    assert_eq!(&output[40..48], &16u64.to_le_bytes());
    assert_eq!(&output[48..56], &0x40u64.to_le_bytes());
    assert!(output[96..].iter().all(|b| *b == 0xa5));
}

#[test]
fn range_reply_reports_total_and_copied_and_rejects_empty_success() {
    let request = Request::ReadCatalogRange {
        catalog_offset: 0,
        requested_bytes: 146,
        buffer_offset: 0,
        buffer: buffer(),
    };
    assert_eq!(
        Reply::decode(request, result_words(0, [146, 146]))
            .unwrap()
            .inline_words(),
        [146, 146]
    );
    assert_eq!(
        Reply::decode(request, result_words(0, [146, 0])),
        Err(Error::Shape)
    );
    assert_eq!(
        Reply::decode(request, result_words(0, [146, 147])),
        Err(Error::Shape)
    );
    assert!(Reply::decode(request, result_words(5, [0, 0])).is_ok());
    assert_eq!(
        Reply::decode(request, result_words(5, [146, 0])),
        Err(Error::Shape)
    );
}

fn package_revision() -> [u8; 32] {
    core::array::from_fn(|index| (index as u8) + 1)
}

fn package_revision_words(revision: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|index| {
        u64::from_le_bytes(revision[index * 8..index * 8 + 8].try_into().unwrap())
    })
}

fn record_range_envelope(
    operation: OperationId,
    revision: [u8; 32],
    offset: u64,
    requested: u64,
    buffer_offset: u64,
) -> ReceivedInvocationEnvelope {
    let mut e = envelope(operation, 7, 0);
    e.descriptor_words[..4].copy_from_slice(&package_revision_words(revision));
    e.descriptor_words[4] = offset;
    e.descriptor_words[5] = requested;
    e.descriptor_words[6] = buffer_offset;
    e
}

fn content_range_envelope(
    revision: [u8; 32],
    object_index: u64,
    offset: u64,
    requested: u64,
    buffer_offset: u64,
) -> ReceivedInvocationEnvelope {
    let mut e = envelope(READ_CONTENT_RANGE, 8, 0);
    e.descriptor_words[..4].copy_from_slice(&package_revision_words(revision));
    e.descriptor_words[4] = object_index;
    e.descriptor_words[5] = offset;
    e.descriptor_words[6] = requested;
    e.descriptor_words[7] = buffer_offset;
    e
}

#[test]
fn exact_package_range_requests_roundtrip_fixed_revision_words_and_shapes() {
    assert_eq!(INTERFACE_ID, [0x534f_5350_4b47_4354, 1]);
    assert_eq!(INTERFACE_REVISION, 3);
    assert_eq!(OPERATION_SET_ID, 0x534f_5350_4b47_0003);
    assert_eq!(READ_RECORD_RANGE, OperationId(3));
    assert_eq!(READ_CONTENT_RANGE, OperationId(4));
    assert_eq!(READ_PROVENANCE_RANGE, OperationId(5));
    assert_eq!(MAX_DESCRIPTOR_BYTES, 32 + 64 + HandleAttachment::BYTE_LEN);

    let revision = package_revision();
    let cases = [
        (
            record_range_envelope(READ_RECORD_RANGE, revision, 12, 128, 64),
            Request::ReadRecordRange {
                revision,
                record_offset: 12,
                requested_bytes: 128,
                buffer_offset: 64,
                buffer: buffer(),
            },
        ),
        (
            content_range_envelope(revision, 255, 16, WINDOW_BYTES as u64, 0),
            Request::ReadContentRange {
                revision,
                object_index: 255,
                content_offset: 16,
                requested_bytes: WINDOW_BYTES as u64,
                buffer_offset: 0,
                buffer: buffer(),
            },
        ),
        (
            record_range_envelope(READ_PROVENANCE_RANGE, revision, 512, 512, 8),
            Request::ReadProvenanceRange {
                revision,
                provenance_offset: 512,
                requested_bytes: 512,
                buffer_offset: 8,
                buffer: buffer(),
            },
        ),
    ];
    let deadline = AbsoluteDeadline::new(123, 9);
    for (wire, expected) in cases {
        assert_eq!(Request::decode(wire), Ok(expected));
        assert_eq!(expected.descriptor_word_count(), wire.descriptor_word_count);
        let words = expected.descriptor_words();
        match expected {
            Request::ReadRecordRange { .. } | Request::ReadProvenanceRange { .. } => {
                assert_eq!(&words[..4], &package_revision_words(revision));
                assert_eq!(words[6], expected.buffer_offset());
                assert_eq!(words[7], 0);
            }
            Request::ReadContentRange { .. } => {
                assert_eq!(&words[..4], &package_revision_words(revision));
                assert_eq!(words[4], 255);
                assert_eq!(words[7], expected.buffer_offset());
            }
            _ => unreachable!(),
        }
        let mut output = [0xa5; MAX_DESCRIPTOR_BYTES];
        let length = expected.encode_descriptor(deadline, &mut output).unwrap();
        assert!(length <= MAX_DESCRIPTOR_BYTES);
        let header = InvocationDescriptorHeader::from_le_bytes(output[..32].try_into().unwrap());
        assert_eq!(header.word_count, expected.descriptor_word_count() as u16);
        assert_eq!(
            header.attachments_offset as usize,
            32 + 8 * expected.descriptor_word_count() as usize
        );
        assert_eq!(header.total_bytes as usize, length);
        for (index, word) in words
            .iter()
            .take(expected.descriptor_word_count() as usize)
            .enumerate()
        {
            let start = 32 + index * 8;
            assert_eq!(&output[start..start + 8], &word.to_le_bytes());
        }
        assert_eq!(
            HandleAttachment::from_le_bytes(
                output[header.attachments_offset as usize..length]
                    .try_into()
                    .unwrap()
            )
            .transfer_mode,
            TransferMode::Borrow as u8
        );
        assert!(output[length..].iter().all(|byte| *byte == 0xa5));
    }
}

#[test]
fn exact_package_range_request_shapes_and_old_interface_fail_closed() {
    let revision = package_revision();
    let good_record = record_range_envelope(READ_RECORD_RANGE, revision, 0, 1, 0);
    assert!(Request::decode(good_record).is_ok());
    let mut old_revision = good_record;
    old_revision.interface_revision = 1;
    assert_eq!(Request::decode(old_revision), Err(Error::Shape));

    let mut zero_revision = good_record;
    zero_revision.descriptor_words[..4].fill(0);
    assert_eq!(Request::decode(zero_revision), Err(Error::Shape));
    let mut record_end = good_record;
    record_end.descriptor_words[4] = shared::package_record::MAX_BYTES as u64;
    assert_eq!(Request::decode(record_end), Err(Error::Shape));
    let mut oversized = good_record;
    oversized.descriptor_words[5] = WINDOW_BYTES as u64 + 1;
    assert_eq!(Request::decode(oversized), Err(Error::Shape));
    let mut no_bytes = good_record;
    no_bytes.descriptor_words[5] = 0;
    assert_eq!(Request::decode(no_bytes), Err(Error::Shape));
    let mut offset_overflow = good_record;
    offset_overflow.descriptor_words[4] = u64::MAX;
    assert_eq!(Request::decode(offset_overflow), Err(Error::Shape));
    let mut buffer_overflow = good_record;
    buffer_overflow.descriptor_words[6] = u64::MAX;
    assert_eq!(Request::decode(buffer_overflow), Err(Error::Shape));
    let mut wrong_word_count = good_record;
    wrong_word_count.descriptor_word_count = 8;
    assert_eq!(Request::decode(wrong_word_count), Err(Error::Shape));

    let good_content = content_range_envelope(revision, 0, 0, 1, 0);
    let mut content_index = good_content;
    content_index.descriptor_words[4] = shared::package_manifest::MAX_COUNTS[0] as u64;
    assert_eq!(Request::decode(content_index), Err(Error::Shape));
    let mut content_wrong_count = good_content;
    content_wrong_count.descriptor_word_count = 7;
    assert_eq!(Request::decode(content_wrong_count), Err(Error::Shape));
    let mut provenance_overflow =
        record_range_envelope(READ_PROVENANCE_RANGE, revision, u64::MAX, 1, 0);
    assert_eq!(Request::decode(provenance_overflow), Err(Error::Shape));
    provenance_overflow = record_range_envelope(READ_PROVENANCE_RANGE, revision, 0, 1, u64::MAX);
    assert_eq!(Request::decode(provenance_overflow), Err(Error::Shape));

    let mut delegated = good_record;
    delegated.delegated = true;
    delegated.delegation_depth = 1;
    assert_eq!(Request::decode(delegated), Err(Error::Shape));
    let mut sender_drift = good_record;
    sender_drift.current_sender.workspace_generation += 1;
    assert_eq!(Request::decode(sender_drift), Err(Error::Shape));
    let mut wrong_buffer = good_record;
    wrong_buffer.attachments[0] = RawHandle::new(9, 1, HandleType::File).unwrap();
    assert_eq!(Request::decode(wrong_buffer), Err(Error::Shape));
}

#[test]
fn exact_package_range_replies_bound_total_copy_remaining_and_failure_words() {
    let revision = package_revision();
    let record = Request::ReadRecordRange {
        revision,
        record_offset: 155_000,
        requested_bytes: 8192,
        buffer_offset: 0,
        buffer: buffer(),
    };
    assert_eq!(
        Reply::new(record, Status::Success, [156_000, 1000])
            .unwrap()
            .inline_words(),
        [156_000, 1000]
    );
    assert_eq!(
        Reply::decode(record, result_words(0, [156_000, 1000]))
            .unwrap()
            .inline_words(),
        [156_000, 1000]
    );
    for words in [
        [0, 1],
        [155_000, 1],
        [156_001, 1],
        [156_000, 0],
        [156_000, 8192],
    ] {
        assert_eq!(
            Reply::new(record, Status::Success, words),
            Err(Error::Shape)
        );
    }

    let content = Request::ReadContentRange {
        revision,
        object_index: 0,
        content_offset: u64::MAX - 8192,
        requested_bytes: 8192,
        buffer_offset: 0,
        buffer: buffer(),
    };
    assert!(content.is_canonical());
    assert_eq!(
        Reply::new(content, Status::Success, [u64::MAX, 8192])
            .unwrap()
            .inline_words(),
        [u64::MAX, 8192]
    );
    assert_eq!(
        Reply::decode(content, result_words(0, [u64::MAX, 8192]))
            .unwrap()
            .inline_words(),
        [u64::MAX, 8192]
    );
    let provenance = Request::ReadProvenanceRange {
        revision,
        provenance_offset: 0,
        requested_bytes: 2,
        buffer_offset: 0,
        buffer: buffer(),
    };
    assert!(Reply::new(provenance, Status::Success, [u64::MAX, 2]).is_ok());
    assert_eq!(
        Reply::new(content, Status::Success, [u64::MAX, 8193]),
        Err(Error::Shape)
    );
    assert_eq!(
        Reply::new(content, Status::Success, [u64::MAX, 0]),
        Err(Error::Shape)
    );
    assert!(Reply::new(content, Status::Success, [u64::MAX - 1, 2]).is_ok());
    assert_eq!(
        Reply::new(content, Status::Success, [u64::MAX - 8191, 2]),
        Err(Error::Shape)
    );
    assert_eq!(
        Reply::new(content, Status::NotAuthorized, [0, 1]),
        Err(Error::Shape)
    );
    assert_eq!(
        Reply::new(content, Status::NotAuthorized, [0, 0])
            .unwrap()
            .inline_words(),
        [0, 0]
    );
}
