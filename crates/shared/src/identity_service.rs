//! Read-only Identity recovery IPC. These bytes do not authenticate an Endpoint or prove Head
//! reachability. The provider resolves only its complete recovered history; consumers must check
//! current provider authority and successful buffer custody before parsing the observation.

use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5349_4445_4e54, 1];
pub const INTERFACE_REVISION: u32 = 1;
pub const OPERATION_SET_ID: u64 = 0x534f_5349_4445_0001;
pub const DESCRIBE_RECOVERY: OperationId = OperationId(1);
pub const RESOLVE_CREATION: OperationId = OperationId(2);
pub const OBSERVATION_HEADER_BYTES: usize = 104;
pub const MAX_OBSERVATION_BYTES: usize = OBSERVATION_HEADER_BYTES
    + crate::identity_creation::BYTES
    + crate::identity_user_record::MAX_BYTES
    + crate::identity_membership::BYTES;
pub const MAX_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 5 * 8 + HandleAttachment::BYTE_LEN;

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
        if !self.is_canonical() || !deadline.is_well_formed() || deadline.clock_epoch == 0 {
            return Err(Error::Shape);
        }
        let after_words =
            InvocationDescriptorHeader::BYTE_LEN + self.descriptor_word_count() as usize * 8;
        let total = after_words + HandleAttachment::BYTE_LEN;
        let out = output.get_mut(..total).ok_or(Error::Output)?;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: self.descriptor_word_count() as u16,
            attachment_count: 1,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: after_words as u32,
            total_bytes: total as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        out[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (bytes, word) in out[InvocationDescriptorHeader::BYTE_LEN..after_words]
            .chunks_exact_mut(8)
            .zip(self.descriptor_words())
        {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        out[after_words..].copy_from_slice(
            &HandleAttachment {
                handle: self.buffer,
                rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                deadline_ticks: deadline.ticks,
                // DescribeLocalWindow requires one operation unit before provider access.
                operation_budget_ceiling: 1,
                deadline_epoch: deadline.clock_epoch,
                transfer_mode: TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            }
            .to_le_bytes(),
        );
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
            _ => return Err(Error::Shape),
        };
        Self::new(request, status, e.inline_words[0])
    }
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
