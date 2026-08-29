//! Authority-free wire contract for the SYSTEM Random service.
//!
//! This module validates only the canonical operation shape and reply facts.  Buffer custody,
//! page rounding, zeroing, policy and provider state remain authority-owned concerns.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};

pub const RANDOM_SERVICE_INTERFACE_ID: [u64; 2] = [0x534f_5352_414e_444d, 1];
pub const RANDOM_SERVICE_INTERFACE_REVISION: u32 = 1;
pub const RANDOM_SERVICE_OPERATION_SET_ID: u64 = 0x534f_5352_414e_0001;
pub const RANDOM_SERVICE_OPERATION_DESCRIBE_STATE: OperationId = OperationId(1);
pub const RANDOM_SERVICE_OPERATION_FILL: OperationId = OperationId(2);
pub const RANDOM_MAX_REQUEST_BYTES: u64 = 65_536;
pub const RANDOM_PAGE_BYTES: u64 = 4_096;
pub const RANDOM_BUFFER_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + core::mem::size_of::<u64>() + HandleAttachment::BYTE_LEN;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomState {
    Unseeded = 1,
    DegradedNoEntropy = 2,
    CryptoReady = 3,
    ReseedRequired = 4,
    DeterministicTestReady = 5,
}
impl RandomState {
    pub const fn from_raw(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Unseeded),
            2 => Some(Self::DegradedNoEntropy),
            3 => Some(Self::CryptoReady),
            4 => Some(Self::ReseedRequired),
            5 => Some(Self::DeterministicTestReady),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomProfile {
    HmacDrbgSha256Rbg2NpV1 = 1,
    DeterministicTestV1 = 2,
}
impl RandomProfile {
    pub const fn from_raw(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::HmacDrbgSha256Rbg2NpV1),
            2 => Some(Self::DeterministicTestV1),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomQuality {
    Cryptographic = 1,
    DeterministicTest = 2,
}
impl RandomQuality {
    pub const fn from_raw(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Cryptographic),
            2 => Some(Self::DeterministicTest),
            _ => None,
        }
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    EntropyUnavailable = 3,
    ReseedRequired = 4,
    ResourceExhausted = 5,
}
impl RandomProviderStatus {
    pub const fn from_raw(v: u32) -> Option<Self> {
        match v {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::EntropyUnavailable),
            4 => Some(Self::ReseedRequired),
            5 => Some(Self::ResourceExhausted),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomEndpointRequest {
    DescribeState,
    RandomFill {
        requested_length: u64,
        quality: RandomQuality,
        buffer: RawHandle,
    },
}

impl RandomEndpointRequest {
    pub fn is_canonical(self) -> bool {
        match self {
            Self::DescribeState => true,
            Self::RandomFill {
                requested_length,
                quality,
                buffer,
            } => {
                requested_length != 0
                    && requested_length <= RANDOM_MAX_REQUEST_BYTES
                    && RandomQuality::from_raw(quality as u8).is_some()
                    && is_buffer(buffer)
            }
        }
    }
    pub const fn describe_state() -> Self {
        Self::DescribeState
    }
    pub const fn random_fill(
        requested_length: u64,
        quality: RandomQuality,
        buffer: RawHandle,
    ) -> Option<Self> {
        if requested_length == 0
            || requested_length > RANDOM_MAX_REQUEST_BYTES
            || !is_buffer(buffer)
        {
            None
        } else {
            Some(Self::RandomFill {
                requested_length,
                quality,
                buffer,
            })
        }
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, RandomServiceProtocolError> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != RANDOM_SERVICE_INTERFACE_REVISION
        {
            return Err(RandomServiceProtocolError::InvalidShape);
        }
        match e.operation {
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE
                if e.inline_count == 0
                    && e.inline_words == [0, 0]
                    && e.descriptor_word_count == 0
                    && e.descriptor_words[0] == 0
                    && e.attachment_count == 0 =>
            {
                Ok(Self::DescribeState)
            }
            RANDOM_SERVICE_OPERATION_FILL
                if e.inline_count == 2
                    && e.descriptor_word_count == 1
                    && e.descriptor_words[0] == 0
                    && e.attachment_count == 1
                    && is_buffer(e.attachments[0])
                    && e.inline_words[0] > 0
                    && e.inline_words[0] <= RANDOM_MAX_REQUEST_BYTES
                    && e.inline_words[1] >> 8 == 0 =>
            {
                let q = RandomQuality::from_raw(e.inline_words[1] as u8)
                    .ok_or(RandomServiceProtocolError::InvalidShape)?;
                Self::random_fill(e.inline_words[0], q, e.attachments[0])
                    .ok_or(RandomServiceProtocolError::InvalidShape)
            }
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE | RANDOM_SERVICE_OPERATION_FILL => {
                Err(RandomServiceProtocolError::InvalidShape)
            }
            _ => Err(RandomServiceProtocolError::UnsupportedOperation),
        }
    }
    pub const fn operation(self) -> OperationId {
        match self {
            Self::DescribeState => RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
            Self::RandomFill { .. } => RANDOM_SERVICE_OPERATION_FILL,
        }
    }
    pub const fn inline_count(self) -> u8 {
        match self {
            Self::DescribeState => 0,
            Self::RandomFill { .. } => 2,
        }
    }
    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::DescribeState => [0, 0],
            Self::RandomFill {
                requested_length,
                quality,
                ..
            } => [requested_length, quality as u64],
        }
    }
    pub const fn descriptor_word_count(self) -> u8 {
        match self {
            Self::DescribeState => 0,
            Self::RandomFill { .. } => 1,
        }
    }
    pub const fn attachment_count(self) -> u8 {
        match self {
            Self::DescribeState => 0,
            Self::RandomFill { .. } => 1,
        }
    }
    pub const fn buffer(self) -> Option<RawHandle> {
        match self {
            Self::DescribeState => None,
            Self::RandomFill { buffer, .. } => Some(buffer),
        }
    }
    pub fn encode_buffer_descriptor(
        self,
        deadline: AbsoluteDeadline,
    ) -> Option<[u8; RANDOM_BUFFER_DESCRIPTOR_BYTES]> {
        if !self.is_canonical() {
            return None;
        }
        let buffer = self.buffer()?;
        if !deadline.is_well_formed() || deadline.clock_epoch == 0 || !is_buffer(buffer) {
            return None;
        }
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: 1,
            attachment_count: 1,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: (InvocationDescriptorHeader::BYTE_LEN + 8) as u32,
            total_bytes: RANDOM_BUFFER_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let attachment = HandleAttachment {
            handle: buffer,
            rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
            deadline_ticks: deadline.ticks,
            operation_budget_ceiling: 0,
            deadline_epoch: deadline.clock_epoch,
            transfer_mode: TransferMode::Borrow as u8,
            delegation_depth: 0,
            reserved: 0,
        };
        let mut out = [0; RANDOM_BUFFER_DESCRIPTOR_BYTES];
        out[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        out[InvocationDescriptorHeader::BYTE_LEN..InvocationDescriptorHeader::BYTE_LEN + 8]
            .copy_from_slice(&0u64.to_le_bytes());
        out[InvocationDescriptorHeader::BYTE_LEN + 8..].copy_from_slice(&attachment.to_le_bytes());
        Some(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RandomServiceReply {
    operation: OperationId,
    status: RandomProviderStatus,
    inline_words: [u64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RandomServiceProtocolError {
    InvalidShape,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

impl RandomServiceReply {
    pub fn failure(operation: OperationId, status: RandomProviderStatus) -> Option<Self> {
        if matches!(
            operation,
            RANDOM_SERVICE_OPERATION_DESCRIBE_STATE | RANDOM_SERVICE_OPERATION_FILL
        ) && status != RandomProviderStatus::Success
        {
            Some(Self {
                operation,
                status,
                inline_words: [0, 0],
            })
        } else {
            None
        }
    }
    pub fn describe_state(
        state: RandomState,
        profile: RandomProfile,
        sequence: u32,
        epoch: u64,
    ) -> Option<Self> {
        if sequence != 0 && valid_state(state, profile, epoch) {
            Some(Self {
                operation: RANDOM_SERVICE_OPERATION_DESCRIBE_STATE,
                status: RandomProviderStatus::Success,
                inline_words: [
                    (state as u64) | ((profile as u64) << 8) | ((sequence as u64) << 32),
                    epoch,
                ],
            })
        } else {
            None
        }
    }
    pub fn random_fill(epoch: u64, sequence: u64) -> Option<Self> {
        if epoch != 0 && sequence != 0 {
            Some(Self {
                operation: RANDOM_SERVICE_OPERATION_FILL,
                status: RandomProviderStatus::Success,
                inline_words: [epoch, sequence],
            })
        } else {
            None
        }
    }
    pub fn decode(
        request: RandomEndpointRequest,
        e: InvocationResultEnvelope,
    ) -> Result<Self, RandomServiceProtocolError> {
        if !request.is_canonical() {
            return Err(RandomServiceProtocolError::InvalidShape);
        }
        if !e.is_well_formed() {
            return Err(RandomServiceProtocolError::NonCanonicalReply);
        }
        if e.transport_status != KernelStatus::Success {
            return Err(RandomServiceProtocolError::Transport(e.transport_status));
        }
        if e.delivery_status != KernelStatus::Success {
            return Err(RandomServiceProtocolError::Delivery(e.delivery_status));
        }
        if e.result_attachment_count != 0
            || e.delivered_attachment_count != 0
            || e.attachments.iter().any(|h| *h != RawHandle::INVALID)
        {
            return Err(RandomServiceProtocolError::NonCanonicalReply);
        }
        let status = RandomProviderStatus::from_raw(e.provider_status)
            .ok_or(RandomServiceProtocolError::NonCanonicalReply)?;
        let reply = match (request, status) {
            (RandomEndpointRequest::DescribeState, RandomProviderStatus::Success) => {
                let state = RandomState::from_raw(e.inline_words[0] as u8)
                    .ok_or(RandomServiceProtocolError::NonCanonicalReply)?;
                let profile = RandomProfile::from_raw((e.inline_words[0] >> 8) as u8)
                    .ok_or(RandomServiceProtocolError::NonCanonicalReply)?;
                let seq = (e.inline_words[0] >> 32) as u32;
                let epoch = e.inline_words[1];
                if e.inline_words[0] >> 16 & 0xffff != 0
                    || seq == 0
                    || !valid_state(state, profile, epoch)
                {
                    return Err(RandomServiceProtocolError::NonCanonicalReply);
                }
                Self::describe_state(state, profile, seq, epoch)
                    .ok_or(RandomServiceProtocolError::NonCanonicalReply)
            }
            (RandomEndpointRequest::RandomFill { .. }, RandomProviderStatus::Success) => {
                if e.inline_words[0] == 0 || e.inline_words[1] == 0 {
                    return Err(RandomServiceProtocolError::NonCanonicalReply);
                }
                Self::random_fill(e.inline_words[0], e.inline_words[1])
                    .ok_or(RandomServiceProtocolError::NonCanonicalReply)
            }
            (_, s) if s != RandomProviderStatus::Success => {
                if e.inline_words != [0, 0] {
                    return Err(RandomServiceProtocolError::NonCanonicalReply);
                }
                Self::failure(request.operation(), s)
                    .ok_or(RandomServiceProtocolError::NonCanonicalReply)
            }
            _ => Err(RandomServiceProtocolError::NonCanonicalReply),
        }?;
        if !reply.is_valid_for(request) {
            return Err(RandomServiceProtocolError::NonCanonicalReply);
        }
        Ok(reply)
    }
    pub const fn operation(self) -> OperationId {
        self.operation
    }
    pub const fn status(self) -> RandomProviderStatus {
        self.status
    }
    pub const fn inline_words(self) -> [u64; 2] {
        self.inline_words
    }
    pub fn is_valid_for(self, request: RandomEndpointRequest) -> bool {
        if !request.is_canonical() || self.operation != request.operation() {
            return false;
        }
        if self.status != RandomProviderStatus::Success {
            return self.inline_words == [0, 0];
        }
        match request {
            RandomEndpointRequest::DescribeState => {
                self.inline_words[0] >> 16 & 0xffff == 0
                    && (self.inline_words[0] >> 32) as u32 != 0
                    && RandomState::from_raw(self.inline_words[0] as u8)
                        .and_then(|s| {
                            RandomProfile::from_raw((self.inline_words[0] >> 8) as u8)
                                .map(|p| (s, p))
                        })
                        .is_some_and(|(s, p)| valid_state(s, p, self.inline_words[1]))
            }
            RandomEndpointRequest::RandomFill { .. } => {
                self.inline_words[0] != 0 && self.inline_words[1] != 0
            }
        }
    }
}

fn valid_state(s: RandomState, p: RandomProfile, e: u64) -> bool {
    match s {
        RandomState::Unseeded | RandomState::DegradedNoEntropy => {
            p == RandomProfile::HmacDrbgSha256Rbg2NpV1 && e == 0
        }
        RandomState::CryptoReady | RandomState::ReseedRequired => {
            p == RandomProfile::HmacDrbgSha256Rbg2NpV1 && e != 0
        }
        RandomState::DeterministicTestReady => p == RandomProfile::DeterministicTestV1 && e != 0,
    }
}
const fn is_buffer(h: RawHandle) -> bool {
    matches!(h.decode(), Some(p) if p.kind as u16 == HandleType::Buffer as u16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind, MAX_DESCRIPTOR_WORDS,
        MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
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
    fn envelope(request: RandomEndpointRequest) -> ReceivedInvocationEnvelope {
        let mut e = ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: 1,
            operation: request.operation(),
            inline_count: request.inline_count(),
            descriptor_word_count: request.descriptor_word_count(),
            attachment_count: request.attachment_count(),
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
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        e.inline_words = request.inline_words();
        if let Some(b) = request.buffer() {
            e.attachments[0] = b;
        }
        e
    }

    #[test]
    fn request_shape_is_closed_and_identity_bound() {
        assert!(
            RandomEndpointRequest::random_fill(0, RandomQuality::Cryptographic, buffer()).is_none()
        );
        assert!(
            RandomEndpointRequest::random_fill(65_537, RandomQuality::Cryptographic, buffer())
                .is_none()
        );
        let request =
            RandomEndpointRequest::random_fill(32, RandomQuality::Cryptographic, buffer()).unwrap();
        assert_eq!(
            RandomEndpointRequest::decode(envelope(request)),
            Ok(request)
        );
        let mut slot_zero = envelope(request);
        slot_zero.endpoint_slot = 0;
        assert_eq!(RandomEndpointRequest::decode(slot_zero), Ok(request));
        let mut drift = envelope(request);
        drift.current_sender.workspace_generation = 4;
        assert_eq!(
            RandomEndpointRequest::decode(drift),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.inline_words[0] = 65_537;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut describe_bad = envelope(RandomEndpointRequest::DescribeState);
        describe_bad.inline_count = 1;
        describe_bad.inline_words[0] = 1;
        assert_eq!(
            RandomEndpointRequest::decode(describe_bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut describe_bad = envelope(RandomEndpointRequest::DescribeState);
        describe_bad.descriptor_word_count = 1;
        describe_bad.descriptor_words[0] = 1;
        assert_eq!(
            RandomEndpointRequest::decode(describe_bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut describe_bad = envelope(RandomEndpointRequest::DescribeState);
        describe_bad.attachment_count = 1;
        describe_bad.attachments[0] = buffer();
        assert_eq!(
            RandomEndpointRequest::decode(describe_bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.inline_words[1] = 0x100 | 1;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.descriptor_words[0] = 1;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.endpoint_generation = 0;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.endpoint_epoch = 0;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.inline_words[1] = 0;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.inline_words[1] = 3;
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let mut bad = envelope(request);
        bad.attachments[0] = RawHandle::new(8, 1, HandleType::File).unwrap();
        assert_eq!(
            RandomEndpointRequest::decode(bad),
            Err(RandomServiceProtocolError::InvalidShape)
        );
        let dirty = RandomEndpointRequest::RandomFill {
            requested_length: 0,
            quality: RandomQuality::Cryptographic,
            buffer: buffer(),
        };
        assert!(!dirty.is_canonical());
        assert!(dirty
            .encode_buffer_descriptor(AbsoluteDeadline::new(1, 1))
            .is_none());
        let desc = request
            .encode_buffer_descriptor(AbsoluteDeadline::new(9, 2))
            .unwrap();
        let att = HandleAttachment::from_le_bytes(desc[40..80].try_into().unwrap());
        assert_eq!(u64::from_le_bytes(desc[32..40].try_into().unwrap()), 0);
        assert_eq!(att.handle, buffer());
        assert_eq!(att.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        assert_eq!(att.transfer_mode, TransferMode::Borrow as u8);
        assert_eq!(att.deadline_ticks, 9);
        assert_eq!(att.deadline_epoch, 2);
        assert_eq!(att.reserved, 0);
    }

    #[test]
    fn describe_and_fill_reply_facts_are_strict() {
        let describe = RandomEndpointRequest::DescribeState;
        let success = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: 0,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [1 | (1u64 << 8) | (2u64 << 32), 0],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert!(RandomServiceReply::decode(describe, success).is_ok());
        let mut bad = success;
        bad.inline_words[1] = 1;
        assert_eq!(
            RandomServiceReply::decode(describe, bad),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
        let mut bad = success;
        bad.inline_words[0] |= 1u64 << 16;
        assert_eq!(
            RandomServiceReply::decode(describe, bad),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
        let fill =
            RandomEndpointRequest::random_fill(1, RandomQuality::Cryptographic, buffer()).unwrap();
        let mut fill_reply = success;
        fill_reply.inline_words = [1, 2];
        assert!(RandomServiceReply::decode(fill, fill_reply).is_ok());
        let mut bad = fill_reply;
        bad.provider_status = 99;
        assert_eq!(
            RandomServiceReply::decode(fill, bad),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
        let mut bad = fill_reply;
        bad.result_attachment_count = 1;
        assert_eq!(
            RandomServiceReply::decode(fill, bad),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
        for (state, profile, epoch) in [
            (
                RandomState::Unseeded,
                RandomProfile::HmacDrbgSha256Rbg2NpV1,
                0,
            ),
            (
                RandomState::DegradedNoEntropy,
                RandomProfile::HmacDrbgSha256Rbg2NpV1,
                0,
            ),
            (
                RandomState::CryptoReady,
                RandomProfile::HmacDrbgSha256Rbg2NpV1,
                1,
            ),
            (
                RandomState::ReseedRequired,
                RandomProfile::HmacDrbgSha256Rbg2NpV1,
                2,
            ),
            (
                RandomState::DeterministicTestReady,
                RandomProfile::DeterministicTestV1,
                1,
            ),
        ] {
            let reply = RandomServiceReply::describe_state(state, profile, 1, epoch).unwrap();
            assert!(reply.is_valid_for(describe));
            assert!(RandomServiceReply::decode(
                describe,
                InvocationResultEnvelope {
                    inline_words: reply.inline_words(),
                    provider_status: 0,
                    ..success
                }
            )
            .is_ok());
        }
        assert!(RandomServiceReply::describe_state(
            RandomState::CryptoReady,
            RandomProfile::DeterministicTestV1,
            1,
            1
        )
        .is_none());
        assert!(RandomServiceReply::describe_state(
            RandomState::Unseeded,
            RandomProfile::HmacDrbgSha256Rbg2NpV1,
            0,
            0
        )
        .is_none());
        assert!(RandomServiceReply::failure(
            RANDOM_SERVICE_OPERATION_FILL,
            RandomProviderStatus::Success
        )
        .is_none());
        assert!(
            RandomServiceReply::failure(OperationId(99), RandomProviderStatus::InvalidRequest)
                .is_none()
        );
        let mut bad = success;
        bad.transport_status = KernelStatus::Cancelled;
        bad.inline_words = [0, 0];
        assert_eq!(
            RandomServiceReply::decode(describe, bad),
            Err(RandomServiceProtocolError::Transport(
                KernelStatus::Cancelled
            ))
        );
        let mut bad = success;
        bad.delivery_status = KernelStatus::Cancelled;
        bad.result_attachment_count = 1;
        assert_eq!(
            RandomServiceReply::decode(describe, bad),
            Err(RandomServiceProtocolError::Delivery(
                KernelStatus::Cancelled
            ))
        );
        assert_eq!(
            RandomServiceReply::decode(
                fill,
                InvocationResultEnvelope {
                    provider_status: 1,
                    ..fill_reply
                }
            ),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            RandomServiceReply::decode(describe, fill_reply),
            Err(RandomServiceProtocolError::NonCanonicalReply)
        );
    }
}
