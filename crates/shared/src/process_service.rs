//! Narrow process-manager IPC used to hand an ordinary StartPermit to PM.
//!
//! This describes the request bytes and envelope shape only. The machine's approved endpoint
//! client graph is the authority that limits callers to its current Assembler entry.

use crate::kernel_abi::{
    HandleAttachment, HandleType, InvocationDescriptorHeader, InvocationResultEnvelope,
    KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity, ReceivedInvocationEnvelope,
    ReceivedIssuerKind, ReceivedSubjectKind, TransferMode, KERNEL_ABI_REVISION,
    MAX_HANDLE_ATTACHMENTS,
};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5350_524f_4353, 1];
pub const INTERFACE_REVISION: u32 = 1;
pub const OPERATION_SET_ID: u64 = 0x534f_5350_5253_0001;
pub const START_ORDINARY: OperationId = OperationId(1);
pub const START_ORDINARY_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + HandleAttachment::BYTE_LEN;

/// PM's machine-published provider handle follows its existing root-permit and clock slots.
/// Only the two M1 profiles publish this endpoint; historical C3/C4 do not.
pub const fn pm_ordinary_start_endpoint_slot(root_count: u32) -> Option<u32> {
    match root_count {
        crate::boot_policy::M1_SYSTEM_ROOT_COUNT
        | crate::boot_policy::M1_NORMAL_ROOT_COUNT => Some(root_count + 1),
        _ => None,
    }
}

pub const fn pm_ordinary_start_endpoint_handle(root_count: u32) -> Option<RawHandle> {
    match pm_ordinary_start_endpoint_slot(root_count) {
        Some(slot) => RawHandle::new(
            slot,
            crate::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
            HandleType::Endpoint,
        ),
        None => None,
    }
}

/// Current QEMU machine's approved ordinary Assembler BootRoot role. C3's seven-root profile has
/// no Assembler root, so it deliberately has no approved requester for this service.
pub const fn pm_ordinary_start_assembler_role(root_count: u32) -> Option<u64> {
    match root_count {
        crate::boot_policy::M1_SYSTEM_ROOT_COUNT
        | crate::boot_policy::M1_NORMAL_ROOT_COUNT => {
            Some(crate::system_boot::QEMU_VIRT_M1_ROOT_ROLE_IDS[crate::system_boot::ASSEMBLER_ROOT_INDEX])
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    MalformedEnvelope,
    WrongEndpoint,
    WrongContract,
    WrongShape,
    UnapprovedCallerClass,
    WrongAttachment,
}

/// A validated direct request. The machine endpoint client profile authorizes this boot root;
/// this decoder additionally pins its approved Assembler role and forbids sender delegation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOrdinaryRequest {
    permit: RawHandle,
}

impl StartOrdinaryRequest {
    pub const fn permit(self) -> RawHandle {
        self.permit
    }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
        endpoint: RawHandle,
        approved_assembler_role_id: u64,
    ) -> Result<Self, RequestError> {
        if !envelope.is_well_formed() {
            return Err(RequestError::MalformedEnvelope);
        }
        let endpoint_parts = endpoint.decode().ok_or(RequestError::WrongEndpoint)?;
        if endpoint_parts.kind != HandleType::Endpoint
            || envelope.endpoint_slot != endpoint_parts.slot
            || envelope.endpoint_generation != endpoint_parts.generation
        {
            return Err(RequestError::WrongEndpoint);
        }
        if envelope.interface_revision != INTERFACE_REVISION
            || envelope.operation != START_ORDINARY
        {
            return Err(RequestError::WrongContract);
        }
        if !envelope.expects_reply
            || envelope.delegated
            || envelope.delegation_depth != 0
            || envelope.inline_count != 0
            || envelope.inline_words != [0; 2]
            || envelope.descriptor_word_count != 0
            || envelope.descriptor_words.iter().any(|word| *word != 0)
            || envelope.attachment_count != 1
            || envelope.attachments[1..].iter().any(|handle| *handle != RawHandle::INVALID)
            || envelope.current_sender != envelope.origin
        {
            return Err(RequestError::WrongShape);
        }
        if !is_approved_assembler_identity(
            envelope.current_sender,
            approved_assembler_role_id,
        ) {
            return Err(RequestError::UnapprovedCallerClass);
        }
        let permit = envelope.attachments[0];
        if permit.decode().is_none_or(|parts| parts.kind != HandleType::StartPermit) {
            return Err(RequestError::WrongAttachment);
        }
        Ok(Self { permit })
    }
}

pub const fn is_approved_assembler_identity(
    identity: ReceivedCallerIdentity,
    approved_assembler_role_id: u64,
) -> bool {
    identity.is_well_formed()
        && matches!(identity.subject_kind, ReceivedSubjectKind::BootRoot)
        && matches!(identity.issuer_kind, ReceivedIssuerKind::BootServiceSet)
        && approved_assembler_role_id != 0
        && identity.subject_role == approved_assembler_role_id
        && identity.subject_primary == identity.issuer_revision
}

/// Encode the exact one-attachment Move descriptor used by Assembler to submit a permit.
pub fn encode_start_ordinary_move_descriptor(
    permit: RawHandle,
) -> Option<[u8; START_ORDINARY_DESCRIPTOR_BYTES]> {
    if permit.decode()?.kind != HandleType::StartPermit {
        return None;
    }
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: 0,
        attachment_count: 1,
        words_offset: 0,
        attachments_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        total_bytes: START_ORDINARY_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let attachment = HandleAttachment {
        handle: permit,
        rights: 0,
        deadline_ticks: 0,
        operation_budget_ceiling: 0,
        deadline_epoch: 0,
        transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0,
        reserved: 0,
    };
    let mut bytes = [0; START_ORDINARY_DESCRIPTOR_BYTES];
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    bytes[InvocationDescriptorHeader::BYTE_LEN..].copy_from_slice(&attachment.to_le_bytes());
    Some(bytes)
}

/// Scalar provider status returned in the endpoint Invocation result.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartOrdinaryStatus {
    Started = 0,
    TargetFailed = 1,
    InvalidRequest = 2,
    NotAuthorized = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOrdinaryReply {
    status: StartOrdinaryStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplyError {
    Malformed,
    WrongStatus,
}

impl StartOrdinaryReply {
    pub const fn status(self) -> StartOrdinaryStatus {
        self.status
    }

    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, ReplyError> {
        if !envelope.is_well_formed()
            || envelope.transport_status != KernelStatus::Success
            || envelope.provider_status != KernelStatus::Success as u32
            || envelope.delivery_status != KernelStatus::Success
            || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope.inline_words[1..].iter().any(|word| *word != 0)
        {
            return Err(ReplyError::Malformed);
        }
        let status = StartOrdinaryStatus::from_raw(envelope.inline_words[0])
            .ok_or(ReplyError::WrongStatus)?;
        Ok(Self { status })
    }
}

impl StartOrdinaryStatus {
    pub const fn from_raw(value: u64) -> Option<Self> {
        match value {
            0 => Some(Self::Started),
            1 => Some(Self::TargetFailed),
            2 => Some(Self::InvalidRequest),
            3 => Some(Self::NotAuthorized),
            _ => None,
        }
    }
}

const _: () = assert!(MAX_HANDLE_ATTACHMENTS >= 1);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
    };

    fn identity() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 7,
            process_generation: 2,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 3,
            subject_primary: 13,
            subject_role: 11,
            workspace_id: 17,
            package_instance_id: 13,
            issuer_revision: 13,
        }
    }

    fn envelope() -> ReceivedInvocationEnvelope {
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        attachments[0] = RawHandle::new(22, 4, HandleType::StartPermit).unwrap();
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: INTERFACE_REVISION,
            operation: START_ORDINARY,
            inline_count: 0,
            descriptor_word_count: 0,
            attachment_count: 1,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 1),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: identity(),
            current_sender: identity(),
            inline_words: [0; 2],
            descriptor_words: [0; crate::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachments,
        }
    }

    #[test]
    fn descriptor_is_exact_single_startpermit_move() {
        let permit = RawHandle::new(22, 4, HandleType::StartPermit).unwrap();
        let bytes = encode_start_ordinary_move_descriptor(permit).unwrap();
        assert_eq!(bytes.len(), START_ORDINARY_DESCRIPTOR_BYTES);
        assert!(encode_start_ordinary_move_descriptor(
            RawHandle::new(22, 4, HandleType::Process).unwrap()
        )
        .is_none());
    }

    #[test]
    fn received_request_requires_exact_direct_assembler_shape() {
        let endpoint = RawHandle::new(9, 1, HandleType::Endpoint).unwrap();
        let request = StartOrdinaryRequest::from_envelope(&envelope(), endpoint, 11).unwrap();
        assert_eq!(request.permit(), envelope().attachments[0]);

        let mut changed = envelope();
        changed.inline_count = 1;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&changed, endpoint, 11),
            Err(RequestError::WrongShape)
        );
        let mut changed = envelope();
        changed.current_sender.subject_role = 10;
        changed.origin.subject_role = 10;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&changed, endpoint, 11),
            Err(RequestError::UnapprovedCallerClass)
        );
    }

    #[test]
    fn endpoint_slots_are_after_existing_clock_for_approved_rosters() {
        for count in [4, 9] {
            let endpoint = pm_ordinary_start_endpoint_handle(count).unwrap().decode().unwrap();
            assert_eq!(endpoint.slot, count + 1);
            assert_eq!(endpoint.kind, HandleType::Endpoint);
        }
        assert!(pm_ordinary_start_endpoint_handle(6).is_none());
        assert!(pm_ordinary_start_endpoint_handle(7).is_none());
        assert!(pm_ordinary_start_endpoint_handle(11).is_none());
        assert_eq!(pm_ordinary_start_assembler_role(11), None);
        assert_eq!(pm_ordinary_start_assembler_role(7), None);
        assert_eq!(pm_ordinary_start_assembler_role(9), Some(11));
    }

    #[test]
    fn reply_requires_success_transport_and_one_status_word() {
        let reply = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: KernelStatus::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [StartOrdinaryStatus::Started as u64, 0],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(
            StartOrdinaryReply::decode(&reply).unwrap().status(),
            StartOrdinaryStatus::Started
        );
        let mut malformed = reply;
        malformed.inline_words[1] = 1;
        assert_eq!(
            StartOrdinaryReply::decode(&malformed),
            Err(ReplyError::Malformed)
        );
    }
}
