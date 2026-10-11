//! Source factory framing on the original MM Endpoint. Values are observations and selectors;
//! the kernel still authenticates the original live Reply/Invocation and current MM grant.

use super::*;
use crate::kernel_abi::{AbsoluteDeadline, HandleAttachment, TransferMode, BUFFER_RIGHT_READ};

pub const MM_SOURCE_MAX_BYTES: u64 = 1 << 20;
pub const MM_SOURCE_DESCRIPTOR_MAX_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 16 + HandleAttachment::BYTE_LEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSourceFactoryRequest {
    Begin {
        request: MmSystemMemoryRequestId,
        byte_length: u64,
        binding: RawHandle,
    },
    Write {
        request: MmSystemMemoryRequestId,
        operation: u64,
        page_index: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    Seal {
        request: MmSystemMemoryRequestId,
        operation: u64,
    },
    Query {
        request: MmSystemMemoryRequestId,
        operation: u64,
    },
    Cancel {
        request: MmSystemMemoryRequestId,
        operation: u64,
    },
}

impl MmSourceFactoryRequest {
    pub const fn request_id(self) -> MmSystemMemoryRequestId {
        match self {
            Self::Begin { request, .. }
            | Self::Write { request, .. }
            | Self::Seal { request, .. }
            | Self::Query { request, .. }
            | Self::Cancel { request, .. } => request,
        }
    }
    pub const fn operation(self) -> OperationId {
        match self {
            Self::Begin { .. } => MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE,
            Self::Write { .. } => MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE,
            Self::Seal { .. } => MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE,
            Self::Query { .. } => MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE,
            Self::Cancel { .. } => MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE,
        }
    }
    pub const fn inline_words(self) -> [u64; 2] {
        [
            self.request_id().raw(),
            match self {
                Self::Begin { byte_length, .. } => byte_length,
                Self::Write { operation, .. }
                | Self::Seal { operation, .. }
                | Self::Query { operation, .. }
                | Self::Cancel { operation, .. } => operation,
            },
        ]
    }
    pub const fn descriptor_words(self) -> [u64; 2] {
        match self {
            Self::Write {
                page_index,
                buffer_offset,
                ..
            } => [page_index, buffer_offset],
            _ => [0, 0],
        }
    }
    pub const fn descriptor_word_count(self) -> usize {
        if matches!(self, Self::Write { .. }) {
            2
        } else {
            0
        }
    }
    pub const fn buffer(self) -> Option<RawHandle> {
        match self {
            Self::Begin { binding, .. } => Some(binding),
            Self::Write { buffer, .. } => Some(buffer),
            _ => None,
        }
    }
    pub fn is_canonical(self) -> bool {
        if self.buffer().is_some_and(|buffer| {
            buffer
                .decode()
                .is_none_or(|parts| parts.kind != HandleType::Buffer)
        }) {
            return false;
        }
        match self {
            Self::Begin { byte_length, .. } => (1..=MM_SOURCE_MAX_BYTES).contains(&byte_length),
            Self::Write {
                operation,
                page_index,
                buffer_offset,
                ..
            } => {
                operation != 0
                    && page_index < MM_SOURCE_MAX_BYTES / ROOT_PAGE_BYTES
                    && buffer_offset % ROOT_PAGE_BYTES == 0
                    && buffer_offset.checked_add(ROOT_PAGE_BYTES).is_some()
            }
            Self::Seal { operation, .. }
            | Self::Query { operation, .. }
            | Self::Cancel { operation, .. } => operation != 0,
        }
    }
    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, MmSystemMemoryProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.inline_count != 2
            || envelope.interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let request = MmSystemMemoryRequestId::new(envelope.inline_words[0])
            .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
        let value = match envelope.operation {
            MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE => Self::Begin {
                request,
                byte_length: envelope.inline_words[1],
                binding: envelope.attachments[0],
            },
            MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE => Self::Write {
                request,
                operation: envelope.inline_words[1],
                page_index: envelope.descriptor_words[0],
                buffer_offset: envelope.descriptor_words[1],
                buffer: envelope.attachments[0],
            },
            MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE => Self::Seal {
                request,
                operation: envelope.inline_words[1],
            },
            MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE => Self::Query {
                request,
                operation: envelope.inline_words[1],
            },
            MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE => Self::Cancel {
                request,
                operation: envelope.inline_words[1],
            },
            _ => return Err(MmSystemMemoryProtocolError::UnsupportedOperation),
        };
        if !value.is_canonical()
            || envelope.descriptor_word_count as usize != value.descriptor_word_count()
            || envelope.descriptor_words[value.descriptor_word_count()..]
                .iter()
                .any(|word| *word != 0)
            || envelope.attachment_count != u8::from(value.buffer().is_some())
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        Ok(value)
    }
    /// Own guard remains the caller's actual query Reply; the data Buffer is a Read Borrow.
    pub fn encode_descriptor(
        self,
        deadline: AbsoluteDeadline,
        guard: Option<RawHandle>,
    ) -> Option<([u8; MM_SOURCE_DESCRIPTOR_MAX_BYTES], usize)> {
        if !self.is_canonical()
            || !deadline.is_well_formed()
            || deadline.clock_epoch == 0
            || guard.is_some_and(|reply| {
                reply
                    .decode()
                    .is_none_or(|parts| parts.kind != HandleType::Reply)
            })
        {
            return None;
        }
        let words = self.descriptor_word_count();
        let after_words = InvocationDescriptorHeader::BYTE_LEN + words * 8;
        let total = after_words + self.buffer().map_or(0, |_| HandleAttachment::BYTE_LEN);
        let context = guard.map_or(0, RawHandle::raw);
        let mut bytes = [0; MM_SOURCE_DESCRIPTOR_MAX_BYTES];
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: if guard.is_some() {
                INVOCATION_DESCRIPTOR_OWN_GUARD
            } else {
                0
            },
            word_count: words as u16,
            attachment_count: u16::from(self.buffer().is_some()),
            words_offset: if words == 0 {
                0
            } else {
                InvocationDescriptorHeader::BYTE_LEN as u32
            },
            attachments_offset: if self.buffer().is_some() {
                after_words as u32
            } else {
                0
            },
            total_bytes: total as u32,
            context_handle_low: context as u32,
            context_handle_high: (context >> 32) as u32,
        };
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (index, word) in self.descriptor_words().into_iter().take(words).enumerate() {
            let start = InvocationDescriptorHeader::BYTE_LEN + index * 8;
            bytes[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        if let Some(buffer) = self.buffer() {
            bytes[after_words..total].copy_from_slice(
                &HandleAttachment {
                    handle: buffer,
                    rights: BUFFER_RIGHT_READ,
                    deadline_ticks: deadline.ticks,
                    operation_budget_ceiling: u64::from(matches!(self, Self::Write { .. })),
                    deadline_epoch: deadline.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                }
                .to_le_bytes(),
            );
        }
        Some((bytes, total))
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSourceFactoryState {
    Building = 1,
    Sealing = 2,
    Sealed = 3,
    Closing = 4,
    Closed = 5,
    /// The exact absent tuple was consumed by authenticated Cancel in the original MM
    /// namespace. It cannot acquire a Source later; a lookup miss is not this terminal result.
    Unallocated = 6,
}
impl MmSourceFactoryState {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            1 => Some(Self::Building),
            2 => Some(Self::Sealing),
            3 => Some(Self::Sealed),
            4 => Some(Self::Closing),
            5 => Some(Self::Closed),
            6 => Some(Self::Unallocated),
            _ => None,
        }
    }
}
