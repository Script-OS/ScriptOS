//! Complete ordinary input framing on the original MM Endpoint. No authority is encoded.
use super::*;
use crate::kernel_abi::{AbsoluteDeadline, HandleAttachment, TransferMode, BUFFER_RIGHT_READ};
pub const MM_ORDINARY_HEADER_BYTES: usize = 88 + crate::native_action::TARGET_BYTES + 32;
pub const MM_ORDINARY_HEADER_REVISION: u64 = 2;
pub const MM_ORDINARY_DESCRIPTOR_MAX_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 24 + 2 * HandleAttachment::BYTE_LEN;
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmOrdinaryPhase {
    Header = 1,
    CatalogChunk = 2,
    RecordChunk = 3,
    SourceChunk = 4,
    PackageChunk = 5,
    SourceMove = 6,
    Finalize = 7,
    StartupChunk = 8,
    EnvironmentView = 9,
    EnvironmentChunk = 10,
}
impl MmOrdinaryPhase {
    pub const fn from_raw(v: u64) -> Option<Self> {
        match v {
            1 => Some(Self::Header),
            2 => Some(Self::CatalogChunk),
            3 => Some(Self::RecordChunk),
            4 => Some(Self::SourceChunk),
            5 => Some(Self::PackageChunk),
            6 => Some(Self::SourceMove),
            7 => Some(Self::Finalize),
            8 => Some(Self::StartupChunk),
            9 => Some(Self::EnvironmentView),
            10 => Some(Self::EnvironmentChunk),
            _ => None,
        }
    }
    pub const fn is_chunk(self) -> bool {
        matches!(
            self,
            Self::CatalogChunk | Self::RecordChunk | Self::SourceChunk | Self::PackageChunk
                | Self::StartupChunk | Self::EnvironmentChunk
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmOrdinaryHeader {
    pub caller_local_la: RawHandle,
    pub assembly_revision: u64,
    pub package_instance: u64,
    pub outer_end: AbsoluteDeadline,
    pub catalog_bytes: u64,
    pub record_bytes: u64,
    pub source_bytes: u64,
    pub package_bytes: u64,
    pub startup_bytes: u64,
    pub target: [u8; crate::native_action::TARGET_BYTES],
    /// Content binding for this launch input; it carries no authority.
    pub startup_digest: [u8; 32],
}
impl MmOrdinaryHeader {
    pub fn validate(self) -> Result<(), MmSystemMemoryProtocolError> {
        if self
            .caller_local_la
            .decode()
            .is_none_or(|p| p.kind != HandleType::LaunchAuthority)
            || self.assembly_revision == 0
            || self.package_instance == 0
            || self.outer_end.clock_epoch == 0
            || !self.outer_end.is_well_formed()
            || self.catalog_bytes == 0
            || self.catalog_bytes > crate::bootstrap_catalog::MAX_BYTES as u64
            || self.record_bytes == 0
            || self.record_bytes > crate::native_assembly::MAX_BYTES as u64
            || self.source_bytes == 0
            || self.source_bytes > crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
            || self.package_bytes == 0
            || usize::try_from(self.package_bytes).is_err()
            || !(crate::startup_abi::STARTUP_DATA_HEADER_BYTES as u64
                ..=crate::startup_abi::STARTUP_DATA_MAX_BYTES as u64)
                .contains(&self.startup_bytes)
            || crate::native_action::NativeTargetReference::parse(&self.target).is_err()
        {
            return Err(MmSystemMemoryProtocolError::InvalidField);
        }
        Ok(())
    }
    pub fn encode(self) -> Result<[u8; MM_ORDINARY_HEADER_BYTES], MmSystemMemoryProtocolError> {
        self.validate()?;
        let mut b = [0; MM_ORDINARY_HEADER_BYTES];
        let words = [
            MM_ORDINARY_HEADER_REVISION,
            self.caller_local_la.raw(),
            self.assembly_revision,
            self.package_instance,
            self.outer_end.clock_epoch as u64,
            self.outer_end.ticks,
            self.catalog_bytes,
            self.record_bytes,
            self.source_bytes,
            self.package_bytes,
            self.startup_bytes,
        ];
        for (i, w) in words.into_iter().enumerate() {
            b[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        let target_end = 88 + crate::native_action::TARGET_BYTES;
        b[88..target_end].copy_from_slice(&self.target);
        b[target_end..].copy_from_slice(&self.startup_digest);
        Ok(b)
    }
    pub fn decode(b: &[u8]) -> Result<Self, MmSystemMemoryProtocolError> {
        if b.len() != MM_ORDINARY_HEADER_BYTES {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let w = |i: usize| u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        if w(0) != MM_ORDINARY_HEADER_REVISION || w(4) > u32::MAX as u64 {
            return Err(MmSystemMemoryProtocolError::InvalidField);
        }
        let v = Self {
            caller_local_la: RawHandle::from_raw_unchecked(w(1)),
            assembly_revision: w(2),
            package_instance: w(3),
            outer_end: AbsoluteDeadline::new(w(5), w(4) as u32),
            catalog_bytes: w(6),
            record_bytes: w(7),
            source_bytes: w(8),
            package_bytes: w(9),
            startup_bytes: w(10),
            target: b[88..88 + crate::native_action::TARGET_BYTES].try_into().unwrap(),
            startup_digest: b[88 + crate::native_action::TARGET_BYTES..].try_into().unwrap(),
        };
        v.validate()?;
        Ok(v)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmOrdinaryRequest {
    Begin {
        request: MmSystemMemoryRequestId,
        launch: u64,
        phase: MmOrdinaryPhase,
        offset: u64,
        length: u64,
        control: RawHandle,
        input: Option<RawHandle>,
        source: Option<RawHandle>,
    },
    Query {
        request: MmSystemMemoryRequestId,
        launch: u64,
    },
    Cancel {
        request: MmSystemMemoryRequestId,
        launch: u64,
    },
}
impl MmOrdinaryRequest {
    pub const fn request_id(self) -> MmSystemMemoryRequestId {
        match self {
            Self::Begin { request, .. }
            | Self::Query { request, .. }
            | Self::Cancel { request, .. } => request,
        }
    }
    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Begin {
                request, launch, ..
            }
            | Self::Query { request, launch }
            | Self::Cancel { request, launch } => [request.raw(), launch],
        }
    }
    pub const fn operation(self) -> OperationId {
        match self {
            Self::Begin { .. } => MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,
            Self::Query { .. } => MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY,
            Self::Cancel { .. } => MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL,
        }
    }
    pub const fn descriptor_word_count(self) -> usize {
        if matches!(self, Self::Begin { .. }) {
            3
        } else {
            0
        }
    }
    pub const fn descriptor_words(self) -> [u64; 3] {
        match self {
            Self::Begin {
                phase,
                offset,
                length,
                ..
            } => [phase as u64, offset, length],
            _ => [0; 3],
        }
    }
    pub const fn attachment_count(self) -> u8 {
        match self {
            Self::Begin { input, source, .. } => 1 + input.is_some() as u8 + source.is_some() as u8,
            _ => 0,
        }
    }
    pub fn is_canonical(self) -> bool {
        if self.inline_words()[1] == 0 {
            return false;
        }
        match self {
            Self::Begin {
                phase,
                offset,
                length,
                control,
                input,
                source,
                ..
            } => {
                if control
                    .decode()
                    .is_none_or(|p| p.kind != HandleType::Buffer)
                {
                    return false;
                }
                let buffer =
                    input.is_some_and(|h| h.decode().is_some_and(|p| p.kind == HandleType::Buffer));
                let source_ok = source
                    .is_some_and(|h| h.decode().is_some_and(|p| p.kind == HandleType::Source));
                match phase {
                    MmOrdinaryPhase::Header => {
                        offset == 0
                            && length == MM_ORDINARY_HEADER_BYTES as u64
                            && input.is_none()
                            && source.is_none()
                    }
                    MmOrdinaryPhase::Finalize => {
                        offset == 0 && length == 0 && input.is_none() && source.is_none()
                    }
                    MmOrdinaryPhase::SourceMove => length == 0 && input.is_none() && source_ok,
                    MmOrdinaryPhase::EnvironmentView => offset==0&&length==0&&source.is_none()&&input.is_some_and(|h|h.decode().is_some_and(|p|p.kind==HandleType::ServiceReference)),
                    _ => {
                        phase.is_chunk()
                            && length != 0
                            && offset.checked_add(length).is_some()
                            && buffer
                            && source.is_none()
                    }
                }
            }
            _ => true,
        }
    }
    pub fn decode(e: ReceivedInvocationEnvelope) -> Result<Self, MmSystemMemoryProtocolError> {
        if !e.is_well_formed()
            || !e.expects_reply
            || e.delegated
            || e.origin != e.current_sender
            || e.interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
            || e.inline_count != 2
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let request = MmSystemMemoryRequestId::new(e.inline_words[0])
            .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
        let launch = e.inline_words[1];
        let v = match e.operation {
            MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN => {
                let phase = MmOrdinaryPhase::from_raw(e.descriptor_words[0])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Self::Begin {
                    request,
                    launch,
                    phase,
                    offset: e.descriptor_words[1],
                    length: e.descriptor_words[2],
                    control: e.attachments[0],
                    input: (phase.is_chunk()||phase==MmOrdinaryPhase::EnvironmentView).then_some(e.attachments[1]),
                    source: (phase == MmOrdinaryPhase::SourceMove).then_some(e.attachments[1]),
                }
            }
            MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY => Self::Query { request, launch },
            MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL => Self::Cancel { request, launch },
            _ => return Err(MmSystemMemoryProtocolError::UnsupportedOperation),
        };
        if !v.is_canonical()
            || e.attachment_count != v.attachment_count()
            || e.descriptor_word_count as usize != v.descriptor_word_count()
            || e.descriptor_words[v.descriptor_word_count()..]
                .iter()
                .any(|w| *w != 0)
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        Ok(v)
    }
    /// Every Begin borrows the same Header. Source uses a canonical zero-bounds exact Move.
    pub fn encode_descriptor(
        self,
        deadline: AbsoluteDeadline,
        guard: Option<RawHandle>,
    ) -> Option<([u8; MM_ORDINARY_DESCRIPTOR_MAX_BYTES], usize)> {
        if !self.is_canonical()
            || !deadline.is_well_formed()
            || deadline.clock_epoch == 0
            || guard.is_some_and(|h| h.decode().is_none_or(|p| p.kind != HandleType::Reply))
        {
            return None;
        }
        let words = self.descriptor_word_count();
        let attachments = self.attachment_count();
        let after = InvocationDescriptorHeader::BYTE_LEN + 8 * words;
        let total = after + HandleAttachment::BYTE_LEN * attachments as usize;
        let mut b = [0; MM_ORDINARY_DESCRIPTOR_MAX_BYTES];
        let context = guard.map_or(0, RawHandle::raw);
        let h = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: if guard.is_some() {
                INVOCATION_DESCRIPTOR_OWN_GUARD
            } else {
                0
            },
            word_count: words as u16,
            attachment_count: attachments as u16,
            words_offset: if words == 0 {
                0
            } else {
                InvocationDescriptorHeader::BYTE_LEN as u32
            },
            attachments_offset: if attachments == 0 { 0 } else { after as u32 },
            total_bytes: total as u32,
            context_handle_low: context as u32,
            context_handle_high: (context >> 32) as u32,
        };
        b[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&h.to_le_bytes());
        for (i, w) in self.descriptor_words().into_iter().take(words).enumerate() {
            b[InvocationDescriptorHeader::BYTE_LEN + i * 8
                ..InvocationDescriptorHeader::BYTE_LEN + i * 8 + 8]
                .copy_from_slice(&w.to_le_bytes());
        }
        if let Self::Begin {
            control,
            input,
            source,
            ..
        } = self
        {
            let borrow = |handle, budget| HandleAttachment {
                handle,
                rights: BUFFER_RIGHT_READ,
                deadline_ticks: deadline.ticks,
                operation_budget_ceiling: budget,
                deadline_epoch: deadline.clock_epoch,
                transfer_mode: TransferMode::Borrow as u8,
                delegation_depth: 0,
                reserved: 0,
            };
            b[after..after + HandleAttachment::BYTE_LEN]
                .copy_from_slice(&borrow(control, 0).to_le_bytes());
            if let Some(input) = input {
                b[after + HandleAttachment::BYTE_LEN..total]
                    .copy_from_slice(&borrow(input, 1).to_le_bytes());
            }
            if let Some(source) = source {
                b[after + HandleAttachment::BYTE_LEN..total].copy_from_slice(
                    &HandleAttachment {
                        handle: source,
                        rights: 0,
                        deadline_ticks: 0,
                        operation_budget_ceiling: 0,
                        deadline_epoch: 0,
                        transfer_mode: TransferMode::Move as u8,
                        delegation_depth: 0,
                        reserved: 0,
                    }
                    .to_le_bytes(),
                );
            }
        }
        Some((b, total))
    }
}
#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmOrdinaryState {
    Receiving = 1,
    Checked = 2,
    Building = 3,
    Closing = 4,
    Settled = 5,
    NoCreator = 6,
    Prepared = 7,
    Transferred = 8,
}
impl MmOrdinaryState {
    pub const fn from_raw(v: u64) -> Option<Self> {
        match v {
            1 => Some(Self::Receiving),
            2 => Some(Self::Checked),
            3 => Some(Self::Building),
            4 => Some(Self::Closing),
            5 => Some(Self::Settled),
            6 => Some(Self::NoCreator),
            7 => Some(Self::Prepared),
            8 => Some(Self::Transferred),
            _ => None,
        }
    }
}

/// Fixed metadata sent back by the MM after original StartPrepare. It carries no callable
/// authority, mapping rows, or seal digest; the kernel revalidates the retained AS seal.
pub const MM_ORDINARY_PREPARED_METADATA_MAGIC: u64 = u64::from_le_bytes(*b"SOSMMPD1");
pub const MM_ORDINARY_PREPARED_METADATA_REVISION: u64 = 1;
pub const MM_ORDINARY_PREPARED_METADATA_WORDS: usize = 17;
pub const MM_ORDINARY_PREPARED_METADATA_BYTES: usize = MM_ORDINARY_PREPARED_METADATA_WORDS * 8;
pub const MM_ORDINARY_PREPARED_MOVE_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 2 * HandleAttachment::BYTE_LEN;

/// The sole ordinary Prepared result batch: unique AS, then the immutable
/// SnapshotControlBuffer whose original read bounds are retained exactly.
pub fn encode_ordinary_prepared_move_descriptor(
    address_space: RawHandle, metadata: RawHandle, deadline: AbsoluteDeadline,
) -> Option<[u8; MM_ORDINARY_PREPARED_MOVE_DESCRIPTOR_BYTES]> {
    if address_space.decode()?.kind != HandleType::AddressSpace
        || metadata.decode()?.kind != HandleType::Buffer
        || !deadline.is_well_formed() || deadline.clock_epoch == 0
    { return None; }
    let header = InvocationDescriptorHeader {
        abi_revision: crate::kernel_abi::KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
        flags: 0, word_count: 0, attachment_count: 2, words_offset: 0,
        attachments_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
        total_bytes: MM_ORDINARY_PREPARED_MOVE_DESCRIPTOR_BYTES as u32,
        context_handle_low: 0, context_handle_high: 0,
    };
    let as_move = HandleAttachment {
        handle: address_space, rights: 0, deadline_ticks: 0, deadline_epoch: 0,
        operation_budget_ceiling: 0, transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0, reserved: 0,
    };
    let metadata_move = HandleAttachment {
        handle: metadata, rights: BUFFER_RIGHT_READ,
        deadline_ticks: deadline.ticks, deadline_epoch: deadline.clock_epoch,
        operation_budget_ceiling: 0, transfer_mode: TransferMode::Move as u8,
        delegation_depth: 0, reserved: 0,
    };
    let mut bytes = [0; MM_ORDINARY_PREPARED_MOVE_DESCRIPTOR_BYTES];
    let offset = InvocationDescriptorHeader::BYTE_LEN;
    bytes[..offset].copy_from_slice(&header.to_le_bytes());
    bytes[offset..offset + HandleAttachment::BYTE_LEN].copy_from_slice(&as_move.to_le_bytes());
    bytes[offset + HandleAttachment::BYTE_LEN..].copy_from_slice(&metadata_move.to_le_bytes());
    Some(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmOrdinaryPreparedMetadata {
    pub creator_key: u64,
    pub address_space: crate::kernel_abi::MemoryControlAddressSpaceIdentity,
    pub seal_generation: u64,
    pub layout_generation: u32,
    pub start_words: [u64; 11],
}

impl MmOrdinaryPreparedMetadata {
    pub fn validate(self) -> Result<(), MmSystemMemoryProtocolError> {
        use crate::kernel_abi::{ExecutionClass, KERNEL_ABI_REVISION};

        let words = self.start_words;
        let abi_revision = words[3] as u32;
        let execution_class = ExecutionClass::from_raw((words[3] >> 32) as u32);
        if self.creator_key == 0
            || self.address_space.generation() == 0
            || self.seal_generation == 0
            || self.layout_generation == 0
            || words[0] == 0 // PackageInstanceId
            || words[1] == 0 // LaunchOperationId
            || words[2] == 0 // AssemblyRevision
            || abi_revision != KERNEL_ABI_REVISION
            || execution_class.is_none_or(|class| class == ExecutionClass::None)
            || words[4] == 0 // entry MappingId
            || words[6] == 0 // stack MappingId
            || (words[8] == 0 && words[9] != 0) // absent TLS has no offset
            || words[10] != 0
        // StartPrepare reserved word
        {
            return Err(MmSystemMemoryProtocolError::InvalidField);
        }
        Ok(())
    }

    pub fn encode(
        self,
    ) -> Result<[u8; MM_ORDINARY_PREPARED_METADATA_BYTES], MmSystemMemoryProtocolError> {
        self.validate()?;
        let mut bytes = [0; MM_ORDINARY_PREPARED_METADATA_BYTES];
        let mut words = [0; MM_ORDINARY_PREPARED_METADATA_WORDS];
        words[0] = MM_ORDINARY_PREPARED_METADATA_MAGIC;
        words[1] = MM_ORDINARY_PREPARED_METADATA_REVISION;
        words[2] = self.creator_key;
        words[3] = self.address_space.raw();
        words[4] = self.seal_generation;
        words[5] = u64::from(self.layout_generation);
        words[6..17].copy_from_slice(&self.start_words);
        for (index, word) in words.into_iter().enumerate() {
            bytes[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MmSystemMemoryProtocolError> {
        if bytes.len() != MM_ORDINARY_PREPARED_METADATA_BYTES {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let mut words = [0; MM_ORDINARY_PREPARED_METADATA_WORDS];
        for (index, word) in words.iter_mut().enumerate() {
            let encoded: [u8; 8] = bytes[index * 8..index * 8 + 8]
                .try_into()
                .map_err(|_| MmSystemMemoryProtocolError::InvalidShape)?;
            *word = u64::from_le_bytes(encoded);
        }
        if words[0] != MM_ORDINARY_PREPARED_METADATA_MAGIC
            || words[1] != MM_ORDINARY_PREPARED_METADATA_REVISION
            || words[5] >> 32 != 0
        {
            return Err(MmSystemMemoryProtocolError::InvalidField);
        }
        let address_space =
            crate::kernel_abi::MemoryControlAddressSpaceIdentity::from_raw(words[3])
                .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
        let metadata = Self {
            creator_key: words[2],
            address_space,
            seal_generation: words[4],
            layout_generation: words[5] as u32,
            start_words: words[6..17]
                .try_into()
                .map_err(|_| MmSystemMemoryProtocolError::InvalidShape)?,
        };
        metadata.validate()?;
        Ok(metadata)
    }
}

const _: () = assert!(
    MM_ORDINARY_PREPARED_METADATA_BYTES
        <= crate::kernel_abi::PROCESS_CONTROL_BUFFER_MAX_BYTES as usize
);

#[cfg(test)]
mod prepared_metadata_tests {
    use super::*;
    use crate::kernel_abi::{ExecutionClass, KERNEL_ABI_REVISION};

    fn fixture() -> MmOrdinaryPreparedMetadata {
        MmOrdinaryPreparedMetadata {
            creator_key: 7,
            address_space: crate::kernel_abi::MemoryControlAddressSpaceIdentity::new(3, 5).unwrap(),
            seal_generation: 11,
            layout_generation: 13,
            start_words: [
                17,
                19,
                23,
                u64::from(KERNEL_ABI_REVISION) | ((ExecutionClass::NativeRv64Integer as u64) << 32),
                29,
                0,
                31,
                4096,
                0,
                0,
                0,
            ],
        }
    }

    fn put_word(bytes: &mut [u8], index: usize, word: u64) {
        bytes[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }

    #[test]
    fn prepared_metadata_is_exact_canonical_136_byte_projection() {
        let metadata = fixture();
        let bytes = metadata.encode().unwrap();
        assert_eq!(bytes.len(), 136);
        assert_eq!(&bytes[..8], b"SOSMMPD1");
        assert_eq!(MmOrdinaryPreparedMetadata::decode(&bytes), Ok(metadata));
        assert!(MmOrdinaryPreparedMetadata::decode(&bytes[..135]).is_err());
        let mut extra = [0u8; MM_ORDINARY_PREPARED_METADATA_BYTES + 1];
        extra[..MM_ORDINARY_PREPARED_METADATA_BYTES].copy_from_slice(&bytes);
        assert!(MmOrdinaryPreparedMetadata::decode(&extra).is_err());
    }

    #[test]
    fn prepared_metadata_rejects_bad_versions_reserved_and_layout_generation_shape() {
        let canonical = fixture().encode().unwrap();
        for (index, value) in [
            (0, 0),
            (1, MM_ORDINARY_PREPARED_METADATA_REVISION + 1),
            (2, 0),
            (3, 3), // generation zero
            (4, 0),
            (5, 0),
            (5, 1u64 << 32 | 13),
            (16, 1),
        ] {
            let mut changed = canonical;
            put_word(&mut changed, index, value);
            assert!(
                MmOrdinaryPreparedMetadata::decode(&changed).is_err(),
                "word {index}"
            );
        }
    }

    #[test]
    fn prepared_metadata_validates_original_start_prepare_words() {
        let canonical = fixture();
        for (index, value) in [
            (0, 0),                                                   // package
            (1, 0),                                                   // launch
            (2, 0),                                                   // assembly
            (3, (u64::from(KERNEL_ABI_REVISION) + 1) | (1u64 << 32)), // ABI
            (3, u64::from(KERNEL_ABI_REVISION)),                      // ExecutionClass::None
            (3, u64::from(KERNEL_ABI_REVISION) | (2u64 << 32)),       // unknown class
            (4, 0),                                                   // entry MappingId
            (6, 0),                                                   // stack MappingId
            (9, 1),  // absent TLS with nonzero offset
            (10, 1), // reserved
        ] {
            let mut start_words = canonical.start_words;
            start_words[index] = value;
            assert!(
                MmOrdinaryPreparedMetadata {
                    start_words,
                    ..canonical
                }
                .encode()
                .is_err(),
                "StartPrepare word {index}"
            );
        }
    }
}
