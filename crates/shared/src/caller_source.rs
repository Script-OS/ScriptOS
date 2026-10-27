//! Read-only checked deployment provenance of a live Reply's current sender.
//! These bytes identify the original checked input; they do not grant access to it.

use crate::kernel_abi::{CapInvokeRequest, HandleType, InvokeMode, KernelStatus, RawHandle,
    REPLY_OPERATION_DESCRIBE_CALLER_SOURCE};

pub const OBSERVATION_BYTES: usize = 48;
const MAGIC: &[u8; 8] = b"SOSCSC01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerSource {
    pub source_object_id: [u8; 32],
    pub instance: u16,
}

impl CallerSource {
    pub fn new(source_object_id: [u8; 32], instance: u16) -> Option<Self> {
        (source_object_id != [0; 32]).then_some(Self { source_object_id, instance })
    }

    pub fn encode(self) -> [u8; OBSERVATION_BYTES] {
        let mut bytes = [0; OBSERVATION_BYTES];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&(OBSERVATION_BYTES as u16).to_le_bytes());
        bytes[12..14].copy_from_slice(&self.instance.to_le_bytes());
        bytes[16..].copy_from_slice(&self.source_object_id);
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != OBSERVATION_BYTES || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (OBSERVATION_BYTES as u16).to_le_bytes()
            || bytes[14..16] != [0; 2] { return None; }
        Self::new(bytes[16..].try_into().ok()?, u16::from_le_bytes(bytes[12..14].try_into().ok()?))
    }
}

pub fn validate_request(request: CapInvokeRequest) -> Result<(), KernelStatus> {
    if request.target.decode().is_none_or(|part| part.kind != HandleType::Reply)
        || request.control.operation() != REPLY_OPERATION_DESCRIBE_CALLER_SOURCE
        || request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 2 || request.control.attachment_count() != 0
        || request.descriptor != RawHandle::INVALID || !request.deadline.is_well_formed()
        || request.deadline.clock_epoch == 0 || request.inline_words[0] == 0
        || request.inline_words[1] != OBSERVATION_BYTES as u64
        || request.inline_words[0].checked_add(OBSERVATION_BYTES as u64).is_none() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(())
}
