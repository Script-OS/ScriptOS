//! Canonical StartPermit::CreateEndpoint request framing.
//!
//! This codec checks wire shape and scalar bounds. Endpoint creation authority and policy
//! installation remain with the kernel.

use crate::invocation_policy::{
    INVOCATION_POLICY_RULE_CANONICAL_BYTES, MAX_INVOCATION_POLICY_RULES_PER_SET,
};
use crate::kernel_abi::{
    AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, HandleType, InvocationDescriptorHeader,
    InvokeMode, KernelStatus, RawHandle, ENDPOINT_RIGHT_INVOKE, ENDPOINT_RIGHT_SEND,
    KERNEL_ABI_REVISION, START_PERMIT_OPERATION_CREATE_ENDPOINT,
};

pub const CREATE_ENDPOINT_DESCRIPTOR_BYTES: usize = InvocationDescriptorHeader::BYTE_LEN + 10 * 8;
const CREATE_ENDPOINT_WORDS: u16 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateEndpointError {
    WrongBounds,
    WrongDescriptor,
}

/// The policy bytes are read from the current Assembler at policy_va when the kernel consumes this
/// immutable descriptor. This request carries no endpoint or policy authority itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreateEndpointRequest {
    pub target_slot: u32,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub queue_capacity: u32,
    pub client_rights: u64,
    pub policy_va: u64,
    pub policy_rule_count: u32,
}

impl CreateEndpointRequest {
    pub fn new(
        target_slot: u32,
        interface_id: [u64; 2],
        interface_revision: u32,
        operation_set_id: u64,
        queue_capacity: u32,
        client_rights: u64,
        policy_va: u64,
        policy_rule_count: u32,
    ) -> Option<Self> {
        let request = Self {
            target_slot,
            interface_id,
            interface_revision,
            operation_set_id,
            queue_capacity,
            client_rights,
            policy_va,
            policy_rule_count,
        };
        request.is_canonical().then_some(request)
    }

    fn is_canonical(self) -> bool {
        self.interface_id != [0; 2]
            && self.interface_revision != 0
            && self.operation_set_id != 0
            && self.queue_capacity != 0
            && self.client_rights != 0
            && self.client_rights & !(ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND) == 0
            && self.policy_va != 0
            && (1..=MAX_INVOCATION_POLICY_RULES_PER_SET as u32).contains(&self.policy_rule_count)
            && self
                .policy_va
                .checked_add(
                    u64::from(self.policy_rule_count)
                        * INVOCATION_POLICY_RULE_CANONICAL_BYTES as u64,
                )
                .is_some()
    }

    fn words(self) -> [u64; CREATE_ENDPOINT_WORDS as usize] {
        [
            1,
            u64::from(self.target_slot),
            self.interface_id[0],
            self.interface_id[1],
            u64::from(self.interface_revision),
            self.operation_set_id,
            u64::from(self.queue_capacity),
            self.client_rights,
            self.policy_va,
            u64::from(self.policy_rule_count),
        ]
    }

    pub fn decode_descriptor(bytes: &[u8]) -> Result<Self, CreateEndpointError> {
        if bytes.len() != CREATE_ENDPOINT_DESCRIPTOR_BYTES {
            return Err(CreateEndpointError::WrongDescriptor);
        }
        let mut header_bytes = [0; InvocationDescriptorHeader::BYTE_LEN];
        header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
        let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
        if header.abi_revision != KERNEL_ABI_REVISION
            || header.header_bytes != InvocationDescriptorHeader::BYTE_LEN as u16
            || header.flags != 0
            || header.word_count != CREATE_ENDPOINT_WORDS
            || header.attachment_count != 0
            || header.words_offset != InvocationDescriptorHeader::BYTE_LEN as u32
            || header.attachments_offset != 0
            || header.total_bytes != CREATE_ENDPOINT_DESCRIPTOR_BYTES as u32
            || header.context_handle_low != 0
            || header.context_handle_high != 0
        {
            return Err(CreateEndpointError::WrongDescriptor);
        }
        let mut words = [0u64; CREATE_ENDPOINT_WORDS as usize];
        for (word, chunk) in words
            .iter_mut()
            .zip(bytes[InvocationDescriptorHeader::BYTE_LEN..].chunks_exact(8))
        {
            *word = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        if words[0] != 1 {
            return Err(CreateEndpointError::WrongBounds);
        }
        let target_slot = u32::try_from(words[1]).map_err(|_| CreateEndpointError::WrongBounds)?;
        let interface_revision =
            u32::try_from(words[4]).map_err(|_| CreateEndpointError::WrongBounds)?;
        let queue_capacity =
            u32::try_from(words[6]).map_err(|_| CreateEndpointError::WrongBounds)?;
        let policy_rule_count =
            u32::try_from(words[9]).map_err(|_| CreateEndpointError::WrongBounds)?;
        Self::new(
            target_slot,
            [words[2], words[3]],
            interface_revision,
            words[5],
            queue_capacity,
            words[7],
            words[8],
            policy_rule_count,
        )
        .ok_or(CreateEndpointError::WrongBounds)
    }

    pub fn encode_descriptor(self) -> Option<[u8; CREATE_ENDPOINT_DESCRIPTOR_BYTES]> {
        if !self.is_canonical() {
            return None;
        }
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: CREATE_ENDPOINT_WORDS,
            attachment_count: 0,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: 0,
            total_bytes: CREATE_ENDPOINT_DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0; CREATE_ENDPOINT_DESCRIPTOR_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (chunk, word) in bytes[InvocationDescriptorHeader::BYTE_LEN..]
            .chunks_exact_mut(8)
            .zip(self.words())
        {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        Some(bytes)
    }
}

/// Validate the register-level call paired with a CreateEndpoint descriptor.
pub fn validate_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    if request
        .target
        .decode()
        .is_none_or(|handle| handle.kind != HandleType::StartPermit)
        || request.control.operation() != START_PERMIT_OPERATION_CREATE_ENDPOINT
        || request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.deadline.clock_epoch == 0
        || request.deadline.ticks == 0
        || !request.deadline.is_well_formed()
        || request.descriptor == RawHandle::INVALID
        || request.inline_words != [0, 0]
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}

pub const fn create_endpoint_deadline_is_valid(deadline: AbsoluteDeadline) -> bool {
    deadline.clock_epoch != 0 && deadline.ticks != 0 && deadline.is_well_formed()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> CreateEndpointRequest {
        CreateEndpointRequest::new(
            7,
            [11, 12],
            3,
            13,
            4,
            ENDPOINT_RIGHT_INVOKE | ENDPOINT_RIGHT_SEND,
            0x1000,
            2,
        )
        .unwrap()
    }

    #[test]
    fn create_endpoint_descriptor_round_trip() {
        let request = request();
        let bytes = request.encode_descriptor().unwrap();
        assert_eq!(bytes.len(), 112);
        assert_eq!(
            CreateEndpointRequest::decode_descriptor(&bytes),
            Ok(request)
        );
    }

    #[test]
    fn create_endpoint_rejects_noncanonical_scalars_and_high_u32_bits() {
        assert!(
            CreateEndpointRequest::new(7, [0, 0], 3, 13, 4, ENDPOINT_RIGHT_INVOKE, 0x1000, 1)
                .is_none()
        );
        assert!(CreateEndpointRequest::new(7, [11, 12], 3, 13, 4, 4, 0x1000, 1).is_none());
        assert!(CreateEndpointRequest::new(
            7,
            [11, 12],
            3,
            13,
            4,
            ENDPOINT_RIGHT_INVOKE,
            u64::MAX - 100,
            1
        )
        .is_none());
        let mut bytes = request().encode_descriptor().unwrap();
        bytes[32 + 4 * 8..32 + 5 * 8].copy_from_slice(&(u64::from(u32::MAX) + 1).to_le_bytes());
        assert_eq!(
            CreateEndpointRequest::decode_descriptor(&bytes),
            Err(CreateEndpointError::WrongBounds)
        );
        let mut bytes = request().encode_descriptor().unwrap();
        bytes[32 + 9 * 8..32 + 10 * 8].copy_from_slice(&(u64::from(u32::MAX) + 1).to_le_bytes());
        assert_eq!(
            CreateEndpointRequest::decode_descriptor(&bytes),
            Err(CreateEndpointError::WrongBounds)
        );
    }

    #[test]
    fn create_endpoint_register_shape_round_trip() {
        let request = CapInvokeRequest {
            target: RawHandle::new(1, 1, HandleType::StartPermit).unwrap(),
            control: CapInvokeControl::new(
                START_PERMIT_OPERATION_CREATE_ENDPOINT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(9, 1),
            inline_words: [0, 0],
            descriptor: RawHandle::new(2, 1, HandleType::Buffer).unwrap(),
        };
        assert_eq!(validate_request(request), Ok(()));
        assert_eq!(
            validate_request(CapInvokeRequest {
                deadline: AbsoluteDeadline::new(0, 1),
                ..request
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
    }
}
