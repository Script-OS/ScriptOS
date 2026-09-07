//! Authority-free wire contract for the SYSTEM entropy-source interface.
//!
//! The virtio-rng driver publishes this endpoint; the later Entropy Service is its only C3
//! consumer. A request names only an offset in one Invocation-scoped writable Buffer. Endpoint
//! identity, provider Process generation, physical Device lease, DMA binding and health policy do
//! not enter the payload. Successful replies return only a driver-instance source epoch and a
//! strictly increasing batch sequence; they do not claim `CryptoReady` or credited entropy bits.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};

pub const ENTROPY_SOURCE_INTERFACE_ID: [u64; 2] = [0x534f_5345_4e54_5352, 0x0000_0000_0000_0001];
pub const ENTROPY_SOURCE_INTERFACE_REVISION: u32 = 1;
pub const ENTROPY_SOURCE_OPERATION_SET_ID: u64 = 0x534f_5345_4e54_0001;
pub const ENTROPY_SOURCE_OPERATION_FILL_BATCH: OperationId = OperationId(1);
pub const ENTROPY_SOURCE_BATCH_BYTES: u64 = 4096;

pub const ENTROPY_SOURCE_BUFFER_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>() + HandleAttachment::BYTE_LEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropySourceRequest {
    buffer_offset: u64,
    buffer: RawHandle,
}

impl EntropySourceRequest {
    pub const fn fill_batch(buffer_offset: u64, buffer: RawHandle) -> Option<Self> {
        if !is_buffer(buffer)
            || buffer_offset
                .checked_add(ENTROPY_SOURCE_BATCH_BYTES)
                .is_none()
        {
            None
        } else {
            Some(Self {
                buffer_offset,
                buffer,
            })
        }
    }

    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, EntropySourceProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != ENTROPY_SOURCE_INTERFACE_REVISION
        {
            return Err(EntropySourceProtocolError::InvalidShape);
        }
        if envelope.operation != ENTROPY_SOURCE_OPERATION_FILL_BATCH {
            return Err(EntropySourceProtocolError::UnsupportedOperation);
        }
        if envelope.inline_count != 0
            || envelope.inline_words != [0, 0]
            || envelope.descriptor_word_count != 1
            || envelope.attachment_count != 1
            || !is_buffer(envelope.attachments[0])
        {
            return Err(EntropySourceProtocolError::InvalidShape);
        }
        Self::fill_batch(envelope.descriptor_words[0], envelope.attachments[0])
            .ok_or(EntropySourceProtocolError::InvalidShape)
    }

    pub const fn operation(self) -> OperationId {
        ENTROPY_SOURCE_OPERATION_FILL_BATCH
    }

    pub const fn buffer_offset(self) -> u64 {
        self.buffer_offset
    }

    pub const fn buffer(self) -> RawHandle {
        self.buffer
    }

    /// Encode the exact one-word, one-Borrow descriptor consumed by Endpoint::Invoke.
    pub fn encode_buffer_descriptor(
        self,
        deadline: AbsoluteDeadline,
    ) -> Option<[u8; ENTROPY_SOURCE_BUFFER_DESCRIPTOR_BYTES]> {
        if !deadline.is_well_formed() || deadline.clock_epoch == 0 {
            return None;
        }
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 1,
            attachment_count: 1,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: (InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>())
                as u32,
            total_bytes: ENTROPY_SOURCE_BUFFER_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: self.buffer,
            rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            deadline_ticks: deadline.ticks,
            operation_budget_ceiling: crate::system_boot::ENTROPY_SOURCE_BULK_OPERATION_BUDGET,
            deadline_epoch: deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut bytes = [0; ENTROPY_SOURCE_BUFFER_DESCRIPTOR_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        bytes[InvocationDescriptorHeader::BYTE_LEN
            ..InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>()]
            .copy_from_slice(&self.buffer_offset.to_le_bytes());
        bytes[InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>()..]
            .copy_from_slice(&attachment.to_le_bytes());
        Some(bytes)
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropySourceProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    DeviceError = 3,
    Cancelled = 4,
    Unavailable = 5,
}

impl EntropySourceProviderStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::DeviceError),
            4 => Some(Self::Cancelled),
            5 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropySourceReply {
    status: EntropySourceProviderStatus,
    source_epoch: u64,
    batch_sequence: u64,
}

impl EntropySourceReply {
    pub fn decode(envelope: InvocationResultEnvelope) -> Result<Self, EntropySourceProtocolError> {
        if !envelope.is_well_formed() {
            return Err(EntropySourceProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(EntropySourceProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(EntropySourceProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        let status = EntropySourceProviderStatus::from_raw(envelope.provider_status)
            .ok_or(EntropySourceProtocolError::NonCanonicalReply)?;
        let [source_epoch, batch_sequence] = envelope.inline_words;
        if envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope
                .attachments
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
            || match status {
                EntropySourceProviderStatus::Success => source_epoch == 0 || batch_sequence == 0,
                _ => source_epoch != 0 || batch_sequence != 0,
            }
        {
            return Err(EntropySourceProtocolError::NonCanonicalReply);
        }
        Ok(Self {
            status,
            source_epoch,
            batch_sequence,
        })
    }

    pub const fn status(self) -> EntropySourceProviderStatus {
        self.status
    }

    pub const fn source_epoch(self) -> u64 {
        self.source_epoch
    }

    pub const fn batch_sequence(self) -> u64 {
        self.batch_sequence
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropySourceProtocolError {
    InvalidShape,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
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
        ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind, MAX_DESCRIPTOR_WORDS,
        MAX_HANDLE_ATTACHMENTS,
    };

    const DEADLINE: AbsoluteDeadline = AbsoluteDeadline::new(100, 3);

    fn buffer() -> RawHandle {
        RawHandle::new(7, 2, HandleType::Buffer).unwrap()
    }

    fn caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 5,
            subject_role: 6,
            workspace_id: 1,
            package_instance_id: 8,
            issuer_revision: 5,
        }
    }

    fn envelope(request: EntropySourceRequest) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[0] = request.buffer_offset();
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        attachments[0] = request.buffer();
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: ENTROPY_SOURCE_INTERFACE_REVISION,
            operation: request.operation(),
            inline_count: 0,
            descriptor_word_count: 1,
            attachment_count: 1,
            delegation_depth: 0,
            deadline: DEADLINE,
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 3,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller(),
            current_sender: caller(),
            inline_words: [0, 0],
            descriptor_words,
            attachments,
        }
    }

    #[test]
    fn fill_batch_uses_one_exact_writable_borrow() {
        let request = EntropySourceRequest::fill_batch(4096, buffer()).unwrap();
        assert_eq!(EntropySourceRequest::decode(envelope(request)), Ok(request));
        let bytes = request.encode_buffer_descriptor(DEADLINE).unwrap();
        let header = InvocationDescriptorHeader::from_le_bytes(
            bytes[..InvocationDescriptorHeader::BYTE_LEN]
                .try_into()
                .unwrap(),
        );
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.word_count, 1);
        assert_eq!(header.attachment_count, 1);
        assert_eq!(u64::from_le_bytes(bytes[32..40].try_into().unwrap()), 4096);
        let attachment = HandleAttachment::from_le_bytes(bytes[40..80].try_into().unwrap());
        assert_eq!(attachment.handle, buffer());
        assert_eq!(attachment.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        assert_eq!(attachment.transfer_mode, TransferMode::Borrow as u8);
        assert_eq!(
            attachment.operation_budget_ceiling,
            crate::system_boot::ENTROPY_SOURCE_BULK_OPERATION_BUDGET
        );
    }

    #[test]
    fn provider_decode_rejects_delegation_caller_drift_and_shape_drift() {
        let request = EntropySourceRequest::fill_batch(0, buffer()).unwrap();
        let mut malformed = envelope(request);
        malformed.delegated = true;
        malformed.delegation_depth = 1;
        assert_eq!(
            EntropySourceRequest::decode(malformed),
            Err(EntropySourceProtocolError::InvalidShape)
        );

        let mut malformed = envelope(request);
        malformed.current_sender.subject_role += 1;
        assert_eq!(
            EntropySourceRequest::decode(malformed),
            Err(EntropySourceProtocolError::InvalidShape)
        );

        let mut malformed = envelope(request);
        malformed.inline_count = 1;
        assert_eq!(
            EntropySourceRequest::decode(malformed),
            Err(EntropySourceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn reply_success_requires_epoch_sequence_and_failure_is_scalar_free() {
        assert_eq!(EntropySourceProviderStatus::from_raw(6), None);
        let mut envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            delivery_status: KernelStatus::Success,
            provider_status: EntropySourceProviderStatus::Success as u32,
            inline_words: [1, 9],
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = EntropySourceReply::decode(envelope).unwrap();
        assert_eq!(reply.source_epoch(), 1);
        assert_eq!(reply.batch_sequence(), 9);

        envelope.inline_words = [0, 0];
        assert_eq!(
            EntropySourceReply::decode(envelope),
            Err(EntropySourceProtocolError::NonCanonicalReply)
        );

        envelope.provider_status = EntropySourceProviderStatus::Unavailable as u32;
        assert_eq!(
            EntropySourceReply::decode(envelope).unwrap().status(),
            EntropySourceProviderStatus::Unavailable
        );
        envelope.inline_words = [1, 9];
        assert_eq!(
            EntropySourceReply::decode(envelope),
            Err(EntropySourceProtocolError::NonCanonicalReply)
        );
    }
}
