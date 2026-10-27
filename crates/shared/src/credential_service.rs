//! Credential enrollment and login share one consuming Secret input wire. Parsing bytes never
//! authenticates a password, caller, current source or a live SessionReference issuer.
use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};
use crate::{credential_record as record, identity_user_record as user};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5343_5245_4454, 1];
pub const INTERFACE_REVISION: u32 = 2;
pub const OPERATION_SET_ID: u64 = 0x534f_5343_5244_0002;
pub const ENROLL_FIRST: OperationId = OperationId(1);
pub const VERIFY_LOGIN: OperationId = OperationId(2);
pub const PROVIDER_SLOT: u32 = 7;
/// This deployment's first account receives the initial owner membership.
pub const INITIAL_OWNER_RIGHTS: crate::identity_membership::Rights =
    crate::identity_membership::Rights {
        admission: crate::identity_membership::admission::ENTER,
        membership: crate::identity_membership::membership::INSPECT
            | crate::identity_membership::membership::MANAGE,
        workspace: crate::identity_membership::workspace::MANAGE,
    };
pub const SECRET_PAGE_BYTES: usize = 4096;
pub const INPUT_HEADER_BYTES: usize = 24;
pub const MAX_INPUT_BYTES: usize = INPUT_HEADER_BYTES
    + user::MAX_LOGIN_NAME_BYTES
    + user::MAX_DISPLAY_NAME_BYTES
    + record::MAX_PASSWORD_BYTES;
pub const DESCRIPTOR_WORDS: u8 = 6;
pub const DESCRIPTOR_BYTES: usize = InvocationDescriptorHeader::BYTE_LEN
    + DESCRIPTOR_WORDS as usize * 8
    + HandleAttachment::BYTE_LEN;
const MAGIC: &[u8; 8] = b"SOSCIN01";

/// The checked ordinary Endpoint installs this exact Move/Consume rule.
pub const INVOCATION_RULES: [crate::invocation_policy::InvocationPolicyRuleProfile; 2] =
    [input_rule(ENROLL_FIRST), input_rule(VERIFY_LOGIN)];
const fn input_rule(
    operation: OperationId,
) -> crate::invocation_policy::InvocationPolicyRuleProfile {
    use crate::invocation_policy::*;
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(
        HandleType::Buffer,
        InvocationTransferModeSet::MOVE,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        1,
        0,
    );
    let budget = InvocationBudgetProfile::new(
        crate::system_boot::IDENTITY_CPU_TICKS,
        0,
        SECRET_PAGE_BYTES as u64,
        1,
    );
    InvocationPolicyRuleProfile {
        ordinary_phase: 0,
        operation,
        mode: crate::kernel_abi::InvokeMode::Start,
        call_kind: InvocationCallKind::Own,
        minimum_inline_words: 1,
        maximum_inline_words: 1,
        minimum_descriptor_words: DESCRIPTOR_WORDS,
        maximum_descriptor_words: DESCRIPTOR_WORDS,
        attachment_count: 1,
        attachments,
        decision: InvocationPolicyDecisionProfile {
            operation_units: 1,
            maximum_call_ticks: crate::system_boot::CREDENTIAL_CALL_DEADLINE_TICKS,
            reservation: budget,
            per_origin_outstanding_limit: 1,
            per_origin_budget_limit: budget,
            maximum_delegation_depth: 0,
            bulk_terminal_disposition: BulkTerminalDisposition::ConsumeOnAnyTerminal,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnrollFirst {
    pub creation_operation: [u8; 32],
    pub normal_workspace: u64,
    pub normal_generation: u32,
    pub payload_bytes: u64,
    pub secret: RawHandle,
}
impl EnrollFirst {
    pub fn is_canonical(self) -> bool {
        self.creation_operation != [0; 32]
            && self.normal_workspace != 0
            && self.normal_generation != 0
            && self.payload_bytes > INPUT_HEADER_BYTES as u64
            && self.payload_bytes <= MAX_INPUT_BYTES as u64
            && self
                .secret
                .decode()
                .is_some_and(|p| p.kind == HandleType::Buffer)
    }
    pub fn descriptor_words(self) -> [u64; DESCRIPTOR_WORDS as usize] {
        let mut words = [0; DESCRIPTOR_WORDS as usize];
        for (word, bytes) in words[..4]
            .iter_mut()
            .zip(self.creation_operation.chunks_exact(8))
        {
            *word = u64::from_le_bytes(bytes.try_into().unwrap());
        }
        words[4] = self.normal_workspace;
        words[5] = u64::from(self.normal_generation);
        words
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        Self::decode_for(e, ENROLL_FIRST)
    }
    fn decode_for(e: ReceivedInvocationEnvelope, operation: OperationId) -> Result<Self, Error> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != INTERFACE_REVISION
            || e.operation != operation
            || e.inline_count != 1
            || e.inline_words[1] != 0
            || e.descriptor_word_count != DESCRIPTOR_WORDS
            || e.attachment_count != 1
            || e.descriptor_words[5] > u32::MAX as u64
        {
            return Err(Error::Shape);
        }
        let mut operation = [0; 32];
        for (bytes, word) in operation.chunks_exact_mut(8).zip(&e.descriptor_words[..4]) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        let request = Self {
            creation_operation: operation,
            normal_workspace: e.descriptor_words[4],
            normal_generation: e.descriptor_words[5] as u32,
            payload_bytes: e.inline_words[0],
            secret: e.attachments[0],
        };
        request
            .is_canonical()
            .then_some(request)
            .ok_or(Error::Shape)
    }
    /// Move is mandatory. The deployment must independently seal SystemSecret WriteTransferred
    /// and ConsumeOnAnyTerminal; encoding an attachment cannot establish that policy.
    pub fn encode_descriptor(self, end: AbsoluteDeadline) -> Result<[u8; DESCRIPTOR_BYTES], Error> {
        if !self.is_canonical() || !end.is_well_formed() || end.clock_epoch == 0 {
            return Err(Error::Shape);
        }
        let after_words = InvocationDescriptorHeader::BYTE_LEN + DESCRIPTOR_WORDS as usize * 8;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: DESCRIPTOR_WORDS as u16,
            attachment_count: 1,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: after_words as u32,
            total_bytes: DESCRIPTOR_BYTES as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0; DESCRIPTOR_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (out, word) in bytes[InvocationDescriptorHeader::BYTE_LEN..after_words]
            .chunks_exact_mut(8)
            .zip(self.descriptor_words())
        {
            out.copy_from_slice(&word.to_le_bytes());
        }
        bytes[after_words..].copy_from_slice(
            &HandleAttachment {
                handle: self.secret,
                rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                deadline_ticks: end.ticks,
                operation_budget_ceiling: 1,
                deadline_epoch: end.clock_epoch,
                transfer_mode: TransferMode::Move as u8,
                delegation_depth: 0,
                reserved: 0,
            }
            .to_le_bytes(),
        );
        Ok(bytes)
    }
}

/// Both operations share one exact input/Move wire. The operation id is interpreted by its
/// unique owner; a Verify operation can never be used to resume enrollment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    EnrollFirst(EnrollFirst),
    VerifyLogin(EnrollFirst),
}
impl Request {
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        match e.operation {
            ENROLL_FIRST => EnrollFirst::decode_for(e, ENROLL_FIRST).map(Self::EnrollFirst),
            VERIFY_LOGIN => EnrollFirst::decode_for(e, VERIFY_LOGIN).map(Self::VerifyLogin),
            _ => Err(Error::Shape),
        }
    }
    pub fn input(self) -> EnrollFirst {
        match self {
            Self::EnrollFirst(x) | Self::VerifyLogin(x) => x,
        }
    }
    pub fn operation(self) -> OperationId {
        match self {
            Self::EnrollFirst(_) => ENROLL_FIRST,
            Self::VerifyLogin(_) => VERIFY_LOGIN,
        }
    }
}

pub const SESSION_CLAIM_WORDS: usize = 10;
pub const LOCAL_PASSWORD: u64 = 1;
/// This separate object interface carries only authentication facts. It grants no shell/Enter.
pub const SESSION_INTERFACE_ID: [u64; 2] = [0x534f_5353_4553_534e, 1];
pub const SESSION_READ_USE: u64 = 1;
/// Immutable public facts carried by the actual ServiceReference. Parsing does not authenticate
/// an issuer or seat. Full ReceivedOrigin remains in Credential's sole runtime slot. Current
/// minimal authentication_epoch is exactly CredentialGeneration, never a guessed constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionClaims {
    pub user_id: u64,
    pub credential_id: u64,
    pub credential_generation: u64,
    pub normal_workspace: u64,
    pub normal_generation: u32,
    pub clock_epoch: u32,
    pub issued_at_ticks: u64,
    pub expires_ticks: u64,
    pub seat_process_slot: u32,
    pub seat_process_generation: u32,
}
impl SessionClaims {
    pub fn to_words(self) -> [u64; SESSION_CLAIM_WORDS] {
        [
            self.user_id,
            self.credential_id,
            self.credential_generation,
            self.normal_workspace,
            u64::from(self.normal_generation) | (u64::from(self.clock_epoch) << 32),
            self.issued_at_ticks,
            self.expires_ticks,
            u64::from(self.seat_process_slot) | (u64::from(self.seat_process_generation) << 32),
            LOCAL_PASSWORD,
            0,
        ]
    }
    pub fn from_words(w: [u64; SESSION_CLAIM_WORDS]) -> Option<Self> {
        let value = Self {
            user_id: w[0],
            credential_id: w[1],
            credential_generation: w[2],
            normal_workspace: w[3],
            normal_generation: w[4] as u32,
            clock_epoch: (w[4] >> 32) as u32,
            issued_at_ticks: w[5],
            expires_ticks: w[6],
            seat_process_slot: w[7] as u32,
            seat_process_generation: (w[7] >> 32) as u32,
        };
        (value.user_id != 0
            && value.credential_id != 0
            && value.credential_generation != 0
            && value.normal_workspace != 0
            && value.normal_generation != 0
            && value.clock_epoch != 0
            && value.expires_ticks > value.issued_at_ticks
            && value.seat_process_generation != 0
            && w[8] == LOCAL_PASSWORD
            && w[9] == 0)
            .then_some(value)
    }
    pub fn authentication_epoch(self) -> u64 {
        self.credential_generation
    }
}

/// This borrowed view may contain a password. It deliberately has no Debug/Copy/Clone.
/// Keep it within a no-trap local scope; persistent records never contain these bytes.
pub struct Input<'a> {
    pub login_name: &'a str,
    pub display_name: Option<&'a str>,
    pub password: &'a str,
}
impl<'a> Input<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < INPUT_HEADER_BYTES
            || bytes.len() > MAX_INPUT_BYTES
            || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (INPUT_HEADER_BYTES as u16).to_le_bytes()
            || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize != bytes.len()
            || bytes[22..24] != [0; 2]
        {
            return Err(Error::Input);
        }
        let login = u16::from_le_bytes(bytes[16..18].try_into().unwrap()) as usize;
        let display = u16::from_le_bytes(bytes[18..20].try_into().unwrap()) as usize;
        let password = u16::from_le_bytes(bytes[20..22].try_into().unwrap()) as usize;
        if login == 0
            || login > user::MAX_LOGIN_NAME_BYTES
            || display > user::MAX_DISPLAY_NAME_BYTES
            || password > record::MAX_PASSWORD_BYTES
            || INPUT_HEADER_BYTES + login + display + password != bytes.len()
        {
            return Err(Error::Input);
        }
        let login_end = INPUT_HEADER_BYTES + login;
        let display_end = login_end + display;
        let input = Self {
            login_name: core::str::from_utf8(&bytes[INPUT_HEADER_BYTES..login_end])
                .map_err(|_| Error::Input)?,
            display_name: if display == 0 {
                None
            } else {
                Some(
                    core::str::from_utf8(&bytes[login_end..display_end])
                        .map_err(|_| Error::Input)?,
                )
            },
            password: core::str::from_utf8(&bytes[display_end..]).map_err(|_| Error::Input)?,
        };
        Ok(input)
    }
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        let display = self.display_name.unwrap_or("");
        if self.login_name.is_empty()
            || self.login_name.len() > user::MAX_LOGIN_NAME_BYTES
            || self.display_name.is_some_and(str::is_empty)
            || display.len() > user::MAX_DISPLAY_NAME_BYTES
            || self.password.len() > record::MAX_PASSWORD_BYTES
        {
            return Err(Error::Input);
        }
        let length =
            INPUT_HEADER_BYTES + self.login_name.len() + display.len() + self.password.len();
        let out = output.get_mut(..length).ok_or(Error::Output)?;
        out.fill(0);
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&1u16.to_le_bytes());
        out[10..12].copy_from_slice(&(INPUT_HEADER_BYTES as u16).to_le_bytes());
        out[12..16].copy_from_slice(&(length as u32).to_le_bytes());
        out[16..18].copy_from_slice(&(self.login_name.len() as u16).to_le_bytes());
        out[18..20].copy_from_slice(&(display.len() as u16).to_le_bytes());
        out[20..22].copy_from_slice(&(self.password.len() as u16).to_le_bytes());
        let login_end = INPUT_HEADER_BYTES + self.login_name.len();
        let display_end = login_end + display.len();
        out[INPUT_HEADER_BYTES..login_end].copy_from_slice(self.login_name.as_bytes());
        out[login_end..display_end].copy_from_slice(display.as_bytes());
        out[display_end..].copy_from_slice(self.password.as_bytes());
        Ok(length)
    }
    /// The machine supplies the complete immutable newline-delimited UTF-8 blocklist. Compare
    /// complete password bytes, without trimming, normalization or network lookup. An absent or
    /// malformed list cannot satisfy enrollment policy. Identity owns the name grammar.
    pub fn check_new_password(&self, blocklist: &[u8]) -> Result<(), Error> {
        let list = core::str::from_utf8(blocklist).map_err(|_| Error::PolicyUnavailable)?;
        if !list.split('\n').any(|entry| !entry.is_empty()) {
            return Err(Error::PolicyUnavailable);
        }
        if self.password.chars().count() < record::MIN_PASSWORD_CHARS
            || list.split('\n').any(|entry| entry == self.password)
        {
            return Err(Error::Input);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Shape,
    Input,
    Output,
    PolicyUnavailable,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    Rejected = 3,
    Unavailable = 4,
    ResourceExhausted = 5,
}

/// Successful words are the exact durably Active UserId/CredentialGeneration. No password,
/// salt, verifier or session is exported; successful derivation alone cannot create this reply.
pub fn decode_reply(envelope: InvocationResultEnvelope) -> Result<(Status, [u64; 2]), Error> {
    if !envelope.is_well_formed()
        || envelope.result_attachment_count != 0
        || envelope.delivered_attachment_count != 0
    {
        return Err(Error::Shape);
    }
    if envelope.transport_status != KernelStatus::Success {
        return Err(Error::Transport(envelope.transport_status));
    }
    if envelope.delivery_status != KernelStatus::Success {
        return Err(Error::Delivery(envelope.delivery_status));
    }
    let status = match envelope.provider_status {
        0 => Status::Success,
        1 => Status::InvalidRequest,
        2 => Status::NotAuthorized,
        3 => Status::Rejected,
        4 => Status::Unavailable,
        5 => Status::ResourceExhausted,
        _ => return Err(Error::Shape),
    };
    if (status == Status::Success
        && (envelope.inline_words[0] == 0 || envelope.inline_words[1] == 0))
        || (status != Status::Success && envelope.inline_words != [0; 2])
    {
        return Err(Error::Shape);
    }
    Ok((status, envelope.inline_words))
}

/// A successful Verify reply must contain one actual typed reference; claims are read through
/// authenticated kernel Resolve against the deployment's immutable Credential issuer source.
pub fn decode_verify_reply(
    e: InvocationResultEnvelope,
) -> Result<(Status, Option<RawHandle>), Error> {
    if !e.is_well_formed() {
        return Err(Error::Shape);
    }
    if e.transport_status != KernelStatus::Success {
        return Err(Error::Transport(e.transport_status));
    }
    if e.delivery_status != KernelStatus::Success {
        return Err(Error::Delivery(e.delivery_status));
    }
    let status = match e.provider_status {
        0 => Status::Success,
        1 => Status::InvalidRequest,
        2 => Status::NotAuthorized,
        3 => Status::Rejected,
        4 => Status::Unavailable,
        5 => Status::ResourceExhausted,
        _ => return Err(Error::Shape),
    };
    if e.inline_words != [0; 2] {
        return Err(Error::Shape);
    }
    let handle = if status == Status::Success {
        if e.result_attachment_count != 1
            || e.delivered_attachment_count != 1
            || !e.attachments[0]
                .decode()
                .is_some_and(|p| p.kind == HandleType::ServiceReference)
        {
            return Err(Error::Shape);
        }
        Some(e.attachments[0])
    } else {
        if e.result_attachment_count != 0 || e.delivered_attachment_count != 0 {
            return Err(Error::Shape);
        }
        None
    };
    Ok((status, handle))
}

pub fn encode_interface(output: &mut [u8]) -> Result<usize, crate::interface_contract::Error> {
    use crate::interface_contract::{OperationContract, Semantics};
    use crate::invocation_policy::{
        BulkTerminalDisposition, InvocationAttachmentPolicyProfile as Attachment,
        InvocationCallKind, InvocationPolicyRuleProfile, InvocationTransferModeSet,
    };
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = Attachment::new(
        HandleType::Buffer,
        InvocationTransferModeSet::MOVE,
        BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        1,
        0,
    );
    let operation = OperationContract {
        operation: ENROLL_FIRST,
        semantics: Semantics::Invoke,
        call_kind: InvocationCallKind::Own,
        bulk_terminal: BulkTerminalDisposition::ConsumeOnAnyTerminal,
        request_inline: [1, 1],
        request_descriptor: [DESCRIPTOR_WORDS, DESCRIPTOR_WORDS],
        request_attachment_count: 1,
        reply_inline: [2, 2],
        reply_attachment_count: [0, 0],
        request_attachments: attachments,
        reply_attachments: InvocationPolicyRuleProfile::empty_attachments(),
    };
    let protocol = [
        "Request: inline word0 is exact input length; descriptor carries creation operation and exact normal workspace/generation; one moved Secret Buffer.\n",
        "Reply: two inline words are durable Active UserId and CredentialGeneration on success, otherwise zero; no attachments.\n",
        "Errors: typed status; transport and delivery errors are independent.\n",
        "Units: one first enrollment; UTF-8 password up to1024 bytes and at least15 scalars; machine blocklist required.\n",
        "Deadline: authenticated finite absolute deadline in current ClockEpoch.\n",
        "Cancel: consume source and provider Secret mappings and scrub backing on every terminal.\n",
        "Replay: creation operation selects original durable enrollment; never create a second identity after unknown commit.\n",
        "Stream: one KDF; no queue retains password plaintext.\n",
        "Rights: Endpoint INVOKE; Buffer Move READ|WRITE, budget1, depth0; machine seals SystemSecret WriteTransferred.\n",
        "Audit: status and operation metadata only; exclude input, salt and verifier.\n",
    ];
    let mut verify = operation;
    verify.operation = VERIFY_LOGIN;
    verify.reply_attachment_count = [0, 1];
    verify.reply_attachments[0] = Attachment::new(
        HandleType::ServiceReference,
        InvocationTransferModeSet::DELEGATE_EXACT,
        SESSION_READ_USE,
        1,
        0,
    );
    let verify_protocol = [
        "Request: the same operation/normal tuple and moved Secret input; UTF-8 login/password, display absent.\n",
        "Reply: zero inline words; only a newly live authenticated success carries one delegated Session1 reference.\n",
        "Errors: missing name and wrong password share Rejected; transport/delivery remain independent.\n",
        "Units: persist the original attempt charge before the fixed profile KDF, including NoAccount dummy work.\n",
        "Deadline: current protected Clock ticks/epoch/frequency; session lifetime1800 seconds cannot exceed issuer authority.\n",
        "Cancel: source is consumed; pending attempts remain charged and unknown commits recover through the original Head.\n",
        "Replay: persistent Success never recreates a session; a new live password comparison is required.\n",
        "Stream: the same serial KDF and one runtime session slot; replacement revokes the old reference.\n",
        "Rights: Secret Buffer Move RW; reply DelegateExact Session1 READ_USE, budget1, no further delegation; issuer retains revoke.\n",
        "Audit: status and operation metadata; never input, salt, verifier or bearer reference bytes.\n",
    ];
    crate::interface_contract::encode(
        INTERFACE_ID,
        INTERFACE_REVISION,
        &[(operation, protocol), (verify, verify_protocol)],
        output,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enrollment_wire_requires_consuming_move_and_exact_unicode_password_policy() {
        let request = EnrollFirst {
            creation_operation: [3; 32],
            normal_workspace: 6,
            normal_generation: 9,
            payload_bytes: 80,
            secret: RawHandle::new(11, 1, HandleType::Buffer).unwrap(),
        };
        let descriptor = request
            .encode_descriptor(AbsoluteDeadline::new(1000, 1))
            .unwrap();
        let attachment = HandleAttachment::from_le_bytes(
            descriptor[DESCRIPTOR_BYTES - HandleAttachment::BYTE_LEN..]
                .try_into()
                .unwrap(),
        );
        assert_eq!(attachment.transfer_mode, TransferMode::Move as u8);
        assert_eq!(attachment.rights, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE);
        assert_eq!(attachment.operation_budget_ceiling, 1);
        let mut contract = [0; 4096];
        let length = encode_interface(&mut contract).unwrap();
        let contract =
            crate::interface_contract::InterfaceContract::parse(&contract[..length]).unwrap();
        assert_eq!(contract.operation_count(), 2);
        let operation = contract.operation(0).unwrap();
        assert_eq!(
            operation.bulk_terminal,
            crate::invocation_policy::BulkTerminalDisposition::ConsumeOnAnyTerminal
        );
        assert_eq!(
            operation.request_attachments[0].transfer_modes,
            crate::invocation_policy::InvocationTransferModeSet::MOVE
        );
        let mut bytes = [0; MAX_INPUT_BYTES];
        let short = Input {
            login_name: "member",
            display_name: None,
            password: "密密密密密密密密密密密密密密",
        };
        let n = short.encode(&mut bytes).unwrap();
        assert_eq!(
            Input::parse(&bytes[..n])
                .unwrap()
                .check_new_password(b"a blocked password\n"),
            Err(Error::Input)
        );
        let input = Input {
            login_name: "member",
            display_name: Some("Member"),
            password: " 密密密密密密密密密密密密密密 ",
        };
        let n = input.encode(&mut bytes).unwrap();
        let input = Input::parse(&bytes[..n]).unwrap();
        assert_eq!(input.check_new_password(b"a blocked password\n"), Ok(()));
        assert_eq!(
            input.check_new_password(input.password.as_bytes()),
            Err(Error::Input)
        );
        assert_eq!(input.check_new_password(b""), Err(Error::PolicyUnavailable));
        bytes[n - 1] = 0xff;
        assert!(matches!(Input::parse(&bytes[..n]), Err(Error::Input)));
    }
}
