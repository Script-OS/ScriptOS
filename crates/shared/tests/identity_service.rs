use shared::identity_service::{
    Error, Query, Reply, Request, Status, DESCRIBE_RECOVERY, INTERFACE_REVISION,
    MAX_OBSERVATION_BYTES, OBSERVATION_HEADER_BYTES, RESOLVE_CREATION,
};
use shared::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS,
    MAX_INLINE_WORDS,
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

fn envelope(
    operation: OperationId,
    words: u8,
    descriptor_words: [u64; 5],
) -> ReceivedInvocationEnvelope {
    let mut descriptor = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
    descriptor[..5].copy_from_slice(&descriptor_words);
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

fn resolve_event() -> [u8; 32] {
    [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
        26, 27, 28, 29, 30, 31, 32,
    ]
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

#[test]
fn request_operations_have_exact_receive_shapes_and_direct_sender() {
    let describe = envelope(DESCRIBE_RECOVERY, 1, [0x20, 0, 0, 0, 0]);
    let request = Request::decode(describe).unwrap();
    assert_eq!(request.query, Query::DescribeRecovery);
    assert_eq!(request.operation(), DESCRIBE_RECOVERY);

    let event = resolve_event();
    let words = request_words(0x40, event);
    let resolve = envelope(RESOLVE_CREATION, 5, words);
    let request = Request::decode(resolve).unwrap();
    assert_eq!(request.query, Query::ResolveCreation { event });
    assert_eq!(request.operation(), RESOLVE_CREATION);

    for (operation, words) in [(DESCRIBE_RECOVERY, 5), (RESOLVE_CREATION, 1)] {
        assert_eq!(
            Request::decode(envelope(operation, words, [0x20, 0, 0, 0, 0])),
            Err(Error::Shape)
        );
    }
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
    let mut inline = describe;
    inline.inline_count = 1;
    assert_eq!(Request::decode(inline), Err(Error::Shape));
}

fn request_words(offset: u64, event: [u8; 32]) -> [u64; 5] {
    let mut words = [0; 5];
    words[0] = offset;
    for (word, bytes) in words[1..].iter_mut().zip(event.chunks_exact(8)) {
        *word = u64::from_le_bytes(bytes.try_into().unwrap());
    }
    words
}

#[test]
fn request_canonicality_rejects_buffer_event_offset_and_trailing_words() {
    let mut bad = envelope(DESCRIBE_RECOVERY, 1, [0, 0, 0, 0, 0]);
    bad.attachments[0] = RawHandle::new(8, 1, HandleType::File).unwrap();
    assert_eq!(Request::decode(bad), Err(Error::Shape));

    let zero_event = envelope(RESOLVE_CREATION, 5, request_words(0, [0; 32]));
    assert_eq!(Request::decode(zero_event), Err(Error::Shape));
    let overflow = envelope(DESCRIBE_RECOVERY, 1, [u64::MAX, 0, 0, 0, 0]);
    assert_eq!(Request::decode(overflow), Err(Error::Shape));
    let mut tail = envelope(DESCRIBE_RECOVERY, 1, [0, 0, 0, 0, 0]);
    tail.descriptor_words[1] = 1;
    assert_eq!(Request::decode(tail), Err(Error::Shape));
    for query in [
        Query::DescribeRecovery,
        Query::ResolveCreation {
            event: resolve_event(),
        },
    ] {
        let mut req = Request {
            query,
            buffer_offset: 0,
            buffer: buffer(),
        };
        req.buffer_offset = u64::MAX - req.window_bytes();
        assert!(req.is_canonical());
        req.buffer_offset += 1;
        assert!(!req.is_canonical());
    }
}

#[test]
fn descriptor_wire_shape_and_output_atomicity_are_strict() {
    let request = Request {
        query: Query::ResolveCreation {
            event: resolve_event(),
        },
        buffer_offset: 0x40,
        buffer: buffer(),
    };
    let deadline = AbsoluteDeadline::new(99, 7);
    let mut output = [0xa5; 256];
    let len = request.encode_descriptor(deadline, &mut output).unwrap();
    assert_eq!(len, 32 + 5 * 8 + HandleAttachment::BYTE_LEN);
    let header = InvocationDescriptorHeader::from_le_bytes(output[..32].try_into().unwrap());
    assert_eq!(header.abi_revision, KERNEL_ABI_REVISION);
    assert_eq!(header.word_count, 5);
    assert_eq!(header.attachment_count, 1);
    assert_eq!(header.words_offset, 32);
    assert_eq!(header.attachments_offset, 72);
    assert_eq!(header.total_bytes as usize, len);
    assert_eq!(header.header_bytes, 32);
    assert_eq!(header.flags, 0);
    assert_eq!(
        (header.context_handle_low, header.context_handle_high),
        (0, 0)
    );
    assert_eq!(&output[32..40], &0x40u64.to_le_bytes());
    assert_eq!(&output[40..72], &resolve_event());
    let attachment = HandleAttachment::from_le_bytes(output[72..112].try_into().unwrap());
    assert_eq!(attachment.handle, buffer());
    assert_eq!(attachment.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
    assert_eq!(attachment.transfer_mode, TransferMode::Borrow as u8);
    assert_eq!(attachment.deadline_ticks, 99);
    assert_eq!(attachment.deadline_epoch, 7);
    assert_eq!(attachment.operation_budget_ceiling, 1);
    assert_eq!(attachment.delegation_depth, 0);
    assert_eq!(attachment.reserved, 0);
    assert_eq!(output[len..], [0xa5; 256 - 112]);

    let before = output;
    assert_eq!(
        request.encode_descriptor(deadline, &mut output[..111]),
        Err(Error::Output)
    );
    assert_eq!(output, before);
    let invalid = Request {
        buffer_offset: u64::MAX,
        ..request
    };
    assert_eq!(
        invalid.encode_descriptor(deadline, &mut output),
        Err(Error::Shape)
    );
    assert_eq!(output, before);
    assert_eq!(
        request.encode_descriptor(
            AbsoluteDeadline {
                ticks: 1,
                clock_epoch: 0,
                reserved: 0
            },
            &mut output
        ),
        Err(Error::Shape)
    );
    assert_eq!(output, before);
    let describe = Request {
        query: Query::DescribeRecovery,
        ..request
    };
    output.fill(0xa5);
    assert_eq!(describe.encode_descriptor(deadline, &mut output), Ok(80));
    let header = InvocationDescriptorHeader::from_le_bytes(output[..32].try_into().unwrap());
    assert_eq!(
        (
            header.word_count,
            header.attachments_offset,
            header.total_bytes
        ),
        (1, 40, 80)
    );
    assert_eq!(&output[32..40], &0x40u64.to_le_bytes());
    let described_attachment = HandleAttachment::from_le_bytes(output[40..80].try_into().unwrap());
    assert_eq!(described_attachment, attachment);
    assert!(output[80..].iter().all(|b| *b == 0xa5));
}

#[test]
fn reply_success_lengths_and_provider_errors_are_canonical() {
    let describe = Request {
        query: Query::DescribeRecovery,
        buffer_offset: 0,
        buffer: buffer(),
    };
    assert_eq!(
        Reply::decode(describe, result(0, OBSERVATION_HEADER_BYTES as u64))
            .unwrap()
            .status(),
        Status::Success
    );
    for bytes in [
        0,
        (OBSERVATION_HEADER_BYTES - 1) as u64,
        (OBSERVATION_HEADER_BYTES + 1) as u64,
    ] {
        assert_eq!(Reply::decode(describe, result(0, bytes)), Err(Error::Shape));
    }
    let resolve = Request {
        query: Query::ResolveCreation {
            event: resolve_event(),
        },
        buffer_offset: 0,
        buffer: buffer(),
    };
    let min = (OBSERVATION_HEADER_BYTES
        + shared::identity_creation::BYTES
        + shared::identity_user_record::HEADER_BYTES
        + 1) as u64;
    assert!(Reply::decode(resolve, result(0, min)).is_ok());
    assert!(Reply::decode(resolve, result(0, MAX_OBSERVATION_BYTES as u64)).is_ok());
    for bytes in [0, min - 1, MAX_OBSERVATION_BYTES as u64 + 1, u64::MAX] {
        assert_eq!(Reply::decode(resolve, result(0, bytes)), Err(Error::Shape));
    }
    assert_eq!(Reply::decode(resolve, result(3, 1)), Err(Error::Shape));
    assert_eq!(Reply::decode(resolve, result(6, 0)), Err(Error::Shape));
    assert_eq!(
        Reply::decode(resolve, result(3, 0)).unwrap().status(),
        Status::NotFound
    );
    assert_eq!(Reply::decode(describe, result(3, 0)), Err(Error::Shape));
    for status in [1, 2, 4, 5] {
        assert!(Reply::decode(describe, result(status, 0)).is_ok());
        assert_eq!(
            Reply::decode(describe, result(status, 1)),
            Err(Error::Shape)
        );
    }
}

#[test]
fn reply_transport_delivery_and_attachment_shapes_are_strict() {
    let request = Request {
        query: Query::DescribeRecovery,
        buffer_offset: 0,
        buffer: buffer(),
    };
    let mut transport = result(0, OBSERVATION_HEADER_BYTES as u64);
    transport.transport_status = KernelStatus::Cancelled;
    transport.inline_words = [0, 0];
    assert_eq!(
        Reply::decode(request, transport),
        Err(Error::Transport(KernelStatus::Cancelled))
    );
    let mut delivery = result(0, OBSERVATION_HEADER_BYTES as u64);
    delivery.delivery_status = KernelStatus::Cancelled;
    delivery.result_attachment_count = 1;
    assert_eq!(
        Reply::decode(request, delivery),
        Err(Error::Delivery(KernelStatus::Cancelled))
    );
    let mut attachment = result(0, OBSERVATION_HEADER_BYTES as u64);
    attachment.result_attachment_count = 1;
    attachment.delivered_attachment_count = 1;
    attachment.delivery_status = KernelStatus::Success;
    attachment.attachments[0] = buffer();
    assert_eq!(Reply::decode(request, attachment), Err(Error::Shape));
    let mut words = result(0, OBSERVATION_HEADER_BYTES as u64);
    words.inline_words[1] = 1;
    assert_eq!(Reply::decode(request, words), Err(Error::Shape));
}
