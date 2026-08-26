//! Authority-free wire contract for SYSTEM MM service interfaces.
//!
//! This module never decides whether a caller is a driver and never resolves an AddressSpace.
//! It only gives the sealed Endpoint policy, Native clients and SYSTEM MM one canonical
//! interpretation of the bounded request/reply words.

use crate::{
    boot_root::ROOT_PAGE_BYTES,
    kernel_abi::{
        InvocationResultEnvelope, KernelStatus, OperationId, ReceivedInvocationEnvelope,
        VirtualLayoutReservationId,
    },
};

pub const MM_DEVICE_LAYOUT_INTERFACE_ID: [u64; 2] = [0x534f_534d_4d44_4c59, 0x0000_0000_0000_0001];
pub const MM_DEVICE_LAYOUT_INTERFACE_REVISION: u32 = 1;
pub const MM_DEVICE_LAYOUT_OPERATION_SET_ID: u64 = 0x534f_534d_444c_0001;
pub const MM_DEVICE_LAYOUT_OPERATION_RESERVE: OperationId = OperationId(1);
pub const MM_DEVICE_LAYOUT_OPERATION_RELEASE: OperationId = OperationId(2);

pub const MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2: u8 = 12;
pub const MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2: u8 = 38;
pub const MM_DEVICE_LAYOUT_MAX_BYTES: u64 = 1u64 << MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2;

const SPEC_PAGE_COUNT_MASK: u64 = u32::MAX as u64;
const SPEC_ALIGNMENT_SHIFT: u32 = 32;
const SPEC_ALIGNMENT_MASK: u64 = 0xff << SPEC_ALIGNMENT_SHIFT;
const SPEC_WRITABLE: u64 = 1 << 40;
const SPEC_KNOWN_MASK: u64 = SPEC_PAGE_COUNT_MASK | SPEC_ALIGNMENT_MASK | SPEC_WRITABLE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmDeviceLayoutRequestId(u64);

impl MmDeviceLayoutRequestId {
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
pub enum MmDeviceLayoutRequest {
    Reserve {
        request: MmDeviceLayoutRequestId,
        spec: MmDeviceLayoutSpec,
    },
    Release {
        request: MmDeviceLayoutRequestId,
        reservation: VirtualLayoutReservationId,
    },
}

impl MmDeviceLayoutRequest {
    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, MmDeviceLayoutProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != MM_DEVICE_LAYOUT_INTERFACE_REVISION
            || envelope.inline_count != 2
            || envelope.descriptor_word_count != 0
            || envelope.attachment_count != 0
        {
            return Err(MmDeviceLayoutProtocolError::InvalidShape);
        }
        let request = MmDeviceLayoutRequestId::new(envelope.inline_words[0])
            .ok_or(MmDeviceLayoutProtocolError::InvalidField)?;
        match envelope.operation {
            MM_DEVICE_LAYOUT_OPERATION_RESERVE => {
                let spec = MmDeviceLayoutSpec::from_word(envelope.inline_words[1])
                    .ok_or(MmDeviceLayoutProtocolError::InvalidField)?;
                Ok(Self::Reserve { request, spec })
            }
            MM_DEVICE_LAYOUT_OPERATION_RELEASE => {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[1])
                    .ok_or(MmDeviceLayoutProtocolError::InvalidField)?;
                Ok(Self::Release {
                    request,
                    reservation,
                })
            }
            _ => Err(MmDeviceLayoutProtocolError::UnsupportedOperation),
        }
    }

    pub const fn request_id(self) -> MmDeviceLayoutRequestId {
        match self {
            Self::Reserve { request, .. } | Self::Release { request, .. } => request,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserve { request, spec } => [request.raw(), spec.to_word()],
            Self::Release {
                request,
                reservation,
            } => [request.raw(), reservation.raw()],
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::Reserve { .. } => MM_DEVICE_LAYOUT_OPERATION_RESERVE,
            Self::Release { .. } => MM_DEVICE_LAYOUT_OPERATION_RELEASE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmDeviceLayoutProtocolError {
    InvalidShape,
    InvalidField,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmDeviceLayoutProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    StaleRequest = 3,
    Pending = 4,
    CapacityExceeded = 5,
    WrongPhase = 6,
    Unavailable = 7,
}

impl MmDeviceLayoutProviderStatus {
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
pub enum MmDeviceLayoutReply {
    Reserved {
        reservation: VirtualLayoutReservationId,
        gva: u64,
    },
    Released {
        reservation: VirtualLayoutReservationId,
    },
    Failed(MmDeviceLayoutProviderStatus),
}

impl MmDeviceLayoutReply {
    pub fn decode(
        operation: OperationId,
        envelope: InvocationResultEnvelope,
    ) -> Result<Self, MmDeviceLayoutProtocolError> {
        if operation != MM_DEVICE_LAYOUT_OPERATION_RESERVE
            && operation != MM_DEVICE_LAYOUT_OPERATION_RELEASE
        {
            return Err(MmDeviceLayoutProtocolError::UnsupportedOperation);
        }
        if !envelope.is_well_formed() {
            return Err(MmDeviceLayoutProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(MmDeviceLayoutProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(MmDeviceLayoutProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        if envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope.attachments.iter().any(|handle| handle.raw() != 0)
        {
            return Err(MmDeviceLayoutProtocolError::NonCanonicalReply);
        }
        let status = MmDeviceLayoutProviderStatus::from_raw(envelope.provider_status)
            .ok_or(MmDeviceLayoutProtocolError::NonCanonicalReply)?;
        if status != MmDeviceLayoutProviderStatus::Success {
            return if envelope.inline_words == [0, 0] {
                Ok(Self::Failed(status))
            } else {
                Err(MmDeviceLayoutProtocolError::NonCanonicalReply)
            };
        }
        let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
            .ok_or(MmDeviceLayoutProtocolError::NonCanonicalReply)?;
        match operation {
            MM_DEVICE_LAYOUT_OPERATION_RESERVE
                if envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0 =>
            {
                Ok(Self::Reserved {
                    reservation,
                    gva: envelope.inline_words[1],
                })
            }
            MM_DEVICE_LAYOUT_OPERATION_RELEASE if envelope.inline_words[1] == 0 => {
                Ok(Self::Released { reservation })
            }
            _ => Err(MmDeviceLayoutProtocolError::NonCanonicalReply),
        }
    }

    pub const fn provider_status(self) -> MmDeviceLayoutProviderStatus {
        match self {
            Self::Reserved { .. } | Self::Released { .. } => MmDeviceLayoutProviderStatus::Success,
            Self::Failed(status) => status,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserved { reservation, gva } => [reservation.raw(), gva],
            Self::Released { reservation } => [reservation.raw(), 0],
            Self::Failed(_) => [0, 0],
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
            interface_revision: MM_DEVICE_LAYOUT_INTERFACE_REVISION,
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
            origin: caller(),
            current_sender: caller(),
            inline_words: words,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    fn result(status: MmDeviceLayoutProviderStatus, words: [u64; 2]) -> InvocationResultEnvelope {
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
        let request = MmDeviceLayoutRequest::Reserve {
            request: MmDeviceLayoutRequestId::new(5).unwrap(),
            spec: MmDeviceLayoutSpec::new(2, 12, false).unwrap(),
        };
        assert_eq!(
            MmDeviceLayoutRequest::decode(envelope(request.operation(), request.inline_words())),
            Ok(request)
        );
        let reservation = VirtualLayoutReservationId::new(2, 3).unwrap();
        let release = MmDeviceLayoutRequest::Release {
            request: request.request_id(),
            reservation,
        };
        assert_eq!(
            MmDeviceLayoutRequest::decode(envelope(release.operation(), release.inline_words())),
            Ok(release)
        );

        let mut delegated = envelope(request.operation(), request.inline_words());
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert_eq!(
            MmDeviceLayoutRequest::decode(delegated),
            Err(MmDeviceLayoutProtocolError::InvalidShape)
        );
        let mut forged = envelope(request.operation(), request.inline_words());
        forged.current_sender.process_generation += 1;
        assert_eq!(
            MmDeviceLayoutRequest::decode(forged),
            Err(MmDeviceLayoutProtocolError::InvalidShape)
        );
        assert_eq!(
            MmDeviceLayoutRequest::decode(envelope(OperationId(99), request.inline_words())),
            Err(MmDeviceLayoutProtocolError::UnsupportedOperation)
        );
    }

    #[test]
    fn replies_keep_provider_failures_separate_and_publish_no_partial_result() {
        let reservation = VirtualLayoutReservationId::new(1, 2).unwrap();
        assert_eq!(
            MmDeviceLayoutReply::decode(
                MM_DEVICE_LAYOUT_OPERATION_RESERVE,
                result(
                    MmDeviceLayoutProviderStatus::Success,
                    [reservation.raw(), 0x8000],
                ),
            ),
            Ok(MmDeviceLayoutReply::Reserved {
                reservation,
                gva: 0x8000,
            })
        );
        assert_eq!(
            MmDeviceLayoutReply::decode(
                MM_DEVICE_LAYOUT_OPERATION_RELEASE,
                result(
                    MmDeviceLayoutProviderStatus::Success,
                    [reservation.raw(), 0],
                ),
            ),
            Ok(MmDeviceLayoutReply::Released { reservation })
        );
        assert_eq!(
            MmDeviceLayoutReply::decode(
                MM_DEVICE_LAYOUT_OPERATION_RESERVE,
                result(MmDeviceLayoutProviderStatus::Pending, [0, 0]),
            ),
            Ok(MmDeviceLayoutReply::Failed(
                MmDeviceLayoutProviderStatus::Pending
            ))
        );
        assert_eq!(
            MmDeviceLayoutReply::decode(
                MM_DEVICE_LAYOUT_OPERATION_RESERVE,
                result(
                    MmDeviceLayoutProviderStatus::Pending,
                    [reservation.raw(), 0]
                ),
            ),
            Err(MmDeviceLayoutProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmDeviceLayoutReply::decode(
                OperationId(99),
                result(MmDeviceLayoutProviderStatus::Pending, [0, 0]),
            ),
            Err(MmDeviceLayoutProtocolError::UnsupportedOperation)
        );

        let mut failed = result(MmDeviceLayoutProviderStatus::Success, [0, 0]);
        failed.transport_status = KernelStatus::ProviderDead;
        assert_eq!(
            MmDeviceLayoutReply::decode(MM_DEVICE_LAYOUT_OPERATION_RESERVE, failed),
            Err(MmDeviceLayoutProtocolError::Transport(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(MAX_INLINE_WORDS, 2);
    }
}
