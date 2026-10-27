extern crate std;

use super::*;
use crate::kernel_abi::{
    HandleType, KernelStatus, RawHandle, ReceivedCallerIdentity, ReceivedInvocationEnvelope, ReceivedIssuerKind,
    ReceivedSubjectKind, MAX_HANDLE_ATTACHMENTS,
};
use crate::{package_catalog_service as catalog, raw_store_service as raw};
use std::vec;
use std::vec::Vec;

// Syntactic inequality witness only; this does not represent a source HandleTable fact.
fn source_handle_sentinel() -> RawHandle {
    RawHandle::new(3, 2, HandleType::Buffer).unwrap()
}

// Canonical-handle stand-in for the receiver-local envelope; no HandleTable is modeled here.
fn receiver_buffer() -> RawHandle {
    RawHandle::new(19, 4, HandleType::Buffer).unwrap()
}

fn identity() -> ReceivedCallerIdentity {
    ReceivedCallerIdentity {
        process_slot: 7,
        process_generation: 2,
        subject_kind: ReceivedSubjectKind::BootRoot,
        issuer_kind: ReceivedIssuerKind::BootServiceSet,
        workspace_generation: 3,
        subject_primary: 60,
        subject_role: 2,
        workspace_id: 101,
        package_instance_id: 11,
        issuer_revision: 60,
    }
}

fn binding() -> RequestBinding {
    RequestBinding {
        machine_epoch: 10,
        channel_generation: 20,
        sequence: 30,
        export_id: 40,
        export_generation: 50,
        source: KernelInstance {
            workspace_id: 101,
            workspace_generation: 3,
            kernel_generation: 60,
            kernel_revision: [0x61; 32],
        },
        destination: KernelInstance {
            workspace_id: 202,
            workspace_generation: 4,
            kernel_generation: 70,
            kernel_revision: [0x72; 32],
        },
    }
}

fn make_request<'a>(
    interface_id: [u64; 2],
    interface_revision: u32,
    operation: OperationId,
    inline_count: u8,
    descriptor_word_count: u8,
    attachment_count: u8,
    inline_words: [u64; 2],
    mut descriptor_words: [u64; MAX_DESCRIPTOR_WORDS],
    input: &'a [u8],
) -> (Request<'a>, u64) {
    let (copy, source_offset) = normalize_request_words(
        interface_id,
        interface_revision,
        operation,
        inline_count,
        descriptor_word_count,
        attachment_count,
        &mut descriptor_words,
    )
    .unwrap();
    let request = Request {
        binding: binding(),
        interface_id,
        interface_revision,
        operation,
        call_slot: 8,
        call_generation: 9,
        audit_trace_epoch: 10,
        audit_trace_sequence: 11,
        deadline: crate::kernel_abi::AbsoluteDeadline::new(12, 10),
        origin: identity(),
        caller_source: None,
        invocation_grant: [0x81; 32],
        budget: [14, 15, 16, 17],
        inline_count,
        descriptor_word_count,
        inline_words,
        descriptor_words,
        copy,
        input,
    };
    (request, source_offset)
}

fn package_describe() -> (Request<'static>, u64) {
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    words[0] = 0x4000;
    make_request(
        catalog::INTERFACE_ID,
        catalog::INTERFACE_REVISION,
        catalog::DESCRIBE_CATALOG,
        0,
        1,
        1,
        [0; 2],
        words,
        &[],
    )
}

fn package_read() -> (Request<'static>, u64) {
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    words[0] = 128; // catalog offset
    words[1] = 64; // copy length
    words[2] = 0x5000; // source Buffer offset; normalized to zero on wire
    make_request(
        catalog::INTERFACE_ID,
        catalog::INTERFACE_REVISION,
        catalog::READ_CATALOG_RANGE,
        0,
        3,
        1,
        [0; 2],
        words,
        &[],
    )
}

fn package_range(operation: OperationId) -> (Request<'static>, u64) {
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    for (index, chunk) in [0x34; 32].chunks_exact(8).enumerate() {
        words[index] = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    let (descriptor_count, offset_index, source_offset) = match operation {
        catalog::READ_RECORD_RANGE => {
            words[5] = 1;
            words[6] = 0x6000;
            (7, 6, 0x6000)
        }
        catalog::READ_CONTENT_RANGE => {
            words[4] = 0; // manifest object index
            words[6] = 1;
            words[7] = 0x7000;
            (8, 7, 0x7000)
        }
        catalog::READ_PROVENANCE_RANGE => {
            words[5] = 1;
            words[6] = 0x8000;
            (7, 6, 0x8000)
        }
        _ => panic!("not a Package range operation"),
    };
    let (request, observed_offset) = make_request(
        catalog::INTERFACE_ID,
        catalog::INTERFACE_REVISION,
        operation,
        0,
        descriptor_count,
        1,
        [0; 2],
        words,
        &[],
    );
    assert_eq!(observed_offset, source_offset);
    assert_eq!(request.descriptor_words[offset_index], 0);
    (request, source_offset)
}

fn raw_request_for(operation: OperationId, input: &'static [u8]) -> (Request<'static>, u64) {
    let mut inline = [0; 2];
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    let (inline_count, descriptor_count, attachment_count) = match operation {
        raw::RAW_STORE_OPERATION_DESCRIBE_SESSION => {
            words[0] = 0x6000;
            (0, 1, 1)
        }
        raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE => {
            words[..4].copy_from_slice(&[1, 2, 3, 4]);
            words[4] = 8;
            words[5] = 64;
            words[6] = 0x7000;
            (0, 7, 1)
        }
        raw::RAW_STORE_OPERATION_READ_REF => {
            words[..4].copy_from_slice(&[5, 6, 7, 8]);
            words[4] = 0x8000;
            (0, 5, 1)
        }
        raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY | raw::RAW_STORE_OPERATION_PROBE_READY => {
            (0, 0, 0)
        }
        raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT => {
            inline = [21, 4096];
            words[..4].copy_from_slice(&[9, 10, 11, 12]);
            (2, 4, 0)
        }
        raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK => {
            inline = [21, 128];
            words[0] = 4;
            words[1] = 0x9000;
            (2, 2, 1)
        }
        raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT | raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT => {
            inline[0] = 21;
            (1, 0, 0)
        }
        raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF => {
            inline[0] = 21;
            words[..4].copy_from_slice(&[13, 14, 15, 16]);
            words[4..8].copy_from_slice(&[17, 18, 19, 20]);
            words[8] = 1;
            words[9..13].copy_from_slice(&[21, 22, 23, 24]);
            (1, 13, 0)
        }
        _ => panic!("not an Assembler RawStore operation"),
    };
    make_request(
        raw::RAW_STORE_SERVICE_INTERFACE_ID,
        raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
        operation,
        inline_count,
        descriptor_count,
        attachment_count,
        inline,
        words,
        input,
    )
}

fn encode(request: &Request<'_>) -> Vec<u8> {
    let mut bytes = vec![0; MAX_REQUEST_BYTES];
    let length = request.encode(&mut bytes).unwrap();
    bytes.truncate(length);
    bytes
}

#[test]
fn encode_prefix_matches_complete_encoding_for_each_copy_direction() {
    let cases = [
        raw_request_for(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, &[]).0,
        raw_request_for(raw::RAW_STORE_OPERATION_READ_REF, &[]).0,
        raw_request_for(raw::RAW_STORE_OPERATION_PROBE_READY, &[]).0,
    ];
    for prefix_request in cases {
        let mut prefix = vec![0; HEADER_BYTES + 8 * (prefix_request.inline_count as usize
            + prefix_request.descriptor_word_count as usize)];
        let (prefix_len, total_len) = prefix_request.encode_prefix(&mut prefix).unwrap();
        assert_eq!(prefix_len, prefix.len());
        let input = if prefix_request.copy == (BorrowCopy::Input { bytes: 4 }) {
            &[1, 2, 3, 4][..]
        } else {
            &[][..]
        };
        assert_eq!(total_len, prefix_len + input.len());
        let complete_request = Request { input, ..prefix_request };
        let expected = encode(&complete_request);
        prefix.resize(total_len, 0);
        prefix[prefix_len..].copy_from_slice(input);
        assert_eq!(prefix, expected);
    }

    let (mut wrong, _) = raw_request_for(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, &[1, 2, 3, 4]);
    let mut prefix = vec![0; HEADER_BYTES + 32];
    assert_eq!(wrong.encode_prefix(&mut prefix), Err(Error::Copy));
    wrong.input = &[1, 2, 3];
    assert_eq!(wrong.encode_prefix(&mut prefix), Err(Error::Copy));
}

fn local_envelope(request: &Request<'_>) -> ReceivedInvocationEnvelope {
    let mut descriptor_words = [0; crate::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
    descriptor_words[..MAX_DESCRIPTOR_WORDS].copy_from_slice(&request.descriptor_words);
    let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
    if request.copy != BorrowCopy::None {
        assert_ne!(source_handle_sentinel(), receiver_buffer());
        attachments[0] = receiver_buffer();
    }
    ReceivedInvocationEnvelope {
        expects_reply: true,
        delegated: false,
        interface_revision: request.interface_revision,
        operation: request.operation,
        inline_count: request.inline_count,
        descriptor_word_count: request.descriptor_word_count,
        attachment_count: u8::from(request.copy != BorrowCopy::None),
        delegation_depth: 0,
        deadline: request.deadline,
        call_slot: 901, // destination-local call identifiers need not equal source identifiers
        call_generation: 902,
        audit_trace_epoch: 903,
        audit_trace_sequence: 904,
        endpoint_slot: 905,
        endpoint_generation: 906,
        endpoint_epoch: 907,
        origin: request.origin,
        current_sender: request.origin,
        inline_words: request.inline_words,
        descriptor_words,
        attachments,
    }
}

fn raw_buffer(request: raw::RawStoreEndpointRequest) -> Option<RawHandle> {
    match request {
        raw::RawStoreEndpointRequest::DescribeSession { buffer, .. }
        | raw::RawStoreEndpointRequest::ReadObjectRange { buffer, .. }
        | raw::RawStoreEndpointRequest::ReadRef { buffer, .. }
        | raw::RawStoreEndpointRequest::WriteObjectChunk { buffer, .. } => Some(buffer),
        _ => None,
    }
}

#[test]
fn package_catalog_two_operations_roundtrip_with_receiver_local_buffer() {
    for (request, expected_source_offset) in [package_describe(), package_read()] {
        assert_eq!(request.validate(), Ok(()));
        assert_eq!(request.inline_count, 0);
        assert_eq!(
            request.descriptor_word_count,
            if request.operation == catalog::DESCRIBE_CATALOG {
                1
            } else {
                3
            }
        );
        assert_eq!(
            request.copy,
            BorrowCopy::Output {
                bytes: if request.operation == catalog::DESCRIBE_CATALOG {
                    catalog::WINDOW_BYTES as u64
                } else {
                    64
                }
            }
        );
        let bytes = encode(&request);
        let decoded = Request::decode(&bytes).unwrap();
        assert_eq!(decoded, request);
        let buffer_offset_index = if request.operation == catalog::DESCRIBE_CATALOG {
            0
        } else {
            2
        };
        assert_eq!(request.descriptor_words[buffer_offset_index], 0);
        assert_eq!(
            expected_source_offset,
            if request.operation == catalog::DESCRIBE_CATALOG {
                0x4000
            } else {
                0x5000
            }
        );
        let local = local_envelope(&decoded);
        let typed = decoded.package_request(local).unwrap();
        assert_eq!(typed.buffer(), receiver_buffer());
        assert_ne!(typed.buffer(), source_handle_sentinel());
        assert_eq!(typed.buffer_offset(), 0);
        assert_eq!(typed.operation(), request.operation);
    }
}

#[test]
fn package_record_content_and_provenance_ranges_keep_exact_source_offsets() {
    for operation in [
        catalog::READ_RECORD_RANGE,
        catalog::READ_CONTENT_RANGE,
        catalog::READ_PROVENANCE_RANGE,
    ] {
        let (request, expected_source_offset) = package_range(operation);
        assert_eq!(request.validate(), Ok(()));
        assert_eq!(request.inline_count, 0);
        assert_eq!(
            request.descriptor_word_count,
            if operation == catalog::READ_CONTENT_RANGE {
                8
            } else {
                7
            }
        );
        assert_eq!(request.copy, BorrowCopy::Output { bytes: 1 });
        let encoded = encode(&request);
        let decoded = Request::decode(&encoded).unwrap();
        assert_eq!(decoded, request);
        let local = local_envelope(&decoded);
        let typed = decoded.package_request(local).unwrap();
        assert_eq!(typed.operation(), operation);
        assert_eq!(typed.buffer(), receiver_buffer());
        assert_eq!(typed.buffer_offset(), 0);
        assert_eq!(
            expected_source_offset,
            match operation {
                catalog::READ_RECORD_RANGE => 0x6000,
                catalog::READ_CONTENT_RANGE => 0x7000,
                catalog::READ_PROVENANCE_RANGE => 0x8000,
                _ => unreachable!(),
            }
        );
    }
}

#[test]
fn nine_assembler_raw_operations_roundtrip_through_original_typed_decoder() {
    let operations = [
        raw::RAW_STORE_OPERATION_DESCRIBE_SESSION,
        raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        raw::RAW_STORE_OPERATION_READ_REF,
        raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
        raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
        raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
        raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
        raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
        raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    ];
    let shapes = [
        (0, 1, 1),
        (0, 7, 1),
        (0, 5, 1),
        (0, 0, 0),
        (2, 4, 0),
        (2, 2, 1),
        (1, 0, 0),
        (1, 0, 0),
        (1, 13, 0),
    ];
    for (operation, shape) in operations.into_iter().zip(shapes) {
        let input: &'static [u8] = if operation == raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK {
            &[0x5a; 4]
        } else {
            &[]
        };
        let (request, source_offset) = raw_request_for(operation, input);
        assert_eq!(
            (
                request.inline_count,
                request.descriptor_word_count,
                u8::from(request.copy != BorrowCopy::None)
            ),
            shape,
        );
        let bytes = encode(&request);
        let decoded = Request::decode(&bytes).unwrap();
        assert_eq!(decoded, request);
        let typed = decoded.raw_request(local_envelope(&decoded)).unwrap();
        assert_eq!(typed.operation(), operation);
        assert!(typed.is_canonical());
        match raw_buffer(typed) {
            Some(buffer) => {
                assert_eq!(buffer, receiver_buffer());
                assert_ne!(buffer, source_handle_sentinel());
            }
            None => assert_eq!(request.copy, BorrowCopy::None),
        }
        let expected_offset = match operation {
            raw::RAW_STORE_OPERATION_DESCRIBE_SESSION => 0x6000,
            raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE => 0x7000,
            raw::RAW_STORE_OPERATION_READ_REF => 0x8000,
            raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK => 0x9000,
            _ => 0,
        };
        assert_eq!(source_offset, expected_offset);
        if source_offset != 0 {
            let offset_index = match operation {
                raw::RAW_STORE_OPERATION_DESCRIBE_SESSION => 0,
                raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE => 6,
                raw::RAW_STORE_OPERATION_READ_REF => 4,
                raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK => 1,
                _ => unreachable!(),
            };
            assert_eq!(request.descriptor_words[offset_index], 0);
        }
    }
}

#[test]
fn output_copy_limits_and_source_offset_overflow_are_checked() {
    let (mut catalog_read, _) = package_read();
    catalog_read.descriptor_words[1] = catalog::WINDOW_BYTES as u64;
    let (mut words, source_offset) = {
        let mut words = catalog_read.descriptor_words;
        words[2] = 0xa000;
        let (copy, source) = normalize_request_words(
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            catalog::READ_CATALOG_RANGE,
            0,
            3,
            1,
            &mut words,
        )
        .unwrap();
        assert_eq!(copy, BorrowCopy::Output { bytes: catalog::WINDOW_BYTES as u64 });
        (words, source)
    };
    assert_eq!(source_offset, 0xa000);
    assert_eq!(words[2], 0);
    words[1] = catalog::WINDOW_BYTES as u64 + 1;
    assert_eq!(
        normalize_request_words(
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            catalog::READ_CATALOG_RANGE,
            0,
            3,
            1,
            &mut words,
        ),
        Err(Error::Copy)
    );

    let mut raw_words = [0; MAX_DESCRIPTOR_WORDS];
    raw_words[..4].copy_from_slice(&[1, 2, 3, 4]);
    raw_words[5] = raw::RAW_STORE_SERVICE_MAX_CHUNK_BYTES;
    raw_words[6] = 0xb000;
    let (copy, offset) = normalize_request_words(
        raw::RAW_STORE_SERVICE_INTERFACE_ID,
        raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
        raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
        0,
        7,
        1,
        &mut raw_words,
    )
    .unwrap();
    assert_eq!(
        copy,
        BorrowCopy::Output {
            bytes: MAX_COPY_BYTES as u64
        }
    );
    assert_eq!(offset, 0xb000);
    assert_eq!(raw_words[6], 0);

    raw_words[5] = MAX_COPY_BYTES as u64 + 1;
    assert_eq!(
        normalize_request_words(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            0,
            7,
            1,
            &mut raw_words,
        ),
        Err(Error::Copy)
    );
    raw_words[5] = 16;
    raw_words[6] = u64::MAX - 7;
    assert_eq!(
        normalize_request_words(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            0,
            7,
            1,
            &mut raw_words,
        ),
        Err(Error::Copy)
    );
    assert_eq!(raw_words[6], u64::MAX - 7); // failed normalization preserves the source value
}

#[test]
fn package_ranges_share_bounded_normalization_and_require_current_revision() {
    for (operation, offset_index, length_index, descriptor_count) in [
        (catalog::READ_RECORD_RANGE, 6, 5, 7),
        (catalog::READ_CONTENT_RANGE, 7, 6, 8),
        (catalog::READ_PROVENANCE_RANGE, 6, 5, 7),
    ] {
        let (request, _) = package_range(operation);
        let mut words = request.descriptor_words;
        words[offset_index] = 0x1234;
        words[length_index] = 8192;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count,
                1,
                &mut words,
            )
            .unwrap()
            .0,
            BorrowCopy::Output { bytes: 8192 }
        );

        words = request.descriptor_words;
        words[offset_index] = 0x1234;
        words[length_index] = MAX_COPY_BYTES as u64;
        let (copy, offset) = normalize_request_words(
            catalog::INTERFACE_ID,
            catalog::INTERFACE_REVISION,
            operation,
            0,
            descriptor_count,
            1,
            &mut words,
        )
        .unwrap();
        assert_eq!(copy, BorrowCopy::Output { bytes: MAX_COPY_BYTES as u64 });
        assert_eq!(offset, 0x1234);
        assert_eq!(words[offset_index], 0);

        words[length_index] = MAX_COPY_BYTES as u64 + 1;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count,
                1,
                &mut words,
            ),
            Err(Error::Copy)
        );

        let mut overflow = request.descriptor_words;
        overflow[offset_index] = u64::MAX;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count,
                1,
                &mut overflow,
            ),
            Err(Error::Copy)
        );

        let mut old_revision = request.descriptor_words;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                1,
                operation,
                0,
                descriptor_count,
                1,
                &mut old_revision,
            ),
            Err(Error::UnsupportedOperation)
        );

        let mut malformed = request.descriptor_words;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count - 1,
                1,
                &mut malformed,
            ),
            Err(Error::Shape)
        );
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count,
                0,
                &mut malformed,
            ),
            Err(Error::Shape)
        );
        malformed[descriptor_count as usize] = 1;
        assert_eq!(
            normalize_request_words(
                catalog::INTERFACE_ID,
                catalog::INTERFACE_REVISION,
                operation,
                0,
                descriptor_count,
                1,
                &mut malformed,
            ),
            Err(Error::Shape)
        );
    }
}

#[test]
fn input_copy_limit_and_exact_input_length_are_checked() {
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    words[0] = raw::RAW_STORE_SERVICE_MAX_CHUNK_BYTES;
    words[1] = 0x1000;
    let mut input = vec![0x4d; MAX_COPY_BYTES];
    let (request, source_offset) = make_request(
        raw::RAW_STORE_SERVICE_INTERFACE_ID,
        raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
        raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
        2,
        2,
        1,
        [21, 128],
        words,
        &input,
    );
    assert_eq!(
        request.copy,
        BorrowCopy::Input {
            bytes: MAX_COPY_BYTES as u64
        }
    );
    assert_eq!(source_offset, 0x1000);
    let encoded = encode(&request);
    assert_eq!(encoded.len(), HEADER_BYTES + 16 + 16 + MAX_COPY_BYTES);
    assert_eq!(Request::decode(&encoded).unwrap(), request);

    input.pop();
    assert_eq!(
        make_request(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            2,
            2,
            1,
            [21, 128],
            words,
            &input,
        )
        .0
        .validate(),
        Err(Error::Copy)
    );
    words[0] = MAX_COPY_BYTES as u64 + 1;
    assert_eq!(
        normalize_request_words(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            2,
            2,
            1,
            &mut words,
        ),
        Err(Error::Copy)
    );
}

#[test]
fn bootroot_issuer_generation_must_match_source_kernel_generation() {
    let (mut request, _) = raw_request_for(raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY, &[]);
    request.origin.issuer_revision += 1;
    request.origin.subject_primary += 1; // keep the ReceivedCallerIdentity tuple well formed
    assert_eq!(request.validate(), Err(Error::Identity));

    let (mut request, _) = raw_request_for(raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY, &[]);
    request.audit_trace_epoch += 1;
    assert_eq!(request.validate(), Err(Error::Shape));
}

#[test]
fn thirteen_descriptor_words_are_supported_but_fourteen_are_rejected() {
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, &[]);
    assert_eq!(request.descriptor_word_count as usize, MAX_DESCRIPTOR_WORDS);
    let bytes = encode(&request);
    assert_eq!(Request::decode(&bytes).unwrap(), request);
    assert_eq!(MAX_DESCRIPTOR_WORDS, 13);

    let mut too_many = bytes;
    too_many[353] = 14;
    assert_eq!(Request::decode(&too_many), Err(Error::Shape));
    let mut words = request.descriptor_words;
    assert_eq!(
        normalize_request_words(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
            1,
            14,
            0,
            &mut words,
        ),
        Err(Error::Shape)
    );
}

#[test]
fn zero_revision_and_unknown_operation_fail_closed() {
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, &[]);
    let bytes = encode(&request);

    let mut zero_version = bytes.clone();
    zero_version[8..10].fill(0);
    assert_eq!(Request::decode(&zero_version), Err(Error::Version));

    let mut zero_interface_revision = bytes.clone();
    zero_interface_revision[184..188].fill(0);
    assert_eq!(
        Request::decode(&zero_interface_revision),
        Err(Error::UnsupportedOperation)
    );
    let mut wrong_interface_revision = bytes.clone();
    wrong_interface_revision[184..188].copy_from_slice(&2u32.to_le_bytes());
    assert_eq!(
        Request::decode(&wrong_interface_revision),
        Err(Error::UnsupportedOperation)
    );

    let mut unknown = bytes.clone();
    unknown[188..192].copy_from_slice(&0xffff_ff00u32.to_le_bytes());
    assert_eq!(Request::decode(&unknown), Err(Error::UnsupportedOperation));

    let mut zero_binding = bytes.clone();
    zero_binding[16..24].fill(0);
    assert_eq!(Request::decode(&zero_binding), Err(Error::Binding));

    let mut zero_generation = bytes.clone();
    zero_generation[196..200].fill(0);
    assert_eq!(Request::decode(&zero_generation), Err(Error::Shape));
    let mut zero_operation = bytes;
    zero_operation[188..192].fill(0);
    assert_eq!(
        Request::decode(&zero_operation),
        Err(Error::UnsupportedOperation)
    );
}

#[test]
fn every_reserved_byte_is_rejected() {
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, &[]);
    let bytes = encode(&request);
    for range in [68..72, 124..128, 204..208, 220..224, 355..360, 368..384] {
        for index in range {
            let mut malformed = bytes.clone();
            malformed[index] = 1;
            assert_eq!(
                Request::decode(&malformed),
                Err(Error::Reserved),
                "byte {index}"
            );
        }
    }
}

#[test]
fn truncated_trailing_and_overlong_input_never_panic() {
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, &[]);
    let bytes = encode(&request);
    for end in 0..bytes.len() {
        assert!(
            Request::decode(&bytes[..end]).is_err(),
            "prefix length {end}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert_eq!(Request::decode(&trailing), Err(Error::Length));

    let too_long = vec![0; MAX_REQUEST_BYTES + 1];
    assert_eq!(Request::decode(&too_long), Err(Error::Length));
    let mut overflowing_total = bytes;
    overflowing_total[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(Request::decode(&overflowing_total), Err(Error::Length));

    let mut short_output = [0; HEADER_BYTES - 1];
    assert_eq!(request.encode(&mut short_output), Err(Error::Output));
}

#[test]
fn every_request_binding_field_drift_is_rejected() {
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, &[]);
    let expected = binding();
    let mut drifted = [expected; 13];

    drifted[0].machine_epoch += 1;
    drifted[1].channel_generation += 1;
    drifted[2].sequence += 1;
    drifted[3].export_id += 1;
    drifted[4].export_generation += 1;
    drifted[5].source.workspace_id += 1;
    drifted[6].source.workspace_generation += 1;
    drifted[7].source.kernel_generation += 1;
    drifted[8].source.kernel_revision[0] ^= 1;
    drifted[9].destination.workspace_id += 1;
    drifted[10].destination.workspace_generation += 1;
    drifted[11].destination.kernel_generation += 1;
    drifted[12].destination.kernel_revision[0] ^= 1;

    assert_eq!(request.require_binding(expected), Ok(request));
    for changed in drifted {
        assert_eq!(request.require_binding(changed), Err(Error::Binding));
    }
}

#[test]
fn source_buffer_offsets_are_removed_only_after_overflow_check() {
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    words[0] = u64::MAX - 255;
    assert_eq!(
        normalize_request_words(
            raw::RAW_STORE_SERVICE_INTERFACE_ID,
            raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
            raw::RAW_STORE_OPERATION_DESCRIBE_SESSION,
            0,
            1,
            1,
            &mut words,
        ),
        Err(Error::Copy)
    );
    assert_eq!(words[0], u64::MAX - 255);

    let (request, original_offset) = package_describe();
    assert_eq!(original_offset, 0x4000);
    assert_eq!(request.descriptor_words[0], 0);
    let mut unnormalized = request;
    unnormalized.descriptor_words[0] = original_offset;
    assert_eq!(unnormalized.validate(), Err(Error::Copy));
    let encoded = encode(&request);
    let decoded = Request::decode(&encoded).unwrap();
    assert_eq!(decoded.descriptor_words[0], 0);
}

#[test]
fn typed_consumption_keeps_business_and_receiver_envelope_checks() {
    let (request, _) = package_describe();
    let local = local_envelope(&request);
    for changed in 0..5 {
        let mut wrong = local;
        match changed {
            0 => wrong.origin.process_generation += 1,
            1 => wrong.current_sender.process_generation += 1,
            2 => wrong.descriptor_words[0] = 1,
            3 => wrong.attachments[0] = RawHandle::new(19, 4, HandleType::Process).unwrap(),
            4 => wrong.inline_count = 1,
            _ => unreachable!(),
        }
        assert_eq!(request.package_request(wrong), Err(Error::Shape));
    }
    let (mut request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, &[]);
    request.inline_words[0] = 0;
    // A canonical transport shape does not replace the original business decoder's operation-id
    // gate. No wire parse can authorize the zero operation id.
    let bytes = encode(&request);
    let decoded = Request::decode(&bytes).unwrap();
    let local = local_envelope(&decoded);
    assert!(raw::RawStoreEndpointRequest::decode(local).is_err());
    assert_eq!(decoded.raw_request(local), Err(Error::Shape));
    let (mut request, _) = package_read();
    request.descriptor_words[0] = crate::bootstrap_catalog::MAX_BYTES as u64;
    assert_eq!(
        request.package_request(local_envelope(&request)),
        Err(Error::Shape)
    );
}

#[test]
fn copy_tag_and_length_are_operation_facts() {
    let (request, _) = package_describe();
    let bytes = encode(&request);
    for (tag, copy_bytes) in [
        (0, 0),
        (1, catalog::WINDOW_BYTES),
        (2, 0),
        (2, 8191),
        (3, catalog::WINDOW_BYTES - 1),
    ] {
        let mut malformed = bytes.clone();
        malformed[354] = tag;
        malformed[360..368].copy_from_slice(&(copy_bytes as u64).to_le_bytes());
        assert!(Request::decode(&malformed).is_err());
    }
    let mut unsupported = bytes.clone();
    unsupported[168..184].copy_from_slice(&[0; 16]);
    assert_eq!(
        Request::decode(&unsupported),
        Err(Error::UnsupportedOperation)
    );
    let (request, _) = raw_request_for(raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, &[]);
    let mut release = encode(&request);
    release[188..192].copy_from_slice(&raw::RAW_STORE_OPERATION_RELEASE_OBJECT.0.to_le_bytes());
    assert_eq!(Request::decode(&release), Err(Error::UnsupportedOperation));
}

fn terminal_result(
    transport: crate::kernel_abi::KernelStatus,
    provider: u32,
    words: [u64; 2],
) -> crate::kernel_abi::InvocationResultEnvelope {
    crate::kernel_abi::InvocationResultEnvelope {
        transport_status: transport,
        provider_status: provider,
        delivery_status: crate::kernel_abi::KernelStatus::Success,
        result_attachment_count: 0,
        delivered_attachment_count: 0,
        inline_words: words,
        attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
    }
}

fn encode_terminal(
    request: &Request<'_>,
    result: crate::kernel_abi::InvocationResultEnvelope,
    output: &[u8],
) -> Vec<u8> {
    let terminal = terminal::Terminal { result, output };
    let mut bytes = vec![0xa5; terminal::HEADER_BYTES + output.len()];
    let len = terminal.encode(request, &mut bytes).unwrap();
    assert_eq!(len, bytes.len());
    bytes
}

fn source_content(byte_length: u64) -> crate::sealed_object::ContentBinding {
    crate::sealed_object::ContentBinding {
        store_id: [0x11; 32],
        publication: catalog::NodePublication {
            revision: [0x22; 32],
            winner_record_id: [0x33; 32],
            ref_sequence: 7,
        },
        trust_epoch: 8,
        object_index: 4,
        kind: crate::package_manifest::ObjectKind::NativeElf,
        object_hash: [0x44; 32],
        byte_length,
        maximum_permissions: crate::sealed_object::PERMISSION_READ_EXECUTE,
    }
}

fn source_acquire_request(content: crate::sealed_object::ContentBinding) -> Request<'static> {
    let selected = catalog::Request::AcquireSource {
        revision: content.publication.revision,
        object_index: content.object_index,
    };
    let mut words = [0; MAX_DESCRIPTOR_WORDS];
    words[..5].copy_from_slice(&selected.descriptor_words()[..5]);
    make_request(
        catalog::INTERFACE_ID,
        catalog::INTERFACE_REVISION,
        catalog::ACQUIRE_SOURCE,
        0,
        5,
        0,
        [0; 2],
        words,
        &[],
    )
    .0
}

#[test]
fn source_chunk_roundtrips_native_object_at_bounded_offsets_and_preserves_canary() {
    for byte_length in [1, 65_536, 65_543] {
        let content = source_content(byte_length);
        let request = source_acquire_request(content);
        let mut offset = 0u64;
        loop {
            let count = core::cmp::min(
                byte_length - offset,
                MAX_COPY_BYTES as u64,
            ) as usize;
            let payload = vec![0x5a; count];
            let chunk = source::SourceChunk {
                content,
                offset,
                bytes: &payload,
            };
            // The real sender can stage Source pages directly into TX after metadata.
            let prefix = source::SourceChunk { content, offset, bytes: &[] };
            let mut staged = vec![0xa5; MAX_REQUEST_BYTES];
            let total = prefix.encode_prefix(&request, &mut staged).unwrap();
            assert_eq!(total, source::HEADER_BYTES + count);
            assert!(staged[source::HEADER_BYTES..].iter().all(|byte| *byte == 0xa5));
            staged[source::HEADER_BYTES..total].copy_from_slice(&payload);
            assert_eq!(source::SourceChunk::decode(&staged[..total], &request).unwrap(), chunk);
            let last = offset + count as u64 == byte_length;
            assert_eq!(chunk.is_last(), last);
            let mut frame = vec![0xa5; MAX_REQUEST_BYTES];
            let frame_len = chunk.encode(&request, &mut frame).unwrap();
            assert!(frame_len <= MAX_REQUEST_BYTES);
            assert!(frame[frame_len..].iter().all(|byte| *byte == 0xa5));
            let decoded = source::SourceChunk::decode(&frame[..frame_len], &request).unwrap();
            assert_eq!(decoded.content, content);
            assert_eq!(decoded.offset, offset);
            assert_eq!(decoded.bytes, payload.as_slice());
            assert_eq!(decoded.is_last(), last);
            if last {
                break;
            }
            offset += count as u64;
        }
    }
}

#[test]
fn source_chunk_rejects_parent_binding_content_selection_and_range_drift() {
    let content = source_content(65_543);
    let request = source_acquire_request(content);
    let payload = vec![0x5a; MAX_COPY_BYTES];
    let chunk = source::SourceChunk {
        content,
        offset: 0,
        bytes: &payload,
    };
    let mut frame = vec![0; MAX_REQUEST_BYTES];
    let frame_len = chunk.encode(&request, &mut frame).unwrap();
    frame.truncate(frame_len);

    // Every echoed parent binding/call field must still match the retained request.
    for at in [
        16usize, 24, 32, 40, 48, 56, 64, 72, 80, 112, 120, 128, 136,
        168, 176, 184, 188, 192, 196, 200, 208,
    ] {
        let mut drifted = frame.clone();
        drifted[at] ^= 1;
        assert_eq!(source::SourceChunk::decode(&drifted, &request), Err(Error::Binding), "byte {at}");
    }
    for at in [68usize, 124, 204] {
        let mut reserved = frame.clone();
        reserved[at] = 1;
        assert_eq!(source::SourceChunk::decode(&reserved, &request), Err(Error::Reserved), "byte {at}");
    }

    let content_offset = 216;
    let mut wrong_revision = frame.clone();
    wrong_revision[content_offset + 48] ^= 1;
    assert_eq!(source::SourceChunk::decode(&wrong_revision, &request), Err(Error::Shape));
    let mut wrong_object_index = frame.clone();
    wrong_object_index[content_offset + 128] ^= 1;
    assert_eq!(source::SourceChunk::decode(&wrong_object_index, &request), Err(Error::Shape));

    let offset_at = source::HEADER_BYTES - 8;
    let mut misaligned = frame.clone();
    misaligned[offset_at..offset_at + 8].copy_from_slice(&1u64.to_le_bytes());
    assert_eq!(source::SourceChunk::decode(&misaligned, &request), Err(Error::Copy));
    let mut out_of_range = frame.clone();
    out_of_range[offset_at..offset_at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(source::SourceChunk::decode(&out_of_range, &request), Err(Error::Copy));

    let mut missing_chunk_byte = frame[..frame.len() - 1].to_vec();
    let shortened_len = missing_chunk_byte.len() as u32;
    missing_chunk_byte[12..16].copy_from_slice(&shortened_len.to_le_bytes());
    assert_eq!(source::SourceChunk::decode(&missing_chunk_byte, &request), Err(Error::Copy));

    // Payload hashing belongs to the object verifier, not this authority-free frame codec.
    let mut changed_payload = frame;
    let last = changed_payload.len() - 1;
    changed_payload[last] ^= 1;
    assert!(source::SourceChunk::decode(&changed_payload, &request).is_ok());
}

#[test]
fn acquire_source_terminal_requires_imported_source_but_allows_transport_refusal() {
    use crate::kernel_abi::KernelStatus;
    let request = source_acquire_request(source_content(1));
    let success = terminal_result(KernelStatus::Success, 0, [0, 0]);
    assert_eq!(
        (terminal::Terminal { result: success, output: &[] }).validate(&request),
        Err(Error::Shape)
    );

    let denied = terminal_result(KernelStatus::OperationDenied, 0, [0, 0]);
    let bytes = encode_terminal(&request, denied, &[]);
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    assert_eq!(decoded.result, denied);
    assert!(decoded.output.is_empty());
    assert_eq!(decoded.package_reply(&request, catalog::Request::AcquireSource {
        revision: source_content(1).publication.revision, object_index: source_content(1).object_index,
    }), Err(catalog::Error::Transport(KernelStatus::OperationDenied)));
}

#[test]
fn terminal_all_fourteen_operations_use_original_typed_reply_decoders() {
    use crate::kernel_abi::KernelStatus;
    for (request, words, copy_bytes) in [
        (package_describe().0, [200, 0], 200),
        (package_read().0, [1024, 64], 64),
        (
            package_range(catalog::READ_RECORD_RANGE).0,
            [crate::package_record::MAX_BYTES as u64, 1],
            1,
        ),
        (package_range(catalog::READ_CONTENT_RANGE).0, [1, 1], 1),
        (package_range(catalog::READ_PROVENANCE_RANGE).0, [1, 1], 1),
    ] {
        let output = vec![0x51; copy_bytes];
        let result = terminal_result(KernelStatus::Success, 0, words);
        let bytes = encode_terminal(&request, result, &output);
        let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
        assert_eq!(decoded.result, result);
        assert_eq!(decoded.output, output);
        let reply = decoded
            .package_reply(
                &request,
                request.package_request(local_envelope(&request)).unwrap(),
            )
            .unwrap();
        assert_eq!(reply.inline_words(), words);
        assert_eq!(reply.status(), catalog::Status::Success);
    }
    for (operation, words, copy_bytes) in [
        (
            raw::RAW_STORE_OPERATION_DESCRIBE_SESSION,
            [3, raw::RAW_STORE_SESSION_OBSERVATION_BYTES as u64],
            raw::RAW_STORE_SESSION_OBSERVATION_BYTES,
        ),
        (raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, [256, 64], 64),
        (raw::RAW_STORE_OPERATION_READ_REF, [5, 56], 56),
        (
            raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            [crate::raw_store::RAW_STORE_MINIMUM_CAPACITY_BYTES, 0],
            0,
        ),
        (raw::RAW_STORE_OPERATION_BEGIN_OBJECT_PUT, [0, 4096], 0),
        (raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, [132, 4096], 0),
        (raw::RAW_STORE_OPERATION_COMMIT_OBJECT_PUT, [22, 1], 0),
        (raw::RAW_STORE_OPERATION_ABORT_OBJECT_PUT, [0, 0], 0),
        (raw::RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, [5, 5], 0),
        (raw::RAW_STORE_OPERATION_PROBE_READY, [0, 0], 0),
    ] {
        let input = if operation == raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK {
            &[0x5a; 4][..]
        } else {
            &[]
        };
        let request = raw_request_for(operation, input).0;
        let output = vec![0x52; copy_bytes];
        let result = terminal_result(KernelStatus::Success, 0, words);
        let bytes = encode_terminal(&request, result, &output);
        let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
        let reply = decoded
            .raw_reply(
                &request,
                request.raw_request(local_envelope(&request)).unwrap(),
            )
            .unwrap_or_else(|error| panic!("operation {operation:?}: {error:?}"));
        assert_eq!(reply.operation(), operation);
        assert_eq!(reply.inline_words(), words);
        assert_eq!(reply.status(), raw::RawStoreProviderStatus::Success);
        assert_eq!(decoded.output, output);
    }
}

#[test]
fn terminal_correlates_complete_pair_export_interface_call_and_audit() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [1024, 64]),
        &[1; 64],
    );
    for offset in [
        16, 24, 32, 40, 48, 56, 64, 72, 80, 112, 120, 128, 136, 168, 176, 184, 188, 192, 196, 200,
        208,
    ] {
        let mut changed = bytes.clone();
        changed[offset] ^= 1;
        assert_eq!(
            terminal::Terminal::decode(&changed, &request),
            Err(Error::Binding),
            "offset {offset}"
        );
    }
    // Observation bytes may repeat. This is not an ACK or one-shot consume gate.
    assert_eq!(
        terminal::Terminal::decode(&bytes, &request),
        terminal::Terminal::decode(&bytes, &request)
    );
}

#[test]
fn terminal_transport_and_provider_failures_remain_distinct_and_copy_free() {
    use crate::kernel_abi::KernelStatus;
    let request = raw_request_for(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, &[]).0;
    for status in [
        KernelStatus::Cancelled,
        KernelStatus::DeadlineExceeded,
        KernelStatus::ClockEpochMismatch,
        KernelStatus::ProviderDead,
        KernelStatus::OperationDenied,
    ] {
        let result = terminal_result(status, 0, [0, 0]);
        let bytes = encode_terminal(&request, result, &[]);
        let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
        assert_eq!(decoded.result.transport_status, status);
        assert_eq!(
            decoded.raw_reply(
                &request,
                request.raw_request(local_envelope(&request)).unwrap()
            ),
            Err(raw::RawStoreServiceProtocolError::Transport(status))
        );
        assert_eq!(
            terminal::Terminal {
                result,
                output: &[1]
            }
            .validate(&request),
            Err(Error::Copy)
        );
    }
    for status in 1..=8 {
        let result = terminal_result(KernelStatus::Success, status, [0, 0]);
        let bytes = encode_terminal(&request, result, &[]);
        let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
        assert_eq!(
            decoded
                .raw_reply(
                    &request,
                    request.raw_request(local_envelope(&request)).unwrap()
                )
                .unwrap()
                .status() as u32,
            status
        );
        assert_eq!(
            terminal::Terminal {
                result,
                output: &[1]
            }
            .validate(&request),
            Err(Error::Copy)
        );
    }
    let package = package_read().0;
    for status in [1, 2, 4, 5] {
        let result = terminal_result(KernelStatus::Success, status, [0, 0]);
        let bytes = encode_terminal(&package, result, &[]);
        assert_eq!(
            terminal::Terminal::decode(&bytes, &package)
                .unwrap()
                .package_reply(
                    &package,
                    package.package_request(local_envelope(&package)).unwrap()
                )
                .unwrap()
                .status() as u32,
            status
        );
    }
}

#[test]
fn terminal_rejects_nonterminal_unknown_status_handles_and_delivery_failure() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    let good = terminal_result(KernelStatus::Success, 0, [1024, 64]);
    let mut bad = good;
    bad.result_attachment_count = 1;
    bad.delivered_attachment_count = 1;
    bad.attachments[0] = receiver_buffer();
    assert!(bad.is_well_formed());
    let mut delivery_failure = bad;
    delivery_failure.delivered_attachment_count = 0;
    delivery_failure.attachments.fill(RawHandle::INVALID);
    delivery_failure.delivery_status = KernelStatus::HandleTableFull;
    assert!(delivery_failure.is_well_formed());
    let mut invalid_handle_tail = good;
    invalid_handle_tail.attachments[0] = receiver_buffer();
    for result in [
        bad,
        delivery_failure,
        invalid_handle_tail,
        terminal_result(KernelStatus::WouldBlock, 0, [0, 0]),
        terminal_result(KernelStatus::AlreadyCompleted, 0, [0, 0]),
        terminal_result(KernelStatus::Cancelled, 7, [0, 0]),
        terminal_result(KernelStatus::Cancelled, 0, [1, 0]),
        terminal_result(KernelStatus::Success, 3, [0, 0]),
        terminal_result(KernelStatus::Success, 4, [1, 0]),
    ] {
        assert_eq!(
            terminal::Terminal {
                result,
                output: &[]
            }
            .validate(&request),
            Err(Error::Shape)
        );
    }
    let raw = raw_request_for(raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY, &[]).0;
    assert_eq!(
        terminal::Terminal {
            result: terminal_result(KernelStatus::Success, 9, [0, 0]),
            output: &[]
        }
        .validate(&raw),
        Err(Error::Shape)
    );
}

#[test]
fn terminal_copy_matches_actual_length_and_input_never_returns_payload() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    for (words, length) in [([1024, 64], 63), ([1024, 64], 65), ([1024, 65], 65)] {
        let output = vec![1; length];
        assert_eq!(
            terminal::Terminal {
                result: terminal_result(KernelStatus::Success, 0, words),
                output: &output
            }
            .validate(&request),
            Err(Error::Copy)
        );
    }
    let request = raw_request_for(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, &[0x5a; 4]).0;
    let result = terminal_result(KernelStatus::Success, 0, [132, 4096]);
    assert_eq!(
        terminal::Terminal {
            result,
            output: &[1]
        }
        .validate(&request),
        Err(Error::Copy)
    );
    assert_eq!(
        terminal::Terminal {
            result,
            output: &[]
        }
        .validate(&request),
        Ok(())
    );
}

#[test]
fn terminal_maximum_and_raw_eof_zero_copy_use_original_range_contract() {
    use crate::kernel_abi::KernelStatus;
    let mut request = raw_request_for(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, &[]).0;
    request.descriptor_words[5] = 65536;
    request.copy = BorrowCopy::Output { bytes: 65536 };
    let output = vec![0x67; 65536];
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [65544, 65536]),
        &output,
    );
    assert_eq!(bytes.len(), terminal::MAX_TERMINAL_BYTES);
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    assert!(decoded
        .raw_reply(
            &request,
            request.raw_request(local_envelope(&request)).unwrap()
        )
        .is_ok());
    let request = raw_request_for(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, &[]).0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [8, 0]),
        &[],
    );
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    assert_eq!(decoded.output, &[]);
    assert_eq!(
        decoded
            .raw_reply(
                &request,
                request.raw_request(local_envelope(&request)).unwrap()
            )
            .unwrap()
            .status(),
        raw::RawStoreProviderStatus::Success
    );
}

#[test]
fn terminal_typed_consumer_rejects_scalar_and_local_request_drift() {
    use crate::kernel_abi::KernelStatus;
    let request = raw_request_for(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, &[]).0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [256, 32]),
        &[1; 32],
    );
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    assert_eq!(
        decoded.raw_reply(
            &request,
            request.raw_request(local_envelope(&request)).unwrap()
        ),
        Err(raw::RawStoreServiceProtocolError::NonCanonicalReply)
    );
    let mut local = local_envelope(&request);
    local.descriptor_words[4] = 9;
    assert_eq!(
        decoded.raw_reply(
            &request,
            raw::RawStoreEndpointRequest::decode(local).unwrap()
        ),
        Err(raw::RawStoreServiceProtocolError::InvalidShape)
    );
    let request = package_describe().0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [208, 0]),
        &[1; 208],
    );
    assert_eq!(
        terminal::Terminal::decode(&bytes, &request)
            .unwrap()
            .package_reply(
                &request,
                request.package_request(local_envelope(&request)).unwrap()
            ),
        Err(catalog::Error::Shape)
    );
}

#[test]
fn terminal_rejects_malformed_headers_reserved_nested_result_and_lengths() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [1024, 64]),
        &[1; 64],
    );
    for offset in [0, 8, 10] {
        let mut bad = bytes.clone();
        bad[offset] ^= 1;
        assert_eq!(
            terminal::Terminal::decode(&bad, &request),
            Err(Error::Version)
        );
    }
    for offset in [68, 124, 204] {
        let mut bad = bytes.clone();
        bad[offset] = 1;
        assert_eq!(
            terminal::Terminal::decode(&bad, &request),
            Err(Error::Reserved)
        );
    }
    for offset in [216, 222, 224, 242, 244] {
        let mut bad = bytes.clone();
        bad[offset] ^= 1;
        assert_eq!(
            terminal::Terminal::decode(&bad, &request),
            Err(Error::Shape),
            "nested offset {offset}"
        );
    }
    let mut unknown_transport = bytes.clone();
    put32(&mut unknown_transport, 228, 23);
    assert_eq!(
        terminal::Terminal::decode(&unknown_transport, &request),
        Err(Error::Shape)
    );
    for bad in [
        &bytes[..terminal::HEADER_BYTES - 1],
        &bytes[..bytes.len() - 1],
    ] {
        assert_eq!(
            terminal::Terminal::decode(bad, &request),
            Err(Error::Length)
        );
    }
    let mut extra = bytes.clone();
    extra.push(0);
    assert_eq!(
        terminal::Terminal::decode(&extra, &request),
        Err(Error::Length)
    );
    put32(&mut extra, 12, (bytes.len() + 1) as u32);
    assert_eq!(
        terminal::Terminal::decode(&extra, &request),
        Err(Error::Copy)
    );
}

#[test]
fn terminal_encode_failure_preserves_complete_output_and_request() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    let original = request;
    let result = terminal_result(KernelStatus::Success, 0, [1024, 64]);
    let mut short = vec![0xa5; terminal::HEADER_BYTES + 63];
    assert_eq!(
        terminal::Terminal {
            result,
            output: &[1; 64]
        }
        .encode(&request, &mut short),
        Err(Error::Output)
    );
    assert!(short.iter().all(|byte| *byte == 0xa5));
    let mut out = vec![0xa5; terminal::MAX_TERMINAL_BYTES];
    assert_eq!(
        terminal::Terminal {
            result,
            output: &[1; 65]
        }
        .encode(&request, &mut out),
        Err(Error::Copy)
    );
    assert!(out.iter().all(|byte| *byte == 0xa5));
    assert_eq!(request, original);
}

#[test]
fn terminal_original_nonzero_buffer_offsets_are_normalized_without_fake_handles() {
    use crate::kernel_abi::KernelStatus;
    let request = package_read().0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [1024, 64]),
        &[1; 64],
    );
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    let local = catalog::Request::ReadCatalogRange {
        catalog_offset: 128,
        requested_bytes: 64,
        buffer_offset: 0x5000,
        buffer: source_handle_sentinel(),
    };
    assert!(decoded.package_reply(&request, local).is_ok());
    let drift = catalog::Request::ReadCatalogRange {
        catalog_offset: 129,
        requested_bytes: 64,
        buffer_offset: 0x5000,
        buffer: source_handle_sentinel(),
    };
    assert_eq!(
        decoded.package_reply(&request, drift),
        Err(catalog::Error::Shape)
    );
    let overflow = catalog::Request::ReadCatalogRange {
        catalog_offset: 128,
        requested_bytes: 64,
        buffer_offset: u64::MAX,
        buffer: source_handle_sentinel(),
    };
    assert_eq!(
        decoded.package_reply(&request, overflow),
        Err(catalog::Error::Shape)
    );
    let request = raw_request_for(raw::RAW_STORE_OPERATION_READ_OBJECT_RANGE, &[]).0;
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [256, 64]),
        &[1; 64],
    );
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    let local = raw::RawStoreEndpointRequest::ReadObjectRange {
        object_id: [1, 2, 3, 4],
        object_offset: 8,
        requested_bytes: 64,
        buffer_offset: 0x7000,
        buffer: source_handle_sentinel(),
    };
    assert!(decoded.raw_reply(&request, local).is_ok());
    let drift = raw::RawStoreEndpointRequest::ReadObjectRange {
        object_id: [1, 2, 3, 4],
        object_offset: 9,
        requested_bytes: 64,
        buffer_offset: 0x7000,
        buffer: source_handle_sentinel(),
    };
    assert_eq!(
        decoded.raw_reply(&request, drift),
        Err(raw::RawStoreServiceProtocolError::InvalidShape)
    );
    let overflow = raw::RawStoreEndpointRequest::ReadObjectRange {
        object_id: [1, 2, 3, 4],
        object_offset: 8,
        requested_bytes: 64,
        buffer_offset: u64::MAX,
        buffer: source_handle_sentinel(),
    };
    assert_eq!(
        decoded.raw_reply(&request, overflow),
        Err(raw::RawStoreServiceProtocolError::InvalidShape)
    );
}

#[test]
fn terminal_input_correlation_does_not_retain_or_recapture_request_payload() {
    use crate::kernel_abi::KernelStatus;
    let mut request = raw_request_for(raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK, &[0x5a; 4]).0;
    let local = request.raw_request(local_envelope(&request)).unwrap();
    request.input = &[];
    assert_eq!(request.validate(), Err(Error::Copy));
    let bytes = encode_terminal(
        &request,
        terminal_result(KernelStatus::Success, 0, [132, 4096]),
        &[],
    );
    let decoded = terminal::Terminal::decode(&bytes, &request).unwrap();
    assert!(decoded.raw_reply(&request, local).is_ok());
    assert!(decoded.output.is_empty());
}

#[test]
fn terminal_peer_contract_bounds_stream_copies_and_decodes_typed_reply() {
    use crate::terminal_service as service;
    let mut read_words = [0; MAX_DESCRIPTOR_WORDS];
    read_words[..4].copy_from_slice(&[9, 3, 256, 0x9000]);
    let (read, offset) = make_request(service::INTERFACE_ID, service::INTERFACE_REVISION,
        service::READ_INPUT, 0, 4, 1, [0; 2], read_words, &[]);
    assert_eq!(offset, 0x9000);
    assert_eq!(read.copy, BorrowCopy::Output { bytes: 256 });
    assert_eq!(read.terminal_request().unwrap(), service::Request::ReadInput {
        session_id: 9, session_epoch: 3, maximum: 256,
    });
    let result = terminal_result(KernelStatus::Success, 0, [0, 3]);
    let terminal = terminal::Terminal { result, output: b"abc" };
    assert_eq!(terminal.terminal_reply(&read).unwrap(), service::Reply::Read { bytes: 3 });

    let mut write_words = [0; MAX_DESCRIPTOR_WORDS];
    write_words[..4].copy_from_slice(&[9, 3, 3, 0x9100]);
    let (write, offset) = make_request(service::INTERFACE_ID, service::INTERFACE_REVISION,
        service::WRITE_OUTPUT, 0, 4, 1, [0; 2], write_words, b"out");
    assert_eq!(offset, 0x9100);
    assert_eq!(write.copy, BorrowCopy::Input { bytes: 3 });
    assert_eq!(write.terminal_request().unwrap(), service::Request::WriteOutput {
        session_id: 9, session_epoch: 3, bytes: 3,
    });
    let written = terminal::Terminal { result: terminal_result(KernelStatus::Success, 0, [0, 3]), output: &[] };
    assert_eq!(written.terminal_reply(&write).unwrap(), service::Reply::Written { bytes: 3 });

    write_words[2] = 257;
    assert_eq!(normalize_request_words(service::INTERFACE_ID, service::INTERFACE_REVISION,
        service::WRITE_OUTPUT, 0, 4, 1, &mut write_words), Err(Error::Copy));
}

#[test]
fn source_stream_requires_the_acknowledged_offset_and_same_complete_binding() {
    let content = source_content(65_543);
    let request = source_acquire_request(content);
    let payload = vec![0x5a; MAX_COPY_BYTES];
    let mut chunk = source::SourceChunk { content, offset: 0, bytes: &payload };
    let next = chunk.check_continuation(&request, None).unwrap();
    assert_eq!(next, Some((content, MAX_COPY_BYTES as u64)));
    assert_eq!(chunk.check_continuation(&request, next), Err(Error::Binding));
    chunk.offset = MAX_COPY_BYTES as u64;
    chunk.bytes = &payload[..7];
    assert_eq!(chunk.check_continuation(&request, None), Err(Error::Binding));
    assert_eq!(chunk.check_continuation(&request, next), Ok(None));
    for field in 0..7 {
        let mut drift = chunk;
        match field {
            0 => drift.content.store_id[0] ^= 1,
            1 => drift.content.publication.winner_record_id[0] ^= 1,
            2 => drift.content.publication.ref_sequence += 1,
            3 => drift.content.trust_epoch += 1,
            4 => drift.content.object_hash[0] ^= 1,
            5 => drift.content.maximum_permissions = crate::sealed_object::PERMISSION_READ,
            _ => {
                drift.content.byte_length += 1;
                drift.bytes = &payload[..8];
            }
        }
        assert_eq!(drift.check_continuation(&request, next), Err(Error::Binding));
    }
}
