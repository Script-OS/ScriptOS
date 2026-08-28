//! Authority-free wire contract for the SYSTEM persistent raw-store interface.
//!
//! The provider derives `StoreDomainId` from the kernel-authenticated caller identity. Requests
//! never carry a domain, PID, workspace id, device address or physical offset. All calls are
//! direct `Start` invocations; delegation and caller drift fail before business-state lookup.

use crate::kernel_abi::{
    HandleType, OperationId, RawHandle, ReceivedInvocationEnvelope, BUFFER_RIGHT_READ,
    BUFFER_RIGHT_WRITE,
};

pub const RAW_STORE_SERVICE_INTERFACE_ID: [u64; 2] = [0x534f_5352_4157_5354, 0x0000_0000_0000_0001];
pub const RAW_STORE_SERVICE_INTERFACE_REVISION: u32 = 1;
pub const RAW_STORE_SERVICE_OPERATION_SET_ID: u64 = 0x534f_5352_4157_0001;

pub const RAW_STORE_OPERATION_DESCRIBE_SESSION: OperationId = OperationId(1);
pub const RAW_STORE_OPERATION_READ_OBJECT_RANGE: OperationId = OperationId(2);
pub const RAW_STORE_OPERATION_READ_REF: OperationId = OperationId(3);
pub const RAW_STORE_OPERATION_DESCRIBE_CAPACITY: OperationId = OperationId(4);
pub const RAW_STORE_OPERATION_BEGIN_OBJECT_PUT: OperationId = OperationId(5);
pub const RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK: OperationId = OperationId(6);
pub const RAW_STORE_OPERATION_COMMIT_OBJECT_PUT: OperationId = OperationId(7);
pub const RAW_STORE_OPERATION_ABORT_OBJECT_PUT: OperationId = OperationId(8);
pub const RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF: OperationId = OperationId(9);

pub const RAW_STORE_SERVICE_MAX_OBJECT_BYTES: u64 = 256 * 1024;
pub const RAW_STORE_SERVICE_MAX_CHUNK_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreEndpointRequest {
    DescribeSession {
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadObjectRange {
        object_id: [u64; 4],
        object_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadRef {
        ref_key: [u64; 4],
        buffer_offset: u64,
        buffer: RawHandle,
    },
    DescribeCapacity,
    BeginObjectPut {
        operation_id: u64,
        expected_object_id: [u64; 4],
        total_bytes: u64,
    },
    WriteObjectChunk {
        operation_id: u64,
        object_offset: u64,
        chunk_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    CommitObjectPut {
        operation_id: u64,
    },
    AbortObjectPut {
        operation_id: u64,
    },
    CompareExchangeRef {
        operation_id: u64,
        ref_key: [u64; 4],
        expected_object_id: [u64; 4],
        expected_ref_sequence: u64,
        desired_object_id: [u64; 4],
    },
}

impl RawStoreEndpointRequest {
    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, RawStoreServiceProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != RAW_STORE_SERVICE_INTERFACE_REVISION
        {
            return Err(RawStoreServiceProtocolError::InvalidShape);
        }
        let words = envelope.descriptor_words;
        let buffer = envelope.attachments[0];
        match envelope.operation {
            RAW_STORE_OPERATION_DESCRIBE_SESSION
                if scalar_shape(envelope, 0, 1, 1) && is_buffer(buffer) =>
            {
                Ok(Self::DescribeSession {
                    buffer_offset: words[0],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_READ_OBJECT_RANGE
                if scalar_shape(envelope, 0, 7, 1)
                    && is_buffer(buffer)
                    && !words_are_zero(&words[..4])
                    && words[5] != 0
                    && words[5] <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && words[4].checked_add(words[5]).is_some()
                    && words[6].checked_add(words[5]).is_some() =>
            {
                Ok(Self::ReadObjectRange {
                    object_id: words[..4].try_into().expect("four-word object id"),
                    object_offset: words[4],
                    requested_bytes: words[5],
                    buffer_offset: words[6],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_READ_REF
                if scalar_shape(envelope, 0, 5, 1)
                    && is_buffer(buffer)
                    && !words_are_zero(&words[..4]) =>
            {
                Ok(Self::ReadRef {
                    ref_key: words[..4].try_into().expect("four-word ref key"),
                    buffer_offset: words[4],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_DESCRIBE_CAPACITY if scalar_shape(envelope, 0, 0, 0) => {
                Ok(Self::DescribeCapacity)
            }
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
                if scalar_shape(envelope, 2, 4, 0)
                    && envelope.inline_words[0] != 0
                    && envelope.inline_words[1] <= RAW_STORE_SERVICE_MAX_OBJECT_BYTES
                    && !words_are_zero(&words[..4]) =>
            {
                Ok(Self::BeginObjectPut {
                    operation_id: envelope.inline_words[0],
                    expected_object_id: words[..4]
                        .try_into()
                        .expect("four-word expected object id"),
                    total_bytes: envelope.inline_words[1],
                })
            }
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
                if scalar_shape(envelope, 2, 2, 1)
                    && envelope.inline_words[0] != 0
                    && is_buffer(buffer)
                    && words[0] != 0
                    && words[0] <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && envelope.inline_words[1].checked_add(words[0]).is_some()
                    && words[1].checked_add(words[0]).is_some() =>
            {
                Ok(Self::WriteObjectChunk {
                    operation_id: envelope.inline_words[0],
                    object_offset: envelope.inline_words[1],
                    chunk_bytes: words[0],
                    buffer_offset: words[1],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_COMMIT_OBJECT_PUT if scalar_shape(envelope, 1, 0, 0) => {
                Ok(Self::CommitObjectPut {
                    operation_id: envelope.inline_words[0],
                })
            }
            RAW_STORE_OPERATION_ABORT_OBJECT_PUT if scalar_shape(envelope, 1, 0, 0) => {
                Ok(Self::AbortObjectPut {
                    operation_id: envelope.inline_words[0],
                })
            }
            RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
                if scalar_shape(envelope, 1, 13, 0)
                    && !words_are_zero(&words[..4])
                    && object_sequence_pair_is_valid(&words[4..8], words[8]) =>
            {
                Ok(Self::CompareExchangeRef {
                    operation_id: envelope.inline_words[0],
                    ref_key: words[..4].try_into().expect("four-word ref key"),
                    expected_object_id: words[4..8]
                        .try_into()
                        .expect("four-word expected object id"),
                    expected_ref_sequence: words[8],
                    desired_object_id: words[9..13]
                        .try_into()
                        .expect("four-word desired object id"),
                })
            }
            RAW_STORE_OPERATION_DESCRIBE_SESSION
            | RAW_STORE_OPERATION_READ_OBJECT_RANGE
            | RAW_STORE_OPERATION_READ_REF
            | RAW_STORE_OPERATION_DESCRIBE_CAPACITY
            | RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
            | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
            | RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | RAW_STORE_OPERATION_ABORT_OBJECT_PUT
            | RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF => {
                Err(RawStoreServiceProtocolError::InvalidShape)
            }
            _ => Err(RawStoreServiceProtocolError::UnsupportedOperation),
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::DescribeSession { .. } => RAW_STORE_OPERATION_DESCRIBE_SESSION,
            Self::ReadObjectRange { .. } => RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            Self::ReadRef { .. } => RAW_STORE_OPERATION_READ_REF,
            Self::DescribeCapacity => RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            Self::BeginObjectPut { .. } => RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            Self::WriteObjectChunk { .. } => RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            Self::CommitObjectPut { .. } => RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
            Self::AbortObjectPut { .. } => RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
            Self::CompareExchangeRef { .. } => RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
        }
    }

    pub const fn required_buffer_rights(self) -> Option<u64> {
        match self {
            Self::DescribeSession { .. } | Self::ReadObjectRange { .. } | Self::ReadRef { .. } => {
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
            }
            Self::WriteObjectChunk { .. } => Some(BUFFER_RIGHT_READ),
            Self::DescribeCapacity
            | Self::BeginObjectPut { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreServiceProtocolError {
    InvalidShape,
    UnsupportedOperation,
}

fn scalar_shape(
    envelope: ReceivedInvocationEnvelope,
    inline_count: u8,
    descriptor_word_count: u8,
    attachment_count: u8,
) -> bool {
    envelope.inline_count == inline_count
        && envelope.descriptor_word_count == descriptor_word_count
        && envelope.attachment_count == attachment_count
        && (inline_count == 0 || envelope.inline_words[0] != 0)
}

fn words_are_zero(words: &[u64]) -> bool {
    words.iter().all(|word| *word == 0)
}

fn object_sequence_pair_is_valid(object_id: &[u64], sequence: u64) -> bool {
    words_are_zero(object_id) == (sequence == 0)
}

const fn is_buffer(handle: RawHandle) -> bool {
    match handle.decode() {
        Some(parts) => parts.kind as u16 == HandleType::Buffer as u16,
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
        MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
    };

    fn buffer() -> RawHandle {
        RawHandle::new(7, 2, HandleType::Buffer).unwrap()
    }

    fn caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            subject_primary: 5,
            subject_role: 6,
            workspace_id: 1,
            package_instance_id: 8,
            issuer_revision: 5,
        }
    }

    fn envelope(
        operation: OperationId,
        inline_words: [u64; 2],
        inline_count: u8,
        words: &[u64],
        attached: Option<RawHandle>,
    ) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[..words.len()].copy_from_slice(words);
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        if let Some(handle) = attached {
            attachments[0] = handle;
        }
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
            operation,
            inline_count,
            descriptor_word_count: words.len() as u8,
            attachment_count: u8::from(attached.is_some()),
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 3),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 3,
            audit_trace_sequence: 1,
            origin: caller(),
            current_sender: caller(),
            inline_words,
            descriptor_words,
            attachments,
        }
    }

    #[test]
    fn read_and_stream_shapes_are_exact_and_directional() {
        let read = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            [0, 0],
            0,
            &[1, 2, 3, 4, 4096, 8192, 0],
            Some(buffer()),
        ))
        .unwrap();
        assert_eq!(
            read.required_buffer_rights(),
            Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
        );
        let write = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            [9, 4096],
            2,
            &[8192, 0],
            Some(buffer()),
        ))
        .unwrap();
        assert_eq!(write.required_buffer_rights(), Some(BUFFER_RIGHT_READ));

        let mut malformed = envelope(
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            [9, 4096],
            2,
            &[0, 0],
            Some(buffer()),
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        malformed = envelope(
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            [0, 0],
            0,
            &[1, 2, 3, 4, 0, RAW_STORE_SERVICE_MAX_CHUNK_BYTES + 1, 0],
            Some(buffer()),
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn mutation_identity_and_create_pair_fail_closed() {
        let begin = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            [7, 0],
            2,
            &[1, 2, 3, 4],
            None,
        ));
        assert!(matches!(
            begin,
            Ok(RawStoreEndpointRequest::BeginObjectPut { .. })
        ));

        let create = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
            [8, 0],
            1,
            &[1, 2, 3, 4, 0, 0, 0, 0, 0, 5, 6, 7, 8],
            None,
        ));
        assert!(matches!(
            create,
            Ok(RawStoreEndpointRequest::CompareExchangeRef { .. })
        ));

        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [8, 0],
                1,
                &[1, 2, 3, 4, 9, 0, 0, 0, 0, 5, 6, 7, 8],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
                [0, 0],
                1,
                &[],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn delegation_caller_drift_and_unknown_operations_are_rejected() {
        let mut malformed = envelope(RAW_STORE_OPERATION_DESCRIBE_CAPACITY, [0, 0], 0, &[], None);
        malformed.delegated = true;
        malformed.delegation_depth = 1;
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );

        let mut drift = envelope(
            RAW_STORE_OPERATION_DESCRIBE_SESSION,
            [0, 0],
            0,
            &[0],
            Some(buffer()),
        );
        drift.current_sender.subject_role += 1;
        assert_eq!(
            RawStoreEndpointRequest::decode(drift),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(OperationId(10), [0, 0], 0, &[], None,)),
            Err(RawStoreServiceProtocolError::UnsupportedOperation)
        );
    }
}
