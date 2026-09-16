use shared::bootstrap_catalog::CatalogBinding;
use shared::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS,
    MAX_INLINE_WORDS,
};
use shared::package_catalog_service::{
    Error, Observation, Reply, Request, Status, DESCRIBE_CATALOG, INTERFACE_REVISION,
    MAX_OBSERVATION_BYTES, NODE_BYTES, OBSERVATION_HEADER_BYTES, READ_CATALOG_RANGE, WINDOW_BYTES,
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
    let mut descriptor = [0; 16];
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
    revision.interface_revision = 2;
    assert_eq!(Request::decode(revision), Err(Error::Shape));
    let mut unknown = describe;
    unknown.operation = OperationId(3);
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
