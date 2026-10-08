//! Read-only Package catalog and exact Package content IPC. The provider only serves revisions in
//! its independently machine-bound catalog. A request names an exact PackageRevision; that request
//! does not grant launch authority, provide RawStore access, or establish current provenance trust.

use crate::bootstrap_catalog::CatalogBinding;
use crate::dependency_forest::MAX_NODES;
use crate::kernel_abi::{
    AbsoluteDeadline, HandleAttachment, HandleType, InvocationDescriptorHeader,
    InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
    TransferMode, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, KERNEL_ABI_REVISION,
};

pub const INTERFACE_ID: [u64; 2] = [0x534f_5350_4b47_4354, 1];
pub const INTERFACE_REVISION: u32 = 2;
pub const OPERATION_SET_ID: u64 = 0x534f_5350_4b47_0002;
pub const DESCRIBE_CATALOG: OperationId = OperationId(1);
pub const READ_CATALOG_RANGE: OperationId = OperationId(2);
pub const READ_RECORD_RANGE: OperationId = OperationId(3);
pub const READ_CONTENT_RANGE: OperationId = OperationId(4);
pub const READ_PROVENANCE_RANGE: OperationId = OperationId(5);
pub const OBSERVATION_HEADER_BYTES: usize = 128;
pub const NODE_BYTES: usize = 72;
pub const MAX_OBSERVATION_BYTES: usize = OBSERVATION_HEADER_BYTES + MAX_NODES * NODE_BYTES;
pub const WINDOW_BYTES: usize = 8192;
pub const MAX_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 8 * 8 + HandleAttachment::BYTE_LEN;
const MAGIC: &[u8; 8] = b"SOSPCV01";
const _: () = {
    assert!(MAX_OBSERVATION_BYTES == 4736);
    assert!(WINDOW_BYTES == 8192);
    assert!(MAX_OBSERVATION_BYTES <= WINDOW_BYTES);
    assert!(NODE_BYTES == 72);
    assert!(
        MAX_DESCRIPTOR_BYTES
            == InvocationDescriptorHeader::BYTE_LEN + 64 + HandleAttachment::BYTE_LEN
    );
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    DescribeCatalog {
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadCatalogRange {
        catalog_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadRecordRange {
        revision: [u8; 32],
        record_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadContentRange {
        revision: [u8; 32],
        object_index: u64,
        content_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadProvenanceRange {
        revision: [u8; 32],
        provenance_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
}

impl Request {
    pub const fn operation(self) -> OperationId {
        match self {
            Self::DescribeCatalog { .. } => DESCRIBE_CATALOG,
            Self::ReadCatalogRange { .. } => READ_CATALOG_RANGE,
            Self::ReadRecordRange { .. } => READ_RECORD_RANGE,
            Self::ReadContentRange { .. } => READ_CONTENT_RANGE,
            Self::ReadProvenanceRange { .. } => READ_PROVENANCE_RANGE,
        }
    }
    pub const fn buffer(self) -> RawHandle {
        match self {
            Self::DescribeCatalog { buffer, .. }
            | Self::ReadCatalogRange { buffer, .. }
            | Self::ReadRecordRange { buffer, .. }
            | Self::ReadContentRange { buffer, .. }
            | Self::ReadProvenanceRange { buffer, .. } => buffer,
        }
    }
    pub const fn buffer_offset(self) -> u64 {
        match self {
            Self::DescribeCatalog { buffer_offset, .. }
            | Self::ReadCatalogRange { buffer_offset, .. }
            | Self::ReadRecordRange { buffer_offset, .. }
            | Self::ReadContentRange { buffer_offset, .. }
            | Self::ReadProvenanceRange { buffer_offset, .. } => buffer_offset,
        }
    }
    /// Describe reserves two Ordinary pages. Each range is bounded by the same 8-KiB window.
    pub const fn window_bytes(self) -> u64 {
        match self {
            Self::DescribeCatalog { .. } => WINDOW_BYTES as u64,
            Self::ReadCatalogRange {
                requested_bytes, ..
            }
            | Self::ReadRecordRange {
                requested_bytes, ..
            }
            | Self::ReadContentRange {
                requested_bytes, ..
            }
            | Self::ReadProvenanceRange {
                requested_bytes, ..
            } => requested_bytes,
        }
    }
    pub fn is_canonical(self) -> bool {
        if !self
            .buffer()
            .decode()
            .is_some_and(|p| p.kind == HandleType::Buffer)
            || self
                .buffer_offset()
                .checked_add(self.window_bytes())
                .is_none()
        {
            return false;
        }
        match self {
            Self::DescribeCatalog { .. } => true,
            Self::ReadCatalogRange {
                catalog_offset,
                requested_bytes,
                ..
            } => {
                requested_bytes > 0
                    && requested_bytes <= WINDOW_BYTES as u64
                    && catalog_offset < crate::bootstrap_catalog::MAX_BYTES as u64
                    && catalog_offset.checked_add(requested_bytes).is_some()
            }
            Self::ReadRecordRange {
                revision,
                record_offset,
                requested_bytes,
                ..
            } => {
                revision != [0; 32]
                    && valid_range(record_offset, requested_bytes)
                    && record_offset < crate::package_record::MAX_BYTES as u64
            }
            Self::ReadContentRange {
                revision,
                object_index,
                content_offset,
                requested_bytes,
                ..
            } => {
                revision != [0; 32]
                    && object_index < crate::package_manifest::MAX_COUNTS[0] as u64
                    && valid_range(content_offset, requested_bytes)
            }
            Self::ReadProvenanceRange {
                revision,
                provenance_offset,
                requested_bytes,
                ..
            } => revision != [0; 32] && valid_range(provenance_offset, requested_bytes),
        }
    }
    pub const fn descriptor_word_count(self) -> u8 {
        match self {
            Self::DescribeCatalog { .. } => 1,
            Self::ReadCatalogRange { .. } => 3,
            Self::ReadRecordRange { .. } | Self::ReadProvenanceRange { .. } => 7,
            Self::ReadContentRange { .. } => 8,
        }
    }
    pub const fn descriptor_words(self) -> [u64; 8] {
        match self {
            Self::DescribeCatalog { buffer_offset, .. } => [buffer_offset, 0, 0, 0, 0, 0, 0, 0],
            Self::ReadCatalogRange {
                catalog_offset,
                requested_bytes,
                buffer_offset,
                ..
            } => [
                catalog_offset,
                requested_bytes,
                buffer_offset,
                0,
                0,
                0,
                0,
                0,
            ],
            Self::ReadRecordRange {
                revision,
                record_offset,
                requested_bytes,
                buffer_offset,
                ..
            } => [
                revision_word(revision, 0),
                revision_word(revision, 1),
                revision_word(revision, 2),
                revision_word(revision, 3),
                record_offset,
                requested_bytes,
                buffer_offset,
                0,
            ],
            Self::ReadContentRange {
                revision,
                object_index,
                content_offset,
                requested_bytes,
                buffer_offset,
                ..
            } => [
                revision_word(revision, 0),
                revision_word(revision, 1),
                revision_word(revision, 2),
                revision_word(revision, 3),
                object_index,
                content_offset,
                requested_bytes,
                buffer_offset,
            ],
            Self::ReadProvenanceRange {
                revision,
                provenance_offset,
                requested_bytes,
                buffer_offset,
                ..
            } => [
                revision_word(revision, 0),
                revision_word(revision, 1),
                revision_word(revision, 2),
                revision_word(revision, 3),
                provenance_offset,
                requested_bytes,
                buffer_offset,
                0,
            ],
        }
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
        let request = match e.operation {
            DESCRIBE_CATALOG => {
                if e.descriptor_word_count != 1 {
                    return Err(Error::Shape);
                }
                Self::DescribeCatalog {
                    buffer_offset: e.descriptor_words[0],
                    buffer: e.attachments[0],
                }
            }
            READ_CATALOG_RANGE => {
                if e.descriptor_word_count != 3 {
                    return Err(Error::Shape);
                }
                Self::ReadCatalogRange {
                    catalog_offset: e.descriptor_words[0],
                    requested_bytes: e.descriptor_words[1],
                    buffer_offset: e.descriptor_words[2],
                    buffer: e.attachments[0],
                }
            }
            READ_RECORD_RANGE | READ_PROVENANCE_RANGE => {
                if e.descriptor_word_count != 7 {
                    return Err(Error::Shape);
                }
                let revision = decode_revision(&e.descriptor_words[..4]);
                let offset = e.descriptor_words[4];
                let requested_bytes = e.descriptor_words[5];
                let buffer_offset = e.descriptor_words[6];
                if e.operation == READ_RECORD_RANGE {
                    Self::ReadRecordRange {
                        revision,
                        record_offset: offset,
                        requested_bytes,
                        buffer_offset,
                        buffer: e.attachments[0],
                    }
                } else {
                    Self::ReadProvenanceRange {
                        revision,
                        provenance_offset: offset,
                        requested_bytes,
                        buffer_offset,
                        buffer: e.attachments[0],
                    }
                }
            }
            READ_CONTENT_RANGE => {
                if e.descriptor_word_count != 8 {
                    return Err(Error::Shape);
                }
                Self::ReadContentRange {
                    revision: decode_revision(&e.descriptor_words[..4]),
                    object_index: e.descriptor_words[4],
                    content_offset: e.descriptor_words[5],
                    requested_bytes: e.descriptor_words[6],
                    buffer_offset: e.descriptor_words[7],
                    buffer: e.attachments[0],
                }
            }
            _ => return Err(Error::Operation),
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
        let word_bytes = 8 * self.descriptor_word_count() as usize;
        let after_words = InvocationDescriptorHeader::BYTE_LEN + word_bytes;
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
        let words = self.descriptor_words();
        for index in 0..self.descriptor_word_count() as usize {
            let at = InvocationDescriptorHeader::BYTE_LEN + index * 8;
            out[at..at + 8].copy_from_slice(&words[index].to_le_bytes());
        }
        out[after_words..].copy_from_slice(
            &HandleAttachment {
                handle: self.buffer(),
                rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                deadline_ticks: deadline.ticks,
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

    pub const fn success_copy_bytes(self, reply: Reply) -> u64 {
        match self {
            Self::DescribeCatalog { .. } => reply.inline_words()[0],
            Self::ReadCatalogRange { .. }
            | Self::ReadRecordRange { .. }
            | Self::ReadContentRange { .. }
            | Self::ReadProvenanceRange { .. } => reply.inline_words()[1],
        }
    }

    fn success_words_are_canonical(self, words: [u64; 2]) -> bool {
        match self {
            Self::DescribeCatalog { .. } => {
                let bytes = words[0];
                words[1] == 0
                    && bytes >= (OBSERVATION_HEADER_BYTES + NODE_BYTES) as u64
                    && bytes <= MAX_OBSERVATION_BYTES as u64
                    && (bytes - OBSERVATION_HEADER_BYTES as u64) % NODE_BYTES as u64 == 0
            }
            Self::ReadCatalogRange {
                catalog_offset,
                requested_bytes,
                ..
            } => {
                let [total, copied] = words;
                copied >= 1
                    && copied <= requested_bytes
                    && copied <= WINDOW_BYTES as u64
                    && total >= crate::bootstrap_catalog::HEADER_BYTES as u64
                    && total <= crate::bootstrap_catalog::MAX_BYTES as u64
                    && catalog_offset < total
                    && catalog_offset
                        .checked_add(copied)
                        .is_some_and(|end| end <= total)
            }
            Self::ReadRecordRange {
                record_offset,
                requested_bytes,
                ..
            } => range_reply_is_canonical(
                record_offset,
                requested_bytes,
                words,
                crate::package_record::MAX_BYTES as u64,
            ),
            Self::ReadContentRange {
                content_offset,
                requested_bytes,
                ..
            } => range_reply_is_canonical(content_offset, requested_bytes, words, u64::MAX),
            Self::ReadProvenanceRange {
                provenance_offset,
                requested_bytes,
                ..
            } => range_reply_is_canonical(provenance_offset, requested_bytes, words, u64::MAX),
        }
    }
}

fn valid_range(offset: u64, requested_bytes: u64) -> bool {
    requested_bytes > 0
        && requested_bytes <= WINDOW_BYTES as u64
        && offset.checked_add(requested_bytes).is_some()
}

fn range_reply_is_canonical(offset: u64, requested: u64, words: [u64; 2], max_total: u64) -> bool {
    let [total, copied] = words;
    total > offset
        && total <= max_total
        && copied >= 1
        && copied <= requested
        && copied <= WINDOW_BYTES as u64
        && offset.checked_add(copied).is_some_and(|end| end <= total)
}

const fn revision_word(revision: [u8; 32], index: usize) -> u64 {
    let offset = index * 8;
    u64::from_le_bytes([
        revision[offset],
        revision[offset + 1],
        revision[offset + 2],
        revision[offset + 3],
        revision[offset + 4],
        revision[offset + 5],
        revision[offset + 6],
        revision[offset + 7],
    ])
}

fn decode_revision(words: &[u64]) -> [u8; 32] {
    let mut revision = [0; 32];
    for (index, word) in words.iter().copied().enumerate() {
        revision[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    revision
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    ResourceExhausted = 4,
    Unavailable = 5,
}

impl Status {
    pub const fn from_raw(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            4 => Some(Self::ResourceExhausted),
            5 => Some(Self::Unavailable),
            _ => None,
        }
    }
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
    words: [u64; 2],
}

impl Reply {
    pub fn new(request: Request, status: Status, words: [u64; 2]) -> Result<Self, Error> {
        if !request.is_canonical() {
            return Err(Error::Shape);
        }
        let valid = match status {
            Status::Success => request.success_words_are_canonical(words),
            _ => words == [0, 0],
        };
        if !valid {
            return Err(Error::Shape);
        }
        Ok(Self { status, words })
    }
    pub const fn status(self) -> Status {
        self.status
    }
    pub const fn inline_words(self) -> [u64; 2] {
        self.words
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
        if e.result_attachment_count != 0 || e.delivered_attachment_count != 0 {
            return Err(Error::Shape);
        }
        let status = Status::from_raw(e.provider_status).ok_or(Error::Shape)?;
        Self::new(request, status, [e.inline_words[0], e.inline_words[1]])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodePublication {
    pub revision: [u8; 32],
    pub winner_record_id: [u8; 32],
    pub ref_sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Observation {
    pub store_id: [u8; 32],
    pub object_id: [u8; 32],
    pub commitment: [u8; 32],
    pub byte_length: u64,
    pub action_count: u16,
    pub node_count: u16,
    pub nodes: [NodePublication; MAX_NODES],
}

impl Observation {
    fn validate(&self) -> Result<(), Error> {
        if self.store_id == [0; 32]
            || self.object_id == [0; 32]
            || self.commitment == [0; 32]
            || self.byte_length < crate::bootstrap_catalog::HEADER_BYTES as u64
            || self.byte_length > crate::bootstrap_catalog::MAX_BYTES as u64
            || self.node_count == 0
            || usize::from(self.node_count) > MAX_NODES
            || self.action_count == 0
            || self.action_count > self.node_count
        {
            return Err(Error::Observation);
        }
        for node in self.nodes.iter().take(usize::from(self.node_count)) {
            if node.revision == [0; 32]
                || node.winner_record_id == [0; 32]
                || node.ref_sequence == 0
                || node.ref_sequence == u64::MAX
            {
                return Err(Error::Observation);
            }
        }
        Ok(())
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.validate()?;
        let total = OBSERVATION_HEADER_BYTES + usize::from(self.node_count) * NODE_BYTES;
        let out = output.get_mut(..total).ok_or(Error::Output)?;
        out[..OBSERVATION_HEADER_BYTES].fill(0);
        out[..8].copy_from_slice(MAGIC);
        out[8..10].copy_from_slice(&1u16.to_le_bytes());
        out[10..12].copy_from_slice(&(OBSERVATION_HEADER_BYTES as u16).to_le_bytes());
        out[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        out[16..48].copy_from_slice(&self.store_id);
        out[48..80].copy_from_slice(&self.object_id);
        out[80..112].copy_from_slice(&self.commitment);
        out[112..120].copy_from_slice(&self.byte_length.to_le_bytes());
        out[120..122].copy_from_slice(&self.node_count.to_le_bytes());
        out[122..124].copy_from_slice(&self.action_count.to_le_bytes());
        for (index, node) in self
            .nodes
            .iter()
            .take(usize::from(self.node_count))
            .enumerate()
        {
            let at = OBSERVATION_HEADER_BYTES + index * NODE_BYTES;
            let row = &mut out[at..at + NODE_BYTES];
            row.fill(0);
            row[..32].copy_from_slice(&node.revision);
            row[32..64].copy_from_slice(&node.winner_record_id);
            row[64..72].copy_from_slice(&node.ref_sequence.to_le_bytes());
        }
        Ok(total)
    }

    /// Call only after a successful Reply and original Buffer terminal/custody verification.
    /// `expected` is the independent machine CatalogBinding, never derived from these bytes.
    pub fn parse(expected: CatalogBinding, bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < OBSERVATION_HEADER_BYTES + NODE_BYTES
            || bytes.len() > MAX_OBSERVATION_BYTES
            || &bytes[..8] != MAGIC
            || bytes[8..10] != 1u16.to_le_bytes()
            || bytes[10..12] != (OBSERVATION_HEADER_BYTES as u16).to_le_bytes()
            || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize != bytes.len()
            || !bytes[124..128].iter().all(|&b| b == 0)
        {
            return Err(Error::Observation);
        }
        let node_count = u16::from_le_bytes(bytes[120..122].try_into().unwrap());
        if bytes.len() != OBSERVATION_HEADER_BYTES + usize::from(node_count) * NODE_BYTES {
            return Err(Error::Observation);
        }
        let mut nodes = [NodePublication {
            revision: [0; 32],
            winner_record_id: [0; 32],
            ref_sequence: 0,
        }; MAX_NODES];
        for index in 0..usize::from(node_count) {
            let row = &bytes[OBSERVATION_HEADER_BYTES + index * NODE_BYTES..][..NODE_BYTES];
            nodes[index] = NodePublication {
                revision: row[..32].try_into().unwrap(),
                winner_record_id: row[32..64].try_into().unwrap(),
                ref_sequence: u64::from_le_bytes(row[64..72].try_into().unwrap()),
            };
        }
        let observation = Self {
            store_id: bytes[16..48].try_into().unwrap(),
            object_id: bytes[48..80].try_into().unwrap(),
            commitment: bytes[80..112].try_into().unwrap(),
            byte_length: u64::from_le_bytes(bytes[112..120].try_into().unwrap()),
            action_count: u16::from_le_bytes(bytes[122..124].try_into().unwrap()),
            node_count,
            nodes,
        };
        observation.validate()?;
        if observation.store_id != expected.store_id()
            || observation.object_id != expected.object_id()
            || observation.commitment != expected.commitment()
            || observation.byte_length != expected.byte_length()
        {
            return Err(Error::Binding);
        }
        Ok(observation)
    }
}
