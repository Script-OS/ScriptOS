extern crate std;

use super::*;
use crate::kernel_abi::{
    HandleType, RawHandle, ReceivedCallerIdentity, ReceivedInvocationEnvelope, ReceivedIssuerKind,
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
        raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY => (0, 0, 0),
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
                    8192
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
        assert_eq!(copy, BorrowCopy::Output { bytes: 8192 });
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
    for (tag, copy_bytes) in [(0, 0), (1, 8192), (2, 0), (2, 8191), (3, 8192)] {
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
