//! Process-manager v3 Start and durable completion-consume endpoint wire codecs.
//!
//! This describes the request bytes and envelope shape only. The machine's approved endpoint
//! client graph is the authority that limits callers to its current Assembler entry.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS,
};
use crate::completion_record::decode_completion_ack_word;
use crate::namespace::{CoreInitialPlan, CORE_INITIAL_PLAN_WORDS};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5350_524f_4353, 1];
pub const INTERFACE_REVISION: u32 = 3;
pub const OPERATION_SET_ID: u64 = 0x534f_5350_5253_0003;
pub const START_ORDINARY: OperationId = OperationId(1);
pub const FETCH_COMPLETION: OperationId = OperationId(2);
pub const CONFIRM_COMPLETION: OperationId = OperationId(3);
pub const STOP_ORDINARY: OperationId = OperationId(4);
pub const START_ORDINARY_DESCRIPTOR_BYTES: usize = 32 + CORE_INITIAL_PLAN_WORDS * 8 + 2 * 40;
pub const START_ORDINARY_MAX_DESCRIPTOR_BYTES: usize = START_ORDINARY_DESCRIPTOR_BYTES + crate::namespace::MAX_INITIAL_EXTRAS * 40;
pub const CONFIRM_COMPLETION_DESCRIPTOR_BYTES: usize = 64;
pub const FETCH_COMPLETION_MOVE_DESCRIPTOR_BYTES: usize = 72;
pub const FETCH_COMPLETION_CHUNK_BYTES: u64 = 480;
pub const COMPLETION_RECORD_BYTES: usize = crate::completion_record::COMPLETION_RECORD_BYTES;
pub const COMPLETION_DIGEST_WORDS: usize = 4;
const START_ORDINARY_WORDS: u16 = CORE_INITIAL_PLAN_WORDS as u16;
const START_ORDINARY_INLINE_WORDS: u8 = 1;
const START_ORDINARY_ATTACHMENTS: u16 = 2;
const FETCH_COMPLETION_OFFSETS: [u64; 3] = [0, 480, 960];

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
    WrongContract,
    WrongShape,
    UnapprovedCallerClass,
    WrongAttachment,
    WrongPlan,
    WrongSequence,
    WrongOffset,
    WrongOutcome,
    WrongEpoch,
}

/// A validated direct request. The machine endpoint client profile authorizes this boot root;
/// this decoder additionally pins its approved Assembler role and forbids sender delegation.
/// Kernel Receive binds the exact endpoint; its ObjectRef is not a provider-local handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOrdinaryRequest {
    permit: RawHandle,
    namespace: RawHandle,
    plan: CoreInitialPlan,
    launcher_epoch: u64,
    extras: [RawHandle; crate::namespace::MAX_INITIAL_EXTRAS],
}

impl StartOrdinaryRequest {
    pub const fn permit(self) -> RawHandle {
        self.permit
    }

    pub const fn namespace(self) -> RawHandle { self.namespace }

    pub const fn plan(self) -> CoreInitialPlan { self.plan }
    pub fn extras(&self) -> &[RawHandle] { &self.extras[..self.plan.moved_extra_count()] }

    /// Zero selects an unbound bootstrap/AssemblyManaged start; nonzero binds the start to that
    /// launcher epoch.
    pub const fn launcher_epoch(self) -> u64 { self.launcher_epoch }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
        approved_assembler_role_id: u64,
    ) -> Result<Self, RequestError> {
        let plan = CoreInitialPlan::from_words(
            &envelope.descriptor_words[..CORE_INITIAL_PLAN_WORDS],
        ).map_err(|_| RequestError::WrongPlan)?;
        validate_approved_assembler_request(
            envelope,
            START_ORDINARY,
            START_ORDINARY_INLINE_WORDS,
            START_ORDINARY_WORDS as u8,
            (2 + plan.moved_extra_count()) as u8,
            approved_assembler_role_id,
        )?;

        if envelope.deadline.ticks > plan.deadline().ticks
            || envelope.deadline.clock_epoch != plan.deadline().clock_epoch
        {
            return Err(RequestError::WrongPlan);
        }
        let permit = envelope.attachments[0];
        let namespace = envelope.attachments[1];
        let launcher_epoch = envelope.inline_words[0];
        if permit.decode().is_none_or(|parts| parts.kind != HandleType::StartPermit)
            || namespace.decode().is_none_or(|parts| parts.kind != HandleType::Namespace)
        {
            return Err(RequestError::WrongAttachment);
        }
        let mut extras = [RawHandle::INVALID; crate::namespace::MAX_INITIAL_EXTRAS];
        for index in 0..plan.moved_extra_count() {
            let handle = envelope.attachments[2 + index];
            if handle.decode().is_none_or(|parts| Some(parts.kind) != plan.moved_extra(index).map(|spec| spec.kind)) {
                return Err(RequestError::WrongAttachment);
            }
            extras[index] = handle;
        }
        Ok(Self { permit, namespace, plan, launcher_epoch, extras })
    }
}

/// Apply the shared direct-Assembler caller and canonical envelope contract for PM v3 requests.
pub fn validate_approved_assembler_request(
    envelope: &ReceivedInvocationEnvelope,
    operation: OperationId,
    inline_count: u8,
    descriptor_word_count: u8,
    attachment_count: u8,
    approved_assembler_role_id: u64,
) -> Result<(), RequestError> {
    if !envelope.is_well_formed() {
        return Err(RequestError::MalformedEnvelope);
    }
    if envelope.interface_revision != INTERFACE_REVISION || envelope.operation != operation {
        return Err(RequestError::WrongContract);
    }
    if !envelope.expects_reply
        || envelope.delegated
        || envelope.delegation_depth != 0
        || envelope.inline_count != inline_count
        || envelope.descriptor_word_count != descriptor_word_count
        || envelope.attachment_count != attachment_count
        || envelope.current_sender != envelope.origin
        || envelope.inline_words[inline_count as usize..]
            .iter()
            .any(|word| *word != 0)
        || envelope.descriptor_words[descriptor_word_count as usize..]
            .iter()
            .any(|word| *word != 0)
        || envelope.attachments[attachment_count as usize..]
            .iter()
            .any(|handle| *handle != RawHandle::INVALID)
    {
        return Err(RequestError::WrongShape);
    }
    if !is_approved_assembler_identity(envelope.current_sender, approved_assembler_role_id) {
        return Err(RequestError::UnapprovedCallerClass);
    }
    Ok(())
}

/// One 480-byte-bounded Read of the oldest completion row, or continuation of its exact sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FetchCompletionRequest {
    sequence: u64,
    offset: u64,
}

impl FetchCompletionRequest {
    pub fn new(sequence: u64, offset: u64) -> Option<Self> {
        if !FETCH_COMPLETION_OFFSETS.contains(&offset) || (sequence == 0 && offset != 0) {
            return None;
        }
        Some(Self { sequence, offset })
    }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
        approved_assembler_role_id: u64,
    ) -> Result<Self, RequestError> {
        validate_approved_assembler_request(
            envelope,
            FETCH_COMPLETION,
            2,
            0,
            0,
            approved_assembler_role_id,
        )?;
        let sequence = envelope.inline_words[0];
        if sequence == 0 {
            if envelope.inline_words[1] != 0 {
                return Err(RequestError::WrongSequence);
            }
            return Ok(Self { sequence, offset: 0 });
        }
        let offset = envelope.inline_words[1];
        if !FETCH_COMPLETION_OFFSETS.contains(&offset) {
            return Err(RequestError::WrongOffset);
        }
        Ok(Self { sequence, offset })
    }

    pub const fn sequence(self) -> u64 { self.sequence }
    pub const fn offset(self) -> u64 { self.offset }
    pub const fn chunk_bytes(self) -> u64 {
        if self.offset == 960 { 320 } else { FETCH_COMPLETION_CHUNK_BYTES }
    }
}

/// Confirm the exact oldest journal row after its complete body is durable in RawStore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmCompletionRequest {
    sequence: u64,
    outcome_word: u64,
    digest_words: [u64; COMPLETION_DIGEST_WORDS],
}

/// Encode the fixed 32-byte descriptor header followed by the four digest words.
pub fn encode_confirm_completion_descriptor(
    digest_words: [u64; COMPLETION_DIGEST_WORDS],
) -> [u8; CONFIRM_COMPLETION_DESCRIPTOR_BYTES] {
    let header = InvocationDescriptorHeader {
        abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0,
        word_count: COMPLETION_DIGEST_WORDS as u16,
        attachment_count: 0,
        words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        attachments_offset: 0,
        total_bytes: CONFIRM_COMPLETION_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0,
        context_handle_high: 0,
    };
    let mut bytes = [0; CONFIRM_COMPLETION_DESCRIPTOR_BYTES];
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    for (index, word) in digest_words.iter().enumerate() {
        let start = InvocationDescriptorHeader::BYTE_LEN + index * 8;
        bytes[start..start + 8].copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

impl ConfirmCompletionRequest {
    pub fn new(
        sequence: u64,
        outcome_word: u64,
        digest_words: [u64; COMPLETION_DIGEST_WORDS],
    ) -> Option<Self> {
        if sequence == 0 || decode_completion_ack_word(outcome_word, None).is_err() {
            return None;
        }
        Some(Self { sequence, outcome_word, digest_words })
    }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
        approved_assembler_role_id: u64,
    ) -> Result<Self, RequestError> {
        validate_approved_assembler_request(
            envelope,
            CONFIRM_COMPLETION,
            2,
            COMPLETION_DIGEST_WORDS as u8,
            0,
            approved_assembler_role_id,
        )?;
        let sequence = envelope.inline_words[0];
        if sequence == 0 {
            return Err(RequestError::WrongSequence);
        }
        let outcome_word = envelope.inline_words[1];
        if decode_completion_ack_word(outcome_word, None).is_err() {
            return Err(RequestError::WrongOutcome);
        }
        Ok(Self {
            sequence,
            outcome_word,
            digest_words: envelope.descriptor_words[..COMPLETION_DIGEST_WORDS]
                .try_into()
                .expect("fixed four-word completion digest"),
        })
    }

    pub const fn sequence(self) -> u64 { self.sequence }
    pub const fn outcome_word(self) -> u64 { self.outcome_word }
    pub const fn digest_words(self) -> [u64; COMPLETION_DIGEST_WORDS] { self.digest_words }
}

/// Stop the ordinary process bound to its exact launcher and lifecycle epochs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopOrdinaryRequest {
    launcher_epoch: u64,
    child_lifecycle_epoch: u64,
}

impl StopOrdinaryRequest {
    pub const fn new(launcher_epoch: u64, child_lifecycle_epoch: u64) -> Option<Self> {
        if launcher_epoch == 0 || child_lifecycle_epoch == 0 { return None; }
        Some(Self { launcher_epoch, child_lifecycle_epoch })
    }

    pub fn from_envelope(
        envelope: &ReceivedInvocationEnvelope,
        approved_assembler_role_id: u64,
    ) -> Result<Self, RequestError> {
        validate_approved_assembler_request(envelope, STOP_ORDINARY, 2, 0, 0, approved_assembler_role_id)?;
        let [launcher_epoch, child_lifecycle_epoch] = envelope.inline_words;
        Self::new(launcher_epoch, child_lifecycle_epoch).ok_or(RequestError::WrongEpoch)
    }

    pub const fn launcher_epoch(self) -> u64 { self.launcher_epoch }
    pub const fn child_lifecycle_epoch(self) -> u64 { self.child_lifecycle_epoch }
    pub const fn inline_words(self) -> [u64; 2] {
        [self.launcher_epoch, self.child_lifecycle_epoch]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopOrdinaryReply {
    exit_word: u64,
    child_lifecycle_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopOrdinaryReplyError {
    Malformed,
    Transport(KernelStatus),
    Delivery(KernelStatus),
    ProviderStatus(KernelStatus),
    WrongEpoch,
    WrongExit,
}

impl StopOrdinaryReply {
    pub fn decode(
        envelope: &InvocationResultEnvelope,
        request: StopOrdinaryRequest,
    ) -> Result<Self, StopOrdinaryReplyError> {
        if !envelope.is_well_formed() {
            return Err(StopOrdinaryReplyError::Malformed);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(StopOrdinaryReplyError::Transport(envelope.transport_status));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(StopOrdinaryReplyError::Delivery(envelope.delivery_status));
        }
        if envelope.result_attachment_count != 0 || envelope.delivered_attachment_count != 0 {
            return Err(StopOrdinaryReplyError::Malformed);
        }
        if envelope.provider_status != KernelStatus::Success as u32 {
            if envelope.inline_words != [0; 2] {
                return Err(StopOrdinaryReplyError::Malformed);
            }
            return Err(KernelStatus::from_raw(u64::from(envelope.provider_status))
                .filter(|status| *status != KernelStatus::Success)
                .map(StopOrdinaryReplyError::ProviderStatus)
                .unwrap_or(StopOrdinaryReplyError::Malformed));
        }
        if envelope.inline_words[0] == 0 {
            return Err(StopOrdinaryReplyError::WrongExit);
        }
        if envelope.inline_words[1] != request.child_lifecycle_epoch {
            return Err(StopOrdinaryReplyError::WrongEpoch);
        }
        Ok(Self { exit_word: envelope.inline_words[0], child_lifecycle_epoch: envelope.inline_words[1] })
    }

    pub const fn exit_word(self) -> u64 { self.exit_word }
    pub const fn child_lifecycle_epoch(self) -> u64 { self.child_lifecycle_epoch }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionReplyError {
    Malformed,
    Transport(KernelStatus),
    Delivery(KernelStatus),
    ProviderStatus(KernelStatus),
    WrongSequence,
    WrongOutcome,
    WrongAttachment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchCompletionResult {
    Empty,
    Ready {
        sequence: u64,
        outcome_word: u64,
        buffer: RawHandle,
        bytes: u64,
    },
    ProviderError(KernelStatus),
}

pub struct FetchCompletionReply;

impl FetchCompletionReply {
    pub fn decode(
        envelope: &InvocationResultEnvelope,
        request: FetchCompletionRequest,
    ) -> Result<FetchCompletionResult, CompletionReplyError> {
        if let Some(status) = completion_provider_error(envelope)? {
            return Ok(FetchCompletionResult::ProviderError(status));
        }
        let [sequence, outcome_word] = envelope.inline_words;
        if sequence == 0 {
            if request.sequence != 0
                || request.offset != 0
                || outcome_word != 0
                || envelope.result_attachment_count != 0
                || envelope.delivered_attachment_count != 0
            {
                return Err(CompletionReplyError::WrongSequence);
            }
            return Ok(FetchCompletionResult::Empty);
        }
        if request.sequence != 0 && sequence != request.sequence {
            return Err(CompletionReplyError::WrongSequence);
        }
        if decode_completion_ack_word(outcome_word, None).is_err() {
            return Err(CompletionReplyError::WrongOutcome);
        }
        if envelope.result_attachment_count != 1 || envelope.delivered_attachment_count != 1 {
            return Err(CompletionReplyError::WrongAttachment);
        }
        let buffer = envelope.attachments[0];
        if buffer.decode().is_none_or(|parts| parts.kind != HandleType::Buffer) {
            return Err(CompletionReplyError::WrongAttachment);
        }
        Ok(FetchCompletionResult::Ready {
            sequence,
            outcome_word,
            buffer,
            bytes: request.chunk_bytes(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmCompletionReply {
    sequence: u64,
    outcome_word: u64,
}

impl ConfirmCompletionReply {
    pub fn decode(
        envelope: &InvocationResultEnvelope,
        request: ConfirmCompletionRequest,
    ) -> Result<Self, CompletionReplyError> {
        if let Some(status) = completion_provider_error(envelope)? {
            return Err(CompletionReplyError::ProviderStatus(status));
        }
        if envelope.result_attachment_count != 0 || envelope.delivered_attachment_count != 0 {
            return Err(CompletionReplyError::WrongAttachment);
        }
        if envelope.inline_words[0] != request.sequence {
            return Err(CompletionReplyError::WrongSequence);
        }
        if envelope.inline_words[1] != request.outcome_word
            || decode_completion_ack_word(envelope.inline_words[1], None).is_err()
        {
            return Err(CompletionReplyError::WrongOutcome);
        }
        Ok(Self {
            sequence: envelope.inline_words[0],
            outcome_word: envelope.inline_words[1],
        })
    }

    pub const fn sequence(self) -> u64 { self.sequence }
    pub const fn outcome_word(self) -> u64 { self.outcome_word }
}

/// The Fetch Buffer Move uses the same canonical readonly Control Buffer descriptor as NS Read.
pub fn encode_completion_fetch_move_descriptor(
    buffer: RawHandle,
    deadline: AbsoluteDeadline,
) -> Option<[u8; FETCH_COMPLETION_MOVE_DESCRIPTOR_BYTES]> {
    crate::namespace::encode_response_move_descriptor(buffer, deadline)
}

fn completion_provider_error(
    envelope: &InvocationResultEnvelope,
) -> Result<Option<KernelStatus>, CompletionReplyError> {
    if !envelope.is_well_formed() {
        return Err(CompletionReplyError::Malformed);
    }
    if envelope.transport_status != KernelStatus::Success {
        return Err(CompletionReplyError::Transport(envelope.transport_status));
    }
    if envelope.delivery_status != KernelStatus::Success {
        return Err(CompletionReplyError::Delivery(envelope.delivery_status));
    }
    if envelope.provider_status == KernelStatus::Success as u32 {
        return Ok(None);
    }
    if envelope.inline_words != [0; 2]
        || envelope.result_attachment_count != 0
        || envelope.delivered_attachment_count != 0
    {
        return Err(CompletionReplyError::Malformed);
    }
    let status = KernelStatus::from_raw(u64::from(envelope.provider_status))
        .ok_or(CompletionReplyError::Malformed)?;
    if !matches!(
        status,
        KernelStatus::InvalidDescriptor
            | KernelStatus::OperationDenied
            | KernelStatus::StalePermit
            | KernelStatus::WouldBlock
            | KernelStatus::ResourceExhausted
    ) {
        return Err(CompletionReplyError::ProviderStatus(status));
    }
    Ok(Some(status))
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

/// Zero-extra convenience for the ordinary bootstrap pair.
pub fn encode_start_ordinary_move_descriptor(permit: RawHandle, namespace: RawHandle,
    plan: CoreInitialPlan) -> Option<[u8; START_ORDINARY_DESCRIPTOR_BYTES]> {
    let (bytes, length) = encode_start_ordinary_initial_move_descriptor(permit, namespace, &[], plan)?;
    if length != START_ORDINARY_DESCRIPTOR_BYTES { return None; }
    let mut output = [0; START_ORDINARY_DESCRIPTOR_BYTES];
    output.copy_from_slice(&bytes[..length]);
    Some(output)
}

/// Every additional initial capability is a Move in this same request. The plan carries
/// only typed slot facts; these attachments carry the actual capabilities.
pub fn encode_start_ordinary_initial_move_descriptor(permit: RawHandle, namespace: RawHandle,
    extras: &[RawHandle], plan: CoreInitialPlan,
) -> Option<([u8; START_ORDINARY_MAX_DESCRIPTOR_BYTES], usize)> {
    if permit.decode()?.kind != HandleType::StartPermit || namespace.decode()?.kind != HandleType::Namespace
        || extras.len() != plan.moved_extra_count() { return None; }
    let offset = 32 + CORE_INITIAL_PLAN_WORDS * 8;
    let length = offset + (2 + extras.len()) * 40;
    let header = InvocationDescriptorHeader { abi_revision: KERNEL_ABI_REVISION,
        header_bytes: 32, flags: 0, word_count: START_ORDINARY_WORDS,
        attachment_count: (2 + extras.len()) as u16, words_offset: 32,
        attachments_offset: offset as u32, total_bytes: length as u32,
        context_handle_low: 0, context_handle_high: 0 };
    let mut bytes = [0; START_ORDINARY_MAX_DESCRIPTOR_BYTES];
    bytes[..32].copy_from_slice(&header.to_le_bytes());
    for (index, word) in plan.words().iter().enumerate() {
        bytes[32 + index * 8..40 + index * 8].copy_from_slice(&word.to_le_bytes());
    }
    for index in 0..2 + extras.len() {
        let (handle, rights) = match index {
            0 => (permit, 0),
            1 => (namespace, plan.namespace_rights()),
            _ => {
                let spec = plan.moved_extra(index - 2)?;
                let handle = extras[index - 2];
                if handle.decode()?.kind != spec.kind { return None; }
                (handle, spec.rights)
            }
        };
        let attachment = HandleAttachment { handle, rights,
            deadline_ticks: if index == 0 { 0 } else { plan.deadline().ticks },
            operation_budget_ceiling: if index == 0 { 0 } else if index == 1 { 1 }
                else { plan.moved_extra(index - 2)?.operation_budget },
            deadline_epoch: if index == 0 { 0 } else { plan.deadline().clock_epoch },
            transfer_mode: TransferMode::Move as u8, delegation_depth: 0, reserved: 0 };
        bytes[offset + index * 40..offset + (index + 1) * 40].copy_from_slice(&attachment.to_le_bytes());
    }
    Some((bytes, length))
}

/// Provider status in the endpoint Invocation result. Started also carries the target lifecycle epoch.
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
    lifecycle_epoch: Option<u64>,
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

    pub const fn lifecycle_epoch(self) -> Option<u64> {
        self.lifecycle_epoch
    }

    pub fn from_words(words: [u64; 2]) -> Result<Self, ReplyError> {
        let status = StartOrdinaryStatus::from_raw(words[0]).ok_or(ReplyError::WrongStatus)?;
        let lifecycle_epoch = match (status, words[1]) {
            (StartOrdinaryStatus::Started, epoch) if epoch != 0 => Some(epoch),
            (StartOrdinaryStatus::Started, _) | (_, 1..) => return Err(ReplyError::Malformed),
            (_, 0) => None,
        };
        Ok(Self { status, lifecycle_epoch })
    }

    pub fn decode(envelope: &InvocationResultEnvelope) -> Result<Self, ReplyError> {
        if !envelope.is_well_formed()
            || envelope.transport_status != KernelStatus::Success
            || envelope.provider_status != KernelStatus::Success as u32
            || envelope.delivery_status != KernelStatus::Success
            || envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
        {
            return Err(ReplyError::Malformed);
        }
        Self::from_words(envelope.inline_words)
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

const _: () = assert!(MAX_HANDLE_ATTACHMENTS >= START_ORDINARY_ATTACHMENTS as u8);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, ProcessCompletionAckOutcome, ReceivedCallerIdentity,
        ReceivedIssuerKind, ReceivedSubjectKind,
    };
    use crate::startup_abi::EntryContractId;

    fn plan() -> CoreInitialPlan {
        CoreInitialPlan::new(
            EntryContractId::new([0x5a; 16]).unwrap(),
            2,
            7,
            AbsoluteDeadline::new(100, 1),
        ).unwrap()
    }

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
        attachments[1] = RawHandle::new(23, 4, HandleType::Namespace).unwrap();
        let plan = plan();
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: INTERFACE_REVISION,
            operation: START_ORDINARY,
            inline_count: START_ORDINARY_INLINE_WORDS,
            descriptor_word_count: START_ORDINARY_WORDS as u8,
            attachment_count: START_ORDINARY_ATTACHMENTS as u8,
            delegation_depth: 0,
            deadline: plan.deadline(),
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
            descriptor_words: {
                let mut words = [0; crate::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
                words[..CORE_INITIAL_PLAN_WORDS].copy_from_slice(&plan.words());
                words
            },
            attachments,
        }
    }

    fn fetch_envelope(sequence: u64, offset: u64) -> ReceivedInvocationEnvelope {
        let mut value = envelope();
        value.operation = FETCH_COMPLETION;
        value.inline_count = 2;
        value.descriptor_word_count = 0;
        value.attachment_count = 0;
        value.inline_words = [sequence, offset];
        value.descriptor_words = [0; crate::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
        value.attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        value
    }

    fn confirm_envelope(
        sequence: u64,
        outcome_word: u64,
        digest_words: [u64; COMPLETION_DIGEST_WORDS],
    ) -> ReceivedInvocationEnvelope {
        let mut value = fetch_envelope(sequence, outcome_word);
        value.operation = CONFIRM_COMPLETION;
        value.descriptor_word_count = COMPLETION_DIGEST_WORDS as u8;
        value.descriptor_words[..COMPLETION_DIGEST_WORDS].copy_from_slice(&digest_words);
        value
    }

    fn stop_envelope(launcher_epoch: u64, child_lifecycle_epoch: u64) -> ReceivedInvocationEnvelope {
        let mut value = fetch_envelope(launcher_epoch, child_lifecycle_epoch);
        value.operation = STOP_ORDINARY;
        value
    }

    fn result(
        provider_status: u32,
        inline_words: [u64; 2],
        attachments: &[RawHandle],
    ) -> InvocationResultEnvelope {
        let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        handles[..attachments.len()].copy_from_slice(attachments);
        InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status,
            delivery_status: KernelStatus::Success,
            result_attachment_count: attachments.len() as u8,
            delivered_attachment_count: attachments.len() as u8,
            inline_words,
            attachments: handles,
        }
    }

    #[test]
    fn descriptor_is_exact_permit_and_namespace_move() {
        let permit = RawHandle::new(22, 4, HandleType::StartPermit).unwrap();
        let namespace = RawHandle::new(23, 4, HandleType::Namespace).unwrap();
        let bytes = encode_start_ordinary_move_descriptor(permit, namespace, plan()).unwrap();
        assert_eq!(bytes.len(), START_ORDINARY_DESCRIPTOR_BYTES);
        let handoff = encode_start_ordinary_move_descriptor(permit, namespace, plan().with_handoff()).unwrap();
        let namespace_move = HandleAttachment::from_le_bytes(handoff[176..216].try_into().unwrap());
        assert_eq!(namespace_move.rights,
            crate::namespace::RIGHT_READ | crate::namespace::RIGHT_REPORT_HANDOFF);
        assert!(encode_start_ordinary_move_descriptor(
            RawHandle::new(22, 4, HandleType::Process).unwrap(),
            namespace,
            plan(),
        )
        .is_none());
    }

    #[cfg(feature = "boot-handoff")]
    #[test]
    fn credential_entropy16_endpoint_move_fits_pm_descriptor_and_keeps_full_budget() {
        let slots = crate::service_bindings::credential_entry_slots();
        let deadline = AbsoluteDeadline::new(100, 1);
        let clock = crate::namespace::InitialHandleSpec::new(
            slots[2].target_slot,
            HandleType::Clock,
            crate::kernel_abi::CLOCK_RIGHT_READ_NOW,
        )
        .unwrap();
        let clients: [crate::namespace::InitialHandleSpec; 4] = core::array::from_fn(|index| {
            let budget = if index == 3 {
                crate::system_boot::ENTROPY_RANDOM_MAX_OPERATION_UNITS
            } else {
                1
            };
            crate::namespace::InitialHandleSpec::new(
                slots[index + 3].target_slot,
                HandleType::Endpoint,
                crate::kernel_abi::ENDPOINT_RIGHT_INVOKE,
            )
            .unwrap()
            .with_operation_budget(budget)
            .unwrap()
        });
        let plan = CoreInitialPlan::new(
            crate::service_bindings::CREDENTIAL_ORDINARY_ENTRY_CONTRACT_ID,
            0,
            1,
            deadline,
        )
        .unwrap()
        .with_initial_handles(&[clock, clients[0], clients[1], clients[2], clients[3]])
        .unwrap();
        let permit = RawHandle::new(22, 4, HandleType::StartPermit).unwrap();
        let namespace = RawHandle::new(23, 4, HandleType::Namespace).unwrap();
        let handles = clients.map(|spec| {
            RawHandle::new(
                spec.slot,
                crate::system_boot::BOOT_INITIAL_HANDLE_GENERATION,
                HandleType::Endpoint,
            )
            .unwrap()
        });
        let (bytes, length) =
            encode_start_ordinary_initial_move_descriptor(permit, namespace, &handles, plan)
                .unwrap();
        assert_eq!(length, 32 + CORE_INITIAL_PLAN_WORDS * 8 + 6 * 40);
        assert!(length < crate::namespace::READ_MAX_BYTES as usize);
        let offset = 32 + CORE_INITIAL_PLAN_WORDS * 8;
        let random = HandleAttachment::from_le_bytes(
            bytes[offset + 5 * 40..offset + 6 * 40].try_into().unwrap(),
        );
        assert_eq!(random.handle, handles[3]);
        assert_eq!(random.rights, crate::kernel_abi::ENDPOINT_RIGHT_INVOKE);
        assert_eq!(random.deadline_ticks, deadline.ticks);
        assert_eq!(random.deadline_epoch, deadline.clock_epoch);
        assert_eq!(
            random.operation_budget_ceiling,
            crate::system_boot::ENTROPY_RANDOM_MAX_OPERATION_UNITS
        );
        assert_eq!(random.transfer_mode, TransferMode::Move as u8);
        assert_eq!(random.delegation_depth, 0);
        assert_eq!(random.reserved, 0);
    }

    #[test]
    fn received_request_requires_exact_direct_assembler_shape() {
        let request = StartOrdinaryRequest::from_envelope(&envelope(), 11).unwrap();
        assert_eq!(request.permit(), envelope().attachments[0]);
        assert_eq!(request.namespace(), envelope().attachments[1]);
        assert_eq!(request.plan(), plan());
        assert_eq!(request.launcher_epoch(), 0);

        let mut changed = envelope();
        changed.inline_count = 2;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&changed, 11),
            Err(RequestError::WrongShape)
        );
        let mut changed = envelope();
        changed.inline_words[1] = 9;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&changed, 11),
            Err(RequestError::MalformedEnvelope)
        );
        let mut changed = envelope();
        changed.current_sender.subject_role = 10;
        changed.origin.subject_role = 10;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&changed, 11),
            Err(RequestError::UnapprovedCallerClass)
        );
    }

    #[test]
    fn launcher_epoch_roundtrips_zero_and_bound_values() {
        let mut unbound = envelope();
        unbound.inline_words[0] = 0;
        assert_eq!(StartOrdinaryRequest::from_envelope(&unbound, 11).unwrap().launcher_epoch(), 0);

        let mut bound = envelope();
        bound.inline_words[0] = 0x1234;
        assert_eq!(StartOrdinaryRequest::from_envelope(&bound, 11).unwrap().launcher_epoch(), 0x1234);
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
    fn reply_requires_success_transport_and_exact_started_epoch() {
        let reply = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: KernelStatus::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 0,
            delivered_attachment_count: 0,
            inline_words: [StartOrdinaryStatus::Started as u64, 9],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        assert_eq!(
            StartOrdinaryReply::decode(&reply).unwrap().status(),
            StartOrdinaryStatus::Started
        );
        assert_eq!(StartOrdinaryReply::decode(&reply).unwrap().lifecycle_epoch(), Some(9));
        let mut malformed = reply;
        malformed.inline_words[1] = 0;
        assert_eq!(
            StartOrdinaryReply::decode(&malformed),
            Err(ReplyError::Malformed)
        );
        malformed.inline_words = [StartOrdinaryStatus::TargetFailed as u64, 9];
        assert_eq!(StartOrdinaryReply::decode(&malformed), Err(ReplyError::Malformed));
        malformed.inline_words[1] = 0;
        assert_eq!(StartOrdinaryReply::decode(&malformed).unwrap().lifecycle_epoch(), None);
    }

    #[test]
    fn pm_v3_start_keeps_the_exact_plan_and_attachment_descriptor_and_rejects_old_revision() {
        let request = StartOrdinaryRequest::from_envelope(&envelope(), 11).unwrap();
        assert_eq!(request.permit(), envelope().attachments[0]);
        assert_eq!(request.namespace(), envelope().attachments[1]);
        assert_eq!(request.plan(), plan());
        assert_eq!(request.launcher_epoch(), 0);
        let mut old = envelope();
        old.interface_revision = 2;
        assert_eq!(
            StartOrdinaryRequest::from_envelope(&old, 11),
            Err(RequestError::WrongContract)
        );
        let descriptor = encode_start_ordinary_move_descriptor(
            request.permit(),
            request.namespace(),
            request.plan(),
        )
        .unwrap();
        assert_eq!(descriptor.len(), START_ORDINARY_DESCRIPTOR_BYTES);
        let header = InvocationDescriptorHeader::from_le_bytes(descriptor[..32].try_into().unwrap());
        assert_eq!((header.word_count, header.attachment_count), (CORE_INITIAL_PLAN_WORDS as u16, 2));
    }

    #[test]
    fn fetch_request_pins_oldest_selection_and_three_exact_chunk_offsets() {
        let first = FetchCompletionRequest::from_envelope(&fetch_envelope(0, 0), 11).unwrap();
        assert_eq!((first.sequence(), first.offset(), first.chunk_bytes()), (0, 0, 480));
        for (offset, bytes) in [(0, 480), (480, 480), (960, 320)] {
            let request = FetchCompletionRequest::from_envelope(
                &fetch_envelope(19, offset),
                11,
            )
            .unwrap();
            assert_eq!((request.sequence(), request.offset(), request.chunk_bytes()), (19, offset, bytes));
        }
        assert_eq!(
            FetchCompletionRequest::from_envelope(&fetch_envelope(0, 480), 11),
            Err(RequestError::WrongSequence)
        );
        assert_eq!(
            FetchCompletionRequest::from_envelope(&fetch_envelope(19, 481), 11),
            Err(RequestError::WrongOffset)
        );
        let mut delegated = fetch_envelope(0, 0);
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert_eq!(
            FetchCompletionRequest::from_envelope(&delegated, 11),
            Err(RequestError::WrongShape)
        );
        let mut wrong_role = fetch_envelope(0, 0);
        wrong_role.origin.subject_role = 12;
        wrong_role.current_sender.subject_role = 12;
        assert_eq!(
            FetchCompletionRequest::from_envelope(&wrong_role, 11),
            Err(RequestError::UnapprovedCallerClass)
        );
    }

    #[test]
    fn confirm_request_requires_exact_sequence_outcome_and_four_digest_words() {
        let outcome = (24u64 << 32) | 1;
        let request = ConfirmCompletionRequest::from_envelope(
            &confirm_envelope(8, outcome, [0x10, 0x20, 0x30, 0x40]),
            11,
        )
        .unwrap();
        assert_eq!(request.sequence(), 8);
        assert_eq!(request.outcome_word(), outcome);
        assert_eq!(request.digest_words(), [0x10, 0x20, 0x30, 0x40]);

        assert_eq!(
            ConfirmCompletionRequest::from_envelope(
                &confirm_envelope(0, 0, [0; COMPLETION_DIGEST_WORDS]),
                11,
            ),
            Err(RequestError::WrongSequence)
        );
        assert_eq!(
            ConfirmCompletionRequest::from_envelope(
                &confirm_envelope(8, (24u64 << 32) | 2, [0; COMPLETION_DIGEST_WORDS]),
                11,
            ),
            Err(RequestError::WrongOutcome)
        );
        let mut wrong_shape = confirm_envelope(8, 0, [0; COMPLETION_DIGEST_WORDS]);
        wrong_shape.descriptor_word_count = 3;
        assert_eq!(
            ConfirmCompletionRequest::from_envelope(&wrong_shape, 11),
            Err(RequestError::WrongShape)
        );

        let descriptor = encode_confirm_completion_descriptor([0x10, 0x20, 0x30, 0x40]);
        assert_eq!(descriptor.len(), CONFIRM_COMPLETION_DESCRIPTOR_BYTES);
        let header = InvocationDescriptorHeader::from_le_bytes(descriptor[..32].try_into().unwrap());
        assert!(header.has_valid_fixed_fields());
        assert_eq!(
            (header.word_count, header.attachment_count, header.words_offset,
                header.attachments_offset, header.total_bytes),
            (4, 0, 32, 0, 64)
        );
        for (index, expected) in [0x10u64, 0x20, 0x30, 0x40].into_iter().enumerate() {
            let start = 32 + index * 8;
            assert_eq!(u64::from_le_bytes(descriptor[start..start + 8].try_into().unwrap()), expected);
        }
    }

    #[test]
    fn stop_request_requires_two_nonzero_epochs_and_exact_direct_shape() {
        let request = StopOrdinaryRequest::from_envelope(&stop_envelope(12, 34), 11).unwrap();
        assert_eq!((request.launcher_epoch(), request.child_lifecycle_epoch()), (12, 34));
        assert_eq!(StopOrdinaryRequest::from_envelope(&stop_envelope(0, 34), 11), Err(RequestError::WrongEpoch));
        assert_eq!(StopOrdinaryRequest::from_envelope(&stop_envelope(12, 0), 11), Err(RequestError::WrongEpoch));
        let mut descriptor = stop_envelope(12, 34);
        descriptor.descriptor_word_count = 1;
        descriptor.descriptor_words[0] = 1;
        assert_eq!(StopOrdinaryRequest::from_envelope(&descriptor, 11), Err(RequestError::WrongShape));
        let mut attachment = stop_envelope(12, 34);
        attachment.attachment_count = 1;
        attachment.attachments[0] = RawHandle::new(41, 3, HandleType::Buffer).unwrap();
        assert_eq!(StopOrdinaryRequest::from_envelope(&attachment, 11), Err(RequestError::WrongShape));
    }

    #[test]
    fn stop_reply_requires_success_epoch_and_empty_error_payload() {
        let request = StopOrdinaryRequest::from_envelope(&stop_envelope(12, 34), 11).unwrap();
        let reply = result(KernelStatus::Success as u32, [0xD90, 34], &[]);
        let decoded = StopOrdinaryReply::decode(&reply, request).unwrap();
        assert_eq!((decoded.exit_word(), decoded.child_lifecycle_epoch()), (0xD90, 34));
        assert_eq!(StopOrdinaryReply::decode(&result(KernelStatus::Success as u32, [0xD90, 35], &[]), request), Err(StopOrdinaryReplyError::WrongEpoch));
        assert_eq!(StopOrdinaryReply::decode(&result(KernelStatus::Success as u32, [0, 34], &[]), request), Err(StopOrdinaryReplyError::WrongExit));
        assert_eq!(StopOrdinaryReply::decode(&result(KernelStatus::WouldBlock as u32, [0, 0], &[]), request), Err(StopOrdinaryReplyError::ProviderStatus(KernelStatus::WouldBlock)));
        assert_eq!(StopOrdinaryReply::decode(&result(KernelStatus::WouldBlock as u32, [1, 0], &[]), request), Err(StopOrdinaryReplyError::Malformed));
        let buffer = RawHandle::new(41, 3, HandleType::Buffer).unwrap();
        assert_eq!(StopOrdinaryReply::decode(&result(KernelStatus::Success as u32, [0xD90, 34], &[buffer]), request), Err(StopOrdinaryReplyError::Malformed));
    }

    #[test]
    fn fetch_reply_accepts_only_empty_or_exact_buffer_chunk_and_provider_errors() {
        let oldest = FetchCompletionRequest::new(0, 0).unwrap();
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::Success as u32, [0, 0], &[]),
                oldest,
            ),
            Ok(FetchCompletionResult::Empty)
        );
        let buffer = RawHandle::new(41, 3, HandleType::Buffer).unwrap();
        for (sequence, offset, outcome, bytes) in [
            (7, 0, 0, 480),
            (7, 480, 0, 480),
            (7, 960, (8u64 << 32) | 1, 320),
        ] {
            let request = FetchCompletionRequest::new(sequence, offset).unwrap();
            assert_eq!(
                FetchCompletionReply::decode(
                    &result(KernelStatus::Success as u32, [sequence, outcome], &[buffer]),
                    request,
                ),
                Ok(FetchCompletionResult::Ready {
                    sequence,
                    outcome_word: outcome,
                    buffer,
                    bytes,
                })
            );
        }
        let request = FetchCompletionRequest::new(7, 960).unwrap();
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::WouldBlock as u32, [0, 0], &[]),
                request,
            ),
            Ok(FetchCompletionResult::ProviderError(KernelStatus::WouldBlock))
        );
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::Success as u32, [8, 0], &[buffer]),
                request,
            ),
            Err(CompletionReplyError::WrongSequence)
        );
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::Success as u32, [7, (8u64 << 32) | 2], &[buffer]),
                request,
            ),
            Err(CompletionReplyError::WrongOutcome)
        );
        let process = RawHandle::new(41, 3, HandleType::Process).unwrap();
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::Success as u32, [7, 0], &[process]),
                request,
            ),
            Err(CompletionReplyError::WrongAttachment)
        );
        assert_eq!(
            FetchCompletionReply::decode(
                &result(KernelStatus::Success as u32, [0, 0], &[]),
                request,
            ),
            Err(CompletionReplyError::WrongSequence)
        );
    }

    #[test]
    fn confirm_reply_matches_exact_sequence_and_outcome_and_separates_errors() {
        let outcome = (24u64 << 32) | 1;
        let request = ConfirmCompletionRequest::new(8, outcome, [1, 2, 3, 4]).unwrap();
        let success = result(KernelStatus::Success as u32, [8, outcome], &[]);
        let reply = ConfirmCompletionReply::decode(&success, request).unwrap();
        assert_eq!((reply.sequence(), reply.outcome_word()), (8, outcome));
        assert_eq!(
            ConfirmCompletionReply::decode(
                &result(KernelStatus::Success as u32, [9, outcome], &[]),
                request,
            ),
            Err(CompletionReplyError::WrongSequence)
        );
        assert_eq!(
            ConfirmCompletionReply::decode(
                &result(KernelStatus::Success as u32, [8, 0], &[]),
                request,
            ),
            Err(CompletionReplyError::WrongOutcome)
        );
        assert_eq!(
            ConfirmCompletionReply::decode(
                &result(KernelStatus::OperationDenied as u32, [0, 0], &[]),
                request,
            ),
            Err(CompletionReplyError::ProviderStatus(KernelStatus::OperationDenied))
        );
        let mut transport = success;
        transport.transport_status = KernelStatus::DeadlineExceeded;
        transport.provider_status = 0;
        transport.inline_words = [0; 2];
        assert_eq!(
            ConfirmCompletionReply::decode(&transport, request),
            Err(CompletionReplyError::Transport(KernelStatus::DeadlineExceeded))
        );
    }

    #[test]
    fn completion_ack_word_has_raw_shape_then_full_generation_validation() {
        let word = (8u64 << 32) | 1;
        assert_eq!(
            decode_completion_ack_word(word, None),
            Ok(ProcessCompletionAckOutcome::HistoryReplaced { generation: 8 })
        );
        assert_eq!(
            decode_completion_ack_word(word, Some(7)),
            Ok(ProcessCompletionAckOutcome::HistoryReplaced { generation: 8 })
        );
        assert!(decode_completion_ack_word(word, Some(8)).is_err());
        assert!(decode_completion_ack_word(1, None).is_err());
        assert!(decode_completion_ack_word((8u64 << 32) | 2, None).is_err());
        let over_mask = (u64::from(RawHandle::GENERATION_MASK as u32 + 1) << 32) | 1;
        assert!(decode_completion_ack_word(over_mask, None).is_err());
    }

    #[test]
    fn fetch_move_descriptor_reuses_canonical_readonly_control_move() {
        let buffer = RawHandle::new(41, 3, HandleType::Buffer).unwrap();
        let deadline = AbsoluteDeadline::new(500, 9);
        let bytes = encode_completion_fetch_move_descriptor(buffer, deadline).unwrap();
        assert_eq!(bytes.len(), FETCH_COMPLETION_MOVE_DESCRIPTOR_BYTES);
        let header = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
        assert!(header.has_valid_fixed_fields());
        assert_eq!(
            (header.word_count, header.attachment_count, header.attachments_offset, header.total_bytes),
            (0, 1, 32, 72)
        );
        let attachment = HandleAttachment::from_le_bytes(bytes[32..].try_into().unwrap());
        assert!(attachment.is_well_formed());
        assert_eq!(attachment.handle, buffer);
        assert_eq!(attachment.rights, crate::namespace::RIGHT_READ);
        assert_eq!(attachment.deadline_ticks, deadline.ticks);
        assert_eq!(attachment.deadline_epoch, deadline.clock_epoch);
        assert_eq!(attachment.operation_budget_ceiling, 0);
        assert_eq!(attachment.transfer_mode, TransferMode::Move as u8);
        assert_eq!(attachment.delegation_depth, 0);
        assert!(encode_completion_fetch_move_descriptor(
            RawHandle::new(41, 3, HandleType::Process).unwrap(),
            deadline,
        )
        .is_none());
    }
}
