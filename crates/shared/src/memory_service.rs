//! Authority-free wire contract for SYSTEM MM service interfaces.
//!
//! This module never decides whether a caller is a driver and never resolves an AddressSpace.
//! It only gives the sealed Endpoint policy, Native clients and SYSTEM MM one canonical
//! interpretation of the bounded request/reply words.

use crate::{
    boot_root::ROOT_PAGE_BYTES,
    kernel_abi::{
        BulkBufferProfileKey, DmaWindowProfileKey, HandleType, InvocationResultEnvelope,
        KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
        VirtualLayoutReservationId,
    },
};

pub const MM_SYSTEM_MEMORY_INTERFACE_ID: [u64; 2] = [0x534f_534d_4d50_524f, 0x0000_0000_0000_0001];
pub const MM_SYSTEM_MEMORY_INTERFACE_REVISION: u32 = 1;
pub const MM_SYSTEM_MEMORY_OPERATION_SET_ID: u64 = 0x534f_534d_5052_0001;
pub const MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT: OperationId = OperationId(1);
pub const MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT: OperationId = OperationId(2);
pub const MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW: OperationId = OperationId(3);
pub const MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW: OperationId = OperationId(4);

/// Canonical provider-local operation subset. An empty subset authorizes no operation. This
/// validates the interface vocabulary only; the provider still binds the set to a current root.
pub const fn mm_system_memory_operations_are_canonical(operations: &[OperationId]) -> bool {
    if operations.len() > 4 {
        return false;
    }
    let mut index = 0;
    while index < operations.len() {
        let operation = operations[index].0;
        if !matches!(operation, 1 | 2 | 3 | 4)
            || (index != 0 && operations[index - 1].0 >= operation)
        {
            return false;
        }
        index += 1;
    }
    true
}

pub const MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2: u8 = 12;
pub const MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2: u8 = 38;
pub const MM_DEVICE_LAYOUT_MAX_BYTES: u64 = 1u64 << MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2;

const SPEC_PAGE_COUNT_MASK: u64 = u32::MAX as u64;
const SPEC_ALIGNMENT_SHIFT: u32 = 32;
const SPEC_ALIGNMENT_MASK: u64 = 0xff << SPEC_ALIGNMENT_SHIFT;
const SPEC_WRITABLE: u64 = 1 << 40;
const SPEC_KNOWN_MASK: u64 = SPEC_PAGE_COUNT_MASK | SPEC_ALIGNMENT_MASK | SPEC_WRITABLE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSystemMemoryRequestId(u64);

impl MmSystemMemoryRequestId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmDeviceLayoutSpec {
    page_count: u32,
    alignment_log2: u8,
    writable: bool,
}

impl MmDeviceLayoutSpec {
    pub const fn new(page_count: u32, alignment_log2: u8, writable: bool) -> Option<Self> {
        let length = match (page_count as u64).checked_mul(ROOT_PAGE_BYTES) {
            Some(length) => length,
            None => return None,
        };
        if page_count == 0
            || alignment_log2 < MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2
            || alignment_log2 > MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2
            || length > MM_DEVICE_LAYOUT_MAX_BYTES
        {
            return None;
        }
        Some(Self {
            page_count,
            alignment_log2,
            writable,
        })
    }

    pub const fn from_word(word: u64) -> Option<Self> {
        if word & !SPEC_KNOWN_MASK != 0 {
            return None;
        }
        Self::new(
            (word & SPEC_PAGE_COUNT_MASK) as u32,
            ((word & SPEC_ALIGNMENT_MASK) >> SPEC_ALIGNMENT_SHIFT) as u8,
            word & SPEC_WRITABLE != 0,
        )
    }

    pub const fn to_word(self) -> u64 {
        self.page_count as u64
            | ((self.alignment_log2 as u64) << SPEC_ALIGNMENT_SHIFT)
            | if self.writable { SPEC_WRITABLE } else { 0 }
    }

    pub const fn page_count(self) -> u32 {
        self.page_count
    }

    pub const fn length(self) -> u64 {
        self.page_count as u64 * ROOT_PAGE_BYTES
    }

    pub const fn alignment(self) -> u64 {
        1u64 << self.alignment_log2
    }

    pub const fn alignment_log2(self) -> u8 {
        self.alignment_log2
    }

    pub const fn writable(self) -> bool {
        self.writable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryRequest {
    Reserve {
        request: MmSystemMemoryRequestId,
        spec: MmDeviceLayoutSpec,
    },
    Release {
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
    },
    AcquirePinnedDmaWindow {
        request: MmSystemMemoryRequestId,
        profile_key: DmaWindowProfileKey,
    },
    AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId,
        profile_key: BulkBufferProfileKey,
    },
}

impl MmSystemMemoryRequest {
    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, MmSystemMemoryProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
            || envelope.inline_count != 2
            || envelope.descriptor_word_count != 0
            || envelope.attachment_count != 0
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let request = MmSystemMemoryRequestId::new(envelope.inline_words[0])
            .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
        match envelope.operation {
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT => {
                let spec = MmDeviceLayoutSpec::from_word(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::Reserve { request, spec })
            }
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT => {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::Release {
                    request,
                    reservation,
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW => {
                let profile_key = DmaWindowProfileKey::new(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::AcquirePinnedDmaWindow {
                    request,
                    profile_key,
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW => {
                let profile_key = BulkBufferProfileKey::new(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::AcquireBulkBufferWindow {
                    request,
                    profile_key,
                })
            }
            _ => Err(MmSystemMemoryProtocolError::UnsupportedOperation),
        }
    }

    pub const fn request_id(self) -> MmSystemMemoryRequestId {
        match self {
            Self::Reserve { request, .. }
            | Self::Release { request, .. }
            | Self::AcquirePinnedDmaWindow { request, .. }
            | Self::AcquireBulkBufferWindow { request, .. } => request,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserve { request, spec } => [request.raw(), spec.to_word()],
            Self::Release {
                request,
                reservation,
            } => [request.raw(), reservation.raw()],
            Self::AcquirePinnedDmaWindow {
                request,
                profile_key,
            } => [request.raw(), profile_key.raw()],
            Self::AcquireBulkBufferWindow {
                request,
                profile_key,
            } => [request.raw(), profile_key.raw()],
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::Reserve { .. } => MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            Self::Release { .. } => MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            Self::AcquirePinnedDmaWindow { .. } => {
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            }
            Self::AcquireBulkBufferWindow { .. } => {
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryProtocolError {
    InvalidShape,
    InvalidField,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    StaleRequest = 3,
    Pending = 4,
    CapacityExceeded = 5,
    WrongPhase = 6,
    Unavailable = 7,
}

impl MmSystemMemoryProviderStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::StaleRequest),
            4 => Some(Self::Pending),
            5 => Some(Self::CapacityExceeded),
            6 => Some(Self::WrongPhase),
            7 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryReply {
    Reserved {
        reservation: VirtualLayoutReservationId,
        gva: u64,
    },
    Released {
        reservation: VirtualLayoutReservationId,
    },
    PinnedDmaWindow {
        buffer: RawHandle,
        gva: u64,
        length: u64,
    },
    BulkBufferWindow {
        buffer: RawHandle,
        gva: u64,
        length: u64,
    },
    Failed(MmSystemMemoryProviderStatus),
}

impl MmSystemMemoryReply {
    pub fn decode(
        operation: OperationId,
        envelope: InvocationResultEnvelope,
    ) -> Result<Self, MmSystemMemoryProtocolError> {
        if operation != MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
            && operation != MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
            && operation != MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            && operation != MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
        {
            return Err(MmSystemMemoryProtocolError::UnsupportedOperation);
        }
        if !envelope.is_well_formed() {
            return Err(MmSystemMemoryProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(MmSystemMemoryProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(MmSystemMemoryProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        let status = MmSystemMemoryProviderStatus::from_raw(envelope.provider_status)
            .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
        if status != MmSystemMemoryProviderStatus::Success {
            return if envelope.inline_words == [0, 0]
                && envelope.result_attachment_count == 0
                && envelope.delivered_attachment_count == 0
                && envelope
                    .attachments
                    .iter()
                    .all(|handle| *handle == RawHandle::INVALID)
            {
                Ok(Self::Failed(status))
            } else {
                Err(MmSystemMemoryProtocolError::NonCanonicalReply)
            };
        }
        match operation {
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Reserved {
                    reservation,
                    gva: envelope.inline_words[1],
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Released { reservation })
            }
            operation
                if (operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
                    || operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW)
                    && envelope.result_attachment_count == 1
                    && envelope.delivered_attachment_count == 1
                    && envelope.inline_words[0] != 0
                    && envelope.inline_words[0] % ROOT_PAGE_BYTES == 0
                    && envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0
                    && envelope.inline_words[0]
                        .checked_add(envelope.inline_words[1])
                        .is_some()
                    && matches!(
                        envelope.attachments[0].decode(),
                        Some(parts) if parts.kind == HandleType::Buffer
                    ) =>
            {
                if operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW {
                    Ok(Self::PinnedDmaWindow {
                        buffer: envelope.attachments[0],
                        gva: envelope.inline_words[0],
                        length: envelope.inline_words[1],
                    })
                } else {
                    Ok(Self::BulkBufferWindow {
                        buffer: envelope.attachments[0],
                        gva: envelope.inline_words[0],
                        length: envelope.inline_words[1],
                    })
                }
            }
            _ => Err(MmSystemMemoryProtocolError::NonCanonicalReply),
        }
    }

    pub const fn provider_status(self) -> MmSystemMemoryProviderStatus {
        match self {
            Self::Reserved { .. }
            | Self::Released { .. }
            | Self::PinnedDmaWindow { .. }
            | Self::BulkBufferWindow { .. } => MmSystemMemoryProviderStatus::Success,
            Self::Failed(status) => status,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserved { reservation, gva } => [reservation.raw(), gva],
            Self::Released { reservation } => [reservation.raw(), 0],
            Self::PinnedDmaWindow { gva, length, .. }
            | Self::BulkBufferWindow { gva, length, .. } => [gva, length],
            Self::Failed(_) => [0, 0],
        }
    }

    pub const fn result_attachment(self) -> Option<RawHandle> {
        match self {
            Self::PinnedDmaWindow { buffer, .. } | Self::BulkBufferWindow { buffer, .. } => {
                Some(buffer)
            }
            Self::Reserved { .. } | Self::Released { .. } | Self::Failed(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, RawHandle, ReceivedCallerIdentity, ReceivedIssuerKind,
        ReceivedSubjectKind, MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
    };

    fn caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 7,
            subject_role: 8,
            workspace_id: 9,
            package_instance_id: 10,
            issuer_revision: 7,
        }
    }

    fn envelope(operation: OperationId, words: [u64; 2]) -> ReceivedInvocationEnvelope {
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation,
            inline_count: 2,
            descriptor_word_count: 0,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 2),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller(),
            current_sender: caller(),
            inline_words: words,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    fn result(status: MmSystemMemoryProviderStatus, words: [u64; 2]) -> InvocationResultEnvelope {
        InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: status as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: words,
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    #[test]
    fn compact_spec_is_canonical_and_bounded_to_the_current_sv39_profile() {
        let spec = MmDeviceLayoutSpec::new(3, 16, true).unwrap();
        assert_eq!(MmDeviceLayoutSpec::from_word(spec.to_word()), Some(spec));
        assert_eq!(spec.length(), 3 * ROOT_PAGE_BYTES);
        assert_eq!(spec.alignment(), 1 << 16);
        assert_eq!(MmDeviceLayoutSpec::new(0, 16, false), None);
        assert_eq!(MmDeviceLayoutSpec::new(1, 11, false), None);
        assert_eq!(MmDeviceLayoutSpec::new(1, 39, false), None);
        assert_eq!(
            MmDeviceLayoutSpec::from_word(spec.to_word() | (1 << 63)),
            None
        );
    }

    #[test]
    fn requests_use_only_two_inline_words_and_reject_delegation_or_identity_drift() {
        let request = MmSystemMemoryRequest::Reserve {
            request: MmSystemMemoryRequestId::new(5).unwrap(),
            spec: MmDeviceLayoutSpec::new(2, 12, false).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(request.operation(), request.inline_words())),
            Ok(request)
        );
        let reservation = VirtualLayoutReservationId::new(2, 3).unwrap();
        let release = MmSystemMemoryRequest::Release {
            request: request.request_id(),
            reservation,
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(release.operation(), release.inline_words())),
            Ok(release)
        );
        let acquire = MmSystemMemoryRequest::AcquirePinnedDmaWindow {
            request: MmSystemMemoryRequestId::new(6).unwrap(),
            profile_key: DmaWindowProfileKey::new(7).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(acquire.operation(), acquire.inline_words())),
            Ok(acquire)
        );
        let mut zero_key = envelope(acquire.operation(), acquire.inline_words());
        zero_key.inline_words[1] = 0;
        assert_eq!(
            MmSystemMemoryRequest::decode(zero_key),
            Err(MmSystemMemoryProtocolError::InvalidField)
        );
        let bulk = MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request: MmSystemMemoryRequestId::new(8).unwrap(),
            profile_key: BulkBufferProfileKey::new(9).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(bulk.operation(), bulk.inline_words())),
            Ok(bulk)
        );
        let mut zero_bulk_key = envelope(bulk.operation(), bulk.inline_words());
        zero_bulk_key.inline_words[1] = 0;
        assert_eq!(
            MmSystemMemoryRequest::decode(zero_bulk_key),
            Err(MmSystemMemoryProtocolError::InvalidField)
        );

        let mut delegated = envelope(request.operation(), request.inline_words());
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert_eq!(
            MmSystemMemoryRequest::decode(delegated),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        let mut forged = envelope(request.operation(), request.inline_words());
        forged.current_sender.process_generation += 1;
        assert_eq!(
            MmSystemMemoryRequest::decode(forged),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(OperationId(99), request.inline_words())),
            Err(MmSystemMemoryProtocolError::UnsupportedOperation)
        );
    }

    #[test]
    fn replies_keep_provider_failures_separate_and_publish_no_partial_result() {
        let reservation = VirtualLayoutReservationId::new(1, 2).unwrap();
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Success,
                    [reservation.raw(), 0x8000],
                ),
            ),
            Ok(MmSystemMemoryReply::Reserved {
                reservation,
                gva: 0x8000,
            })
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Success,
                    [reservation.raw(), 0],
                ),
            ),
            Ok(MmSystemMemoryReply::Released { reservation })
        );
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let mut dma_result = result(MmSystemMemoryProviderStatus::Success, [0x9000, 0x2000]);
        dma_result.result_attachment_count = 1;
        dma_result.delivered_attachment_count = 1;
        dma_result.attachments[0] = buffer;
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                dma_result,
            ),
            Ok(MmSystemMemoryReply::PinnedDmaWindow {
                buffer,
                gva: 0x9000,
                length: 0x2000,
            })
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                dma_result,
            ),
            Ok(MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva: 0x9000,
                length: 0x2000,
            })
        );
        let mut wrong_type = dma_result;
        wrong_type.attachments[0] = RawHandle::new(9, 3, HandleType::Process).unwrap();
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                wrong_type,
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        let mut missing_attachment = dma_result;
        missing_attachment.result_attachment_count = 0;
        missing_attachment.delivered_attachment_count = 0;
        missing_attachment.attachments[0] = RawHandle::INVALID;
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                missing_attachment,
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(MmSystemMemoryProviderStatus::Pending, [0, 0]),
            ),
            Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending
            ))
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Pending,
                    [reservation.raw(), 0]
                ),
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                OperationId(99),
                result(MmSystemMemoryProviderStatus::Pending, [0, 0]),
            ),
            Err(MmSystemMemoryProtocolError::UnsupportedOperation)
        );

        let mut failed = result(MmSystemMemoryProviderStatus::Success, [0, 0]);
        failed.transport_status = KernelStatus::ProviderDead;
        assert_eq!(
            MmSystemMemoryReply::decode(MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, failed),
            Err(MmSystemMemoryProtocolError::Transport(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(MAX_INLINE_WORDS, 2);
    }
}
