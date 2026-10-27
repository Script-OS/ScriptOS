//! Identity recovery, first creation, authentication lookup and one-seat admission IPC.
//! Bytes never authenticate an Endpoint or prove Head reachability; live owner authority and
//! successful transfer custody are checked at the actual provider/consumer boundaries.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5349_4445_4e54, 1];
pub const INTERFACE_REVISION: u32 = 4;
pub const OPERATION_SET_ID: u64 = 0x534f_5349_4445_0004;
pub const DESCRIBE_RECOVERY: OperationId = OperationId(1);
pub const RESOLVE_CREATION: OperationId = OperationId(2);
pub const OBSERVATION_HEADER_BYTES: usize = 104;
pub const MAX_OBSERVATION_BYTES: usize = OBSERVATION_HEADER_BYTES
    + crate::identity_creation::BYTES
    + crate::identity_user_record::MAX_BYTES
    + crate::identity_membership::BYTES;
pub const MAX_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 7 * 8 + HandleAttachment::BYTE_LEN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    DescribeRecovery,
    /// An immutable original creation event, not a request for arbitrary raw object access.
    ResolveCreation {
        event: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub query: Query,
    pub buffer_offset: u64,
    pub buffer: RawHandle,
}

impl Request {
    pub const fn operation(self) -> OperationId {
        match self.query {
            Query::DescribeRecovery => DESCRIBE_RECOVERY,
            Query::ResolveCreation { .. } => RESOLVE_CREATION,
        }
    }
    /// Required writable window. Resolve reserves the maximum even for a shorter actual record.
    pub const fn window_bytes(self) -> u64 {
        match self.query {
            Query::DescribeRecovery => OBSERVATION_HEADER_BYTES as u64,
            Query::ResolveCreation { .. } => MAX_OBSERVATION_BYTES as u64,
        }
    }
    pub fn is_canonical(self) -> bool {
        self.buffer
            .decode()
            .is_some_and(|p| p.kind == HandleType::Buffer)
            && self
                .buffer_offset
                .checked_add(self.window_bytes())
                .is_some()
            && match self.query {
                Query::DescribeRecovery => true,
                Query::ResolveCreation { event } => event != [0; 32],
            }
    }
    pub const fn descriptor_word_count(self) -> u8 {
        match self.query {
            Query::DescribeRecovery => 1,
            Query::ResolveCreation { .. } => 5,
        }
    }
    pub fn descriptor_words(self) -> [u64; 5] {
        let mut words = [0; 5];
        words[0] = self.buffer_offset;
        if let Query::ResolveCreation { event } = self.query {
            for (word, bytes) in words[1..].iter_mut().zip(event.chunks_exact(8)) {
                *word = u64::from_le_bytes(bytes.try_into().unwrap());
            }
        }
        words
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != INTERFACE_REVISION
            || e.inline_count != 0
            || e.attachment_count != 1
        {
            return Err(Error::Shape);
        }
        let query = match e.operation {
            DESCRIBE_RECOVERY if e.descriptor_word_count == 1 => Query::DescribeRecovery,
            RESOLVE_CREATION if e.descriptor_word_count == 5 => {
                let mut event = [0; 32];
                for (bytes, word) in event.chunks_exact_mut(8).zip(&e.descriptor_words[1..5]) {
                    bytes.copy_from_slice(&word.to_le_bytes());
                }
                Query::ResolveCreation { event }
            }
            DESCRIBE_RECOVERY | RESOLVE_CREATION => return Err(Error::Shape),
            _ => return Err(Error::Operation),
        };
        let request = Self {
            query,
            buffer_offset: e.descriptor_words[0],
            buffer: e.attachments[0],
        };
        if !request.is_canonical() {
            return Err(Error::Shape);
        }
        Ok(request)
    }
    /// Handle Borrow is the attachment mechanism; the machine bulk policy must separately bind
    /// WriteTransferred, Ordinary class, exact window and one operation to this call.
    pub fn encode_descriptor(
        self,
        deadline: AbsoluteDeadline,
        output: &mut [u8],
    ) -> Result<usize, Error> {
        if !self.is_canonical() { return Err(Error::Shape); }
        encode_buffer_descriptor(self.buffer, &self.descriptor_words()[..self.descriptor_word_count() as usize],
            1, deadline, output)

    }
}

fn encode_buffer_descriptor(buffer: RawHandle, words: &[u64], budget: u64,
    deadline: AbsoluteDeadline, output: &mut [u8]) -> Result<usize, Error> {
    if !deadline.is_well_formed() || deadline.clock_epoch == 0 { return Err(Error::Shape); }
    let after_words = InvocationDescriptorHeader::BYTE_LEN + words.len() * 8;
    let total = after_words + HandleAttachment::BYTE_LEN;
    let out = output.get_mut(..total).ok_or(Error::Output)?;
    let header = InvocationDescriptorHeader { abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16, flags: 0,
        word_count: words.len() as u16, attachment_count: 1,
        words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        attachments_offset: after_words as u32, total_bytes: total as u32,
        context_handle_low: 0, context_handle_high: 0 };
    out[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    for (bytes, word) in out[InvocationDescriptorHeader::BYTE_LEN..after_words].chunks_exact_mut(8).zip(words) {
        bytes.copy_from_slice(&word.to_le_bytes());
    }
    out[after_words..].copy_from_slice(&HandleAttachment { handle: buffer,
        rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, deadline_ticks: deadline.ticks,
        operation_budget_ceiling: budget, deadline_epoch: deadline.clock_epoch,
        transfer_mode: TransferMode::Borrow as u8, delegation_depth: 0, reserved: 0 }.to_le_bytes());
    Ok(total)
}

pub const PREPARE_FIRST: OperationId = OperationId(3);
pub const COMMIT_FIRST: OperationId = OperationId(4);
pub const RESOLVE_OPERATION: OperationId = OperationId(5);
pub const RESOLVE_FOR_AUTHENTICATION: OperationId = OperationId(6);

/// Narrow Credential-only name lookup. The original Ordinary owner page contains the exact
/// UTF-8 name on entry and the public recovered observation on return. No password crosses here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthenticationRequest {
    pub buffer_offset: u64,
    pub login_bytes: u64,
    pub buffer: RawHandle,
}
impl AuthenticationRequest {
    pub fn is_canonical(self) -> bool {
        self.buffer.decode().is_some_and(|p| p.kind == HandleType::Buffer)
            && (1..=crate::identity_user_record::MAX_LOGIN_NAME_BYTES as u64).contains(&self.login_bytes)
            && self.buffer_offset.checked_add(MAX_OBSERVATION_BYTES as u64).is_some()
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        if !e.is_well_formed() || !e.expects_reply || e.delegated || e.origin != e.current_sender
            || e.interface_revision != INTERFACE_REVISION || e.operation != RESOLVE_FOR_AUTHENTICATION
            || e.inline_count != 0 || e.descriptor_word_count != 2 || e.attachment_count != 1 {
            return Err(Error::Shape);
        }
        let request = Self { buffer_offset: e.descriptor_words[0], login_bytes: e.descriptor_words[1], buffer: e.attachments[0] };
        request.is_canonical().then_some(request).ok_or(Error::Shape)
    }
    pub fn encode_descriptor(self, end: AbsoluteDeadline, output: &mut [u8]) -> Result<usize, Error> {
        if !self.is_canonical() { return Err(Error::Shape); }
        encode_buffer_descriptor(self.buffer, &[self.buffer_offset, self.login_bytes], 1, end, output)
    }
    pub fn decode_reply(self, e: InvocationResultEnvelope) -> Result<Reply, Error> {
        if !self.is_canonical() { return Err(Error::Shape); }
        let (status, bytes) = decode_reply_fields(e)?;
        if status == Status::Success {
            if bytes <= (OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES
                + crate::identity_user_record::HEADER_BYTES) as u64 || bytes > MAX_OBSERVATION_BYTES as u64 { return Err(Error::Shape); }
        } else if bytes != 0 { return Err(Error::Shape); }
        Ok(Reply { status, bytes })
    }
    #[cfg(feature = "raw-store-format")]
    pub fn parse_observation<'a>(self, expected_store: [u8; 32], login: &str, bytes: &'a [u8]) -> Result<Observation<'a>, Error> {
        if !self.is_canonical() || login.len() as u64 != self.login_bytes
            || bytes.len() < OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES { return Err(Error::Shape); }
        let event = crate::raw_store::raw_store_object_id(&bytes[OBSERVATION_HEADER_BYTES..OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES]);
        let observation = Observation::parse(Request { query: Query::ResolveCreation { event },
            buffer_offset: self.buffer_offset, buffer: self.buffer }, expected_store, bytes)?;
        let entry = observation.entry.as_ref().ok_or(Error::Observation)?;
        if entry.record().input().phase != crate::identity_creation::Phase::Created
            || entry.user().input().state != crate::identity_user_record::UserState::Active
            || entry.user().input().login_name != login { return Err(Error::Binding); }
        Ok(observation)
    }
}
pub const FIRST_INPUT_HEADER_BYTES: usize = 80;
pub const MAX_FIRST_INPUT_BYTES: usize = FIRST_INPUT_HEADER_BYTES
    + crate::identity_user_record::MAX_LOGIN_NAME_BYTES + crate::identity_user_record::MAX_DISPLAY_NAME_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreationOperation {
    PrepareFirst { operation: [u8; 32], input_bytes: u64 },
    CommitFirst { prepare_event: [u8; 32], credential_id: u64, credential_generation: u64 },
    ResolveOperation { operation: [u8; 32] },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreationRequest { pub creation: CreationOperation, pub buffer_offset: u64, pub buffer: RawHandle }
impl CreationRequest {
    pub const fn operation(self) -> OperationId { match self.creation {
        CreationOperation::PrepareFirst { .. } => PREPARE_FIRST,
        CreationOperation::CommitFirst { .. } => COMMIT_FIRST,
        CreationOperation::ResolveOperation { .. } => RESOLVE_OPERATION,
    } }
    pub const fn descriptor_word_count(self) -> u8 { match self.creation {
        CreationOperation::PrepareFirst { .. } => 6,
        CreationOperation::CommitFirst { .. } => 7,
        CreationOperation::ResolveOperation { .. } => 5,
    } }
    pub const fn buffer_budget(self) -> u64 { if matches!(self.creation, CreationOperation::PrepareFirst {..}) { 2 } else { 1 } }
    pub fn is_canonical(self) -> bool {
        self.buffer.decode().is_some_and(|p| p.kind == HandleType::Buffer)
            && self.buffer_offset.checked_add(MAX_OBSERVATION_BYTES as u64).is_some()
            && match self.creation {
                CreationOperation::PrepareFirst { operation, input_bytes } => operation != [0; 32]
                    && input_bytes > FIRST_INPUT_HEADER_BYTES as u64 && input_bytes <= MAX_FIRST_INPUT_BYTES as u64,
                CreationOperation::CommitFirst { prepare_event, credential_id, credential_generation } =>
                    prepare_event != [0; 32] && credential_id != 0 && credential_generation != 0,
                CreationOperation::ResolveOperation { operation } => operation != [0; 32],
            }
    }
    pub fn descriptor_words(self) -> [u64; 7] {
        let mut words = [0; 7]; words[0] = self.buffer_offset;
        let id = match self.creation {
            CreationOperation::PrepareFirst { operation, input_bytes } => { words[5] = input_bytes; operation },
            CreationOperation::CommitFirst { prepare_event, credential_id, credential_generation } => {
                words[5] = credential_id; words[6] = credential_generation; prepare_event },
            CreationOperation::ResolveOperation { operation } => operation,
        };
        for (word, bytes) in words[1..5].iter_mut().zip(id.chunks_exact(8)) { *word = u64::from_le_bytes(bytes.try_into().unwrap()); }
        words
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, Error> {
        if !e.is_well_formed() || !e.expects_reply || e.delegated || e.origin != e.current_sender
            || e.interface_revision != INTERFACE_REVISION || e.inline_count != 0 || e.attachment_count != 1 { return Err(Error::Shape); }
        let mut id = [0; 32];
        for (bytes, word) in id.chunks_exact_mut(8).zip(&e.descriptor_words[1..5]) { bytes.copy_from_slice(&word.to_le_bytes()); }
        let creation = match e.operation {
            PREPARE_FIRST if e.descriptor_word_count == 6 => CreationOperation::PrepareFirst { operation: id, input_bytes: e.descriptor_words[5] },
            COMMIT_FIRST if e.descriptor_word_count == 7 => CreationOperation::CommitFirst { prepare_event: id, credential_id: e.descriptor_words[5], credential_generation: e.descriptor_words[6] },
            RESOLVE_OPERATION if e.descriptor_word_count == 5 => CreationOperation::ResolveOperation { operation: id },
            _ => return Err(Error::Operation),
        };
        let request = Self { creation, buffer_offset: e.descriptor_words[0], buffer: e.attachments[0] };
        request.is_canonical().then_some(request).ok_or(Error::Shape)
    }
    pub fn encode_descriptor(self, deadline: AbsoluteDeadline, output: &mut [u8]) -> Result<usize, Error> {
        if !self.is_canonical() { return Err(Error::Shape); }
        encode_buffer_descriptor(self.buffer, &self.descriptor_words()[..self.descriptor_word_count() as usize], self.buffer_budget(), deadline, output)
    }
}

/// Metadata endorsed by the currently authorized Credential provider after its real seat call.
/// The serialized historical origin is not an independent token or grant. No normal tuple is
/// accepted from this body; the Identity owner receives that tuple from trusted configuration.
pub struct FirstCreationInput<'a> {
    pub origin: crate::kernel_abi::ReceivedCallerIdentity,
    pub login_name: &'a str,
    pub display_name: Option<&'a str>,
}
impl<'a> FirstCreationInput<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() <= FIRST_INPUT_HEADER_BYTES || bytes.len() > MAX_FIRST_INPUT_BYTES
            || &bytes[..8] != b"SOSIIN02" || bytes[8..10] != 2u16.to_le_bytes()
            || bytes[10..12] != (FIRST_INPUT_HEADER_BYTES as u16).to_le_bytes()
            || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize != bytes.len()
            || bytes[76..80] != [0; 4] { return Err(Error::Shape); }
        let login = u16::from_le_bytes(bytes[72..74].try_into().unwrap()) as usize;
        let display = u16::from_le_bytes(bytes[74..76].try_into().unwrap()) as usize;
        if login == 0 || login > crate::identity_user_record::MAX_LOGIN_NAME_BYTES
            || display > crate::identity_user_record::MAX_DISPLAY_NAME_BYTES
            || FIRST_INPUT_HEADER_BYTES + login + display != bytes.len() { return Err(Error::Shape); }
        let input = Self { origin: crate::kernel_abi::ReceivedCallerIdentity::from_le_bytes(bytes[16..72].try_into().unwrap()).ok_or(Error::Shape)?,
            login_name: core::str::from_utf8(&bytes[FIRST_INPUT_HEADER_BYTES..FIRST_INPUT_HEADER_BYTES+login]).map_err(|_| Error::Shape)?,
            display_name: if display == 0 { None } else { Some(core::str::from_utf8(&bytes[FIRST_INPUT_HEADER_BYTES+login..]).map_err(|_| Error::Shape)?) } };
        input.check()?; Ok(input)
    }
    fn check(&self) -> Result<(), Error> {
        if self.origin.subject_kind != crate::kernel_abi::ReceivedSubjectKind::System
            || self.origin.issuer_kind != crate::kernel_abi::ReceivedIssuerKind::Assembler
            || !self.origin.is_well_formed() || self.login_name.is_empty()
            || self.login_name.len() > crate::identity_user_record::MAX_LOGIN_NAME_BYTES
            || self.display_name.is_some_and(|s| s.is_empty() || s.len() > crate::identity_user_record::MAX_DISPLAY_NAME_BYTES) { return Err(Error::Shape); }
        Ok(())
    }
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.check()?;
        let display = self.display_name.unwrap_or("");
        let total = FIRST_INPUT_HEADER_BYTES + self.login_name.len() + display.len();
        let out = output.get_mut(..total).ok_or(Error::Output)?; out.fill(0);
        out[..8].copy_from_slice(b"SOSIIN02"); out[8..10].copy_from_slice(&2u16.to_le_bytes());
        out[10..12].copy_from_slice(&(FIRST_INPUT_HEADER_BYTES as u16).to_le_bytes()); out[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        out[16..72].copy_from_slice(&self.origin.to_le_bytes());
        out[72..74].copy_from_slice(&(self.login_name.len() as u16).to_le_bytes()); out[74..76].copy_from_slice(&(display.len() as u16).to_le_bytes());
        let end = FIRST_INPUT_HEADER_BYTES + self.login_name.len();
        out[FIRST_INPUT_HEADER_BYTES..end].copy_from_slice(self.login_name.as_bytes()); out[end..].copy_from_slice(display.as_bytes());
        Ok(total)
    }
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    NotFound = 3,
    ResourceExhausted = 4,
    Unavailable = 5,
    Conflict = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Shape,
    Operation,
    Output,
    Observation,
    Binding,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reply {
    status: Status,
    bytes: u64,
}
impl Reply {
    pub fn new(request: Request, status: Status, bytes: u64) -> Result<Self, Error> {
        if !request.is_canonical() {
            return Err(Error::Shape);
        }
        let valid = match status {
            Status::Success => match request.query {
                Query::DescribeRecovery => bytes == OBSERVATION_HEADER_BYTES as u64,
                Query::ResolveCreation { .. } => {
                    bytes
                        > (OBSERVATION_HEADER_BYTES
                            + crate::identity_creation::BYTES
                            + crate::identity_user_record::HEADER_BYTES)
                            as u64
                        && bytes <= MAX_OBSERVATION_BYTES as u64
                }
            },
            Status::NotFound => {
                bytes == 0 && matches!(request.query, Query::ResolveCreation { .. })
            }
            _ => bytes == 0,
        };
        if !valid {
            return Err(Error::Shape);
        }
        Ok(Self { status, bytes })
    }
    pub const fn status(self) -> Status {
        self.status
    }
    pub const fn inline_words(self) -> [u64; 2] {
        [self.bytes, 0]
    }
    pub fn decode(request: Request, e: InvocationResultEnvelope) -> Result<Self, Error> {
        let (status, bytes) = decode_reply_fields(e)?;
        Self::new(request, status, bytes)
    }
}

fn decode_reply_fields(e: InvocationResultEnvelope) -> Result<(Status, u64), Error> {
    if !e.is_well_formed() {
        return Err(Error::Shape);
    }
    if e.transport_status != KernelStatus::Success {
        return Err(Error::Transport(e.transport_status));
    }
    if e.delivery_status != KernelStatus::Success {
        return Err(Error::Delivery(e.delivery_status));
    }
    if e.result_attachment_count != 0
        || e.delivered_attachment_count != 0
        || e.inline_words[1] != 0
    {
        return Err(Error::Shape);
    }
    let status = match e.provider_status {
        0 => Status::Success,
        1 => Status::InvalidRequest,
        2 => Status::NotAuthorized,
        3 => Status::NotFound,
        4 => Status::ResourceExhausted,
        5 => Status::Unavailable,
        6 => Status::Conflict,
        _ => return Err(Error::Shape),
    };
    Ok((status, e.inline_words[0]))
}

/// The observation contains access-controlled Identity metadata only. Credential verifier references never
/// cross this interface. A valid observation is still a statement from an authenticated provider,
/// not a portable cryptographic proof of historical reachability or current account permissions.
#[cfg(feature = "raw-store-format")]
pub struct Observation<'a> {
    pub store_id: [u8; 32],
    pub head: Option<[u8; 32]>,
    pub sequence: u64,
    pub created_users: u64,
    pub entry: Option<crate::identity_creation::HistoryEntry<'a>>,
}

#[cfg(feature = "raw-store-format")]
impl<'a> Observation<'a> {
    fn validate(&self) -> Result<(), Error> {
        if self.store_id == [0; 32]
            || self.head == Some([0; 32])
            || self.head.is_none() != (self.sequence == 0)
            || self.created_users > self.sequence / 2
        {
            return Err(Error::Observation);
        }
        if let Some(entry) = &self.entry {
            let fields = entry.record().input();
            if fields.store_id != self.store_id
                || fields.sequence > self.sequence
                || (fields.sequence == self.sequence)
                    != (Some(entry.record().raw_object_id()) == self.head)
                || (fields.phase == crate::identity_creation::Phase::Created
                    && self.created_users == 0)
            {
                return Err(Error::Observation);
            }
        }
        Ok(())
    }
    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.validate()?;
        let user_bytes = self.entry.as_ref().map_or(0, |e| e.user().as_bytes().len());
        let member_bytes = self
            .entry
            .as_ref()
            .and_then(|e| e.membership())
            .map_or(0, |m| m.as_bytes().len());
        let total = OBSERVATION_HEADER_BYTES
            + self.entry.as_ref().map_or(0, |_| {
                crate::identity_creation::BYTES + user_bytes + member_bytes
            });
        let out = output.get_mut(..total).ok_or(Error::Output)?;
        out[..OBSERVATION_HEADER_BYTES].fill(0);
        out[..8].copy_from_slice(b"SOSIRO01");
        out[8..10].copy_from_slice(&1u16.to_le_bytes());
        out[10..12].copy_from_slice(&(OBSERVATION_HEADER_BYTES as u16).to_le_bytes());
        out[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        out[16..48].copy_from_slice(&self.store_id);
        out[48..80].copy_from_slice(&self.head.unwrap_or([0; 32]));
        out[80..88].copy_from_slice(&self.sequence.to_le_bytes());
        out[88..96].copy_from_slice(&self.created_users.to_le_bytes());
        out[96..100].copy_from_slice(&(user_bytes as u32).to_le_bytes());
        out[100..104].copy_from_slice(&(member_bytes as u32).to_le_bytes());
        if let Some(entry) = &self.entry {
            let after_log = OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES;
            out[OBSERVATION_HEADER_BYTES..after_log].copy_from_slice(entry.record().as_bytes());
            out[after_log..after_log + user_bytes].copy_from_slice(entry.user().as_bytes());
            if let Some(member) = entry.membership() {
                out[after_log + user_bytes..].copy_from_slice(member.as_bytes());
            }
        }
        Ok(total)
    }
    /// Call only after a successful Reply and original Buffer terminal/custody verification.
    /// expected_store is independent recovered configuration, never taken from these response bytes.
    pub fn parse(
        request: Request,
        expected_store: [u8; 32],
        bytes: &'a [u8],
    ) -> Result<Self, Error> {
        if !request.is_canonical() {
            return Err(Error::Shape);
        }
        if !(OBSERVATION_HEADER_BYTES..=MAX_OBSERVATION_BYTES).contains(&bytes.len())
            || &bytes[..8] != b"SOSIRO01"
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (OBSERVATION_HEADER_BYTES as u16).to_le_bytes()
            || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize != bytes.len()
        {
            return Err(Error::Observation);
        }
        let user_bytes = u32::from_le_bytes(bytes[96..100].try_into().unwrap()) as usize;
        let member_bytes = u32::from_le_bytes(bytes[100..104].try_into().unwrap()) as usize;
        let entry = match request.query {
            Query::DescribeRecovery
                if user_bytes == 0
                    && member_bytes == 0
                    && bytes.len() == OBSERVATION_HEADER_BYTES =>
            {
                None
            }
            Query::ResolveCreation { event } => {
                let after_log = OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES;
                if user_bytes > crate::identity_user_record::MAX_BYTES
                    || !matches!(member_bytes, 0 | crate::identity_membership::BYTES)
                    || bytes.len() != after_log + user_bytes + member_bytes
                {
                    return Err(Error::Observation);
                }
                let entry = crate::identity_creation::HistoryEntry::parse(
                    &bytes[OBSERVATION_HEADER_BYTES..after_log],
                    &bytes[after_log..after_log + user_bytes],
                    (member_bytes != 0).then_some(&bytes[after_log + user_bytes..]),
                )
                .map_err(|_| Error::Observation)?;
                if entry.record().raw_object_id() != event {
                    return Err(Error::Binding);
                }
                Some(entry)
            }
            _ => return Err(Error::Observation),
        };
        let head: [u8; 32] = bytes[48..80].try_into().unwrap();
        let observation = Self {
            store_id: bytes[16..48].try_into().unwrap(),
            head: (head != [0; 32]).then_some(head),
            sequence: u64::from_le_bytes(bytes[80..88].try_into().unwrap()),
            created_users: u64::from_le_bytes(bytes[88..96].try_into().unwrap()),
            entry,
        };
        observation.validate()?;
        if observation.store_id != expected_store {
            return Err(Error::Binding);
        }
        Ok(observation)
    }
}

impl CreationRequest {
    pub fn decode_reply(self, e: InvocationResultEnvelope) -> Result<Reply, Error> {
        if !self.is_canonical() || !e.is_well_formed() || e.result_attachment_count != 0
            || e.delivered_attachment_count != 0 || e.inline_words[1] != 0 { return Err(Error::Shape); }
        if e.transport_status != KernelStatus::Success { return Err(Error::Transport(e.transport_status)); }
        if e.delivery_status != KernelStatus::Success { return Err(Error::Delivery(e.delivery_status)); }
        let status = match e.provider_status { 0 => Status::Success, 1 => Status::InvalidRequest,
            2 => Status::NotAuthorized, 3 => Status::NotFound, 4 => Status::ResourceExhausted,
            5 => Status::Unavailable, 6 => Status::Conflict, _ => return Err(Error::Shape) };
        let length = e.inline_words[0];
        if status == Status::Success {
            if length <= (OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES
                + crate::identity_user_record::HEADER_BYTES) as u64 || length > MAX_OBSERVATION_BYTES as u64 { return Err(Error::Shape); }
        } else if length != 0 || (status == Status::NotFound && !matches!(self.creation, CreationOperation::ResolveOperation {..})) {
            return Err(Error::Shape);
        }
        Ok(Reply { status, bytes: length })
    }

    #[cfg(feature = "raw-store-format")]
    pub fn parse_observation<'a>(self, expected_store: [u8; 32], bytes: &'a [u8]) -> Result<Observation<'a>, Error> {
        if !self.is_canonical() || bytes.len() < OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES { return Err(Error::Shape); }
        let event = crate::raw_store::raw_store_object_id(&bytes[OBSERVATION_HEADER_BYTES..OBSERVATION_HEADER_BYTES + crate::identity_creation::BYTES]);
        let observation = Observation::parse(Request { query: Query::ResolveCreation { event },
            buffer_offset: self.buffer_offset, buffer: self.buffer }, expected_store, bytes)?;
        let entry = observation.entry.as_ref().ok_or(Error::Observation)?;
        let fields = entry.record().input();
        if fields.kind != crate::identity_creation::CreationKind::Bootstrap || entry.membership().is_none() { return Err(Error::Binding); }
        match self.creation {
            CreationOperation::PrepareFirst { operation, .. } | CreationOperation::ResolveOperation { operation }
                if entry.user().input().creation_operation == operation => {},
            CreationOperation::CommitFirst { prepare_event, credential_id, credential_generation }
                if fields.phase == crate::identity_creation::Phase::Created && fields.previous == prepare_event
                    && fields.credential_id == credential_id && fields.credential_generation == credential_generation => {},
            _ => return Err(Error::Binding),
        }
        Ok(observation)
    }
}

/// Complete creation portion of the original Identity endpoint. The two recovery operations
/// keep their existing shapes; only Prepare needs two live window observations (input/output).
pub fn creation_contracts() -> [(crate::interface_contract::OperationContract, [&'static str; 10]); 3] {
    use crate::interface_contract::{OperationContract, Semantics};
    use crate::invocation_policy::{BulkTerminalDisposition, InvocationAttachmentPolicyProfile as Attachment,
        InvocationCallKind, InvocationPolicyRuleProfile, InvocationTransferModeSet};
    let contract = |operation, words, budget| {
        let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
        attachments[0] = Attachment::new(HandleType::Buffer, InvocationTransferModeSet::BORROW,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, budget, 0);
        let rule = OperationContract { operation, semantics: Semantics::Invoke, call_kind: InvocationCallKind::Own,
            bulk_terminal: BulkTerminalDisposition::ReturnOnAnyTerminal,
            request_inline: [0,0], request_descriptor: [words,words], request_attachment_count: 1,
            reply_inline: [2,2], reply_attachment_count: [0,0], request_attachments: attachments,
            reply_attachments: InvocationPolicyRuleProfile::empty_attachments() };
        let request = if operation == PREPARE_FIRST {
            "Request: descriptor offset, creation operation and input length; Buffer contains endorsed seat origin and UTF-8 names; no normal tuple.\n"
        } else if operation == COMMIT_FIRST {
            "Request: descriptor offset, exact Prepare event and Credential id/generation; immutable User/membership come only from that Prepare.\n"
        } else {
            "Request: descriptor offset and original creation operation; query only the complete recovered Identity Head history.\n"
        };
        (rule, [request,
            "Reply: two inline words contain observation bytes and zero; no reply attachments.\n",
            "Errors: typed status; transport and delivery failures remain separate.\n",
            "Units: one first-creation transaction step or original operation query.\n",
            "Deadline: authenticated finite absolute deadline in the current ClockEpoch.\n",
            "Cancel: durable Head effects may have committed; query/recover the same creation operation.\n",
            "Replay: resolve original operation/Prepare through the same Head; never allocate another User for an unknown outcome.\n",
            "Stream: one Identity Head writer; no separate operation registry.\n",
            "Rights: exact Credential CallerSource plus immutable service edge; Ordinary Buffer Borrow RW, Prepare budget2 otherwise1.\n",
            "Audit: status, operation and identity metadata; no password, salt or verifier.\n"])
    };
    [contract(PREPARE_FIRST, 6, 2), contract(COMMIT_FIRST, 7, 1), contract(RESOLVE_OPERATION, 5, 1)]
}

pub fn authentication_contract() -> (crate::interface_contract::OperationContract, [&'static str; 10]) {
    use crate::interface_contract::{OperationContract, Semantics};
    use crate::invocation_policy::*;
    let mut attachments = InvocationPolicyRuleProfile::empty_attachments();
    attachments[0] = InvocationAttachmentPolicyProfile::new(HandleType::Buffer,
        InvocationTransferModeSet::BORROW, BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE, 1, 0);
    (OperationContract { operation: RESOLVE_FOR_AUTHENTICATION, semantics: Semantics::Invoke,
        call_kind: InvocationCallKind::Own, bulk_terminal: BulkTerminalDisposition::ReturnOnAnyTerminal,
        request_inline: [0,0], request_descriptor: [2,2], request_attachment_count: 1,
        reply_inline: [2,2], reply_attachment_count: [0,0], request_attachments: attachments,
        reply_attachments: InvocationPolicyRuleProfile::empty_attachments() }, [
        "Request: offset and UTF-8 login byte length; the borrowed Ordinary Buffer contains the exact name.\n",
        "Reply: bounded public current creation observation or typed NotFound; no verifier or reply attachment.\n",
        "Errors: typed status; transport and delivery failures remain separate from name absence.\n",
        "Units: one narrow authentication candidate lookup from the complete original Identity Head.\n",
        "Deadline: authenticated finite absolute deadline in the current ClockEpoch.\n",
        "Cancel: no persistent mutation; the terminal returns the original Buffer custody.\n",
        "Replay: fresh authorized lookup observes the current owner state; historical facts grant no session.\n",
        "Stream: original single Identity writer serializes the current name lookup.\n",
        "Rights: only the exact immutable Credential CallerSource edge, direct call, Buffer Borrow RW budget1.\n",
        "Audit: typed status and authenticated service origin; no login contents or secret material.\n",
    ])
}
