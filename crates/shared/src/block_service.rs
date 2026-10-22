//! Authority-free wire contract for the SYSTEM block resource interface.
//!
//! The client may declare an LBA range and an offset within one attached `Buffer`; it cannot
//! declare queue identity, device lease, capacity, custody mode, authorized window length or a
//! provider virtual address.  Those facts come from the live Endpoint/Buffer adapter and the
//! driver queue authority after Receive.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, INVOCATION_DESCRIPTOR_OWN_GUARD,
    KERNEL_ABI_REVISION,
};

pub const BLOCK_SERVICE_INTERFACE_ID: [u64; 2] = [0x534f_5342_4c4f_434b, 0x0000_0000_0000_0001];
pub const BLOCK_SERVICE_INTERFACE_REVISION: u32 = 2;
pub const BLOCK_SERVICE_OPERATION_SET_ID: u64 = 0x534f_5342_4c4b_0002;
pub const BLOCK_SERVICE_OPERATION_READ: OperationId = OperationId(1);
pub const BLOCK_SERVICE_OPERATION_WRITE: OperationId = OperationId(2);
pub const BLOCK_SERVICE_OPERATION_FLUSH: OperationId = OperationId(3);
pub const BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE: OperationId = OperationId(4);

pub const BLOCK_BUFFER_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>() + HandleAttachment::BYTE_LEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockEndpointRequest {
    Read {
        lba: u64,
        block_count: u32,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    Write {
        lba: u64,
        block_count: u32,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    Flush,
    DescribeNamespace,
}

impl BlockEndpointRequest {
    pub const fn read(
        lba: u64,
        block_count: u32,
        buffer_offset: u64,
        buffer: RawHandle,
    ) -> Option<Self> {
        if block_count == 0 || !is_buffer(buffer) {
            None
        } else {
            Some(Self::Read {
                lba,
                block_count,
                buffer_offset,
                buffer,
            })
        }
    }

    pub const fn write(
        lba: u64,
        block_count: u32,
        buffer_offset: u64,
        buffer: RawHandle,
    ) -> Option<Self> {
        if block_count == 0 || !is_buffer(buffer) {
            None
        } else {
            Some(Self::Write {
                lba,
                block_count,
                buffer_offset,
                buffer,
            })
        }
    }

    pub fn decode(envelope: ReceivedInvocationEnvelope) -> Result<Self, BlockServiceProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != BLOCK_SERVICE_INTERFACE_REVISION
        {
            return Err(BlockServiceProtocolError::InvalidShape);
        }
        match envelope.operation {
            BLOCK_SERVICE_OPERATION_READ | BLOCK_SERVICE_OPERATION_WRITE
                if envelope.inline_count == 2
                    && envelope.descriptor_word_count == 1
                    && envelope.attachment_count == 1
                    && envelope.inline_words[1] <= u32::MAX as u64
                    && envelope.inline_words[1] != 0
                    && is_buffer(envelope.attachments[0]) =>
            {
                let lba = envelope.inline_words[0];
                let block_count = envelope.inline_words[1] as u32;
                let buffer_offset = envelope.descriptor_words[0];
                let buffer = envelope.attachments[0];
                if envelope.operation == BLOCK_SERVICE_OPERATION_READ {
                    Ok(Self::Read {
                        lba,
                        block_count,
                        buffer_offset,
                        buffer,
                    })
                } else {
                    Ok(Self::Write {
                        lba,
                        block_count,
                        buffer_offset,
                        buffer,
                    })
                }
            }
            BLOCK_SERVICE_OPERATION_FLUSH | BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE
                if envelope.inline_count == 0
                    && envelope.descriptor_word_count == 0
                    && envelope.attachment_count == 0 =>
            {
                if envelope.operation == BLOCK_SERVICE_OPERATION_FLUSH {
                    Ok(Self::Flush)
                } else {
                    Ok(Self::DescribeNamespace)
                }
            }
            BLOCK_SERVICE_OPERATION_READ
            | BLOCK_SERVICE_OPERATION_WRITE
            | BLOCK_SERVICE_OPERATION_FLUSH
            | BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE => {
                Err(BlockServiceProtocolError::InvalidShape)
            }
            _ => Err(BlockServiceProtocolError::UnsupportedOperation),
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::Read { .. } => BLOCK_SERVICE_OPERATION_READ,
            Self::Write { .. } => BLOCK_SERVICE_OPERATION_WRITE,
            Self::Flush => BLOCK_SERVICE_OPERATION_FLUSH,
            Self::DescribeNamespace => BLOCK_SERVICE_OPERATION_DESCRIBE_NAMESPACE,
        }
    }

    pub const fn inline_count(self) -> u8 {
        match self {
            Self::Read { .. } | Self::Write { .. } => 2,
            Self::Flush | Self::DescribeNamespace => 0,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Read {
                lba, block_count, ..
            }
            | Self::Write {
                lba, block_count, ..
            } => [lba, block_count as u64],
            Self::Flush | Self::DescribeNamespace => [0, 0],
        }
    }

    pub const fn attachment_count(self) -> u8 {
        match self {
            Self::Read { .. } | Self::Write { .. } => 1,
            Self::Flush | Self::DescribeNamespace => 0,
        }
    }

    pub const fn buffer(self) -> Option<RawHandle> {
        match self {
            Self::Read { buffer, .. } | Self::Write { buffer, .. } => Some(buffer),
            Self::Flush | Self::DescribeNamespace => None,
        }
    }

    pub const fn buffer_offset(self) -> Option<u64> {
        match self {
            Self::Read { buffer_offset, .. } | Self::Write { buffer_offset, .. } => {
                Some(buffer_offset)
            }
            Self::Flush | Self::DescribeNamespace => None,
        }
    }

    /// Encode the exact control descriptor that a client snapshots before `Endpoint::Invoke`.
    /// The attached Buffer remains Invocation-scoped `Borrow`; the sealed Buffer generation, not
    /// this record, decides whether the provider receives WriteTransferred access.
    pub fn encode_buffer_descriptor(
        self,
        deadline: AbsoluteDeadline,
    ) -> Option<[u8; BLOCK_BUFFER_DESCRIPTOR_BYTES]> {
        let (buffer_offset, buffer, rights) = match self {
            Self::Read {
                buffer_offset,
                buffer,
                ..
            } => (
                buffer_offset,
                buffer,
                BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            ),
            Self::Write {
                buffer_offset,
                buffer,
                ..
            } => (
                buffer_offset,
                buffer,
                BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            ),
            Self::Flush | Self::DescribeNamespace => return None,
        };
        if !is_buffer(buffer) || deadline.clock_epoch == 0 || !deadline.is_well_formed() {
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
            total_bytes: BLOCK_BUFFER_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: buffer,
            rights,
            deadline_ticks: deadline.ticks,
            // DescribeLocalWindow requires one operation unit before device access.
            operation_budget_ceiling: 1,
            deadline_epoch: deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut bytes = [0; BLOCK_BUFFER_DESCRIPTOR_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        bytes[InvocationDescriptorHeader::BYTE_LEN
            ..InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>()]
            .copy_from_slice(&buffer_offset.to_le_bytes());
        bytes[InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>()..]
            .copy_from_slice(&attachment.to_le_bytes());
        Some(bytes)
    }

    /// Encode the original request with the exact received Reply as its OwnGuard.
    /// Flush has no business descriptor, so its guard occupies only the canonical header.
    pub fn encode_descriptor_with_guard(
        self,
        deadline: AbsoluteDeadline,
        guard: RawHandle,
    ) -> Option<([u8; BLOCK_BUFFER_DESCRIPTOR_BYTES], usize)> {
        if guard.decode()?.kind != HandleType::Reply
            || deadline.clock_epoch == 0
            || !deadline.is_well_formed()
        {
            return None;
        }
        let (mut bytes, len) = match self.encode_buffer_descriptor(deadline) {
            Some(bytes) => (bytes, BLOCK_BUFFER_DESCRIPTOR_BYTES),
            None if matches!(self, Self::Flush | Self::DescribeNamespace) => {
                let mut bytes = [0; BLOCK_BUFFER_DESCRIPTOR_BYTES];
                let header = InvocationDescriptorHeader {
                    abi_revision: KERNEL_ABI_REVISION,
                    header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                    flags: 0,
                    word_count: 0,
                    attachment_count: 0,
                    words_offset: 0,
                    attachments_offset: 0,
                    total_bytes: InvocationDescriptorHeader::BYTE_LEN as u32,
                    context_handle_low: 0,
                    context_handle_high: 0,
                };
                bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
                (bytes, InvocationDescriptorHeader::BYTE_LEN)
            }
            None => return None,
        };
        let mut header = InvocationDescriptorHeader::from_le_bytes(
            bytes[..InvocationDescriptorHeader::BYTE_LEN].try_into().ok()?,
        );
        header.flags = INVOCATION_DESCRIPTOR_OWN_GUARD;
        header.context_handle_low = guard.raw() as u32;
        header.context_handle_high = (guard.raw() >> 32) as u32;
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        Some((bytes, len))
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockServiceProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    QueueExhausted = 3,
    DeviceError = 4,
    Cancelled = 5,
    CompletionUnknown = 6,
    Unavailable = 7,
}

impl BlockServiceProviderStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::QueueExhausted),
            4 => Some(Self::DeviceError),
            5 => Some(Self::Cancelled),
            6 => Some(Self::CompletionUnknown),
            7 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockServiceReply {
    status: BlockServiceProviderStatus,
}

impl BlockServiceReply {
    pub const fn new(status: BlockServiceProviderStatus) -> Self {
        Self { status }
    }

    pub fn decode(envelope: InvocationResultEnvelope) -> Result<Self, BlockServiceProtocolError> {
        if !envelope.is_well_formed() {
            return Err(BlockServiceProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(BlockServiceProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(BlockServiceProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        let status = BlockServiceProviderStatus::from_raw(envelope.provider_status)
            .ok_or(BlockServiceProtocolError::NonCanonicalReply)?;
        if envelope.inline_words != [0, 0]
            || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope
                .attachments
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(BlockServiceProtocolError::NonCanonicalReply);
        }
        Ok(Self { status })
    }

    pub const fn status(self) -> BlockServiceProviderStatus {
        self.status
    }
}

/// Canonical reply for the sole read-only namespace observation. Unlike block I/O completion,
/// success carries geometry; every failure remains scalar-free so stale geometry cannot leak.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockNamespaceReply {
    status: BlockServiceProviderStatus,
    normal_capacity_blocks: u64,
    logical_block_bytes: u32,
}

impl BlockNamespaceReply {
    pub const fn success(normal_capacity_blocks: u64, logical_block_bytes: u32) -> Option<Self> {
        if normal_capacity_blocks == 0 || !is_supported_logical_block_bytes(logical_block_bytes) {
            None
        } else {
            Some(Self {
                status: BlockServiceProviderStatus::Success,
                normal_capacity_blocks,
                logical_block_bytes,
            })
        }
    }

    pub const fn failure(status: BlockServiceProviderStatus) -> Option<Self> {
        if matches!(status, BlockServiceProviderStatus::Success) {
            None
        } else {
            Some(Self {
                status,
                normal_capacity_blocks: 0,
                logical_block_bytes: 0,
            })
        }
    }

    pub fn decode(envelope: InvocationResultEnvelope) -> Result<Self, BlockServiceProtocolError> {
        if !envelope.is_well_formed() {
            return Err(BlockServiceProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(BlockServiceProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(BlockServiceProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        if envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope
                .attachments
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(BlockServiceProtocolError::NonCanonicalReply);
        }
        let status = BlockServiceProviderStatus::from_raw(envelope.provider_status)
            .ok_or(BlockServiceProtocolError::NonCanonicalReply)?;
        if status == BlockServiceProviderStatus::Success {
            if envelope.inline_words[1] > u32::MAX as u64 {
                return Err(BlockServiceProtocolError::NonCanonicalReply);
            }
            Self::success(envelope.inline_words[0], envelope.inline_words[1] as u32)
                .ok_or(BlockServiceProtocolError::NonCanonicalReply)
        } else if envelope.inline_words == [0, 0] {
            Self::failure(status).ok_or(BlockServiceProtocolError::NonCanonicalReply)
        } else {
            Err(BlockServiceProtocolError::NonCanonicalReply)
        }
    }

    pub const fn status(self) -> BlockServiceProviderStatus {
        self.status
    }

    pub const fn normal_capacity_blocks(self) -> Option<u64> {
        if matches!(self.status, BlockServiceProviderStatus::Success) {
            Some(self.normal_capacity_blocks)
        } else {
            None
        }
    }

    pub const fn logical_block_bytes(self) -> Option<u32> {
        if matches!(self.status, BlockServiceProviderStatus::Success) {
            Some(self.logical_block_bytes)
        } else {
            None
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        [self.normal_capacity_blocks, self.logical_block_bytes as u64]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockServiceProtocolError {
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

const fn is_supported_logical_block_bytes(bytes: u32) -> bool {
    matches!(bytes, 512 | 1024 | 2048 | 4096)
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
            subject_role: 2,
            workspace_id: 1,
            package_instance_id: 8,
            issuer_revision: 5,
        }
    }

    fn envelope(request: BlockEndpointRequest) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        if let Some(offset) = request.buffer_offset() {
            descriptor_words[0] = offset;
        }
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        if let Some(buffer) = request.buffer() {
            attachments[0] = buffer;
        }
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: BLOCK_SERVICE_INTERFACE_REVISION,
            operation: request.operation(),
            inline_count: request.inline_count(),
            descriptor_word_count: request.attachment_count(),
            attachment_count: request.attachment_count(),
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
            inline_words: request.inline_words(),
            descriptor_words,
            attachments,
        }
    }

    #[test]
    fn read_and_write_are_canonical_borrow_descriptors_with_directional_rights() {
        let read = BlockEndpointRequest::read(9, 2, 4096, buffer()).unwrap();
        let write = BlockEndpointRequest::write(9, 2, 4096, buffer()).unwrap();
        for (request, expected_rights) in [
            (read, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            (write, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
        ] {
            let bytes = request.encode_buffer_descriptor(DEADLINE).unwrap();
            let mut header = [0; InvocationDescriptorHeader::BYTE_LEN];
            header.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
            let header = InvocationDescriptorHeader::from_le_bytes(header);
            assert!(header.has_valid_fixed_fields());
            assert_eq!(header.word_count, 1);
            assert_eq!(header.attachment_count, 1);
            assert_eq!(header.total_bytes as usize, BLOCK_BUFFER_DESCRIPTOR_BYTES);
            assert_eq!(u64::from_le_bytes(bytes[32..40].try_into().unwrap()), 4096);
            let attachment = HandleAttachment::from_le_bytes(bytes[40..80].try_into().unwrap());
            assert!(attachment.is_well_formed());
            assert_eq!(attachment.handle, buffer());
            assert_eq!(attachment.rights, expected_rights);
            assert_eq!(attachment.deadline_ticks, DEADLINE.ticks);
            assert_eq!(attachment.deadline_epoch, DEADLINE.clock_epoch);
            assert_eq!(attachment.operation_budget_ceiling, 1);
            assert_eq!(attachment.transfer_mode, TransferMode::Borrow as u8);
        }
    }

    #[test]
    fn own_guard_descriptor_preserves_io_body_and_covers_flush() {
        let guard = RawHandle::new(8, 2, HandleType::Reply).unwrap();
        let read = BlockEndpointRequest::read(9, 2, 4096, buffer()).unwrap();
        let ordinary = read.encode_buffer_descriptor(DEADLINE).unwrap();
        let (guarded, len) = read.encode_descriptor_with_guard(DEADLINE, guard).unwrap();
        assert_eq!(len, BLOCK_BUFFER_DESCRIPTOR_BYTES);
        assert_eq!(&guarded[InvocationDescriptorHeader::BYTE_LEN..],
            &ordinary[InvocationDescriptorHeader::BYTE_LEN..]);
        let header = InvocationDescriptorHeader::from_le_bytes(
            guarded[..InvocationDescriptorHeader::BYTE_LEN].try_into().unwrap(),
        );
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.own_guard(), Some(guard));
        assert_eq!((header.word_count, header.attachment_count), (1, 1));

        let (flush, len) = BlockEndpointRequest::Flush
            .encode_descriptor_with_guard(DEADLINE, guard).unwrap();
        assert_eq!(len, InvocationDescriptorHeader::BYTE_LEN);
        let header = InvocationDescriptorHeader::from_le_bytes(
            flush[..len].try_into().unwrap(),
        );
        assert!(header.has_valid_fixed_fields());
        assert_eq!(header.own_guard(), Some(guard));
        assert_eq!((header.word_count, header.attachment_count), (0, 0));
        assert_eq!((header.words_offset, header.attachments_offset), (0, 0));
        assert_eq!(header.total_bytes as usize, len);
        assert_eq!(BlockEndpointRequest::Flush.encode_descriptor_with_guard(DEADLINE, buffer()), None);
    }

    #[test]
    fn provider_decode_rejects_delegation_caller_drift_and_noncanonical_shapes() {
        let request = BlockEndpointRequest::read(7, 1, 0, buffer()).unwrap();
        assert_eq!(BlockEndpointRequest::decode(envelope(request)), Ok(request));

        for request in [
            request,
            BlockEndpointRequest::write(7, 1, 0, buffer()).unwrap(),
        ] {
            let mut old_revision = envelope(request);
            old_revision.interface_revision = 1;
            assert_eq!(
                BlockEndpointRequest::decode(old_revision),
                Err(BlockServiceProtocolError::InvalidShape)
            );
        }

        let mut malformed = envelope(request);
        malformed.delegated = true;
        malformed.delegation_depth = 1;
        assert_eq!(
            BlockEndpointRequest::decode(malformed),
            Err(BlockServiceProtocolError::InvalidShape)
        );

        let mut malformed = envelope(request);
        malformed.descriptor_word_count = 0;
        malformed.descriptor_words[0] = 0;
        assert_eq!(
            BlockEndpointRequest::decode(malformed),
            Err(BlockServiceProtocolError::InvalidShape)
        );

        let mut malformed = envelope(request);
        malformed.origin.subject_primary += 1;
        assert_eq!(
            BlockEndpointRequest::decode(malformed),
            Err(BlockServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn scalar_free_requests_have_no_lba_buffer_or_descriptor() {
        assert_eq!(
            BlockEndpointRequest::decode(envelope(BlockEndpointRequest::Flush)),
            Ok(BlockEndpointRequest::Flush)
        );
        assert_eq!(
            BlockEndpointRequest::Flush.encode_buffer_descriptor(DEADLINE),
            None
        );
        let mut malformed = envelope(BlockEndpointRequest::Flush);
        malformed.inline_count = 1;
        malformed.inline_words[0] = 1;
        assert_eq!(
            BlockEndpointRequest::decode(malformed),
            Err(BlockServiceProtocolError::InvalidShape)
        );

        assert_eq!(
            BlockEndpointRequest::decode(envelope(BlockEndpointRequest::DescribeNamespace)),
            Ok(BlockEndpointRequest::DescribeNamespace)
        );
        assert_eq!(
            BlockEndpointRequest::DescribeNamespace.encode_buffer_descriptor(DEADLINE),
            None
        );
        let mut malformed = envelope(BlockEndpointRequest::DescribeNamespace);
        malformed.attachment_count = 1;
        malformed.attachments[0] = buffer();
        assert_eq!(
            BlockEndpointRequest::decode(malformed),
            Err(BlockServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn replies_have_no_scalar_or_handle_side_channel() {
        let envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: BlockServiceProviderStatus::CompletionUnknown as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [0, 0],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(
            BlockServiceReply::decode(envelope),
            Ok(BlockServiceReply::new(
                BlockServiceProviderStatus::CompletionUnknown
            ))
        );
        let mut malformed = envelope;
        malformed.inline_words[0] = 1;
        assert_eq!(
            BlockServiceReply::decode(malformed),
            Err(BlockServiceProtocolError::NonCanonicalReply)
        );
    }

    #[test]
    fn namespace_reply_is_typed_and_failure_cannot_leak_geometry() {
        let success = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: BlockServiceProviderStatus::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [65_536, 4096],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        let reply = BlockNamespaceReply::decode(success).unwrap();
        assert_eq!(reply.status(), BlockServiceProviderStatus::Success);
        assert_eq!(reply.normal_capacity_blocks(), Some(65_536));
        assert_eq!(reply.logical_block_bytes(), Some(4096));

        for malformed_words in [[0, 4096], [65_536, 0], [65_536, 768]] {
            let mut malformed = success;
            malformed.inline_words = malformed_words;
            assert_eq!(
                BlockNamespaceReply::decode(malformed),
                Err(BlockServiceProtocolError::NonCanonicalReply)
            );
        }

        let mut failure = success;
        failure.provider_status = BlockServiceProviderStatus::Unavailable as u32;
        assert_eq!(
            BlockNamespaceReply::decode(failure),
            Err(BlockServiceProtocolError::NonCanonicalReply)
        );
        failure.inline_words = [0, 0];
        assert_eq!(
            BlockNamespaceReply::decode(failure),
            BlockNamespaceReply::failure(BlockServiceProviderStatus::Unavailable)
                .ok_or(BlockServiceProtocolError::NonCanonicalReply)
        );
    }
}
