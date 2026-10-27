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
pub const INTERFACE_REVISION: u32 = 3;
pub const OPERATION_SET_ID: u64 = 0x534f_5350_4b47_0003;
pub const DESCRIBE_CATALOG: OperationId = OperationId(1);
pub const READ_CATALOG_RANGE: OperationId = OperationId(2);
pub const READ_RECORD_RANGE: OperationId = OperationId(3);
pub const READ_CONTENT_RANGE: OperationId = OperationId(4);
pub const READ_PROVENANCE_RANGE: OperationId = OperationId(5);
pub const ACQUIRE_SOURCE: OperationId = OperationId(6);
pub const OBSERVATION_HEADER_BYTES: usize = 128;
pub const NODE_BYTES: usize = 72;
pub const MAX_OBSERVATION_BYTES: usize = OBSERVATION_HEADER_BYTES + MAX_NODES * NODE_BYTES;
pub const WINDOW_BYTES: usize = 64 * 1024;
pub const MAX_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 8 * 8 + HandleAttachment::BYTE_LEN;
const MAGIC: &[u8; 8] = b"SOSPCV01";

#[cfg(test)]
mod source_tests {
    use super::*;
    use crate::kernel_abi::{
        ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind, MAX_HANDLE_ATTACHMENTS,
    };
    use crate::sealed_object::{PERMISSION_READ, PERMISSION_READ_EXECUTE};

    fn request_envelope(request: Request) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; crate::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[..8].copy_from_slice(&request.descriptor_words());
        let caller = ReceivedCallerIdentity {
            process_slot: 1,
            process_generation: 1,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 1,
            subject_role: 2,
            workspace_id: 1,
            package_instance_id: 1,
            issuer_revision: 1,
        };
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: INTERFACE_REVISION,
            operation: request.operation(),
            inline_count: 0,
            descriptor_word_count: 5,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 1),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 1,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller,
            current_sender: caller,
            inline_words: [0; 2],
            descriptor_words,
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    #[test]
    fn acquisition_accepts_only_exact_bufferless_revision_and_object() {
        let request = Request::AcquireSource {
            revision: [0x5a; 32],
            object_index: 255,
        };
        let envelope = request_envelope(request);
        assert_eq!(Request::decode(envelope), Ok(request));
        let mut bytes = [0xa5; MAX_DESCRIPTOR_BYTES];
        let length = request
            .encode_descriptor(envelope.deadline, &mut bytes)
            .unwrap();
        assert_eq!(length, InvocationDescriptorHeader::BYTE_LEN + 40);
        let header = InvocationDescriptorHeader::from_le_bytes(bytes[..32].try_into().unwrap());
        assert_eq!(
            (
                header.word_count,
                header.attachment_count,
                header.attachments_offset
            ),
            (5, 0, 0)
        );
        assert!(bytes[length..].iter().all(|byte| *byte == 0xa5));
        assert_eq!(
            (request.buffer(), request.window_bytes()),
            (RawHandle::INVALID, 0)
        );
        for count in [4, 6] {
            let mut bad = envelope;
            bad.descriptor_word_count = count;
            assert_eq!(Request::decode(bad), Err(Error::Shape));
        }
        let mut bad = envelope;
        bad.attachment_count = 1;
        bad.attachments[0] = RawHandle::new(2, 1, HandleType::Buffer).unwrap();
        assert_eq!(Request::decode(bad), Err(Error::Shape));
        let mut bad = envelope;
        bad.interface_revision = 2;
        assert_eq!(Request::decode(bad), Err(Error::Shape));
        for (revision, object_index) in [([0; 32], 0), ([0x5a; 32], 256)] {
            assert!(!Request::AcquireSource {
                revision,
                object_index
            }
            .is_canonical());
        }
    }

    #[test]
    fn acquisition_reply_requires_unique_source_and_readonly_ceiling() {
        let request = Request::AcquireSource {
            revision: [1; 32],
            object_index: 0,
        };
        let source = RawHandle::new(7, 1, HandleType::Source).unwrap();
        let mut envelope = InvocationResultEnvelope {
            transport_status: KernelStatus::Success,
            provider_status: Status::Success as u32,
            delivery_status: KernelStatus::Success,
            result_attachment_count: 1,
            delivered_attachment_count: 1,
            inline_words: [1, PERMISSION_READ],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        };
        envelope.attachments[0] = source;
        for words in [[1, PERMISSION_READ], [1 << 20, PERMISSION_READ_EXECUTE]] {
            envelope.inline_words = words;
            let reply = Reply::decode(request, envelope).unwrap();
            assert_eq!(reply.source_handle(), Some(source));
            assert_eq!(request.success_copy_bytes(reply), 0);
            assert_eq!(
                Reply::new(request, Status::Success, words),
                Err(Error::Shape)
            );
        }
        for words in [[0, 1], [(1 << 20) + 1, 1], [1, 0], [1, 3], [1, 4], [1, 7]] {
            envelope.inline_words = words;
            assert_eq!(Reply::decode(request, envelope), Err(Error::Shape));
        }
        envelope.inline_words = [1, PERMISSION_READ];
        for (result, delivered) in [(0, 0), (1, 0), (2, 2)] {
            let mut bad = envelope;
            bad.result_attachment_count = result;
            bad.delivered_attachment_count = delivered;
            if delivered == 0 {
                bad.attachments[0] = RawHandle::INVALID;
            }
            if delivered == 2 {
                bad.attachments[1] = RawHandle::new(8, 1, HandleType::Source).unwrap();
            }
            assert_eq!(Reply::decode(request, bad), Err(Error::Shape));
        }
        envelope.attachments[0] = RawHandle::new(7, 1, HandleType::Buffer).unwrap();
        assert_eq!(Reply::decode(request, envelope), Err(Error::Shape));
        envelope.attachments[0] = source;
        envelope.provider_status = Status::Unavailable as u32;
        envelope.inline_words = [0, 0];
        assert_eq!(Reply::decode(request, envelope), Err(Error::Shape));
        let ordinary = Request::DescribeCatalog {
            buffer_offset: 0,
            buffer: RawHandle::new(9, 1, HandleType::Buffer).unwrap(),
        };
        assert_eq!(
            Reply::source(ordinary, source, [1, PERMISSION_READ]),
            Err(Error::Shape)
        );
    }
}
const _: () = {
    assert!(MAX_OBSERVATION_BYTES == 4736);
    assert!(WINDOW_BYTES == crate::local_workspace_channel::MAX_COPY_BYTES);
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
    /// Select the complete checked object. No caller Buffer, byte range, hash or permission
    /// ceiling is accepted; success transfers the provider's sole owned Source reference.
    AcquireSource {
        revision: [u8; 32],
        object_index: u64,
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
            Self::AcquireSource { .. } => ACQUIRE_SOURCE,
        }
    }
    pub const fn buffer(self) -> RawHandle {
        match self {
            Self::DescribeCatalog { buffer, .. }
            | Self::ReadCatalogRange { buffer, .. }
            | Self::ReadRecordRange { buffer, .. }
            | Self::ReadContentRange { buffer, .. }
            | Self::ReadProvenanceRange { buffer, .. } => buffer,
            Self::AcquireSource { .. } => RawHandle::INVALID,
        }
    }
    pub const fn buffer_offset(self) -> u64 {
        match self {
            Self::DescribeCatalog { buffer_offset, .. }
            | Self::ReadCatalogRange { buffer_offset, .. }
            | Self::ReadRecordRange { buffer_offset, .. }
            | Self::ReadContentRange { buffer_offset, .. }
            | Self::ReadProvenanceRange { buffer_offset, .. } => buffer_offset,
            Self::AcquireSource { .. } => 0,
        }
    }
    /// Describe reserves two Ordinary pages. Each range is bounded by the same 8-KiB window.
    pub const fn window_bytes(self) -> u64 {
        match self {
            Self::AcquireSource { .. } => 0,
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
        if let Self::AcquireSource {
            revision,
            object_index,
        } = self
        {
            return revision != [0; 32]
                && object_index < crate::package_manifest::MAX_COUNTS[0] as u64;
        }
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
            Self::AcquireSource { .. } => unreachable!(),
        }
    }
    pub const fn descriptor_word_count(self) -> u8 {
        match self {
            Self::DescribeCatalog { .. } => 1,
            Self::ReadCatalogRange { .. } => 3,
            Self::ReadRecordRange { .. } | Self::ReadProvenanceRange { .. } => 7,
            Self::ReadContentRange { .. } => 8,
            Self::AcquireSource { .. } => 5,
        }
    }
    pub const fn descriptor_words(self) -> [u64; 8] {
        match self {
            Self::AcquireSource {
                revision,
                object_index,
            } => [
                revision_word(revision, 0),
                revision_word(revision, 1),
                revision_word(revision, 2),
                revision_word(revision, 3),
                object_index,
                0,
                0,
                0,
            ],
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
        {
            return Err(Error::Shape);
        }
        let request = match e.operation {
            ACQUIRE_SOURCE => {
                if e.descriptor_word_count != 5 {
                    return Err(Error::Shape);
                }
                Self::AcquireSource {
                    revision: decode_revision(&e.descriptor_words[..4]),
                    object_index: e.descriptor_words[4],
                }
            }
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
        if !request.is_canonical()
            || e.attachment_count != u8::from(!matches!(request, Self::AcquireSource { .. }))
        {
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
        let has_buffer = !matches!(self, Self::AcquireSource { .. });
        let total = after_words
            + if has_buffer {
                HandleAttachment::BYTE_LEN
            } else {
                0
            };
        let out = output.get_mut(..total).ok_or(Error::Output)?;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: self.descriptor_word_count() as u16,
            attachment_count: u16::from(has_buffer),
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: if has_buffer { after_words as u32 } else { 0 },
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
        if has_buffer {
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
        }
        Ok(total)
    }

    pub const fn success_copy_bytes(self, reply: Reply) -> u64 {
        match self {
            Self::AcquireSource { .. } => 0,
            Self::DescribeCatalog { .. } => reply.inline_words()[0],
            Self::ReadCatalogRange { .. }
            | Self::ReadRecordRange { .. }
            | Self::ReadContentRange { .. }
            | Self::ReadProvenanceRange { .. } => reply.inline_words()[1],
        }
    }

    fn success_words_are_canonical(self, words: [u64; 2]) -> bool {
        match self {
            Self::AcquireSource { .. } => {
                words[0] > 0
                    && words[0] <= 1 << 20
                    && matches!(
                        words[1],
                        crate::sealed_object::PERMISSION_READ
                            | crate::sealed_object::PERMISSION_READ_EXECUTE
                    )
            }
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
    source: Option<RawHandle>,
}

impl Reply {
    pub fn new(request: Request, status: Status, words: [u64; 2]) -> Result<Self, Error> {
        if !request.is_canonical() {
            return Err(Error::Shape);
        }
        let valid = match status {
            Status::Success => {
                !matches!(request, Request::AcquireSource { .. })
                    && request.success_words_are_canonical(words)
            }
            _ => words == [0, 0],
        };
        if !valid {
            return Err(Error::Shape);
        }
        Ok(Self {
            status,
            words,
            source: None,
        })
    }
    pub fn source(request: Request, source: RawHandle, words: [u64; 2]) -> Result<Self, Error> {
        if !matches!(request, Request::AcquireSource { .. })
            || !request.is_canonical()
            || !request.success_words_are_canonical(words)
            || source
                .decode()
                .is_none_or(|parts| parts.kind != HandleType::Source)
        {
            return Err(Error::Shape);
        }
        Ok(Self {
            status: Status::Success,
            words,
            source: Some(source),
        })
    }
    pub const fn source_handle(self) -> Option<RawHandle> {
        self.source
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
        let status = Status::from_raw(e.provider_status).ok_or(Error::Shape)?;
        if matches!(request, Request::AcquireSource { .. }) && status == Status::Success {
            if e.result_attachment_count != 1 || e.delivered_attachment_count != 1 {
                return Err(Error::Shape);
            }
            return Self::source(request, e.attachments[0], e.inline_words);
        }
        if e.result_attachment_count != 0 || e.delivered_attachment_count != 0 {
            return Err(Error::Shape);
        }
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
            || usize::from(self.action_count) > crate::bootstrap_catalog::MAX_ACTIONS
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
