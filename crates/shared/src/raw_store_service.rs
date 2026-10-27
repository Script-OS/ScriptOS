//! Authority-free wire contract for the SYSTEM persistent raw-store interface.
//!
//! The provider derives `StoreDomainId` from the kernel-authenticated caller identity. Requests
//! never carry a domain, PID, workspace id, device address or physical offset. All calls are
//! direct `Start` invocations; delegation and caller drift fail before business-state lookup.

use crate::kernel_abi::{
    AbsoluteDeadline, BufferLocalWindowObservation, HandleAttachment, HandleType,
    InvocationDescriptorHeader, InvocationResultEnvelope, KernelStatus, OperationId, RawHandle,
    ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind, TransferMode,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE, INVOCATION_DESCRIPTOR_OWN_GUARD, KERNEL_ABI_REVISION,
};
use crate::raw_store::{
    RawStoreDomainId, RawStoreSessionState, RAW_STORE_ARENA_OFFSET, RAW_STORE_FORMAT_VERSION,
    RAW_STORE_MAX_TRANSFER_BYTES, RAW_STORE_MINIMUM_CAPACITY_BYTES,
    RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
#[cfg(feature = "raw-store-format")]
use crate::raw_store::{
    RawStoreFormatError, RawStoreFreshObjectPutStream, RawStoreMutationAdmission,
    RawStoreMutationIntent, RawStoreObjectPutIntent, RawStoreObjectReleaseIntent,
    RawStoreReceiptCowPath, RawStoreRefCasIntent, RawStoreTransactionOperation,
    RawStoreVerifiedObjectPutPayload, RawStoreWalkedReceiptEntry,
};

pub const RAW_STORE_SERVICE_INTERFACE_ID: [u64; 2] = [0x534f_5352_4157_5354, 0x0000_0000_0000_0001];
pub const RAW_STORE_SERVICE_INTERFACE_REVISION: u32 = 1;
pub const RAW_STORE_SERVICE_OPERATION_SET_ID: u64 = 0x534f_5352_4157_0001;
pub const RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION: u32 = 2;

pub const RAW_STORE_OPERATION_DESCRIBE_SESSION: OperationId = OperationId(1);
pub const RAW_STORE_OPERATION_READ_OBJECT_RANGE: OperationId = OperationId(2);
pub const RAW_STORE_OPERATION_READ_REF: OperationId = OperationId(3);
pub const RAW_STORE_OPERATION_DESCRIBE_CAPACITY: OperationId = OperationId(4);
pub const RAW_STORE_OPERATION_BEGIN_OBJECT_PUT: OperationId = OperationId(5);
pub const RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK: OperationId = OperationId(6);
pub const RAW_STORE_OPERATION_COMMIT_OBJECT_PUT: OperationId = OperationId(7);
pub const RAW_STORE_OPERATION_ABORT_OBJECT_PUT: OperationId = OperationId(8);
pub const RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF: OperationId = OperationId(9);
pub const RAW_STORE_OPERATION_RELEASE_OBJECT: OperationId = OperationId(10);
pub const RAW_STORE_OPERATION_PROBE_READY: OperationId = OperationId(11);
pub const RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM: OperationId = OperationId(12);
pub const RAW_STORE_SERVICE_OPERATIONS: [OperationId; 12] = [
    RAW_STORE_OPERATION_DESCRIBE_SESSION,
    RAW_STORE_OPERATION_READ_OBJECT_RANGE,
    RAW_STORE_OPERATION_READ_REF,
    RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
    RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
    RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
    RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
    RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
    RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
    RAW_STORE_OPERATION_RELEASE_OBJECT,
    RAW_STORE_OPERATION_PROBE_READY,
    RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
];

pub const RAW_STORE_SERVICE_MAX_OBJECT_BYTES: u64 = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES;
pub const RAW_STORE_SERVICE_MAX_CHUNK_BYTES: u64 = RAW_STORE_MAX_TRANSFER_BYTES;
pub const RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT: usize =
    RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize / RAW_STORE_PAGE_BYTES;
pub const RAW_STORE_OBJECT_PUT_STAGING_BYTES_PER_SLOT: usize =
    RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT * RAW_STORE_PAGE_BYTES;
pub const RAW_STORE_SESSION_OBSERVATION_BYTES: usize = 264;
pub const RAW_STORE_REF_OBSERVATION_BYTES: usize = 56;
pub const RAW_STORE_BUFFER_DESCRIPTOR_MAX_BYTES: usize = InvocationDescriptorHeader::BYTE_LEN
    + 13 * core::mem::size_of::<u64>()
    + HandleAttachment::BYTE_LEN;

const RAW_STORE_SESSION_OBSERVATION_MAGIC: [u8; 8] = *b"SOSRSES2";
const RAW_STORE_REF_OBSERVATION_MAGIC: [u8; 8] = *b"SOSRREF1";
const RAW_STORE_OBSERVATION_REVISION: u16 = 1;
const RAW_STORE_SESSION_OBSERVATION_REVISION: u16 = 2;
pub const RAW_STORE_PROVIDER_MAX_DOMAINS: usize = 16;

/// Allocation-tree COW pages for a mounted committed capacity.
#[cfg(feature = "raw-store-format")]
pub fn allocation_tree_pages_for_capacity(capacity: u64) -> Option<usize> {
    use crate::raw_store::{RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES, RAW_STORE_TREE_INTERNAL_MAX_ENTRIES};
    if capacity < RAW_STORE_MINIMUM_CAPACITY_BYTES
        || capacity < RAW_STORE_ARENA_OFFSET
        || (capacity - RAW_STORE_ARENA_OFFSET) % RAW_STORE_SEGMENT_BYTES != 0
    {
        return None;
    }
    let segments = (capacity - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES;
    let segments = usize::try_from(segments).ok()?;
    if segments == 0 || segments > crate::system_boot::RAW_STORE_MOUNT_MAX_SEGMENT_COUNT {
        return None;
    }
    let mut level = segments.div_ceil(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES);
    let mut pages = level;
    while level > 1 {
        level = level.div_ceil(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES);
        pages = pages.checked_add(level)?;
    }
    Some(pages)
}

/// Conservative physical bytes for one complete Audit ObjectPut and Head CAS.
#[cfg(feature = "raw-store-format")]
pub fn audit_batch_physical_floor(capacity: u64) -> Option<u64> {
    use crate::raw_store::{
        RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES, RAW_STORE_OBJECT_HEADER_BYTES,
        RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES, RAW_STORE_REF_COW_MAX_AUTHORED_PAGES,
    };
    let allocation_pages = allocation_tree_pages_for_capacity(capacity)? as u64;
    let record_pages = (RAW_STORE_OBJECT_HEADER_BYTES as u64)
        .checked_add(crate::audit_checkpoint::MAX_BYTES as u64)?
        .div_ceil(RAW_STORE_PAGE_BYTES as u64);
    let pages = 2 * RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES as u64
        + RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES as u64
        + 2 * RAW_STORE_REF_COW_MAX_AUTHORED_PAGES as u64
        + record_pages
        + 2 * allocation_pages
        + 4;
    pages.checked_mul(RAW_STORE_PAGE_BYTES as u64)
}

/// Physical bytes that an Audit ObjectPut must leave for its following Head CAS.
#[cfg(feature = "raw-store-format")]
pub fn audit_head_cas_physical_floor(capacity: u64) -> Option<u64> {
    use crate::raw_store::{
        RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES, RAW_STORE_REF_COW_MAX_AUTHORED_PAGES,
    };
    let pages = RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES
        .checked_add(RAW_STORE_REF_COW_MAX_AUTHORED_PAGES)?
        .checked_add(allocation_tree_pages_for_capacity(capacity)?)?
        .checked_add(2)?;
    (pages as u64).checked_mul(RAW_STORE_PAGE_BYTES as u64)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreEncodedBufferDescriptor {
    bytes: [u8; RAW_STORE_BUFFER_DESCRIPTOR_MAX_BYTES],
    total_bytes: usize,
}

impl RawStoreEncodedBufferDescriptor {
    pub const fn len(&self) -> usize {
        self.total_bytes
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.total_bytes]
    }
}

impl AsRef<[u8]> for RawStoreEncodedBufferDescriptor {
    fn as_ref(&self) -> &[u8] {
        self.as_bytes()
    }
}

impl core::ops::Deref for RawStoreEncodedBufferDescriptor {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        self.as_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreBootDomainBinding {
    pub root_role_id: u64,
    pub domain: RawStoreDomainId,
    /// Provider-local machine policy, not a request field or an Invoke handle right. Bit N
    /// represents OperationId(N + 1). The operation set is stored without image pointers;
    /// Ready still hashes its count and original ascending u32 IDs, never this representation.
    pub operation_mask: u16,
}

impl RawStoreBootDomainBinding {
    pub const fn allows_operation(self, operation: OperationId) -> bool {
        operation.0 != 0
            && operation.0 <= RAW_STORE_SERVICE_OPERATIONS.len() as u32
            && self.operation_mask & (1u16 << (operation.0 - 1)) != 0
    }
}

// This interface deliberately has dense IDs. Changing that vocabulary requires revisiting
// both its wire contract and this finite provider policy, not silently truncating a bit shift.
const _: () = {
    assert!(!RAW_STORE_SERVICE_OPERATIONS.is_empty());
    assert!(RAW_STORE_SERVICE_OPERATIONS.len() <= u16::BITS as usize);
    let mut index = 0;
    while index < RAW_STORE_SERVICE_OPERATIONS.len() {
        assert!(RAW_STORE_SERVICE_OPERATIONS[index].0 == index as u32 + 1);
        index += 1;
    }
};
pub const RAW_STORE_KNOWN_OPERATION_MASK: u16 =
    u16::MAX >> (u16::BITS - RAW_STORE_SERVICE_OPERATIONS.len() as u32);

pub const fn raw_store_operation_mask_is_canonical(mask: u16) -> bool {
    mask != 0 && mask & !RAW_STORE_KNOWN_OPERATION_MASK == 0
}

/// Compile the canonical nonempty operation list into pointer-free provider policy.
/// Reject duplicates, reordering and unknown IDs instead of normalizing an ambiguous policy.
pub const fn raw_store_boot_operation_mask(operations: &[OperationId]) -> Option<u16> {
    if operations.is_empty() || operations.len() > RAW_STORE_SERVICE_OPERATIONS.len() {
        return None;
    }
    let mut mask = 0;
    let mut prior = 0;
    let mut index = 0;
    while index < operations.len() {
        let operation = operations[index].0;
        if operation <= prior || operation > RAW_STORE_SERVICE_OPERATIONS.len() as u32 {
            return None;
        }
        mask |= 1u16 << (operation - 1);
        prior = operation;
        index += 1;
    }
    Some(mask)
}

pub const fn raw_store_boot_domain_bindings_are_canonical(
    bindings: &[RawStoreBootDomainBinding],
) -> bool {
    if bindings.len() > RAW_STORE_PROVIDER_MAX_DOMAINS {
        return false;
    }
    let mut index = 0;
    while index < bindings.len() {
        if bindings[index].root_role_id == 0
            || (index != 0 && bindings[index - 1].root_role_id >= bindings[index].root_role_id)
            || bindings[index].operation_mask == 0
            || bindings[index].operation_mask & !RAW_STORE_KNOWN_OPERATION_MASK != 0
        {
            return false;
        }
        let mut prior = 0;
        while prior < index {
            if bindings[prior].domain.raw() == bindings[index].domain.raw() {
                return false;
            }
            prior += 1;
        }
        index += 1;
    }
    true
}

/// Validate the provider's fixed, numeric raw-domain slot order.
pub const fn raw_store_provider_domains_are_canonical(domains: &[RawStoreDomainId]) -> bool {
    if domains.len() > RAW_STORE_PROVIDER_MAX_DOMAINS {
        return false;
    }
    let mut index = 0;
    while index < domains.len() {
        if domains[index].raw() == 0
            || (index != 0 && domains[index - 1].raw() >= domains[index].raw())
        {
            return false;
        }
        index += 1;
    }
    true
}

/// Authorize one direct boot request and resolve its persistent domain before request decoding,
/// Buffer access or business lookup. The runtime supplies its actual current Receive envelope;
/// this helper cannot authenticate arbitrary bytes. Policy selectors come only from the machine.
pub fn authorize_raw_store_boot_request(
    envelope: ReceivedInvocationEnvelope,
    active_boot_generation: u64,
    system_workspace_id: u64,
    bindings: &[RawStoreBootDomainBinding],
) -> Option<RawStoreDomainId> {
    let caller = envelope.origin;
    if active_boot_generation == 0
        || system_workspace_id == 0
        || !raw_store_boot_domain_bindings_are_canonical(bindings)
        || !envelope.is_well_formed()
        || !envelope.expects_reply
        || envelope.delegated
        || caller != envelope.current_sender
        || caller.subject_kind != ReceivedSubjectKind::BootRoot
        || caller.issuer_kind != ReceivedIssuerKind::BootServiceSet
        || caller.subject_primary != active_boot_generation
        || caller.issuer_revision != active_boot_generation
        || caller.workspace_id != system_workspace_id
    {
        return None;
    }
    bindings
        .iter()
        .find(|binding| {
            binding.root_role_id == caller.subject_role
                && binding.allows_operation(envelope.operation)
        })
        .map(|binding| binding.domain)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreEndpointRequest {
    DescribeSession {
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadObjectRange {
        object_id: [u64; 4],
        object_offset: u64,
        requested_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    ReadRef {
        ref_key: [u64; 4],
        buffer_offset: u64,
        buffer: RawHandle,
    },
    DescribeCapacity,
    /// Remaining monotonic allocation space; unlike domain charge, this cannot be reclaimed.
    DescribePhysicalHeadroom,
    /// Mounted-provider readiness without a Buffer or domain-charge scan.
    ProbeReady,
    BeginObjectPut {
        operation_id: u64,
        expected_object_id: [u64; 4],
        total_bytes: u64,
    },
    WriteObjectChunk {
        operation_id: u64,
        object_offset: u64,
        chunk_bytes: u64,
        buffer_offset: u64,
        buffer: RawHandle,
    },
    CommitObjectPut {
        operation_id: u64,
    },
    AbortObjectPut {
        operation_id: u64,
    },
    CompareExchangeRef {
        operation_id: u64,
        ref_key: [u64; 4],
        expected_object_id: [u64; 4],
        expected_ref_sequence: u64,
        desired_object_id: [u64; 4],
    },
    ReleaseObject {
        operation_id: u64,
        object_id: [u64; 4],
    },
}

impl RawStoreEndpointRequest {
    pub const fn inline_count(self) -> u8 {
        match self {
            Self::DescribeSession { .. }
            | Self::ReadObjectRange { .. }
            | Self::ReadRef { .. }
            | Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady => 0,
            Self::BeginObjectPut { .. } | Self::WriteObjectChunk { .. } => 2,
            Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. }
            | Self::ReleaseObject { .. } => 1,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::DescribeSession { .. }
            | Self::ReadObjectRange { .. }
            | Self::ReadRef { .. }
            | Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady => [0, 0],
            Self::BeginObjectPut {
                operation_id,
                total_bytes,
                ..
            } => [operation_id, total_bytes],
            Self::WriteObjectChunk {
                operation_id,
                object_offset,
                ..
            } => [operation_id, object_offset],
            Self::CommitObjectPut { operation_id }
            | Self::AbortObjectPut { operation_id }
            | Self::CompareExchangeRef { operation_id, .. }
            | Self::ReleaseObject { operation_id, .. } => [operation_id, 0],
        }
    }

    pub const fn descriptor_word_count(self) -> u8 {
        match self {
            Self::DescribeSession { .. } => 1,
            Self::ReadObjectRange { .. } => 7,
            Self::ReadRef { .. } => 5,
            Self::BeginObjectPut { .. } => 4,
            Self::WriteObjectChunk { .. } => 2,
            Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. } => 0,
            Self::CompareExchangeRef { .. } => 13,
            Self::ReleaseObject { .. } => 4,
        }
    }

    pub const fn attachment_count(self) -> u8 {
        match self {
            Self::DescribeSession { .. }
            | Self::ReadObjectRange { .. }
            | Self::ReadRef { .. }
            | Self::WriteObjectChunk { .. } => 1,
            Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::BeginObjectPut { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. }
            | Self::ReleaseObject { .. } => 0,
        }
    }

    pub fn encode_buffer_descriptor(
        self,
        deadline: AbsoluteDeadline,
    ) -> Option<RawStoreEncodedBufferDescriptor> {
        if !self.is_canonical() || !deadline.is_well_formed() || deadline.clock_epoch == 0 {
            return None;
        }

        let (descriptor_words, descriptor_word_count, attachment) = match self {
            Self::DescribeSession {
                buffer_offset,
                buffer,
            } => {
                let mut words = [0u64; 13];
                words[0] = buffer_offset;
                let attachment = HandleAttachment {
                    handle: buffer,
                    rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                    deadline_ticks: deadline.ticks,
                    // DescribeLocalWindow requires one operation unit before provider access.
                    operation_budget_ceiling: 1,
                    deadline_epoch: deadline.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                };
                (words, 1usize, Some(attachment))
            }
            Self::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                buffer_offset,
                buffer,
            } => {
                let mut words = [0u64; 13];
                words[..4].copy_from_slice(&object_id);
                words[4] = object_offset;
                words[5] = requested_bytes;
                words[6] = buffer_offset;
                let attachment = HandleAttachment {
                    handle: buffer,
                    rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                    deadline_ticks: deadline.ticks,
                    // DescribeLocalWindow requires one operation unit before provider access.
                    operation_budget_ceiling: 1,
                    deadline_epoch: deadline.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                };
                (words, 7usize, Some(attachment))
            }
            Self::ReadRef {
                ref_key,
                buffer_offset,
                buffer,
            } => {
                let mut words = [0u64; 13];
                words[..4].copy_from_slice(&ref_key);
                words[4] = buffer_offset;
                let attachment = HandleAttachment {
                    handle: buffer,
                    rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                    deadline_ticks: deadline.ticks,
                    // DescribeLocalWindow requires one operation unit before provider access.
                    operation_budget_ceiling: 1,
                    deadline_epoch: deadline.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                };
                (words, 5usize, Some(attachment))
            }
            Self::BeginObjectPut {
                expected_object_id, ..
            } => {
                let mut words = [0u64; 13];
                words[..4].copy_from_slice(&expected_object_id);
                (words, 4usize, None)
            }
            Self::WriteObjectChunk {
                chunk_bytes,
                buffer_offset,
                buffer,
                ..
            } => {
                let mut words = [0u64; 13];
                words[0] = chunk_bytes;
                words[1] = buffer_offset;
                let attachment = HandleAttachment {
                    handle: buffer,
                    // The assembler raw window is sealed WriteTransferred, and the bulk custody
                    // gate requires the requested rights to equal the sealed share mode exactly
                    // (ReadBorrowed→Read, WriteTransferred→ReadWrite). Requesting Read-only here
                    // made every WriteObjectChunk invoke fail at the kernel bulk gate with
                    // OperationDenied (§433). Same adjudication as the block Write attachment:
                    // the business operation still only reads the chunk bytes, but the exclusive
                    // custody hands the provider an RW mapping, so the attachment must say RW.
                    rights: BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
                    deadline_ticks: deadline.ticks,
                    // DescribeLocalWindow requires one operation unit before provider access.
                    operation_budget_ceiling: 1,
                    deadline_epoch: deadline.clock_epoch,
                    transfer_mode: TransferMode::Borrow as u8,
                    delegation_depth: 0,
                    reserved: 0,
                };
                (words, 2usize, Some(attachment))
            }
            Self::CompareExchangeRef {
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
                ..
            } => {
                let mut words = [0u64; 13];
                words[..4].copy_from_slice(&ref_key);
                words[4..8].copy_from_slice(&expected_object_id);
                words[8] = expected_ref_sequence;
                words[9..13].copy_from_slice(&desired_object_id);
                (words, 13usize, None)
            }
            Self::ReleaseObject { object_id, .. } => {
                let mut words = [0u64; 13];
                words[..4].copy_from_slice(&object_id);
                (words, 4usize, None)
            }
            Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. } => return None,
        };
        if attachment.is_some_and(|attachment| !is_buffer(attachment.handle)) {
            return None;
        }

        let words_bytes = descriptor_word_count.checked_mul(core::mem::size_of::<u64>())?;
        let after_words = InvocationDescriptorHeader::BYTE_LEN.checked_add(words_bytes)?;
        let attachment_count = if attachment.is_some() { 1usize } else { 0usize };
        let attachments_offset = if attachment_count == 0 {
            0
        } else {
            after_words
        };
        let total_bytes = after_words.checked_add(attachment_count * HandleAttachment::BYTE_LEN)?;
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: 0,
            word_count: descriptor_word_count as u16,
            attachment_count: attachment_count as u16,
            words_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
            attachments_offset: attachments_offset as u32,
            total_bytes: total_bytes as u32,
            context_handle_low: 0,
            context_handle_high: 0,
        };
        let mut bytes = [0u8; RAW_STORE_BUFFER_DESCRIPTOR_MAX_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        let mut offset = InvocationDescriptorHeader::BYTE_LEN;
        for word in descriptor_words.iter().take(descriptor_word_count) {
            bytes[offset..offset + core::mem::size_of::<u64>()]
                .copy_from_slice(&word.to_le_bytes());
            offset += core::mem::size_of::<u64>();
        }
        if let Some(attachment) = attachment {
            bytes[attachments_offset..total_bytes].copy_from_slice(&attachment.to_le_bytes());
        }
        Some(RawStoreEncodedBufferDescriptor { bytes, total_bytes })
    }

    /// Carry the exact received Reply as an OwnGuard without changing business data.
    pub fn encode_buffer_descriptor_with_guard(
        self,
        deadline: AbsoluteDeadline,
        guard: RawHandle,
    ) -> Option<RawStoreEncodedBufferDescriptor> {
        if self.descriptor_word_count() == 0 && self.attachment_count() == 0 {
            return None;
        }
        if guard.decode()?.kind != HandleType::Reply {
            return None;
        }
        let mut descriptor = self.encode_buffer_descriptor(deadline)?;
        let mut header = InvocationDescriptorHeader::from_le_bytes(
            descriptor.bytes[..InvocationDescriptorHeader::BYTE_LEN]
                .try_into().ok()?,
        );
        header.flags = INVOCATION_DESCRIPTOR_OWN_GUARD;
        header.context_handle_low = guard.raw() as u32;
        header.context_handle_high = (guard.raw() >> 32) as u32;
        descriptor.bytes[..InvocationDescriptorHeader::BYTE_LEN]
            .copy_from_slice(&header.to_le_bytes());
        Some(descriptor)
    }

    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, RawStoreServiceProtocolError> {
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != RAW_STORE_SERVICE_INTERFACE_REVISION
        {
            return Err(RawStoreServiceProtocolError::InvalidShape);
        }
        let words = envelope.descriptor_words;
        let buffer = envelope.attachments[0];
        match envelope.operation {
            RAW_STORE_OPERATION_DESCRIBE_SESSION
                if scalar_shape(envelope, 0, 1, 1)
                    && is_buffer(buffer)
                    && words[0]
                        .checked_add(RAW_STORE_SESSION_OBSERVATION_BYTES as u64)
                        .is_some() =>
            {
                Ok(Self::DescribeSession {
                    buffer_offset: words[0],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_READ_OBJECT_RANGE
                if scalar_shape(envelope, 0, 7, 1)
                    && is_buffer(buffer)
                    && !words_are_zero(&words[..4])
                    && words[5] != 0
                    && words[5] <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && words[4].checked_add(words[5]).is_some()
                    && words[6].checked_add(words[5]).is_some() =>
            {
                Ok(Self::ReadObjectRange {
                    object_id: words[..4].try_into().expect("four-word object id"),
                    object_offset: words[4],
                    requested_bytes: words[5],
                    buffer_offset: words[6],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_READ_REF
                if scalar_shape(envelope, 0, 5, 1)
                    && is_buffer(buffer)
                    && !words_are_zero(&words[..4])
                    && words[4]
                        .checked_add(RAW_STORE_REF_OBSERVATION_BYTES as u64)
                        .is_some() =>
            {
                Ok(Self::ReadRef {
                    ref_key: words[..4].try_into().expect("four-word ref key"),
                    buffer_offset: words[4],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_DESCRIBE_CAPACITY if scalar_shape(envelope, 0, 0, 0) => {
                Ok(Self::DescribeCapacity)
            }
            RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM
                if scalar_shape(envelope, 0, 0, 0) =>
            {
                Ok(Self::DescribePhysicalHeadroom)
            }
            RAW_STORE_OPERATION_PROBE_READY if scalar_shape(envelope, 0, 0, 0) => {
                Ok(Self::ProbeReady)
            }
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
                if scalar_shape(envelope, 2, 4, 0)
                    && envelope.inline_words[0] != 0
                    && envelope.inline_words[1] <= RAW_STORE_SERVICE_MAX_OBJECT_BYTES
                    && !words_are_zero(&words[..4]) =>
            {
                Ok(Self::BeginObjectPut {
                    operation_id: envelope.inline_words[0],
                    expected_object_id: words[..4]
                        .try_into()
                        .expect("four-word expected object id"),
                    total_bytes: envelope.inline_words[1],
                })
            }
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
                if scalar_shape(envelope, 2, 2, 1)
                    && envelope.inline_words[0] != 0
                    && is_buffer(buffer)
                    && words[0] != 0
                    && words[0] <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && envelope.inline_words[1].checked_add(words[0]).is_some()
                    && words[1].checked_add(words[0]).is_some() =>
            {
                Ok(Self::WriteObjectChunk {
                    operation_id: envelope.inline_words[0],
                    object_offset: envelope.inline_words[1],
                    chunk_bytes: words[0],
                    buffer_offset: words[1],
                    buffer,
                })
            }
            RAW_STORE_OPERATION_COMMIT_OBJECT_PUT if scalar_shape(envelope, 1, 0, 0) => {
                Ok(Self::CommitObjectPut {
                    operation_id: envelope.inline_words[0],
                })
            }
            RAW_STORE_OPERATION_ABORT_OBJECT_PUT if scalar_shape(envelope, 1, 0, 0) => {
                Ok(Self::AbortObjectPut {
                    operation_id: envelope.inline_words[0],
                })
            }
            RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
                if scalar_shape(envelope, 1, 13, 0)
                    && !words_are_zero(&words[..4])
                    && object_sequence_pair_is_valid(&words[4..8], words[8])
                    && words[8] != u64::MAX
                    && !(words_are_zero(&words[4..8]) && words_are_zero(&words[9..13])) =>
            {
                Ok(Self::CompareExchangeRef {
                    operation_id: envelope.inline_words[0],
                    ref_key: words[..4].try_into().expect("four-word ref key"),
                    expected_object_id: words[4..8]
                        .try_into()
                        .expect("four-word expected object id"),
                    expected_ref_sequence: words[8],
                    desired_object_id: words[9..13]
                        .try_into()
                        .expect("four-word desired object id"),
                })
            }
            RAW_STORE_OPERATION_RELEASE_OBJECT
                if scalar_shape(envelope, 1, 4, 0) && !words_are_zero(&words[..4]) =>
            {
                Ok(Self::ReleaseObject {
                    operation_id: envelope.inline_words[0],
                    object_id: words[..4].try_into().expect("four-word object id"),
                })
            }
            RAW_STORE_OPERATION_DESCRIBE_SESSION
            | RAW_STORE_OPERATION_READ_OBJECT_RANGE
            | RAW_STORE_OPERATION_READ_REF
            | RAW_STORE_OPERATION_DESCRIBE_CAPACITY
            | RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM
            | RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
            | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
            | RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | RAW_STORE_OPERATION_ABORT_OBJECT_PUT
            | RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
            | RAW_STORE_OPERATION_RELEASE_OBJECT => Err(RawStoreServiceProtocolError::InvalidShape),
            RAW_STORE_OPERATION_PROBE_READY => Err(RawStoreServiceProtocolError::InvalidShape),
            _ => Err(RawStoreServiceProtocolError::UnsupportedOperation),
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::DescribeSession { .. } => RAW_STORE_OPERATION_DESCRIBE_SESSION,
            Self::ReadObjectRange { .. } => RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            Self::ReadRef { .. } => RAW_STORE_OPERATION_READ_REF,
            Self::DescribeCapacity => RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            Self::DescribePhysicalHeadroom => RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
            Self::ProbeReady => RAW_STORE_OPERATION_PROBE_READY,
            Self::BeginObjectPut { .. } => RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            Self::WriteObjectChunk { .. } => RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            Self::CommitObjectPut { .. } => RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
            Self::AbortObjectPut { .. } => RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
            Self::CompareExchangeRef { .. } => RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
            Self::ReleaseObject { .. } => RAW_STORE_OPERATION_RELEASE_OBJECT,
        }
    }

    pub fn is_canonical(self) -> bool {
        match self {
            Self::DescribeSession {
                buffer_offset,
                buffer,
            } => {
                is_buffer(buffer)
                    && buffer_offset
                        .checked_add(RAW_STORE_SESSION_OBSERVATION_BYTES as u64)
                        .is_some()
            }
            Self::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                buffer_offset,
                buffer,
            } => {
                is_buffer(buffer)
                    && !words_are_zero(&object_id)
                    && requested_bytes != 0
                    && requested_bytes <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && object_offset.checked_add(requested_bytes).is_some()
                    && buffer_offset.checked_add(requested_bytes).is_some()
            }
            Self::ReadRef {
                ref_key,
                buffer_offset,
                buffer,
            } => {
                is_buffer(buffer)
                    && !words_are_zero(&ref_key)
                    && buffer_offset
                        .checked_add(RAW_STORE_REF_OBSERVATION_BYTES as u64)
                        .is_some()
            }
            Self::DescribeCapacity => true,
            Self::DescribePhysicalHeadroom => true,
            Self::ProbeReady => true,
            Self::BeginObjectPut {
                operation_id,
                expected_object_id,
                total_bytes,
            } => {
                !matches!(operation_id, 0 | u64::MAX)
                    && !words_are_zero(&expected_object_id)
                    && total_bytes <= RAW_STORE_SERVICE_MAX_OBJECT_BYTES
            }
            Self::WriteObjectChunk {
                operation_id,
                object_offset,
                chunk_bytes,
                buffer_offset,
                buffer,
            } => {
                !matches!(operation_id, 0 | u64::MAX)
                    && is_buffer(buffer)
                    && chunk_bytes != 0
                    && chunk_bytes <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && object_offset.checked_add(chunk_bytes).is_some()
                    && buffer_offset.checked_add(chunk_bytes).is_some()
            }
            Self::CommitObjectPut { operation_id } | Self::AbortObjectPut { operation_id } => {
                !matches!(operation_id, 0 | u64::MAX)
            }
            Self::CompareExchangeRef {
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            } => {
                !matches!(operation_id, 0 | u64::MAX)
                    && !words_are_zero(&ref_key)
                    && object_sequence_pair_is_valid(&expected_object_id, expected_ref_sequence)
                    && expected_ref_sequence != u64::MAX
                    && !(words_are_zero(&expected_object_id) && words_are_zero(&desired_object_id))
            }
            Self::ReleaseObject {
                operation_id,
                object_id,
            } => !matches!(operation_id, 0 | u64::MAX) && !words_are_zero(&object_id),
        }
    }

    pub const fn required_buffer_rights(self) -> Option<u64> {
        match self {
            Self::DescribeSession { .. } | Self::ReadObjectRange { .. } | Self::ReadRef { .. } => {
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
            }
            // §435: WriteObjectChunk rides the WriteTransferred raw window, so the
            // provider-local observation is custody-matched Read|Write — the mirror of
            // §433's attachment rule on the provider side. Expecting Read-only here made
            // bind_buffer_window's exact-equality gate reject every WriteObjectChunk after
            // a successful Begin with Provider(InvalidRequest).
            Self::WriteObjectChunk { .. } => Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::BeginObjectPut { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. }
            | Self::ReleaseObject { .. } => None,
        }
    }

    /// Bind this exact request to one kernel-minted provider-local Buffer observation.
    ///
    /// The result remains authority-free. The service must retain the live Invocation and Buffer
    /// attachment, revalidate the observation at every architecture-required boundary, and never
    /// retain the returned GVA after the Invocation reaches a terminal state.
    pub fn bind_buffer_window(
        self,
        observation: BufferLocalWindowObservation,
    ) -> Result<RawStoreBoundBufferWindow, RawStoreBufferWindowError> {
        if !self.is_canonical() {
            return Err(RawStoreBufferWindowError::InvalidRequest);
        }
        let (buffer, buffer_offset, transfer_bytes) = match self {
            Self::DescribeSession {
                buffer_offset,
                buffer,
            } => (
                buffer,
                buffer_offset,
                RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
            ),
            Self::ReadObjectRange {
                requested_bytes,
                buffer_offset,
                buffer,
                ..
            } => (buffer, buffer_offset, requested_bytes),
            Self::ReadRef {
                buffer_offset,
                buffer,
                ..
            } => (
                buffer,
                buffer_offset,
                RAW_STORE_REF_OBSERVATION_BYTES as u64,
            ),
            Self::WriteObjectChunk {
                chunk_bytes,
                buffer_offset,
                buffer,
                ..
            } => (buffer, buffer_offset, chunk_bytes),
            Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::BeginObjectPut { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. }
            | Self::ReleaseObject { .. } => {
                return Err(RawStoreBufferWindowError::InvalidRequest);
            }
        };
        let required_access = self
            .required_buffer_rights()
            .ok_or(RawStoreBufferWindowError::InvalidRequest)?;
        buffer_offset
            .checked_add(transfer_bytes)
            .filter(|end| *end <= observation.length())
            .ok_or(RawStoreBufferWindowError::InvalidRequest)?;
        let local_address = observation
            .gva()
            .checked_add(buffer_offset)
            .ok_or(RawStoreBufferWindowError::InvalidRequest)?;
        local_address
            .checked_add(transfer_bytes)
            .ok_or(RawStoreBufferWindowError::InvalidRequest)?;
        if observation.access() != required_access {
            return Err(RawStoreBufferWindowError::InvalidRequest);
        }
        Ok(RawStoreBoundBufferWindow {
            request: self,
            buffer,
            observation,
            local_address,
            transfer_bytes,
        })
    }

    /// Derive the durable mutation identity from the decoded request and provider-selected domain.
    /// Commit/Abort/Chunk reuse the intent retained by the active ObjectPut stream and therefore do
    /// not mint a second digest here.
    #[cfg(feature = "raw-store-format")]
    pub fn durable_object_put_intent(
        self,
        store_id: [u8; 32],
        domain: RawStoreDomainId,
    ) -> Option<RawStoreObjectPutIntent> {
        let Self::BeginObjectPut {
            operation_id,
            expected_object_id,
            total_bytes,
        } = self
        else {
            return None;
        };
        RawStoreObjectPutIntent::new(
            store_id,
            domain,
            operation_id,
            words_to_id(expected_object_id),
            total_bytes,
        )
    }

    /// Derive the common Receipt identity. ObjectPut providers must additionally retain the typed
    /// intent above in their active stream; this projection intentionally cannot reconstruct it.
    #[cfg(feature = "raw-store-format")]
    pub fn durable_mutation_intent(
        self,
        store_id: [u8; 32],
        domain: RawStoreDomainId,
    ) -> Option<RawStoreMutationIntent> {
        match self {
            Self::BeginObjectPut {
                operation_id: _,
                expected_object_id: _,
                total_bytes: _,
            } => self
                .durable_object_put_intent(store_id, domain)
                .map(RawStoreObjectPutIntent::mutation_intent),
            Self::CompareExchangeRef {
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            } => RawStoreRefCasIntent::new(
                store_id,
                domain,
                operation_id,
                words_to_id(ref_key),
                words_to_id(expected_object_id),
                expected_ref_sequence,
                words_to_id(desired_object_id),
            )
            .map(RawStoreRefCasIntent::mutation_intent),
            Self::ReleaseObject {
                operation_id,
                object_id,
            } => RawStoreMutationIntent::object_release(
                store_id,
                domain,
                operation_id,
                words_to_id(object_id),
            ),
            Self::DescribeSession { .. }
            | Self::ReadObjectRange { .. }
            | Self::ReadRef { .. }
            | Self::DescribeCapacity
            | Self::DescribePhysicalHeadroom
            | Self::ProbeReady
            | Self::WriteObjectChunk { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. } => None,
        }
    }

    /// Preserve the exact RefCAS request fields together with their durable mutation digest.
    #[cfg(feature = "raw-store-format")]
    pub fn durable_ref_cas_intent(
        self,
        store_id: [u8; 32],
        domain: RawStoreDomainId,
    ) -> Option<RawStoreRefCasIntent> {
        match self {
            Self::CompareExchangeRef {
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            } => RawStoreRefCasIntent::new(
                store_id,
                domain,
                operation_id,
                words_to_id(ref_key),
                words_to_id(expected_object_id),
                expected_ref_sequence,
                words_to_id(desired_object_id),
            ),
            _ => None,
        }
    }

    /// Preserve the exact ObjectRelease request fields together with their durable mutation
    /// digest.
    #[cfg(feature = "raw-store-format")]
    pub fn durable_object_release_intent(
        self,
        store_id: [u8; 32],
        domain: RawStoreDomainId,
    ) -> Option<RawStoreObjectReleaseIntent> {
        match self {
            Self::ReleaseObject {
                operation_id,
                object_id,
            } => RawStoreObjectReleaseIntent::new(
                store_id,
                domain,
                operation_id,
                words_to_id(object_id),
            ),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreBufferWindowError {
    InvalidRequest,
    ObservationDrift,
}

/// Authority-free projection of the exact provider-local Buffer range selected by one request.
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreBoundBufferWindow {
    request: RawStoreEndpointRequest,
    buffer: RawHandle,
    observation: BufferLocalWindowObservation,
    local_address: u64,
    transfer_bytes: u64,
}

impl RawStoreBoundBufferWindow {
    pub const fn request(&self) -> RawStoreEndpointRequest {
        self.request
    }

    pub const fn buffer(&self) -> RawHandle {
        self.buffer
    }

    pub const fn observation(&self) -> BufferLocalWindowObservation {
        self.observation
    }

    pub const fn local_address(&self) -> u64 {
        self.local_address
    }

    pub const fn transfer_bytes(&self) -> u64 {
        self.transfer_bytes
    }

    /// Reject any mapping/access drift without replacing the original baseline.
    pub fn revalidate(
        self,
        fresh: BufferLocalWindowObservation,
    ) -> Result<Self, RawStoreBufferWindowError> {
        if fresh == self.observation {
            Ok(self)
        } else {
            Err(RawStoreBufferWindowError::ObservationDrift)
        }
    }
}

/// Canonical provider result. Unknown device effects never become a provider status: the root
/// must fail-stop and recover the open session on the next mount instead.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    NotFound = 3,
    Conflict = 4,
    StaleOperation = 5,
    ResourceExhausted = 6,
    Cancelled = 7,
    Unavailable = 8,
}

impl RawStoreProviderStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::NotFound),
            4 => Some(Self::Conflict),
            5 => Some(Self::StaleOperation),
            6 => Some(Self::ResourceExhausted),
            7 => Some(Self::Cancelled),
            8 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[repr(u64)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreCommitDisposition {
    New = 1,
    Deduplicated = 2,
}

impl RawStoreCommitDisposition {
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            1 => Some(Self::New),
            2 => Some(Self::Deduplicated),
            _ => None,
        }
    }
}

/// Provider-private payload arena. Bytes have no meaning without the matching stream table slot.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutStagingArena<'pages, const SLOTS: usize> {
    pages: &'pages mut [[u8; RAW_STORE_PAGE_BYTES]],
}

#[cfg(feature = "raw-store-format")]
impl<'pages, const SLOTS: usize> RawStoreObjectPutStagingArena<'pages, SLOTS> {
    pub fn new(
        pages: &'pages mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreObjectPutStreamError> {
        let expected_pages = SLOTS
            .checked_mul(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        if SLOTS > RAW_STORE_PROVIDER_MAX_DOMAINS || pages.len() != expected_pages {
            return Err(RawStoreObjectPutStreamError::InvalidArena);
        }
        pages.fill([0; RAW_STORE_PAGE_BYTES]);
        Ok(Self { pages })
    }

    fn slot_pages(
        &self,
        slot: usize,
        page_count: usize,
    ) -> Result<&[[u8; RAW_STORE_PAGE_BYTES]], RawStoreObjectPutStreamError> {
        let start = slot
            .checked_mul(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        let end = start
            .checked_add(page_count)
            .filter(|end| {
                page_count <= RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT
                    && *end <= self.pages.len()
            })
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        Ok(&self.pages[start..end])
    }

    fn write(
        &mut self,
        slot: usize,
        offset: usize,
        bytes: &[u8],
    ) -> Result<(), RawStoreObjectPutStreamError> {
        let end = offset
            .checked_add(bytes.len())
            .filter(|end| *end <= RAW_STORE_OBJECT_PUT_STAGING_BYTES_PER_SLOT)
            .ok_or(RawStoreObjectPutStreamError::InvalidRange)?;
        let mut source_offset = 0usize;
        let mut cursor = offset;
        while cursor < end {
            let page_index = cursor / RAW_STORE_PAGE_BYTES;
            let page_offset = cursor % RAW_STORE_PAGE_BYTES;
            let copied = core::cmp::min(RAW_STORE_PAGE_BYTES - page_offset, end - cursor);
            let page = self.slot_page_mut(slot, page_index)?;
            page[page_offset..page_offset + copied]
                .copy_from_slice(&bytes[source_offset..source_offset + copied]);
            cursor += copied;
            source_offset += copied;
        }
        Ok(())
    }

    fn matches(
        &self,
        slot: usize,
        offset: usize,
        bytes: &[u8],
    ) -> Result<bool, RawStoreObjectPutStreamError> {
        let end = offset
            .checked_add(bytes.len())
            .filter(|end| *end <= RAW_STORE_OBJECT_PUT_STAGING_BYTES_PER_SLOT)
            .ok_or(RawStoreObjectPutStreamError::InvalidRange)?;
        let mut source_offset = 0usize;
        let mut cursor = offset;
        let mut equal = true;
        while cursor < end {
            let page_index = cursor / RAW_STORE_PAGE_BYTES;
            let page_offset = cursor % RAW_STORE_PAGE_BYTES;
            let compared = core::cmp::min(RAW_STORE_PAGE_BYTES - page_offset, end - cursor);
            let page = self.slot_page(slot, page_index)?;
            equal &= page[page_offset..page_offset + compared]
                == bytes[source_offset..source_offset + compared];
            cursor += compared;
            source_offset += compared;
        }
        Ok(equal)
    }

    fn scrub_slot(&mut self, slot: usize) -> Result<(), RawStoreObjectPutStreamError> {
        let start = slot
            .checked_mul(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        let end = start
            .checked_add(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .filter(|end| *end <= self.pages.len())
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        self.pages[start..end].fill([0; RAW_STORE_PAGE_BYTES]);
        Ok(())
    }

    fn slot_page(
        &self,
        slot: usize,
        page: usize,
    ) -> Result<&[u8; RAW_STORE_PAGE_BYTES], RawStoreObjectPutStreamError> {
        let index = slot
            .checked_mul(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .and_then(|start| start.checked_add(page))
            .filter(|index| {
                page < RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT && *index < self.pages.len()
            })
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        Ok(&self.pages[index])
    }

    fn slot_page_mut(
        &mut self,
        slot: usize,
        page: usize,
    ) -> Result<&mut [u8; RAW_STORE_PAGE_BYTES], RawStoreObjectPutStreamError> {
        let index = slot
            .checked_mul(RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .and_then(|start| start.checked_add(page))
            .filter(|index| {
                page < RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT && *index < self.pages.len()
            })
            .ok_or(RawStoreObjectPutStreamError::InvalidArena)?;
        Ok(&mut self.pages[index])
    }
}

#[cfg(feature = "raw-store-format")]
impl<const SLOTS: usize> Drop for RawStoreObjectPutStagingArena<'_, SLOTS> {
    fn drop(&mut self) {
        self.pages.fill([0; RAW_STORE_PAGE_BYTES]);
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreObjectPutStreamError {
    InvalidPolicy,
    InvalidArena,
    DomainNotBound,
    IntentMismatch,
    Conflict,
    NotFound,
    WrongState,
    InvalidRange,
    RetryMismatch,
    IncompletePayload,
    TicketExhausted,
    StateDrift,
    InvalidPayload(RawStoreFormatError),
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreObjectPutStreamObservation {
    Staging {
        accepted_prefix_bytes: u64,
        total_object_bytes: u64,
    },
    Durable {
        anchor_generation: u64,
        disposition: RawStoreCommitDisposition,
        total_object_bytes: u64,
    },
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreObjectPutAbortResult {
    VolatileAborted,
    Durable {
        anchor_generation: u64,
        disposition: RawStoreCommitDisposition,
    },
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreObjectPutStreamPhase {
    Staging,
    CommitPrepared,
    DurableReplay,
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawStoreObjectPutStreamState {
    intent: RawStoreObjectPutIntent,
    accepted_prefix_bytes: u64,
    phase: RawStoreObjectPutStreamPhase,
    ticket_epoch: u64,
    generation_floor: u64,
    disposition: RawStoreCommitDisposition,
}

/// One non-copyable ticket freezing an exact stream for Commit planning.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutCommitTicket {
    slot: usize,
    ticket_epoch: u64,
    intent: RawStoreObjectPutIntent,
    base_anchor_generation: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutCommitTicket {
    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.intent
    }

    pub const fn expected_anchor_generation(&self) -> Option<u64> {
        self.base_anchor_generation.checked_add(1)
    }
}

/// Frozen staged payload, current Receipt COW path, and exact ticket that may close the stream
/// after durable promotion.
#[cfg(feature = "raw-store-format")]
pub struct RawStorePreparedObjectPutCommit<'pages, 'path> {
    payload: RawStoreVerifiedObjectPutPayload<'pages>,
    receipt_path: RawStoreReceiptCowPath<'path>,
    ticket: RawStoreObjectPutCommitTicket,
}

#[cfg(feature = "raw-store-format")]
impl<'pages, 'path> RawStorePreparedObjectPutCommit<'pages, 'path> {
    pub fn into_parts(
        self,
    ) -> (
        RawStoreVerifiedObjectPutPayload<'pages>,
        RawStoreReceiptCowPath<'path>,
        RawStoreObjectPutCommitTicket,
    ) {
        (self.payload, self.receipt_path, self.ticket)
    }
}

/// Current-Receipt classification for one Commit retry.
#[cfg(feature = "raw-store-format")]
pub enum RawStoreObjectPutCommitAdmission<'pages, 'path> {
    Fresh(RawStorePreparedObjectPutCommit<'pages, 'path>),
    Replay(RawStoreObjectPutStreamObservation),
    Stale,
}

/// Bounded one-stream-per-domain metadata table. It never owns a caller Buffer or disk authority.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutStreamTable<const SLOTS: usize> {
    store_id: [u8; 32],
    domains: [Option<RawStoreDomainId>; SLOTS],
    states: [Option<RawStoreObjectPutStreamState>; SLOTS],
    next_ticket_epoch: u64,
}

#[cfg(feature = "raw-store-format")]
impl<const SLOTS: usize> RawStoreObjectPutStreamTable<SLOTS> {
    pub fn new(
        store_id: [u8; 32],
        provider_domains: &[RawStoreDomainId],
    ) -> Result<Self, RawStoreObjectPutStreamError> {
        if SLOTS > RAW_STORE_PROVIDER_MAX_DOMAINS
            || store_id.iter().all(|byte| *byte == 0)
            || provider_domains.len() != SLOTS
            || !raw_store_provider_domains_are_canonical(provider_domains)
        {
            return Err(RawStoreObjectPutStreamError::InvalidPolicy);
        }
        let mut domains = [None; SLOTS];
        for (slot, domain) in domains.iter_mut().enumerate() {
            *domain = Some(provider_domains[slot]);
        }
        Ok(Self {
            store_id,
            domains,
            states: [None; SLOTS],
            next_ticket_epoch: 0,
        })
    }

    pub fn begin_fresh(
        &mut self,
        admission: RawStoreFreshObjectPutStream,
        arena: &mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamError> {
        let intent = admission.intent();
        if intent.mutation_intent().store_id() != self.store_id
            || admission.fresh_mutation().store_id() != self.store_id
            || admission.fresh_mutation().intent() != intent.mutation_intent()
        {
            return Err(RawStoreObjectPutStreamError::IntentMismatch);
        }
        let slot = self.slot(intent.domain())?;
        match self.states[slot] {
            Some(mut state) if state.intent == intent => {
                return match state.phase {
                    RawStoreObjectPutStreamPhase::Staging => {
                        let observed_generation = admission.fresh_mutation().anchor_generation();
                        if observed_generation < state.generation_floor {
                            Err(RawStoreObjectPutStreamError::StateDrift)
                        } else {
                            state.generation_floor = observed_generation;
                            self.states[slot] = Some(state);
                            Ok(staging_observation(state))
                        }
                    }
                    RawStoreObjectPutStreamPhase::CommitPrepared => {
                        Err(RawStoreObjectPutStreamError::WrongState)
                    }
                    RawStoreObjectPutStreamPhase::DurableReplay => {
                        Err(RawStoreObjectPutStreamError::StateDrift)
                    }
                };
            }
            Some(state) if !matches!(state.phase, RawStoreObjectPutStreamPhase::DurableReplay) => {
                return Err(RawStoreObjectPutStreamError::Conflict);
            }
            Some(state)
                if intent.mutation_intent().operation_id()
                    <= state.intent.mutation_intent().operation_id()
                    || admission.fresh_mutation().anchor_generation() < state.generation_floor =>
            {
                return Err(RawStoreObjectPutStreamError::StateDrift);
            }
            _ => {}
        }
        arena.scrub_slot(slot)?;
        let state = RawStoreObjectPutStreamState {
            intent,
            accepted_prefix_bytes: 0,
            phase: RawStoreObjectPutStreamPhase::Staging,
            ticket_epoch: 0,
            generation_floor: admission.fresh_mutation().anchor_generation(),
            disposition: RawStoreCommitDisposition::New,
        };
        self.states[slot] = Some(state);
        Ok(staging_observation(state))
    }

    pub fn install_replay(
        &mut self,
        intent: RawStoreObjectPutIntent,
        receipt: RawStoreWalkedReceiptEntry,
        current_anchor_generation: u64,
        arena: &mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamError> {
        if intent.mutation_intent().store_id() != self.store_id {
            return Err(RawStoreObjectPutStreamError::IntentMismatch);
        }
        let disposition = validate_object_put_replay(intent, receipt, current_anchor_generation)?;
        let slot = self.slot(intent.domain())?;
        if let Some(state) = self.states[slot] {
            if !matches!(state.phase, RawStoreObjectPutStreamPhase::DurableReplay) {
                return Err(RawStoreObjectPutStreamError::StateDrift);
            }
            if state.intent == intent {
                return if state.generation_floor == receipt.anchor_generation()
                    && state.disposition == disposition
                {
                    Ok(durable_observation(state))
                } else {
                    Err(RawStoreObjectPutStreamError::StateDrift)
                };
            }
            if receipt.operation_id() <= state.intent.mutation_intent().operation_id() {
                return Err(RawStoreObjectPutStreamError::StateDrift);
            }
            if receipt.anchor_generation() <= state.generation_floor {
                return Err(RawStoreObjectPutStreamError::StateDrift);
            }
        }
        arena.scrub_slot(slot)?;
        let state = RawStoreObjectPutStreamState {
            intent,
            accepted_prefix_bytes: intent.total_bytes(),
            phase: RawStoreObjectPutStreamPhase::DurableReplay,
            ticket_epoch: 0,
            generation_floor: receipt.anchor_generation(),
            disposition,
        };
        self.states[slot] = Some(state);
        Ok(durable_observation(state))
    }

    pub fn write_chunk(
        &mut self,
        domain: RawStoreDomainId,
        operation_id: u64,
        object_offset: u64,
        bytes: &[u8],
        arena: &mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamError> {
        let slot = self.slot(domain)?;
        let mut state = self.states[slot].ok_or(RawStoreObjectPutStreamError::NotFound)?;
        if state.intent.mutation_intent().operation_id() != operation_id {
            return Err(RawStoreObjectPutStreamError::Conflict);
        }
        if !matches!(state.phase, RawStoreObjectPutStreamPhase::Staging) {
            return Err(RawStoreObjectPutStreamError::WrongState);
        }
        let byte_count =
            u64::try_from(bytes.len()).map_err(|_| RawStoreObjectPutStreamError::InvalidRange)?;
        let end = object_offset
            .checked_add(byte_count)
            .filter(|end| {
                byte_count != 0
                    && byte_count <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && *end <= state.intent.total_bytes()
            })
            .ok_or(RawStoreObjectPutStreamError::InvalidRange)?;
        let offset = usize::try_from(object_offset)
            .map_err(|_| RawStoreObjectPutStreamError::InvalidRange)?;
        if object_offset == state.accepted_prefix_bytes {
            arena.write(slot, offset, bytes)?;
            state.accepted_prefix_bytes = end;
            self.states[slot] = Some(state);
            return Ok(staging_observation(state));
        }
        if end <= state.accepted_prefix_bytes {
            return if arena.matches(slot, offset, bytes)? {
                Ok(staging_observation(state))
            } else {
                Err(RawStoreObjectPutStreamError::RetryMismatch)
            };
        }
        Err(RawStoreObjectPutStreamError::InvalidRange)
    }

    /// Return the retained exact intent needed to re-run current Receipt admission. This does not
    /// freeze the stream or authorize any read, COW plan, or block effect.
    pub fn intent_for_commit(
        &self,
        domain: RawStoreDomainId,
        operation_id: u64,
    ) -> Result<RawStoreObjectPutIntent, RawStoreObjectPutStreamError> {
        let slot = self.slot(domain)?;
        let state = self.states[slot].ok_or(RawStoreObjectPutStreamError::NotFound)?;
        if state.intent.mutation_intent().operation_id() != operation_id {
            return Err(RawStoreObjectPutStreamError::Conflict);
        }
        if matches!(state.phase, RawStoreObjectPutStreamPhase::CommitPrepared) {
            return Err(RawStoreObjectPutStreamError::WrongState);
        }
        Ok(state.intent)
    }

    /// Consume the current Receipt admission for the retained stream. Fresh keeps the exact COW
    /// path in the prepared value; Replay installs the authenticated terminal and Stale scrubs
    /// the obsolete volatile stream.
    pub fn prepare_commit<'pages, 'path>(
        &mut self,
        intent: RawStoreObjectPutIntent,
        admission: RawStoreMutationAdmission<'path>,
        current_anchor_generation: u64,
        arena: &'pages mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutCommitAdmission<'pages, 'path>, RawStoreObjectPutStreamError> {
        if intent.mutation_intent().store_id() != self.store_id {
            return Err(RawStoreObjectPutStreamError::IntentMismatch);
        }
        if matches!(current_anchor_generation, 0 | u64::MAX) {
            return Err(RawStoreObjectPutStreamError::StateDrift);
        }
        let slot = self.slot(intent.domain())?;
        let mut state = self.states[slot].ok_or(RawStoreObjectPutStreamError::NotFound)?;
        if state.intent != intent {
            return Err(RawStoreObjectPutStreamError::IntentMismatch);
        }
        match admission {
            RawStoreMutationAdmission::Fresh(receipt_path) => {
                let fresh = receipt_path.fresh_mutation();
                if fresh.store_id() != self.store_id || fresh.intent() != intent.mutation_intent() {
                    return Err(RawStoreObjectPutStreamError::IntentMismatch);
                }
                if fresh.anchor_generation() != current_anchor_generation {
                    return Err(RawStoreObjectPutStreamError::StateDrift);
                }
                if !matches!(state.phase, RawStoreObjectPutStreamPhase::Staging) {
                    return Err(RawStoreObjectPutStreamError::WrongState);
                }
                if fresh.anchor_generation() < state.generation_floor {
                    return Err(RawStoreObjectPutStreamError::StateDrift);
                }
                if state.accepted_prefix_bytes != state.intent.total_bytes() {
                    return Err(RawStoreObjectPutStreamError::IncompletePayload);
                }
                let page_count = if state.intent.total_bytes() == 0 {
                    1
                } else {
                    usize::try_from(
                        state
                            .intent
                            .total_bytes()
                            .div_ceil(RAW_STORE_PAGE_BYTES as u64),
                    )
                    .map_err(|_| RawStoreObjectPutStreamError::InvalidRange)?
                };
                let payload = state
                    .intent
                    .verify_staged_payload(arena.slot_pages(slot, page_count)?)
                    .map_err(RawStoreObjectPutStreamError::InvalidPayload)?;
                let ticket_epoch = self
                    .next_ticket_epoch
                    .checked_add(1)
                    .filter(|epoch| *epoch != u64::MAX)
                    .ok_or(RawStoreObjectPutStreamError::TicketExhausted)?;
                self.next_ticket_epoch = ticket_epoch;
                state.phase = RawStoreObjectPutStreamPhase::CommitPrepared;
                state.ticket_epoch = ticket_epoch;
                self.states[slot] = Some(state);
                Ok(RawStoreObjectPutCommitAdmission::Fresh(
                    RawStorePreparedObjectPutCommit {
                        payload,
                        receipt_path,
                        ticket: RawStoreObjectPutCommitTicket {
                            slot,
                            ticket_epoch,
                            intent: state.intent,
                            base_anchor_generation: fresh.anchor_generation(),
                        },
                    },
                ))
            }
            RawStoreMutationAdmission::Replay(receipt) => {
                let disposition =
                    validate_object_put_replay(intent, receipt, current_anchor_generation)?;
                if receipt.anchor_generation() < state.generation_floor {
                    return Err(RawStoreObjectPutStreamError::StateDrift);
                }
                match state.phase {
                    RawStoreObjectPutStreamPhase::Staging => {
                        arena.scrub_slot(slot)?;
                        state.accepted_prefix_bytes = state.intent.total_bytes();
                        state.phase = RawStoreObjectPutStreamPhase::DurableReplay;
                        state.ticket_epoch = 0;
                        state.generation_floor = receipt.anchor_generation();
                        state.disposition = disposition;
                        self.states[slot] = Some(state);
                        Ok(RawStoreObjectPutCommitAdmission::Replay(
                            durable_observation(state),
                        ))
                    }
                    RawStoreObjectPutStreamPhase::DurableReplay
                        if state.generation_floor == receipt.anchor_generation()
                            && state.disposition == disposition =>
                    {
                        Ok(RawStoreObjectPutCommitAdmission::Replay(
                            durable_observation(state),
                        ))
                    }
                    RawStoreObjectPutStreamPhase::CommitPrepared
                    | RawStoreObjectPutStreamPhase::DurableReplay => {
                        Err(RawStoreObjectPutStreamError::StateDrift)
                    }
                }
            }
            RawStoreMutationAdmission::Stale => match state.phase {
                RawStoreObjectPutStreamPhase::Staging => {
                    arena.scrub_slot(slot)?;
                    self.states[slot] = None;
                    Ok(RawStoreObjectPutCommitAdmission::Stale)
                }
                RawStoreObjectPutStreamPhase::CommitPrepared
                | RawStoreObjectPutStreamPhase::DurableReplay => {
                    Err(RawStoreObjectPutStreamError::StateDrift)
                }
            },
        }
    }

    /// Return a frozen stream to Staging only when no Block Write reported Success and the
    /// trusted writer proved that the attempted request published no device effect.
    pub fn resume_before_io(
        &mut self,
        ticket: RawStoreObjectPutCommitTicket,
    ) -> Result<RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamError> {
        let mut state = self.ticket_state(&ticket)?;
        state.phase = RawStoreObjectPutStreamPhase::Staging;
        state.ticket_epoch = 0;
        self.states[ticket.slot] = Some(state);
        Ok(staging_observation(state))
    }

    /// Close the stream only after the exact generation plan has passed its second Flush and
    /// promoted the in-memory generation owner.
    pub fn finish_durable(
        &mut self,
        ticket: RawStoreObjectPutCommitTicket,
        anchor_generation: u64,
        disposition: RawStoreCommitDisposition,
        arena: &mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutStreamObservation, RawStoreObjectPutStreamError> {
        let mut state = self.ticket_state(&ticket)?;
        if ticket.expected_anchor_generation() != Some(anchor_generation)
            || anchor_generation == u64::MAX
        {
            return Err(RawStoreObjectPutStreamError::StateDrift);
        }
        arena.scrub_slot(ticket.slot)?;
        state.accepted_prefix_bytes = state.intent.total_bytes();
        state.phase = RawStoreObjectPutStreamPhase::DurableReplay;
        state.ticket_epoch = 0;
        state.generation_floor = anchor_generation;
        state.disposition = disposition;
        self.states[ticket.slot] = Some(state);
        Ok(durable_observation(state))
    }

    pub fn abort(
        &mut self,
        domain: RawStoreDomainId,
        operation_id: u64,
        arena: &mut RawStoreObjectPutStagingArena<'_, SLOTS>,
    ) -> Result<RawStoreObjectPutAbortResult, RawStoreObjectPutStreamError> {
        let slot = self.slot(domain)?;
        let state = self.states[slot].ok_or(RawStoreObjectPutStreamError::NotFound)?;
        if state.intent.mutation_intent().operation_id() != operation_id {
            return Err(RawStoreObjectPutStreamError::Conflict);
        }
        match state.phase {
            RawStoreObjectPutStreamPhase::Staging => {
                arena.scrub_slot(slot)?;
                self.states[slot] = None;
                Ok(RawStoreObjectPutAbortResult::VolatileAborted)
            }
            RawStoreObjectPutStreamPhase::CommitPrepared => {
                Err(RawStoreObjectPutStreamError::WrongState)
            }
            RawStoreObjectPutStreamPhase::DurableReplay => {
                Ok(RawStoreObjectPutAbortResult::Durable {
                    anchor_generation: state.generation_floor,
                    disposition: state.disposition,
                })
            }
        }
    }

    /// Scrub a table retained in caller-owned storage when its sole runtime owner terminates.
    /// No domain remains bound afterwards; subsequent operations fail closed.
    pub fn scrub(&mut self) {
        self.store_id.fill(0);
        self.states.fill(None);
        self.domains.fill(None);
        self.next_ticket_epoch = 0;
    }

    fn slot(&self, domain: RawStoreDomainId) -> Result<usize, RawStoreObjectPutStreamError> {
        self.domains
            .iter()
            .position(|candidate| *candidate == Some(domain))
            .ok_or(RawStoreObjectPutStreamError::DomainNotBound)
    }

    fn ticket_state(
        &self,
        ticket: &RawStoreObjectPutCommitTicket,
    ) -> Result<RawStoreObjectPutStreamState, RawStoreObjectPutStreamError> {
        let state = self
            .states
            .get(ticket.slot)
            .copied()
            .flatten()
            .ok_or(RawStoreObjectPutStreamError::NotFound)?;
        if !matches!(state.phase, RawStoreObjectPutStreamPhase::CommitPrepared)
            || state.ticket_epoch != ticket.ticket_epoch
            || state.intent != ticket.intent
            || self.domains.get(ticket.slot).copied().flatten() != Some(ticket.intent.domain())
        {
            return Err(RawStoreObjectPutStreamError::StateDrift);
        }
        Ok(state)
    }
}

#[cfg(feature = "raw-store-format")]
impl<const SLOTS: usize> Drop for RawStoreObjectPutStreamTable<SLOTS> {
    fn drop(&mut self) {
        self.scrub();
    }
}

#[cfg(feature = "raw-store-format")]
fn staging_observation(state: RawStoreObjectPutStreamState) -> RawStoreObjectPutStreamObservation {
    RawStoreObjectPutStreamObservation::Staging {
        accepted_prefix_bytes: state.accepted_prefix_bytes,
        total_object_bytes: state.intent.total_bytes(),
    }
}

#[cfg(feature = "raw-store-format")]
fn durable_observation(state: RawStoreObjectPutStreamState) -> RawStoreObjectPutStreamObservation {
    RawStoreObjectPutStreamObservation::Durable {
        anchor_generation: state.generation_floor,
        disposition: state.disposition,
        total_object_bytes: state.intent.total_bytes(),
    }
}

#[cfg(feature = "raw-store-format")]
fn validate_object_put_replay(
    intent: RawStoreObjectPutIntent,
    receipt: RawStoreWalkedReceiptEntry,
    current_anchor_generation: u64,
) -> Result<RawStoreCommitDisposition, RawStoreObjectPutStreamError> {
    let disposition = RawStoreCommitDisposition::from_raw(receipt.result1())
        .ok_or(RawStoreObjectPutStreamError::StateDrift)?;
    if receipt.domain_id() != intent.domain().raw()
        || receipt.operation_id() != intent.mutation_intent().operation_id()
        || receipt.operation() != RawStoreTransactionOperation::ObjectPut
        || receipt.request_digest() != intent.mutation_intent().request_digest()
        || receipt.provider_status() != RawStoreProviderStatus::Success as u32
        || receipt.anchor_generation() == 0
        || receipt.anchor_generation() == u64::MAX
        || receipt.operation_id() > receipt.anchor_generation()
        || current_anchor_generation == 0
        || current_anchor_generation == u64::MAX
        || receipt.anchor_generation() > current_anchor_generation
        || receipt.result0() != receipt.anchor_generation()
    {
        return Err(RawStoreObjectPutStreamError::StateDrift);
    }
    Ok(disposition)
}

/// Operation-bound, attachment-free raw-store reply.
///
/// The original Invocation journal returns any borrowed request Buffer. A reply never sends that
/// Buffer back as a result attachment, and every provider failure is scalar-free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreServiceReply {
    operation: OperationId,
    status: RawStoreProviderStatus,
    inline_words: [u64; 2],
}

impl RawStoreServiceReply {
    pub const fn failure(operation: OperationId, status: RawStoreProviderStatus) -> Option<Self> {
        if !is_raw_store_operation(operation) || matches!(status, RawStoreProviderStatus::Success) {
            None
        } else {
            Some(Self {
                operation,
                status,
                inline_words: [0, 0],
            })
        }
    }

    pub const fn describe_session(anchor_generation: u64) -> Option<Self> {
        if anchor_generation == 0 || anchor_generation == u64::MAX {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_DESCRIBE_SESSION,
                [
                    anchor_generation,
                    RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
                ],
            ))
        }
    }

    pub const fn probe_ready() -> Self {
        Self::success(RAW_STORE_OPERATION_PROBE_READY, [0, 0])
    }

    pub const fn read_object_range(total_object_bytes: u64, copied_bytes: u64) -> Option<Self> {
        if total_object_bytes > RAW_STORE_SERVICE_MAX_OBJECT_BYTES
            || copied_bytes > RAW_STORE_SERVICE_MAX_CHUNK_BYTES
            || copied_bytes > total_object_bytes
        {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_READ_OBJECT_RANGE,
                [total_object_bytes, copied_bytes],
            ))
        }
    }

    pub const fn read_ref(ref_sequence: u64) -> Option<Self> {
        if ref_sequence == 0 {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_READ_REF,
                [ref_sequence, RAW_STORE_REF_OBSERVATION_BYTES as u64],
            ))
        }
    }

    pub const fn describe_capacity(
        committed_capacity_bytes: u64,
        domain_charged_bytes: u64,
    ) -> Option<Self> {
        if committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || domain_charged_bytes > committed_capacity_bytes
        {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
                [committed_capacity_bytes, domain_charged_bytes],
            ))
        }
    }

    pub const fn describe_physical_headroom(
        committed_capacity_bytes: u64,
        remaining_bytes: u64,
    ) -> Option<Self> {
        if committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || committed_capacity_bytes < RAW_STORE_ARENA_OFFSET
            || (committed_capacity_bytes - RAW_STORE_ARENA_OFFSET) % RAW_STORE_SEGMENT_BYTES != 0
            || remaining_bytes
                > (committed_capacity_bytes - RAW_STORE_ARENA_OFFSET)
                    / RAW_STORE_SEGMENT_BYTES
                    * (RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64)
            || remaining_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
        {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
                [committed_capacity_bytes, remaining_bytes],
            ))
        }
    }

    pub const fn object_put_progress(
        operation: OperationId,
        accepted_prefix_bytes: u64,
        total_object_bytes: u64,
    ) -> Option<Self> {
        if !matches!(
            operation,
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
        ) || total_object_bytes > RAW_STORE_SERVICE_MAX_OBJECT_BYTES
            || accepted_prefix_bytes > total_object_bytes
        {
            None
        } else {
            Some(Self::success(
                operation,
                [accepted_prefix_bytes, total_object_bytes],
            ))
        }
    }

    pub const fn object_put_committed(
        anchor_generation: u64,
        disposition: RawStoreCommitDisposition,
    ) -> Option<Self> {
        if anchor_generation == 0 || anchor_generation == u64::MAX {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
                [anchor_generation, disposition as u64],
            ))
        }
    }

    pub const fn object_put_aborted() -> Self {
        Self::success(RAW_STORE_OPERATION_ABORT_OBJECT_PUT, [0, 0])
    }

    pub const fn object_put_abort_replay(
        anchor_generation: u64,
        disposition: RawStoreCommitDisposition,
    ) -> Option<Self> {
        if anchor_generation == 0 || anchor_generation == u64::MAX {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_ABORT_OBJECT_PUT,
                [anchor_generation, disposition as u64],
            ))
        }
    }

    pub const fn ref_compared_exchange(
        anchor_generation: u64,
        new_ref_sequence: u64,
    ) -> Option<Self> {
        if anchor_generation == 0
            || anchor_generation == u64::MAX
            || new_ref_sequence != anchor_generation
        {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [anchor_generation, new_ref_sequence],
            ))
        }
    }

    pub const fn object_released(
        anchor_generation: u64,
        domain_charged_bytes: u64,
    ) -> Option<Self> {
        if anchor_generation == 0
            || anchor_generation == u64::MAX
            || domain_charged_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
        {
            None
        } else {
            Some(Self::success(
                RAW_STORE_OPERATION_RELEASE_OBJECT,
                [anchor_generation, domain_charged_bytes],
            ))
        }
    }

    /// Replays a durable RefCAS receipt without consulting the business tree.
    #[cfg(feature = "raw-store-format")]
    pub fn replay_ref_cas(
        intent: RawStoreRefCasIntent,
        receipt: RawStoreWalkedReceiptEntry,
        current_anchor_generation: u64,
    ) -> Option<Self> {
        let mutation = intent.mutation_intent();
        let generation = receipt.anchor_generation();
        if receipt.domain_id() != intent.domain().raw()
            || receipt.operation_id() != mutation.operation_id()
            || receipt.request_digest() != mutation.request_digest()
            || receipt.operation() != RawStoreTransactionOperation::RefCompareExchange
            || generation == 0
            || generation == u64::MAX
            || receipt.operation_id() > generation
            || current_anchor_generation == 0
            || current_anchor_generation == u64::MAX
            || generation > current_anchor_generation
        {
            return None;
        }
        let status = RawStoreProviderStatus::from_raw(receipt.provider_status())?;
        match status {
            RawStoreProviderStatus::Success => {
                if receipt.result0() != generation
                    || receipt.result1() != generation
                    || generation <= intent.expected_ref_sequence()
                {
                    None
                } else {
                    Self::ref_compared_exchange(generation, generation)
                }
            }
            RawStoreProviderStatus::NotFound | RawStoreProviderStatus::Conflict => {
                if receipt.result0() != 0 || receipt.result1() != 0 {
                    None
                } else {
                    Self::failure(RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF, status)
                }
            }
            _ => None,
        }
    }

    /// Replays a durable object-release receipt without consulting the business tree.
    #[cfg(feature = "raw-store-format")]
    pub fn replay_object_release(
        intent: RawStoreObjectReleaseIntent,
        receipt: RawStoreWalkedReceiptEntry,
        committed_capacity: u64,
        current_anchor_generation: u64,
    ) -> Option<Self> {
        let mutation = intent.mutation_intent();
        let generation = receipt.anchor_generation();
        if receipt.domain_id() != intent.domain().raw()
            || receipt.operation_id() != mutation.operation_id()
            || receipt.request_digest() != mutation.request_digest()
            || receipt.operation() != RawStoreTransactionOperation::ObjectRelease
            || generation == 0
            || generation == u64::MAX
            || receipt.operation_id() > generation
            || current_anchor_generation == 0
            || current_anchor_generation == u64::MAX
            || generation > current_anchor_generation
        {
            return None;
        }
        let status = RawStoreProviderStatus::from_raw(receipt.provider_status())?;
        match status {
            RawStoreProviderStatus::Success => {
                let charged = receipt.result1();
                if receipt.result0() != generation
                    || charged % RAW_STORE_PAGE_BYTES as u64 != 0
                    || charged > committed_capacity
                {
                    None
                } else {
                    Self::object_released(generation, charged)
                }
            }
            RawStoreProviderStatus::NotFound | RawStoreProviderStatus::Conflict => {
                if receipt.result0() != 0 || receipt.result1() != 0 {
                    None
                } else {
                    Self::failure(RAW_STORE_OPERATION_RELEASE_OBJECT, status)
                }
            }
            _ => None,
        }
    }

    /// Validate this reply against the exact canonical request that produced it.
    ///
    /// This is intentionally authority-free: it only checks the request shape, operation
    /// binding, scalar-free failure rule, and the operation-specific success relation. Runtime
    /// code uses the same predicate before committing the reply to the kernel.
    pub fn is_valid_for(self, request: RawStoreEndpointRequest) -> bool {
        if !request.is_canonical() || self.operation != request.operation() {
            return false;
        }
        if self.status != RawStoreProviderStatus::Success {
            return self.inline_words == [0, 0];
        }

        let [first, second] = self.inline_words;
        match request {
            RawStoreEndpointRequest::DescribeSession { .. } => {
                second == RAW_STORE_SESSION_OBSERVATION_BYTES as u64
                    && Self::describe_session(first).is_some()
            }
            RawStoreEndpointRequest::ReadObjectRange {
                object_offset,
                requested_bytes,
                ..
            } => {
                expected_read_bytes(object_offset, requested_bytes, first) == Some(second)
                    && Self::read_object_range(first, second).is_some()
            }
            RawStoreEndpointRequest::ReadRef { .. } => {
                second == RAW_STORE_REF_OBSERVATION_BYTES as u64 && Self::read_ref(first).is_some()
            }
            RawStoreEndpointRequest::DescribeCapacity => {
                Self::describe_capacity(first, second).is_some()
            }
            RawStoreEndpointRequest::DescribePhysicalHeadroom => {
                Self::describe_physical_headroom(first, second).is_some()
            }
            RawStoreEndpointRequest::ProbeReady => self.inline_words == [0, 0],
            RawStoreEndpointRequest::BeginObjectPut { total_bytes, .. } => {
                second == total_bytes
                    && Self::object_put_progress(self.operation, first, second).is_some()
            }
            RawStoreEndpointRequest::WriteObjectChunk {
                object_offset,
                chunk_bytes,
                ..
            } => {
                object_offset
                    .checked_add(chunk_bytes)
                    .is_some_and(|end| end <= first)
                    && Self::object_put_progress(self.operation, first, second).is_some()
            }
            RawStoreEndpointRequest::CommitObjectPut { .. } => {
                RawStoreCommitDisposition::from_raw(second)
                    .and_then(|disposition| Self::object_put_committed(first, disposition))
                    .is_some()
            }
            RawStoreEndpointRequest::AbortObjectPut { .. } if self.inline_words == [0, 0] => true,
            RawStoreEndpointRequest::AbortObjectPut { .. } => {
                RawStoreCommitDisposition::from_raw(second)
                    .and_then(|disposition| Self::object_put_abort_replay(first, disposition))
                    .is_some()
            }
            RawStoreEndpointRequest::CompareExchangeRef {
                expected_ref_sequence,
                ..
            } => {
                first == second
                    && second > expected_ref_sequence
                    && Self::ref_compared_exchange(first, second).is_some()
            }
            RawStoreEndpointRequest::ReleaseObject { .. } => {
                Self::object_released(first, second).is_some()
            }
        }
    }

    pub fn decode(
        request: RawStoreEndpointRequest,
        envelope: InvocationResultEnvelope,
    ) -> Result<Self, RawStoreServiceProtocolError> {
        if !request.is_canonical() {
            return Err(RawStoreServiceProtocolError::InvalidShape);
        }
        let operation = request.operation();
        if !envelope.is_well_formed() {
            return Err(RawStoreServiceProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(RawStoreServiceProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(RawStoreServiceProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        if envelope.result_attachment_count != 0
            || envelope.delivered_attachment_count != 0
            || envelope
                .attachments
                .iter()
                .any(|handle| *handle != RawHandle::INVALID)
        {
            return Err(RawStoreServiceProtocolError::NonCanonicalReply);
        }
        let status = RawStoreProviderStatus::from_raw(envelope.provider_status)
            .ok_or(RawStoreServiceProtocolError::NonCanonicalReply)?;
        let reply = Self {
            operation,
            status,
            inline_words: envelope.inline_words,
        };
        if reply.is_valid_for(request) {
            Ok(reply)
        } else {
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        }
    }

    const fn success(operation: OperationId, inline_words: [u64; 2]) -> Self {
        Self {
            operation,
            status: RawStoreProviderStatus::Success,
            inline_words,
        }
    }

    pub const fn operation(self) -> OperationId {
        self.operation
    }

    pub const fn status(self) -> RawStoreProviderStatus {
        self.status
    }

    pub const fn inline_words(self) -> [u64; 2] {
        self.inline_words
    }

    pub fn matches_session_observation(self, observation: RawStoreSessionObservation) -> bool {
        self.operation == RAW_STORE_OPERATION_DESCRIBE_SESSION
            && self.status == RawStoreProviderStatus::Success
            && self.inline_words
                == [
                    observation.anchor_generation(),
                    RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
                ]
    }

    pub fn matches_ref_observation(self, observation: RawStoreRefObservation) -> bool {
        self.operation == RAW_STORE_OPERATION_READ_REF
            && self.status == RawStoreProviderStatus::Success
            && self.inline_words
                == [
                    observation.ref_sequence(),
                    RAW_STORE_REF_OBSERVATION_BYTES as u64,
                ]
    }
}

/// Exact session observation copied into a successful `DescribeSession` Buffer.
///
/// Root offsets, segment addresses and device geometry are deliberately absent. Remaining
/// allocatable bytes report the current anchor, not a reservation against future writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreSessionObservation {
    session_state: RawStoreSessionState,
    logical_block_bytes: u32,
    store_id: [u8; 32],
    live_capacity_bytes: u64,
    committed_capacity_bytes: u64,
    charged_bytes: u64,
    anchor_generation: u64,
    session_sequence: u64,
    clean_session_sequence: u64,
    unclean_recovery_count: u64,
    allocation_root_digest: [u8; 32],
    object_root_digest: [u8; 32],
    ref_root_digest: [u8; 32],
    receipt_root_digest: [u8; 32],
    live_pages: u64,
    charged_pages: u64,
    remaining_allocatable_bytes: u64,
}

impl RawStoreSessionObservation {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session_state: RawStoreSessionState,
        logical_block_bytes: u32,
        store_id: [u8; 32],
        live_capacity_bytes: u64,
        committed_capacity_bytes: u64,
        charged_bytes: u64,
        anchor_generation: u64,
        session_sequence: u64,
        clean_session_sequence: u64,
        unclean_recovery_count: u64,
        allocation_root_digest: [u8; 32],
        object_root_digest: [u8; 32],
        ref_root_digest: [u8; 32],
        receipt_root_digest: [u8; 32],
        live_pages: u64,
        charged_pages: u64,
        remaining_allocatable_bytes: u64,
    ) -> Option<Self> {
        if matches!(session_state, RawStoreSessionState::Closed)
            || !matches!(logical_block_bytes, 512 | 1024 | 2048 | 4096)
            || store_id == [0; 32]
            || live_capacity_bytes < committed_capacity_bytes
            || live_capacity_bytes % logical_block_bytes as u64 != 0
            || committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || committed_capacity_bytes < RAW_STORE_ARENA_OFFSET
            || (committed_capacity_bytes - RAW_STORE_ARENA_OFFSET) % RAW_STORE_SEGMENT_BYTES != 0
            || charged_bytes == 0
            || charged_bytes > committed_capacity_bytes
            || anchor_generation == 0
            || anchor_generation == u64::MAX
            || session_sequence == 0
            || clean_session_sequence > session_sequence
            || unclean_recovery_count > session_sequence
            || allocation_root_digest == [0; 32]
            || live_pages == 0
            || live_pages > charged_pages
            || charged_pages
                .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                .is_none_or(|bytes| bytes != charged_bytes)
            || remaining_allocatable_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
            || remaining_allocatable_bytes > committed_capacity_bytes - RAW_STORE_ARENA_OFFSET
        {
            None
        } else {
            Some(Self {
                session_state,
                logical_block_bytes,
                store_id,
                live_capacity_bytes,
                committed_capacity_bytes,
                charged_bytes,
                anchor_generation,
                session_sequence,
                clean_session_sequence,
                unclean_recovery_count,
                allocation_root_digest,
                object_root_digest,
                ref_root_digest,
                receipt_root_digest,
                live_pages,
                charged_pages,
                remaining_allocatable_bytes,
            })
        }
    }

    pub fn to_le_bytes(self) -> [u8; RAW_STORE_SESSION_OBSERVATION_BYTES] {
        let mut bytes = [0; RAW_STORE_SESSION_OBSERVATION_BYTES];
        bytes[..8].copy_from_slice(&RAW_STORE_SESSION_OBSERVATION_MAGIC);
        put_u16(&mut bytes, 8, RAW_STORE_SESSION_OBSERVATION_REVISION);
        put_u16(&mut bytes, 10, RAW_STORE_SESSION_OBSERVATION_BYTES as u16);
        put_u16(
            &mut bytes,
            12,
            match self.session_state {
                RawStoreSessionState::Closed => 0,
                RawStoreSessionState::Open => 1,
                RawStoreSessionState::RecoveredOpen => 2,
            },
        );
        put_u32(&mut bytes, 16, self.logical_block_bytes);
        put_u16(&mut bytes, 20, RAW_STORE_FORMAT_VERSION);
        bytes[24..56].copy_from_slice(&self.store_id);
        put_u64(&mut bytes, 56, self.live_capacity_bytes);
        put_u64(&mut bytes, 64, self.committed_capacity_bytes);
        put_u64(&mut bytes, 72, self.charged_bytes);
        put_u64(&mut bytes, 80, self.anchor_generation);
        put_u64(&mut bytes, 88, self.session_sequence);
        put_u64(&mut bytes, 96, self.clean_session_sequence);
        put_u64(&mut bytes, 104, self.unclean_recovery_count);
        bytes[112..144].copy_from_slice(&self.allocation_root_digest);
        bytes[144..176].copy_from_slice(&self.object_root_digest);
        bytes[176..208].copy_from_slice(&self.ref_root_digest);
        bytes[208..240].copy_from_slice(&self.receipt_root_digest);
        put_u64(&mut bytes, 240, self.live_pages);
        put_u64(&mut bytes, 248, self.charged_pages);
        put_u64(&mut bytes, 256, self.remaining_allocatable_bytes);
        bytes
    }

    pub fn from_le_bytes(bytes: [u8; RAW_STORE_SESSION_OBSERVATION_BYTES]) -> Option<Self> {
        if bytes[..8] != RAW_STORE_SESSION_OBSERVATION_MAGIC
            || read_u16(&bytes, 8) != RAW_STORE_SESSION_OBSERVATION_REVISION
            || read_u16(&bytes, 10) as usize != RAW_STORE_SESSION_OBSERVATION_BYTES
            || bytes[14..16].iter().any(|byte| *byte != 0)
            || read_u16(&bytes, 20) != RAW_STORE_FORMAT_VERSION
            || bytes[22..24].iter().any(|byte| *byte != 0)
        {
            return None;
        }
        let session_state = match read_u16(&bytes, 12) {
            1 => RawStoreSessionState::Open,
            2 => RawStoreSessionState::RecoveredOpen,
            _ => return None,
        };
        Self::new(
            session_state,
            read_u32(&bytes, 16),
            bytes[24..56].try_into().ok()?,
            read_u64(&bytes, 56),
            read_u64(&bytes, 64),
            read_u64(&bytes, 72),
            read_u64(&bytes, 80),
            read_u64(&bytes, 88),
            read_u64(&bytes, 96),
            read_u64(&bytes, 104),
            bytes[112..144].try_into().ok()?,
            bytes[144..176].try_into().ok()?,
            bytes[176..208].try_into().ok()?,
            bytes[208..240].try_into().ok()?,
            read_u64(&bytes, 240),
            read_u64(&bytes, 248),
            read_u64(&bytes, 256),
        )
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn session_state(self) -> RawStoreSessionState {
        self.session_state
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn format_revision(self) -> u16 {
        RAW_STORE_FORMAT_VERSION
    }

    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn live_capacity_bytes(self) -> u64 {
        self.live_capacity_bytes
    }

    pub const fn committed_capacity_bytes(self) -> u64 {
        self.committed_capacity_bytes
    }

    pub const fn charged_bytes(self) -> u64 {
        self.charged_bytes
    }

    pub const fn session_sequence(self) -> u64 {
        self.session_sequence
    }

    pub const fn clean_session_sequence(self) -> u64 {
        self.clean_session_sequence
    }

    pub const fn unclean_recovery_count(self) -> u64 {
        self.unclean_recovery_count
    }

    pub const fn allocation_root_digest(self) -> [u8; 32] {
        self.allocation_root_digest
    }

    pub const fn object_root_digest(self) -> [u8; 32] {
        self.object_root_digest
    }

    pub const fn ref_root_digest(self) -> [u8; 32] {
        self.ref_root_digest
    }

    pub const fn receipt_root_digest(self) -> [u8; 32] {
        self.receipt_root_digest
    }

    pub const fn live_pages(self) -> u64 {
        self.live_pages
    }

    pub const fn charged_pages(self) -> u64 {
        self.charged_pages
    }

    pub const fn remaining_allocatable_bytes(self) -> u64 {
        self.remaining_allocatable_bytes
    }
}

/// Exact Ref observation copied into a successful `ReadRef` Buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRefObservation {
    object_id: [u8; 32],
    ref_sequence: u64,
}

impl RawStoreRefObservation {
    pub fn new(object_id: [u8; 32], ref_sequence: u64) -> Option<Self> {
        if object_id == [0; 32] || ref_sequence == 0 {
            None
        } else {
            Some(Self {
                object_id,
                ref_sequence,
            })
        }
    }

    pub fn to_le_bytes(self) -> [u8; RAW_STORE_REF_OBSERVATION_BYTES] {
        let mut bytes = [0; RAW_STORE_REF_OBSERVATION_BYTES];
        bytes[..8].copy_from_slice(&RAW_STORE_REF_OBSERVATION_MAGIC);
        put_u16(&mut bytes, 8, RAW_STORE_OBSERVATION_REVISION);
        put_u16(&mut bytes, 10, RAW_STORE_REF_OBSERVATION_BYTES as u16);
        bytes[16..48].copy_from_slice(&self.object_id);
        put_u64(&mut bytes, 48, self.ref_sequence);
        bytes
    }

    pub fn from_le_bytes(bytes: [u8; RAW_STORE_REF_OBSERVATION_BYTES]) -> Option<Self> {
        if bytes[..8] != RAW_STORE_REF_OBSERVATION_MAGIC
            || read_u16(&bytes, 8) != RAW_STORE_OBSERVATION_REVISION
            || read_u16(&bytes, 10) as usize != RAW_STORE_REF_OBSERVATION_BYTES
            || bytes[12..16].iter().any(|byte| *byte != 0)
        {
            return None;
        }
        Self::new(bytes[16..48].try_into().ok()?, read_u64(&bytes, 48))
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn ref_sequence(self) -> u64 {
        self.ref_sequence
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreServiceProtocolError {
    InvalidShape,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

fn scalar_shape(
    envelope: ReceivedInvocationEnvelope,
    inline_count: u8,
    descriptor_word_count: u8,
    attachment_count: u8,
) -> bool {
    envelope.inline_count == inline_count
        && envelope.descriptor_word_count == descriptor_word_count
        && envelope.attachment_count == attachment_count
        && (inline_count == 0 || !matches!(envelope.inline_words[0], 0 | u64::MAX))
}

fn words_are_zero(words: &[u64]) -> bool {
    words.iter().all(|word| *word == 0)
}

#[cfg(feature = "raw-store-format")]
fn words_to_id(words: [u64; 4]) -> [u8; 32] {
    let mut id = [0u8; 32];
    for (index, word) in words.into_iter().enumerate() {
        id[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    id
}

fn object_sequence_pair_is_valid(object_id: &[u64], sequence: u64) -> bool {
    words_are_zero(object_id) == (sequence == 0)
}

const fn is_buffer(handle: RawHandle) -> bool {
    match handle.decode() {
        Some(parts) => parts.kind as u16 == HandleType::Buffer as u16,
        None => false,
    }
}

const fn is_raw_store_operation(operation: OperationId) -> bool {
    matches!(
        operation,
        RAW_STORE_OPERATION_DESCRIBE_SESSION
            | RAW_STORE_OPERATION_READ_OBJECT_RANGE
            | RAW_STORE_OPERATION_READ_REF
            | RAW_STORE_OPERATION_DESCRIBE_CAPACITY
            | RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM
            | RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
            | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
            | RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | RAW_STORE_OPERATION_ABORT_OBJECT_PUT
            | RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
            | RAW_STORE_OPERATION_RELEASE_OBJECT
            | RAW_STORE_OPERATION_PROBE_READY
    )
}

const fn expected_read_bytes(
    object_offset: u64,
    requested_bytes: u64,
    total_object_bytes: u64,
) -> Option<u64> {
    if object_offset > total_object_bytes {
        return None;
    }
    let remaining = total_object_bytes - object_offset;
    Some(if remaining < requested_bytes {
        remaining
    } else {
        requested_bytes
    })
}

const fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    let encoded = value.to_le_bytes();
    bytes[offset] = encoded[0];
    bytes[offset + 1] = encoded[1];
}

const fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    let encoded = value.to_le_bytes();
    bytes[offset] = encoded[0];
    bytes[offset + 1] = encoded[1];
    bytes[offset + 2] = encoded[2];
    bytes[offset + 3] = encoded[3];
}

const fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    let encoded = value.to_le_bytes();
    let mut index = 0;
    while index < encoded.len() {
        bytes[offset + index] = encoded[index];
        index += 1;
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("u16 field"))
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32 field"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64 field"))
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "raw-store-format")]
    extern crate std;

    #[cfg(feature = "raw-store-format")]
    use self::std::vec;
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, HandleAttachment, InvocationDescriptorHeader, ReceivedCallerIdentity,
        ReceivedIssuerKind, ReceivedSubjectKind, TransferMode, MAX_DESCRIPTOR_WORDS,
        MAX_HANDLE_ATTACHMENTS,
    };

    fn buffer() -> RawHandle {
        RawHandle::new(7, 2, HandleType::Buffer).unwrap()
    }

    fn caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 5,
            subject_role: 6,
            workspace_id: 1,
            package_instance_id: 8,
            issuer_revision: 5,
        }
    }

    fn envelope(
        operation: OperationId,
        inline_words: [u64; 2],
        inline_count: u8,
        words: &[u64],
        attached: Option<RawHandle>,
    ) -> ReceivedInvocationEnvelope {
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        descriptor_words[..words.len()].copy_from_slice(words);
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        if let Some(handle) = attached {
            attachments[0] = handle;
        }
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: RAW_STORE_SERVICE_INTERFACE_REVISION,
            operation,
            inline_count,
            descriptor_word_count: words.len() as u8,
            attachment_count: u8::from(attached.is_some()),
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 3),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 3,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller(),
            current_sender: caller(),
            inline_words,
            descriptor_words,
            attachments,
        }
    }

    fn result(status: RawStoreProviderStatus, words: [u64; 2]) -> InvocationResultEnvelope {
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

    fn decode_descriptor(
        descriptor: &RawStoreEncodedBufferDescriptor,
    ) -> (
        InvocationDescriptorHeader,
        [u64; MAX_DESCRIPTOR_WORDS as usize],
        Option<HandleAttachment>,
    ) {
        let bytes = descriptor.as_bytes();
        let mut header_bytes = [0u8; InvocationDescriptorHeader::BYTE_LEN];
        header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
        let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
        let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
        for index in 0..usize::from(header.word_count) {
            let start = InvocationDescriptorHeader::BYTE_LEN + index * core::mem::size_of::<u64>();
            words[index] = u64::from_le_bytes(
                bytes[start..start + core::mem::size_of::<u64>()]
                    .try_into()
                    .expect("descriptor word"),
            );
        }
        let attachment = if header.attachment_count == 0 {
            None
        } else {
            let mut attachment_bytes = [0u8; HandleAttachment::BYTE_LEN];
            let attachment_offset = header.attachments_offset as usize;
            attachment_bytes.copy_from_slice(
                &bytes[attachment_offset..attachment_offset + HandleAttachment::BYTE_LEN],
            );
            Some(HandleAttachment::from_le_bytes(attachment_bytes))
        };
        (header, words, attachment)
    }

    #[cfg(feature = "raw-store-format")]
    fn object_id(bytes: &[u8]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS RawStore Object v1\0");
        hasher.update(bytes);
        *hasher.finalize().as_bytes()
    }

    #[cfg(feature = "raw-store-format")]
    fn stream_domains() -> [RawStoreDomainId; 2] {
        [
            RawStoreDomainId::new(7).unwrap(),
            RawStoreDomainId::new(8).unwrap(),
        ]
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn stream_table_requires_exact_canonical_provider_domains() {
        let domains = stream_domains();
        assert!(RawStoreObjectPutStreamTable::<2>::new([1; 32], &domains).is_ok());
        assert!(matches!(
            RawStoreObjectPutStreamTable::<2>::new([1; 32], &domains[..1]),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        assert!(matches!(
            RawStoreObjectPutStreamTable::<1>::new([1; 32], &domains),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        let duplicate = [domains[0], domains[0]];
        assert!(matches!(
            RawStoreObjectPutStreamTable::<2>::new([1; 32], &duplicate),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        let unsorted = [domains[1], domains[0]];
        assert!(matches!(
            RawStoreObjectPutStreamTable::<2>::new([1; 32], &unsorted),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        assert!(matches!(
            RawStoreObjectPutStreamTable::<2>::new([0; 32], &domains),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        let too_many: [RawStoreDomainId; RAW_STORE_PROVIDER_MAX_DOMAINS + 1] =
            core::array::from_fn(|index| RawStoreDomainId::new(index as u64 + 1).unwrap());
        assert!(matches!(
            RawStoreObjectPutStreamTable::<{ RAW_STORE_PROVIDER_MAX_DOMAINS + 1 }>::new(
                [1; 32], &too_many,
            ),
            Err(RawStoreObjectPutStreamError::InvalidPolicy)
        ));
        assert!(RawStoreDomainId::new(0).is_none());
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn nine_domain_stream_table_isolated_fresh_chunk_abort_and_scrub() {
        const SLOTS: usize = 9;
        let raw_domains = [509, 731, 211, 907, 103, 613, 307, 809, 401];
        let policy_bindings: [crate::boot_policy::M1RawStoreCallerBinding; SLOTS] =
            core::array::from_fn(|index| crate::boot_policy::M1RawStoreCallerBinding {
                caller: crate::boot_policy::M1_RAW_STORE_CALLERS[index],
                domain: RawStoreDomainId::new(raw_domains[index]).unwrap(),
                operation_mask: 1,
            });
        let policy = crate::boot_policy::M1RawStorePolicyProfile::new(&policy_bindings).unwrap();
        let domains: [RawStoreDomainId; SLOTS] = policy.domains();
        assert_eq!(
            domains.map(RawStoreDomainId::raw),
            [103, 211, 307, 401, 509, 613, 731, 809, 907]
        );
        let mut pages =
            vec![[0xa5; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &domains).unwrap();
        let payloads: [[u8; 4]; SLOTS] =
            core::array::from_fn(|index| [index as u8 + 1, 0x41, 0x52, 0x63]);
        let intents: [RawStoreObjectPutIntent; SLOTS] = core::array::from_fn(|index| {
            RawStoreObjectPutIntent::new(
                [0x51; 32],
                domains[index],
                10 + index as u64,
                object_id(&payloads[index]),
                payloads[index].len() as u64,
            )
            .unwrap()
        });

        for index in 0..SLOTS {
            table
                .begin_fresh(
                    RawStoreFreshObjectPutStream::for_test(intents[index], 20).unwrap(),
                    &mut arena,
                )
                .unwrap();
            table
                .write_chunk(
                    domains[index],
                    10 + index as u64,
                    0,
                    &payloads[index][..2],
                    &mut arena,
                )
                .unwrap();
            table
                .write_chunk(
                    domains[index],
                    10 + index as u64,
                    2,
                    &payloads[index][2..],
                    &mut arena,
                )
                .unwrap();
        }
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(
                    RawStoreObjectPutIntent::new(
                        [0x51; 32],
                        RawStoreDomainId::new(999).unwrap(),
                        20,
                        [0x77; 32],
                        1
                    )
                    .unwrap(),
                    20,
                )
                .unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::DomainNotBound)
        );
        let conflict =
            RawStoreObjectPutIntent::new([0x51; 32], domains[4], 15, [0x77; 32], 1).unwrap();
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(conflict, 20).unwrap(),
                &mut arena
            ),
            Err(RawStoreObjectPutStreamError::Conflict)
        );
        for index in 0..SLOTS {
            assert_eq!(arena.slot_page(index, 0).unwrap()[..4], payloads[index]);
        }

        assert_eq!(
            table.abort(domains[4], 14, &mut arena),
            Ok(RawStoreObjectPutAbortResult::VolatileAborted)
        );
        assert!(arena
            .slot_pages(4, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
        for index in (0..SLOTS).filter(|index| *index != 4) {
            assert_eq!(arena.slot_page(index, 0).unwrap()[..4], payloads[index]);
        }

        table.scrub();
        assert_eq!(
            table.write_chunk(domains[0], 10, 0, &payloads[0], &mut arena),
            Err(RawStoreObjectPutStreamError::DomainNotBound)
        );
        assert!(table.domains.iter().all(Option::is_none));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_stream_retries_freeze_and_durable_scrub_are_exact() {
        const SLOTS: usize = 2;
        let bindings = stream_domains();
        let domain = bindings[0];
        let mut pages =
            vec![[0xa5; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &bindings).unwrap();
        let mut bytes = vec![0u8; 5000];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = (index % 251) as u8;
        }
        let intent = RawStoreObjectPutIntent::new(
            [0x51; 32],
            domain,
            7,
            object_id(&bytes),
            bytes.len() as u64,
        )
        .unwrap();
        let admission = RawStoreFreshObjectPutStream::for_test(intent, 10).unwrap();
        assert_eq!(
            table.begin_fresh(admission, &mut arena),
            Ok(RawStoreObjectPutStreamObservation::Staging {
                accepted_prefix_bytes: 0,
                total_object_bytes: 5000,
            })
        );
        let refreshed = RawStoreFreshObjectPutStream::for_test(intent, 12).unwrap();
        assert_eq!(
            table.begin_fresh(refreshed, &mut arena),
            Ok(RawStoreObjectPutStreamObservation::Staging {
                accepted_prefix_bytes: 0,
                total_object_bytes: 5000,
            })
        );
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(intent, 11).unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::StateDrift)
        );
        assert_eq!(
            table.write_chunk(domain, 7, 0, &bytes[..4096], &mut arena),
            Ok(RawStoreObjectPutStreamObservation::Staging {
                accepted_prefix_bytes: 4096,
                total_object_bytes: 5000,
            })
        );
        assert_eq!(
            table.write_chunk(domain, 7, 1024, &bytes[1024..1536], &mut arena),
            Ok(RawStoreObjectPutStreamObservation::Staging {
                accepted_prefix_bytes: 4096,
                total_object_bytes: 5000,
            })
        );
        let mut drift = bytes[1024..1536].to_vec();
        drift[0] ^= 1;
        assert_eq!(
            table.write_chunk(domain, 7, 1024, &drift, &mut arena),
            Err(RawStoreObjectPutStreamError::RetryMismatch)
        );
        assert_eq!(
            table.write_chunk(domain, 7, 4000, &bytes[4000..4200], &mut arena),
            Err(RawStoreObjectPutStreamError::InvalidRange)
        );
        table
            .write_chunk(domain, 7, 4096, &bytes[4096..], &mut arena)
            .unwrap();
        assert!(matches!(
            table.prepare_commit(
                intent,
                RawStoreMutationAdmission::fresh_for_test(intent, 10).unwrap(),
                10,
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::StateDrift)
        ));

        let ticket = {
            let prepared = match table
                .prepare_commit(
                    intent,
                    RawStoreMutationAdmission::fresh_for_test(intent, 12).unwrap(),
                    12,
                    &mut arena,
                )
                .unwrap()
            {
                RawStoreObjectPutCommitAdmission::Fresh(prepared) => prepared,
                RawStoreObjectPutCommitAdmission::Replay(_)
                | RawStoreObjectPutCommitAdmission::Stale => {
                    panic!("fresh admission must freeze the stream")
                }
            };
            let (payload, receipt_path, ticket) = prepared.into_parts();
            assert_eq!(payload.intent(), intent);
            assert_eq!(payload.payload_bytes(), 5000);
            assert_eq!(payload.payload_page_count(), 2);
            assert_eq!(receipt_path.fresh_mutation().anchor_generation(), 12);
            ticket
        };
        assert_eq!(
            table.resume_before_io(ticket),
            Ok(RawStoreObjectPutStreamObservation::Staging {
                accepted_prefix_bytes: 5000,
                total_object_bytes: 5000,
            })
        );

        let ticket = {
            let prepared = match table
                .prepare_commit(
                    intent,
                    RawStoreMutationAdmission::fresh_for_test(intent, 12).unwrap(),
                    12,
                    &mut arena,
                )
                .unwrap()
            {
                RawStoreObjectPutCommitAdmission::Fresh(prepared) => prepared,
                RawStoreObjectPutCommitAdmission::Replay(_)
                | RawStoreObjectPutCommitAdmission::Stale => {
                    panic!("fresh admission must freeze the stream")
                }
            };
            let (_, _, ticket) = prepared.into_parts();
            ticket
        };
        assert_eq!(ticket.expected_anchor_generation(), Some(13));
        assert_eq!(
            table.finish_durable(ticket, 13, RawStoreCommitDisposition::New, &mut arena,),
            Ok(RawStoreObjectPutStreamObservation::Durable {
                anchor_generation: 13,
                disposition: RawStoreCommitDisposition::New,
                total_object_bytes: 5000,
            })
        );
        assert!(arena
            .slot_pages(0, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
        assert_eq!(
            table.abort(domain, 7, &mut arena),
            Ok(RawStoreObjectPutAbortResult::Durable {
                anchor_generation: 13,
                disposition: RawStoreCommitDisposition::New,
            })
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_stream_table_scrub_closes_domains_without_scrubbing_arena_payload() {
        const SLOTS: usize = 2;
        let bindings = stream_domains();
        let domain = bindings[0];
        let mut pages =
            vec![[0xa5; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &bindings).unwrap();
        let bytes = [1u8, 2, 3, 4];
        let intent = RawStoreObjectPutIntent::new(
            [0x51; 32],
            domain,
            7,
            object_id(&bytes),
            bytes.len() as u64,
        )
        .unwrap();
        table
            .begin_fresh(
                RawStoreFreshObjectPutStream::for_test(intent, 10).unwrap(),
                &mut arena,
            )
            .unwrap();
        table.write_chunk(domain, 7, 0, &bytes, &mut arena).unwrap();
        let prepared = match table
            .prepare_commit(
                intent,
                RawStoreMutationAdmission::fresh_for_test(intent, 10).unwrap(),
                10,
                &mut arena,
            )
            .unwrap()
        {
            RawStoreObjectPutCommitAdmission::Fresh(prepared) => prepared,
            RawStoreObjectPutCommitAdmission::Replay(_)
            | RawStoreObjectPutCommitAdmission::Stale => {
                panic!("fresh admission must retain the active stream")
            }
        };
        drop(prepared);
        assert_eq!(table.next_ticket_epoch, 1);
        assert!(table.states[0].is_some());
        assert_eq!(arena.slot_page(0, 0).unwrap()[..bytes.len()], bytes);

        table.scrub();

        assert_eq!(table.store_id, [0; 32]);
        assert!(table.domains.iter().all(Option::is_none));
        assert!(table.states.iter().all(Option::is_none));
        assert_eq!(table.next_ticket_epoch, 0);
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(intent, 11).unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::IntentMismatch)
        );
        assert_eq!(
            table.write_chunk(domain, 7, 0, &bytes, &mut arena),
            Err(RawStoreObjectPutStreamError::DomainNotBound)
        );

        // The table only clears its metadata. Its caller-owned staging payload has a separate
        // lifetime and is scrubbed explicitly by the arena owner.
        assert_eq!(arena.slot_page(0, 0).unwrap()[..bytes.len()], bytes);
        arena.scrub_slot(0).unwrap();
        assert!(arena
            .slot_pages(0, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_streams_are_domain_local_and_invalid_payload_stays_abortable() {
        const SLOTS: usize = 2;
        let bindings = stream_domains();
        let mut pages =
            vec![[0x5a; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &bindings).unwrap();
        let first =
            RawStoreObjectPutIntent::new([0x51; 32], bindings[0], 7, [0x71; 32], 4).unwrap();
        let second_bytes = [9u8; 4];
        let second =
            RawStoreObjectPutIntent::new([0x51; 32], bindings[1], 8, object_id(&second_bytes), 4)
                .unwrap();
        let first_admission = RawStoreFreshObjectPutStream::for_test(first, 10).unwrap();
        let second_admission = RawStoreFreshObjectPutStream::for_test(second, 10).unwrap();
        table.begin_fresh(first_admission, &mut arena).unwrap();
        table.begin_fresh(second_admission, &mut arena).unwrap();
        let other_store =
            RawStoreObjectPutIntent::new([0x52; 32], bindings[0], 9, [0x72; 32], 4).unwrap();
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(other_store, 10).unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::IntentMismatch)
        );
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(
                    RawStoreObjectPutIntent::new([0x51; 32], bindings[0], 9, [0x72; 32], 4,)
                        .unwrap(),
                    10,
                )
                .unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::Conflict)
        );
        table
            .write_chunk(bindings[0], 7, 0, &[1, 2, 3, 4], &mut arena)
            .unwrap();
        assert!(matches!(
            table.prepare_commit(
                first,
                RawStoreMutationAdmission::fresh_for_test(first, 10).unwrap(),
                10,
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::InvalidPayload(
                RawStoreFormatError::InvalidObjectPayload
            ))
        ));
        assert_eq!(
            table.abort(bindings[0], 7, &mut arena),
            Ok(RawStoreObjectPutAbortResult::VolatileAborted)
        );
        table
            .write_chunk(bindings[1], 8, 0, &second_bytes, &mut arena)
            .unwrap();
        assert_eq!(
            table.abort(bindings[1], 8, &mut arena),
            Ok(RawStoreObjectPutAbortResult::VolatileAborted)
        );
        assert!(arena.pages.iter().flatten().all(|byte| *byte == 0));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_commit_readmission_replays_or_scrubs_stale_streams() {
        const SLOTS: usize = 2;
        let bindings = stream_domains();
        let mut pages =
            vec![[0xa5; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &bindings).unwrap();
        let first_bytes = [1u8, 2, 3, 4];
        let first = RawStoreObjectPutIntent::new(
            [0x51; 32],
            bindings[0],
            7,
            object_id(&first_bytes),
            first_bytes.len() as u64,
        )
        .unwrap();
        let second_bytes = [5u8, 6, 7, 8];
        let second = RawStoreObjectPutIntent::new(
            [0x51; 32],
            bindings[1],
            8,
            object_id(&second_bytes),
            second_bytes.len() as u64,
        )
        .unwrap();
        table
            .begin_fresh(
                RawStoreFreshObjectPutStream::for_test(first, 10).unwrap(),
                &mut arena,
            )
            .unwrap();
        table
            .write_chunk(bindings[0], 7, 0, &first_bytes, &mut arena)
            .unwrap();
        table
            .begin_fresh(
                RawStoreFreshObjectPutStream::for_test(second, 10).unwrap(),
                &mut arena,
            )
            .unwrap();
        table
            .write_chunk(bindings[1], 8, 0, &second_bytes, &mut arena)
            .unwrap();
        assert_eq!(table.intent_for_commit(bindings[0], 7), Ok(first));

        let receipt = RawStoreWalkedReceiptEntry::for_test(
            first.mutation_intent(),
            RawStoreProviderStatus::Success as u32,
            12,
            RawStoreCommitDisposition::Deduplicated as u64,
            12,
        );
        assert!(matches!(
            table.prepare_commit(
                first,
                RawStoreMutationAdmission::Replay(receipt),
                11,
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::StateDrift)
        ));
        assert!(matches!(
            table
                .prepare_commit(
                    first,
                    RawStoreMutationAdmission::Replay(receipt),
                    12,
                    &mut arena,
                )
                .unwrap(),
            RawStoreObjectPutCommitAdmission::Replay(RawStoreObjectPutStreamObservation::Durable {
                anchor_generation: 12,
                disposition: RawStoreCommitDisposition::Deduplicated,
                total_object_bytes: 4,
            })
        ));
        assert!(arena
            .slot_pages(0, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
        assert!(matches!(
            table
                .prepare_commit(
                    first,
                    RawStoreMutationAdmission::Replay(receipt),
                    12,
                    &mut arena,
                )
                .unwrap(),
            RawStoreObjectPutCommitAdmission::Replay(_)
        ));

        let regressed_receipt = RawStoreWalkedReceiptEntry::for_test(
            second.mutation_intent(),
            RawStoreProviderStatus::Success as u32,
            9,
            RawStoreCommitDisposition::New as u64,
            9,
        );
        assert!(matches!(
            table.prepare_commit(
                second,
                RawStoreMutationAdmission::Replay(regressed_receipt),
                12,
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::StateDrift)
        ));
        assert_eq!(
            arena.slot_page(1, 0).unwrap()[..second_bytes.len()],
            second_bytes
        );
        assert!(matches!(
            table
                .prepare_commit(second, RawStoreMutationAdmission::Stale, 12, &mut arena)
                .unwrap(),
            RawStoreObjectPutCommitAdmission::Stale
        ));
        assert_eq!(
            table.intent_for_commit(bindings[1], 8),
            Err(RawStoreObjectPutStreamError::NotFound)
        );
        assert!(arena
            .slot_pages(1, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_durable_replay_never_restores_staging_bytes() {
        const SLOTS: usize = 2;
        let bindings = stream_domains();
        let domain = bindings[0];
        let mut pages =
            vec![[0xa5; RAW_STORE_PAGE_BYTES]; SLOTS * RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT];
        let mut arena = RawStoreObjectPutStagingArena::<SLOTS>::new(&mut pages).unwrap();
        let mut table = RawStoreObjectPutStreamTable::<SLOTS>::new([0x51; 32], &bindings).unwrap();
        let intent =
            RawStoreObjectPutIntent::new([0x51; 32], domain, 7, object_id(&[]), 0).unwrap();
        let receipt = RawStoreWalkedReceiptEntry::for_test(
            intent.mutation_intent(),
            RawStoreProviderStatus::Success as u32,
            20,
            RawStoreCommitDisposition::Deduplicated as u64,
            20,
        );
        assert_eq!(
            table.install_replay(intent, receipt, 19, &mut arena),
            Err(RawStoreObjectPutStreamError::StateDrift)
        );
        assert_eq!(
            table.install_replay(intent, receipt, 20, &mut arena),
            Ok(RawStoreObjectPutStreamObservation::Durable {
                anchor_generation: 20,
                disposition: RawStoreCommitDisposition::Deduplicated,
                total_object_bytes: 0,
            })
        );
        assert_eq!(
            table.abort(domain, 7, &mut arena),
            Ok(RawStoreObjectPutAbortResult::Durable {
                anchor_generation: 20,
                disposition: RawStoreCommitDisposition::Deduplicated,
            })
        );
        assert_eq!(
            table.begin_fresh(
                RawStoreFreshObjectPutStream::for_test(intent, 20).unwrap(),
                &mut arena,
            ),
            Err(RawStoreObjectPutStreamError::StateDrift)
        );
        assert!(arena
            .slot_pages(0, RAW_STORE_OBJECT_PUT_STAGING_PAGES_PER_SLOT)
            .unwrap()
            .iter()
            .flatten()
            .all(|byte| *byte == 0));
    }

    #[test]
    fn raw_store_buffer_windows_bind_exact_request_range_and_observation() {
        // §435: WriteObjectChunk rides the same WriteTransferred raw window as §433's
        // attachment rule, so the provider-local observation is custody-matched Read|Write.
        // A Read-only observation is not the sealed share mode and must be rejected.
        let read_write = BufferLocalWindowObservation::new(
            0x4000_0000,
            2 * 4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        let chunk = RawStoreEndpointRequest::WriteObjectChunk {
            operation_id: 7,
            object_offset: 0,
            chunk_bytes: 64,
            buffer_offset: 4090,
            buffer: buffer(),
        };
        let bound = chunk.bind_buffer_window(read_write).unwrap();
        assert_eq!(bound.request(), chunk);
        assert_eq!(bound.buffer(), buffer());
        assert_eq!(bound.local_address(), 0x4000_0ffa);
        assert_eq!(bound.transfer_bytes(), 64);
        let bound = bound.revalidate(read_write).unwrap();

        let drift = BufferLocalWindowObservation::new(
            0x5000_0000,
            2 * 4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        assert_eq!(
            bound.revalidate(drift),
            Err(RawStoreBufferWindowError::ObservationDrift)
        );
        let too_short = BufferLocalWindowObservation::new(
            0x4000_0000,
            4096,
            BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE,
        )
        .unwrap();
        assert_eq!(
            chunk.bind_buffer_window(too_short),
            Err(RawStoreBufferWindowError::InvalidRequest)
        );
        let read_only =
            BufferLocalWindowObservation::new(0x4000_0000, 2 * 4096, BUFFER_RIGHT_READ).unwrap();
        assert_eq!(
            chunk.bind_buffer_window(read_only),
            Err(RawStoreBufferWindowError::InvalidRequest)
        );
        let session = RawStoreEndpointRequest::DescribeSession {
            buffer_offset: 4096,
            buffer: buffer(),
        };
        assert_eq!(
            session.bind_buffer_window(read_only),
            Err(RawStoreBufferWindowError::InvalidRequest)
        );
        let session_bound = session.bind_buffer_window(read_write).unwrap();
        assert_eq!(session_bound.local_address(), 0x4000_1000);
        assert_eq!(session_bound.transfer_bytes(), 256);
        assert_eq!(
            RawStoreEndpointRequest::DescribeCapacity.bind_buffer_window(read_write),
            Err(RawStoreBufferWindowError::InvalidRequest)
        );
    }

    #[test]
    fn read_and_stream_shapes_are_exact_and_directional() {
        let read = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            [0, 0],
            0,
            &[1, 2, 3, 4, 4096, 8192, 0],
            Some(buffer()),
        ))
        .unwrap();
        assert_eq!(
            read.required_buffer_rights(),
            Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
        );
        let write = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            [9, 4096],
            2,
            &[8192, 0],
            Some(buffer()),
        ))
        .unwrap();
        // §435: custody-matched Read|Write, mirroring §433's attachment rule; the
        // WriteTransferred raw window never presents a Read-only provider-local mapping.
        assert_eq!(
            write.required_buffer_rights(),
            Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
        );

        let mut malformed = envelope(
            RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
            [9, 4096],
            2,
            &[0, 0],
            Some(buffer()),
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_DESCRIBE_SESSION,
                [0, 0],
                0,
                &[u64::MAX],
                Some(buffer()),
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_READ_REF,
                [0, 0],
                0,
                &[1, 2, 3, 4, u64::MAX],
                Some(buffer()),
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        malformed = envelope(
            RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            [0, 0],
            0,
            &[1, 2, 3, 4, 0, RAW_STORE_SERVICE_MAX_CHUNK_BYTES + 1, 0],
            Some(buffer()),
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn request_encoders_are_canonical_and_round_trip() {
        let deadline = AbsoluteDeadline::new(7, 2);
        let cases = [
            (
                RawStoreEndpointRequest::DescribeSession {
                    buffer_offset: 32,
                    buffer: buffer(),
                },
                0,
                [0, 0],
                1,
                1,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[0] = 32;
                    words
                },
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            ),
            (
                RawStoreEndpointRequest::ReadObjectRange {
                    object_id: [1, 2, 3, 4],
                    object_offset: 4096,
                    requested_bytes: 2048,
                    buffer_offset: 64,
                    buffer: buffer(),
                },
                0,
                [0, 0],
                7,
                1,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..7].copy_from_slice(&[1, 2, 3, 4, 4096, 2048, 64]);
                    words
                },
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            ),
            (
                RawStoreEndpointRequest::ReadRef {
                    ref_key: [5, 6, 7, 8],
                    buffer_offset: 96,
                    buffer: buffer(),
                },
                0,
                [0, 0],
                5,
                1,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..5].copy_from_slice(&[5, 6, 7, 8, 96]);
                    words
                },
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            ),
            (
                RawStoreEndpointRequest::DescribeCapacity,
                0,
                [0, 0],
                0,
                0,
                [0u64; MAX_DESCRIPTOR_WORDS as usize],
                None,
            ),
            (
                RawStoreEndpointRequest::ProbeReady,
                0,
                [0, 0],
                0,
                0,
                [0u64; MAX_DESCRIPTOR_WORDS as usize],
                None,
            ),
            (
                RawStoreEndpointRequest::BeginObjectPut {
                    operation_id: 9,
                    expected_object_id: [10, 11, 12, 13],
                    total_bytes: 8192,
                },
                2,
                [9, 8192],
                4,
                0,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..4].copy_from_slice(&[10, 11, 12, 13]);
                    words
                },
                None,
            ),
            (
                RawStoreEndpointRequest::WriteObjectChunk {
                    operation_id: 14,
                    object_offset: 256,
                    chunk_bytes: 1024,
                    buffer_offset: 128,
                    buffer: buffer(),
                },
                2,
                [14, 256],
                2,
                1,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..2].copy_from_slice(&[1024, 128]);
                    words
                },
                // §433: custody-matched RW (WriteTransferred window), same as block Write.
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE),
            ),
            (
                RawStoreEndpointRequest::CommitObjectPut { operation_id: 15 },
                1,
                [15, 0],
                0,
                0,
                [0u64; MAX_DESCRIPTOR_WORDS as usize],
                None,
            ),
            (
                RawStoreEndpointRequest::AbortObjectPut { operation_id: 16 },
                1,
                [16, 0],
                0,
                0,
                [0u64; MAX_DESCRIPTOR_WORDS as usize],
                None,
            ),
            (
                RawStoreEndpointRequest::CompareExchangeRef {
                    operation_id: 17,
                    ref_key: [21, 22, 23, 24],
                    expected_object_id: [0, 0, 0, 0],
                    expected_ref_sequence: 0,
                    desired_object_id: [31, 32, 33, 34],
                },
                1,
                [17, 0],
                13,
                0,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..13].copy_from_slice(&[21, 22, 23, 24, 0, 0, 0, 0, 0, 31, 32, 33, 34]);
                    words
                },
                None,
            ),
            (
                RawStoreEndpointRequest::ReleaseObject {
                    operation_id: 18,
                    object_id: [41, 42, 43, 44],
                },
                1,
                [18, 0],
                4,
                0,
                {
                    let mut words = [0u64; MAX_DESCRIPTOR_WORDS as usize];
                    words[..4].copy_from_slice(&[41, 42, 43, 44]);
                    words
                },
                None,
            ),
        ];

        for (
            request,
            inline_count,
            inline_words,
            descriptor_word_count,
            attachment_count,
            descriptor_words,
            expected_rights,
        ) in cases
        {
            assert!(request.is_canonical());
            assert_eq!(request.inline_count(), inline_count);
            assert_eq!(request.inline_words(), inline_words);
            assert_eq!(request.descriptor_word_count(), descriptor_word_count);
            assert_eq!(request.attachment_count(), attachment_count);

            let attached = if attachment_count == 0 {
                None
            } else {
                Some(buffer())
            };
            assert_eq!(
                RawStoreEndpointRequest::decode(envelope(
                    request.operation(),
                    request.inline_words(),
                    request.inline_count(),
                    &descriptor_words[..descriptor_word_count as usize],
                    attached,
                )),
                Ok(request)
            );

            if descriptor_word_count == 0 && attachment_count == 0 {
                assert_eq!(request.encode_buffer_descriptor(deadline), None);
                continue;
            }

            let descriptor = request.encode_buffer_descriptor(deadline).unwrap();
            let (header, words, attachment) = decode_descriptor(&descriptor);
            assert!(header.has_valid_fixed_fields());
            assert_eq!(header.word_count, descriptor_word_count as u16);
            assert_eq!(header.attachment_count, attachment_count as u16);
            assert_eq!(
                header.words_offset,
                InvocationDescriptorHeader::BYTE_LEN as u32
            );
            assert_eq!(
                header.attachments_offset,
                if attachment_count == 0 {
                    0
                } else {
                    (InvocationDescriptorHeader::BYTE_LEN
                        + descriptor_word_count as usize * core::mem::size_of::<u64>())
                        as u32
                }
            );
            assert_eq!(header.total_bytes as usize, descriptor.len());
            assert_eq!(
                descriptor.len(),
                InvocationDescriptorHeader::BYTE_LEN
                    + descriptor_word_count as usize * core::mem::size_of::<u64>()
                    + attachment_count as usize * HandleAttachment::BYTE_LEN
            );
            assert_eq!(
                &words[..descriptor_word_count as usize],
                &descriptor_words[..descriptor_word_count as usize]
            );
            match (expected_rights, attachment) {
                (Some(rights), Some(attachment)) => {
                    assert!(attachment.is_well_formed());
                    assert_eq!(attachment.handle, buffer());
                    assert_eq!(attachment.rights, rights);
                    assert_eq!(attachment.deadline_ticks, deadline.ticks);
                    assert_eq!(attachment.deadline_epoch, deadline.clock_epoch);
                    assert_eq!(attachment.operation_budget_ceiling, 1);
                    assert_eq!(attachment.transfer_mode, TransferMode::Borrow as u8);
                }
                (None, None) => {}
                _ => panic!("attachment shape mismatch"),
            }
        }
    }

    #[test]
    fn own_guard_encoding_preserves_raw_request_body_and_requires_descriptor() {
        let request = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1, 2, 3, 4], object_offset: 5, requested_bytes: 6,
            buffer_offset: 7, buffer: buffer(),
        };
        let guard = RawHandle::new(8, 3, HandleType::Reply).unwrap();
        let deadline = AbsoluteDeadline::new(90, 4);
        let ordinary = request.encode_buffer_descriptor(deadline).unwrap();
        let guarded = request.encode_buffer_descriptor_with_guard(deadline, guard).unwrap();
        let (ordinary_header, ordinary_words, ordinary_attachment) = decode_descriptor(&ordinary);
        let (header, words, attachment) = decode_descriptor(&guarded);
        assert_eq!(header.flags, INVOCATION_DESCRIPTOR_OWN_GUARD);
        assert_eq!(header.own_guard(), Some(guard));
        assert!(header.has_valid_fixed_fields());
        assert_eq!(words, ordinary_words);
        assert_eq!(attachment, ordinary_attachment);
        assert_eq!(header.word_count, ordinary_header.word_count);
        assert_eq!(header.attachment_count, ordinary_header.attachment_count);
        assert_eq!(header.total_bytes, ordinary_header.total_bytes);
        assert_eq!(RawStoreEndpointRequest::DescribeCapacity.encode_buffer_descriptor_with_guard(deadline, guard), None);
        assert_eq!(request.encode_buffer_descriptor_with_guard(deadline, RawHandle::new(9, 3, HandleType::Buffer).unwrap()), None);
    }

    #[test]
    fn invalid_requests_fail_closed_before_encoder_can_publish_shape() {
        let deadline = AbsoluteDeadline::new(7, 2);
        let invalid = [
            RawStoreEndpointRequest::DescribeSession {
                buffer_offset: u64::MAX,
                buffer: buffer(),
            },
            RawStoreEndpointRequest::ReadObjectRange {
                object_id: [1; 4],
                object_offset: 0,
                requested_bytes: 0,
                buffer_offset: 0,
                buffer: buffer(),
            },
            RawStoreEndpointRequest::ReadRef {
                ref_key: [0; 4],
                buffer_offset: 0,
                buffer: buffer(),
            },
            RawStoreEndpointRequest::BeginObjectPut {
                operation_id: 0,
                expected_object_id: [2; 4],
                total_bytes: 1,
            },
            RawStoreEndpointRequest::WriteObjectChunk {
                operation_id: 3,
                object_offset: u64::MAX,
                chunk_bytes: 1,
                buffer_offset: 0,
                buffer: buffer(),
            },
            RawStoreEndpointRequest::CommitObjectPut { operation_id: 0 },
            RawStoreEndpointRequest::AbortObjectPut { operation_id: 0 },
            RawStoreEndpointRequest::CompareExchangeRef {
                operation_id: 4,
                ref_key: [3; 4],
                expected_object_id: [4; 4],
                expected_ref_sequence: u64::MAX,
                desired_object_id: [5; 4],
            },
            RawStoreEndpointRequest::ReleaseObject {
                operation_id: 0,
                object_id: [6; 4],
            },
            RawStoreEndpointRequest::BeginObjectPut {
                operation_id: u64::MAX,
                expected_object_id: [2; 4],
                total_bytes: 1,
            },
            RawStoreEndpointRequest::WriteObjectChunk {
                operation_id: u64::MAX,
                object_offset: 0,
                chunk_bytes: 1,
                buffer_offset: 0,
                buffer: buffer(),
            },
            RawStoreEndpointRequest::CommitObjectPut {
                operation_id: u64::MAX,
            },
            RawStoreEndpointRequest::AbortObjectPut {
                operation_id: u64::MAX,
            },
            RawStoreEndpointRequest::CompareExchangeRef {
                operation_id: u64::MAX,
                ref_key: [3; 4],
                expected_object_id: [0; 4],
                expected_ref_sequence: 0,
                desired_object_id: [5; 4],
            },
            RawStoreEndpointRequest::ReleaseObject {
                operation_id: u64::MAX,
                object_id: [6; 4],
            },
        ];
        for request in invalid {
            assert!(!request.is_canonical());
            assert_eq!(request.encode_buffer_descriptor(deadline), None);
        }
    }

    #[test]
    fn mutation_identity_and_create_pair_fail_closed() {
        #[cfg(feature = "raw-store-format")]
        let store_id = [0x51; 32];
        #[cfg(feature = "raw-store-format")]
        let domain = RawStoreDomainId::new(7).unwrap();
        let begin = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
            [7, 0],
            2,
            &[1, 2, 3, 4],
            None,
        ));
        assert!(matches!(
            begin,
            Ok(RawStoreEndpointRequest::BeginObjectPut { .. })
        ));
        #[cfg(feature = "raw-store-format")]
        {
            let begin_request = begin.unwrap();
            let typed = begin_request
                .durable_object_put_intent(store_id, domain)
                .unwrap();
            assert_eq!(typed.domain(), domain);
            assert_eq!(typed.expected_object_id(), words_to_id([1, 2, 3, 4]));
            assert_eq!(typed.total_bytes(), 0);
            assert_eq!(
                begin_request.durable_mutation_intent(store_id, domain),
                Some(typed.mutation_intent())
            );
            assert_eq!(
                RawStoreEndpointRequest::CommitObjectPut { operation_id: 7 }
                    .durable_object_put_intent(store_id, domain),
                None
            );
        }

        let create = RawStoreEndpointRequest::decode(envelope(
            RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
            [8, 0],
            1,
            &[1, 2, 3, 4, 0, 0, 0, 0, 0, 5, 6, 7, 8],
            None,
        ));
        assert!(matches!(
            create,
            Ok(RawStoreEndpointRequest::CompareExchangeRef { .. })
        ));
        #[cfg(feature = "raw-store-format")]
        {
            let request = create.unwrap();
            let typed = request.durable_ref_cas_intent(store_id, domain).unwrap();
            assert_eq!(typed.ref_key(), words_to_id([1, 2, 3, 4]));
            assert_eq!(typed.expected_object_id(), [0; 32]);
            assert_eq!(typed.expected_ref_sequence(), 0);
            assert_eq!(typed.desired_object_id(), words_to_id([5, 6, 7, 8]));
            assert_eq!(
                request.durable_mutation_intent(store_id, domain),
                Some(typed.mutation_intent())
            );
        }
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [8, 0],
                1,
                &[1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );

        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [8, 0],
                1,
                &[1, 2, 3, 4, 9, 0, 0, 0, 0, 5, 6, 7, 8],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [8, 0],
                1,
                &[1, 2, 3, 4, 9, 10, 11, 12, u64::MAX, 5, 6, 7, 8],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert!(matches!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF,
                [8, 0],
                1,
                &[1, 2, 3, 4, 9, 10, 11, 12, 1, 0, 0, 0, 0],
                None,
            )),
            Ok(RawStoreEndpointRequest::CompareExchangeRef {
                desired_object_id: [0, 0, 0, 0],
                ..
            })
        ));
        #[cfg(feature = "raw-store-format")]
        assert!(RawStoreEndpointRequest::CommitObjectPut { operation_id: 7 }
            .durable_mutation_intent(store_id, domain)
            .is_none());
        assert!(matches!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_RELEASE_OBJECT,
                [9, 0],
                1,
                &[1, 2, 3, 4],
                None,
            )),
            Ok(RawStoreEndpointRequest::ReleaseObject {
                operation_id: 9,
                object_id: [1, 2, 3, 4],
            })
        ));
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_RELEASE_OBJECT,
                [9, 0],
                1,
                &[0, 0, 0, 0],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        #[cfg(feature = "raw-store-format")]
        {
            let request = RawStoreEndpointRequest::ReleaseObject {
                operation_id: 9,
                object_id: [1, 2, 3, 4],
            };
            let typed = request
                .durable_object_release_intent(store_id, domain)
                .unwrap();
            assert_eq!(typed.domain(), domain);
            assert_eq!(typed.object_id(), words_to_id([1, 2, 3, 4]));
            assert_eq!(
                request.durable_mutation_intent(store_id, domain),
                Some(typed.mutation_intent())
            );
            assert!(RawStoreEndpointRequest::CommitObjectPut { operation_id: 9 }
                .durable_object_release_intent(store_id, domain)
                .is_none());
        }
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
                [0, 0],
                1,
                &[],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_COMMIT_OBJECT_PUT,
                [u64::MAX, 0],
                1,
                &[],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn begin_object_put_over_capacity_fails_closed_without_truncation() {
        // total_bytes beyond RAW_STORE_SERVICE_MAX_OBJECT_BYTES (== RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES)
        // never decodes, is not canonical, and can mint no durable intent: the provider answer is
        // the named failure mapped from the absent intent (InvalidRequest), never a shortened
        // stream. Store-level committed capacity is a commit-time anchor fact, not a Begin check.
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
                [7, RAW_STORE_SERVICE_MAX_OBJECT_BYTES + 1],
                2,
                &[1, 2, 3, 4],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        let oversized = RawStoreEndpointRequest::BeginObjectPut {
            operation_id: 7,
            expected_object_id: [1, 2, 3, 4],
            total_bytes: RAW_STORE_SERVICE_MAX_OBJECT_BYTES + 1,
        };
        assert!(!oversized.is_canonical());
        #[cfg(feature = "raw-store-format")]
        assert_eq!(
            oversized.durable_object_put_intent([0x51; 32], RawStoreDomainId::new(7).unwrap()),
            None
        );
    }

    #[test]
    fn delegation_caller_drift_and_unknown_operations_are_rejected() {
        let mut malformed = envelope(RAW_STORE_OPERATION_DESCRIBE_CAPACITY, [0, 0], 0, &[], None);
        malformed.delegated = true;
        malformed.delegation_depth = 1;
        assert_eq!(
            RawStoreEndpointRequest::decode(malformed),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );

        let mut drift = envelope(
            RAW_STORE_OPERATION_DESCRIBE_SESSION,
            [0, 0],
            0,
            &[0],
            Some(buffer()),
        );
        drift.current_sender.subject_role += 1;
        assert_eq!(
            RawStoreEndpointRequest::decode(drift),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(OperationId(13), [0, 0], 0, &[], None,)),
            Err(RawStoreServiceProtocolError::UnsupportedOperation)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_PROBE_READY,
                [1, 0],
                1,
                &[],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
    }

    #[test]
    fn ordinary_raw_domain_uses_reply_source_and_machine_operation_mask() {
        use crate::boot_policy::{M1RawStoreCaller, M1RawStoreCallerBinding,
            M1RawStorePolicyProfile, M1RawStoreRootBuildProfile, M1_RAW_STORE_CALLERS};
        use crate::caller_source::CallerSource;
        use crate::raw_store_caller_bindings::{self, CallerBinding, CallerBindings};
        let domains = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
            caller: M1_RAW_STORE_CALLERS[index],
            domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
            operation_mask: 1,
        });
        let profile = M1RawStoreRootBuildProfile::new(
            M1RawStorePolicyProfile::new(&domains).unwrap(), 77, 83, 19, 6, 22, 104,
        ).unwrap();
        let source = CallerSource::new([7; 32], 6).unwrap();
        let mut config = [0; raw_store_caller_bindings::MAX_BYTES];
        let length = raw_store_caller_bindings::encode(&[CallerBinding {
            caller: M1RawStoreCaller::SystemCredential, source,
        }], &mut config).unwrap();
        let bindings = CallerBindings::parse(&config[..length]).unwrap();
        let mut call = envelope(RAW_STORE_OPERATION_DESCRIBE_SESSION, [0, 0], 0, &[0], Some(buffer()));
        call.origin.subject_kind = ReceivedSubjectKind::System;
        call.origin.issuer_kind = ReceivedIssuerKind::Assembler;
        call.origin.subject_role = call.origin.package_instance_id;
        call.current_sender = call.origin;
        assert!(call.is_well_formed());
        assert_eq!(profile.authorize_request(call, 5, 1), None);
        assert_eq!(bindings.authorize_local(profile, call, source, 1), Some(domains[2].domain));
        assert_eq!(bindings.authorize_local(profile, call,
            CallerSource::new([8; 32], 6).unwrap(), 1), None);
        assert_eq!(bindings.authorize_local(profile, call,
            CallerSource::new([7; 32], 7).unwrap(), 1), None);
        let mut other_workspace = call;
        other_workspace.origin.workspace_id = 22;
        other_workspace.current_sender = other_workspace.origin;
        assert_eq!(bindings.authorize_local(profile, other_workspace, source, 1), None);
        let mut mutation = call;
        mutation.operation = OperationId(4);
        assert_eq!(bindings.authorize_local(profile, mutation, source, 1), None);
        let mut conflicting = [0; raw_store_caller_bindings::MAX_BYTES];
        assert!(raw_store_caller_bindings::encode(&[
            CallerBinding { caller: M1RawStoreCaller::SystemIdentity, source },
            CallerBinding { caller: M1RawStoreCaller::SystemCredential, source },
        ], &mut conflicting).is_none());
    }

    #[test]
    fn m1_normal_assembler_receive_domain_uses_exact_machine_peer() {
        use crate::boot_policy::{M1RawStoreCallerBinding, M1RawStorePolicyProfile,
            M1RawStoreRootBuildProfile, M1_RAW_STORE_CALLERS};
        let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
            caller: M1_RAW_STORE_CALLERS[index],
            domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
            operation_mask: 1,
        });
        let profile = M1RawStoreRootBuildProfile::new(
            M1RawStorePolicyProfile::new(&rows).unwrap(), 77, 83, 19, 6, 22, 104,
        ).unwrap();
        let local = envelope(RAW_STORE_OPERATION_DESCRIBE_SESSION, [0, 0], 0, &[0], Some(buffer()));
        assert_eq!(profile.authorize_request(local, 5, 1), Some(rows[3].domain));
        let mut remote = local;
        remote.origin.workspace_id = 22;
        remote.origin.subject_role = 104;
        remote.origin.subject_primary = 9;
        remote.origin.issuer_revision = 9;
        remote.current_sender = remote.origin;
        assert!(remote.is_well_formed());
        // The old boot3 consumer denied the genuine NORMAL origin before business decoding.
        assert_eq!(authorize_raw_store_boot_request(remote, 5, 1, &profile.boot_bindings()), None);
        assert_eq!(profile.authorize_request(remote, 5, 1), Some(rows[5].domain));
        for change in 0..5 {
            let mut wrong = remote;
            match change {
                0 => wrong.origin.workspace_id += 1,
                1 => wrong.origin.subject_role += 1,
                2 => {
                    wrong.origin.subject_kind = ReceivedSubjectKind::User;
                    wrong.origin.issuer_kind = ReceivedIssuerKind::Assembler;
                    wrong.origin.subject_role = 0;
                }
                3 => wrong.operation = RAW_STORE_OPERATION_READ_REF,
                _ => { wrong.delegated = true; wrong.delegation_depth = 1; }
            }
            wrong.current_sender = wrong.origin;
            assert_eq!(profile.authorize_request(wrong, 5, 1), None, "drift {change}");
        }
        let mut stale_local = local;
        stale_local.origin.subject_primary = 4;
        stale_local.origin.issuer_revision = 4;
        stale_local.current_sender = stale_local.origin;
        assert_eq!(profile.authorize_request(stale_local, 5, 1), None);
    }

    #[test]
    fn boot_domain_resolution_uses_only_kernel_observed_identity() {
        fn received(caller: ReceivedCallerIdentity) -> ReceivedInvocationEnvelope {
            let mut received =
                envelope(RAW_STORE_OPERATION_DESCRIBE_CAPACITY, [0, 0], 0, &[], None);
            received.origin = caller;
            received.current_sender = caller;
            received
        }
        let empty: [RawStoreBootDomainBinding; 0] = [];
        let empty_domains: [RawStoreDomainId; 0] = [];
        assert!(raw_store_boot_domain_bindings_are_canonical(&empty));
        assert_eq!(
            authorize_raw_store_boot_request(received(caller()), 5, 1, &empty),
            None
        );
        #[cfg(feature = "raw-store-format")]
        {
            let mut no_pages: [[u8; RAW_STORE_PAGE_BYTES]; 0] = [];
            assert!(RawStoreObjectPutStagingArena::<0>::new(&mut no_pages).is_ok());
            assert!(RawStoreObjectPutStreamTable::<0>::new([1; 32], &empty_domains).is_ok());
        }

        let first = RawStoreDomainId::new(7).unwrap();
        let second = RawStoreDomainId::new(8).unwrap();
        let bindings = [
            RawStoreBootDomainBinding {
                root_role_id: 6,
                domain: first,
                operation_mask: raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS)
                    .unwrap(),
            },
            RawStoreBootDomainBinding {
                root_role_id: 7,
                domain: second,
                operation_mask: raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS)
                    .unwrap(),
            },
        ];
        assert!(raw_store_boot_domain_bindings_are_canonical(&bindings));
        assert_eq!(
            authorize_raw_store_boot_request(received(caller()), 5, 1, &bindings),
            Some(first)
        );

        let mut drift = caller();
        drift.subject_primary = 4;
        drift.issuer_revision = 4;
        assert_eq!(
            authorize_raw_store_boot_request(received(drift), 5, 1, &bindings),
            None
        );
        drift = caller();
        drift.workspace_id = 2;
        assert_eq!(
            authorize_raw_store_boot_request(received(drift), 5, 1, &bindings),
            None
        );
        drift = caller();
        drift.subject_kind = ReceivedSubjectKind::User;
        drift.issuer_kind = ReceivedIssuerKind::Assembler;
        drift.subject_role = 0;
        assert_eq!(
            authorize_raw_store_boot_request(received(drift), 5, 1, &bindings),
            None
        );

        let duplicate_domain = [
            bindings[0],
            RawStoreBootDomainBinding {
                root_role_id: 7,
                domain: first,
                operation_mask: raw_store_boot_operation_mask(&RAW_STORE_SERVICE_OPERATIONS)
                    .unwrap(),
            },
        ];
        assert!(!raw_store_boot_domain_bindings_are_canonical(
            &duplicate_domain
        ));
        let reversed_roles = [bindings[1], bindings[0]];
        assert!(!raw_store_boot_domain_bindings_are_canonical(
            &reversed_roles
        ));
        assert_eq!(
            authorize_raw_store_boot_request(received(caller()), 5, 1, &duplicate_domain),
            None
        );
    }

    #[test]
    fn replies_are_operation_bound_and_fail_closed() {
        let cases = [
            (
                RawStoreEndpointRequest::DescribeSession {
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                RawStoreServiceReply::describe_session(7).unwrap(),
            ),
            (
                RawStoreEndpointRequest::ReadObjectRange {
                    object_id: [1; 4],
                    object_offset: 3072,
                    requested_bytes: 1024,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                RawStoreServiceReply::read_object_range(4096, 1024).unwrap(),
            ),
            (
                RawStoreEndpointRequest::ReadRef {
                    ref_key: [1; 4],
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                RawStoreServiceReply::read_ref(9).unwrap(),
            ),
            (
                RawStoreEndpointRequest::DescribeCapacity,
                RawStoreServiceReply::describe_capacity(RAW_STORE_MINIMUM_CAPACITY_BYTES, 4096)
                    .unwrap(),
            ),
            (
                RawStoreEndpointRequest::ProbeReady,
                RawStoreServiceReply::probe_ready(),
            ),
            (
                RawStoreEndpointRequest::BeginObjectPut {
                    operation_id: 1,
                    expected_object_id: [2; 4],
                    total_bytes: 4096,
                },
                RawStoreServiceReply::object_put_progress(
                    RAW_STORE_OPERATION_BEGIN_OBJECT_PUT,
                    0,
                    4096,
                )
                .unwrap(),
            ),
            (
                RawStoreEndpointRequest::WriteObjectChunk {
                    operation_id: 1,
                    object_offset: 0,
                    chunk_bytes: 1024,
                    buffer_offset: 0,
                    buffer: buffer(),
                },
                RawStoreServiceReply::object_put_progress(
                    RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK,
                    1024,
                    4096,
                )
                .unwrap(),
            ),
            (
                RawStoreEndpointRequest::CommitObjectPut { operation_id: 1 },
                RawStoreServiceReply::object_put_committed(
                    8,
                    RawStoreCommitDisposition::Deduplicated,
                )
                .unwrap(),
            ),
            (
                RawStoreEndpointRequest::AbortObjectPut { operation_id: 1 },
                RawStoreServiceReply::object_put_aborted(),
            ),
            (
                RawStoreEndpointRequest::CompareExchangeRef {
                    operation_id: 1,
                    ref_key: [1; 4],
                    expected_object_id: [2; 4],
                    expected_ref_sequence: 8,
                    desired_object_id: [3; 4],
                },
                RawStoreServiceReply::ref_compared_exchange(9, 9).unwrap(),
            ),
            (
                RawStoreEndpointRequest::ReleaseObject {
                    operation_id: 2,
                    object_id: [4; 4],
                },
                RawStoreServiceReply::object_released(10, 8192).unwrap(),
            ),
        ];
        for (request, expected) in cases {
            assert_eq!(expected.operation(), request.operation());
            assert!(expected.is_valid_for(request));
            assert_eq!(
                RawStoreServiceReply::decode(
                    request,
                    result(expected.status(), expected.inline_words()),
                ),
                Ok(expected)
            );
        }
        assert_eq!(
            RawStoreServiceReply::decode(
                RawStoreEndpointRequest::ProbeReady,
                result(RawStoreProviderStatus::Success, [1, 0]),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );

        let bounded_read = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1; 4],
            object_offset: 3072,
            requested_bytes: 1024,
            buffer_offset: 0,
            buffer: buffer(),
        };
        let truncated_read = RawStoreServiceReply::read_object_range(4096, 0).unwrap();
        assert!(!truncated_read.is_valid_for(bounded_read));
        assert_eq!(
            RawStoreServiceReply::decode(
                bounded_read,
                result(truncated_read.status(), truncated_read.inline_words()),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        let complete_read = RawStoreServiceReply::read_object_range(4096, 1024).unwrap();
        assert!(complete_read.is_valid_for(bounded_read));

        let describe = RawStoreEndpointRequest::DescribeSession {
            buffer_offset: 0,
            buffer: buffer(),
        };
        assert_eq!(
            RawStoreServiceReply::decode(
                describe,
                result(RawStoreProviderStatus::Success, [7, 56]),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        let read = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1; 4],
            object_offset: 0,
            requested_bytes: 1024,
            buffer_offset: 0,
            buffer: buffer(),
        };
        assert_eq!(
            RawStoreServiceReply::decode(
                read,
                result(RawStoreProviderStatus::Success, [512, 1024]),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        let noncanonical_request = RawStoreEndpointRequest::ReadObjectRange {
            object_id: [1; 4],
            object_offset: 0,
            requested_bytes: 0,
            buffer_offset: 0,
            buffer: buffer(),
        };
        assert_eq!(
            RawStoreServiceReply::decode(
                noncanonical_request,
                result(RawStoreProviderStatus::Success, [4096, 0]),
            ),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        assert_eq!(
            RawStoreServiceReply::decode(
                read,
                result(RawStoreProviderStatus::Success, [4096, 512]),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        let cas = RawStoreEndpointRequest::CompareExchangeRef {
            operation_id: 1,
            ref_key: [1; 4],
            expected_object_id: [2; 4],
            expected_ref_sequence: 9,
            desired_object_id: [3; 4],
        };
        assert_eq!(
            RawStoreServiceReply::decode(cas, result(RawStoreProviderStatus::Success, [9, 9]),),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            RawStoreServiceReply::decode(cas, result(RawStoreProviderStatus::Success, [10, 11]),),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        let retry = RawStoreEndpointRequest::WriteObjectChunk {
            operation_id: 1,
            object_offset: 0,
            chunk_bytes: 1024,
            buffer_offset: 0,
            buffer: buffer(),
        };
        assert!(RawStoreServiceReply::decode(
            retry,
            result(RawStoreProviderStatus::Success, [2048, 4096]),
        )
        .is_ok());
        let abort = RawStoreEndpointRequest::AbortObjectPut { operation_id: 1 };
        let replay = RawStoreServiceReply::object_put_abort_replay(
            12,
            RawStoreCommitDisposition::Deduplicated,
        )
        .unwrap();
        assert_eq!(
            RawStoreServiceReply::decode(abort, result(replay.status(), replay.inline_words()),),
            Ok(replay)
        );
        assert_eq!(
            RawStoreServiceReply::decode(abort, result(RawStoreProviderStatus::Success, [0, 1]),),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        assert_eq!(RawStoreServiceReply::object_released(10, 1), None);
    }

    #[test]
    fn physical_headroom_is_distinct_from_domain_charge_and_requires_exact_shape() {
        let request = RawStoreEndpointRequest::DescribePhysicalHeadroom;
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
                [0, 0],
                0,
                &[],
                None,
            )),
            Ok(request)
        );
        assert_eq!(
            RawStoreEndpointRequest::decode(envelope(
                RAW_STORE_OPERATION_DESCRIBE_PHYSICAL_HEADROOM,
                [1, 0],
                1,
                &[],
                None,
            )),
            Err(RawStoreServiceProtocolError::InvalidShape)
        );
        let capacity = RAW_STORE_MINIMUM_CAPACITY_BYTES;
        let remaining = (capacity - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES
            * (RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64);
        let reply = RawStoreServiceReply::describe_physical_headroom(capacity, remaining).unwrap();
        assert_eq!(reply.inline_words(), [capacity, remaining]);
        assert_eq!(
            RawStoreServiceReply::decode(
                request,
                result(RawStoreProviderStatus::Success, reply.inline_words()),
            ),
            Ok(reply)
        );
        assert_eq!(
            RawStoreServiceReply::describe_physical_headroom(capacity, remaining + 1),
            None
        );
        assert_eq!(
            RawStoreServiceReply::decode(
                request,
                result(RawStoreProviderStatus::Success, [capacity, capacity]),
            ),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
    }

    #[test]
    fn failure_replies_carry_no_scalar_or_handle_side_channel() {
        let expected = RawStoreServiceReply::failure(
            RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
            RawStoreProviderStatus::NotAuthorized,
        )
        .expect("failure status");
        assert_eq!(
            RawStoreServiceReply::decode(
                RawStoreEndpointRequest::DescribeCapacity,
                result(expected.status(), expected.inline_words()),
            ),
            Ok(expected)
        );

        let mut malformed = result(RawStoreProviderStatus::NotAuthorized, [1, 0]);
        assert_eq!(
            RawStoreServiceReply::decode(RawStoreEndpointRequest::DescribeCapacity, malformed),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        malformed = result(
            RawStoreProviderStatus::Success,
            [RAW_STORE_MINIMUM_CAPACITY_BYTES, 0],
        );
        malformed.result_attachment_count = 1;
        malformed.delivered_attachment_count = 1;
        malformed.attachments[0] = buffer();
        assert_eq!(
            RawStoreServiceReply::decode(RawStoreEndpointRequest::DescribeCapacity, malformed),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
        malformed = result(
            RawStoreProviderStatus::Success,
            [RAW_STORE_MINIMUM_CAPACITY_BYTES, 0],
        );
        malformed.provider_status = 9;
        assert_eq!(
            RawStoreServiceReply::decode(RawStoreEndpointRequest::DescribeCapacity, malformed),
            Err(RawStoreServiceProtocolError::NonCanonicalReply)
        );
    }

    #[test]
    fn observations_round_trip_and_reject_noncanonical_bytes() {
        let session = RawStoreSessionObservation::new(
            RawStoreSessionState::RecoveredOpen,
            4096,
            [1; 32],
            RAW_STORE_MINIMUM_CAPACITY_BYTES + RAW_STORE_SEGMENT_BYTES,
            RAW_STORE_MINIMUM_CAPACITY_BYTES,
            RAW_STORE_PAGE_BYTES as u64,
            7,
            5,
            4,
            1,
            [2; 32],
            [3; 32],
            [4; 32],
            [5; 32],
            1,
            1,
            RAW_STORE_PAGE_BYTES as u64,
        )
        .unwrap();
        let session_bytes = session.to_le_bytes();
        assert_eq!(
            RawStoreSessionObservation::from_le_bytes(session_bytes),
            Some(session)
        );
        assert_eq!(session.session_state(), RawStoreSessionState::RecoveredOpen);
        assert_eq!(session.logical_block_bytes(), 4096);
        assert_eq!(session.format_revision(), RAW_STORE_FORMAT_VERSION);
        assert_eq!(session.store_id(), [1; 32]);
        assert_eq!(session.remaining_allocatable_bytes(), RAW_STORE_PAGE_BYTES as u64);
        assert!(RawStoreServiceReply::describe_session(7)
            .unwrap()
            .matches_session_observation(session));
        assert!(!RawStoreServiceReply::describe_session(8)
            .unwrap()
            .matches_session_observation(session));
        let mut malformed_session = session_bytes;
        malformed_session[14] = 1;
        assert_eq!(
            RawStoreSessionObservation::from_le_bytes(malformed_session),
            None
        );
        let mut malformed_headroom = session_bytes;
        malformed_headroom[256] = 1;
        assert_eq!(RawStoreSessionObservation::from_le_bytes(malformed_headroom), None);

        let observed_ref = RawStoreRefObservation::new([6; 32], 9).unwrap();
        let ref_bytes = observed_ref.to_le_bytes();
        assert_eq!(
            RawStoreRefObservation::from_le_bytes(ref_bytes),
            Some(observed_ref)
        );
        assert!(RawStoreServiceReply::read_ref(9)
            .unwrap()
            .matches_ref_observation(observed_ref));
        assert!(!RawStoreServiceReply::read_ref(10)
            .unwrap()
            .matches_ref_observation(observed_ref));
        let mut malformed_ref = ref_bytes;
        malformed_ref[12] = 1;
        assert_eq!(RawStoreRefObservation::from_le_bytes(malformed_ref), None);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn direct_receipt_replay_is_strict_and_scalar_free_on_failures() {
        let store = [0x31; 32];
        let domain = RawStoreDomainId::new(7).unwrap();
        let ref_intent =
            RawStoreRefCasIntent::new(store, domain, 8, [1; 32], [2; 32], 4, [3; 32]).unwrap();
        let ref_receipt = |status, a, b, generation| {
            RawStoreWalkedReceiptEntry::for_test(
                ref_intent.mutation_intent(),
                status,
                a,
                b,
                generation,
            )
        };
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 8, 8, 8), 8).is_some()
        );
        for status in [
            RawStoreProviderStatus::NotFound as u32,
            RawStoreProviderStatus::Conflict as u32,
        ] {
            let replay =
                RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(status, 0, 0, 8), 8)
                    .unwrap();
            assert_eq!(replay.operation, RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF);
            assert_eq!(
                replay.status,
                RawStoreProviderStatus::from_raw(status).unwrap()
            );
            assert_eq!(replay.inline_words, [0, 0]);
            assert!(RawStoreServiceReply::replay_ref_cas(
                ref_intent,
                ref_receipt(status, 1, 0, 8),
                8
            )
            .is_none());
        }
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 7, 8, 8), 8).is_none()
        );
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 7, 7, 7), 8).is_none()
        );
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 4, 4, 4), 8).is_none()
        );
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 9, 9, 9), 8).is_none()
        );
        assert!(RawStoreServiceReply::replay_ref_cas(
            ref_intent,
            ref_receipt(RawStoreProviderStatus::InvalidRequest as u32, 0, 0, 8),
            8
        )
        .is_none());
        let wrong =
            RawStoreRefCasIntent::new(store, domain, 9, [1; 32], [2; 32], 4, [3; 32]).unwrap();
        assert!(RawStoreServiceReply::replay_ref_cas(wrong, ref_receipt(0, 8, 8, 8), 8).is_none());
        let other_domain = RawStoreRefCasIntent::new(
            store,
            RawStoreDomainId::new(8).unwrap(),
            8,
            [1; 32],
            [2; 32],
            4,
            [3; 32],
        )
        .unwrap();
        assert!(
            RawStoreServiceReply::replay_ref_cas(other_domain, ref_receipt(0, 8, 8, 8), 8)
                .is_none()
        );
        let digest_drift =
            RawStoreRefCasIntent::new(store, domain, 8, [4; 32], [2; 32], 4, [3; 32]).unwrap();
        assert!(
            RawStoreServiceReply::replay_ref_cas(digest_drift, ref_receipt(0, 8, 8, 8), 8)
                .is_none()
        );
        let release_probe = RawStoreObjectReleaseIntent::new(store, domain, 8, [9; 32]).unwrap();
        let release_receipt =
            RawStoreWalkedReceiptEntry::for_test(release_probe.mutation_intent(), 0, 8, 4096, 8);
        assert!(RawStoreServiceReply::replay_ref_cas(ref_intent, release_receipt, 8).is_none());
        assert!(
            RawStoreServiceReply::replay_ref_cas(ref_intent, ref_receipt(0, 8, 8, 8), 0).is_none()
        );

        let release = RawStoreObjectReleaseIntent::new(store, domain, 8, [9; 32]).unwrap();
        let receipt = |status, a, b, generation| {
            RawStoreWalkedReceiptEntry::for_test(
                release.mutation_intent(),
                status,
                a,
                b,
                generation,
            )
        };
        assert!(RawStoreServiceReply::replay_object_release(
            release,
            receipt(0, 8, 4096, 8),
            8192,
            8
        )
        .is_some());
        assert!(RawStoreServiceReply::replay_object_release(
            release,
            receipt(0, 7, 4096, 8),
            8192,
            8
        )
        .is_none());
        let release_domain =
            RawStoreObjectReleaseIntent::new(store, RawStoreDomainId::new(8).unwrap(), 8, [9; 32])
                .unwrap();
        assert!(RawStoreServiceReply::replay_object_release(
            release_domain,
            receipt(0, 8, 4096, 8),
            8192,
            8
        )
        .is_none());
        let release_digest = RawStoreObjectReleaseIntent::new(store, domain, 8, [8; 32]).unwrap();
        assert!(RawStoreServiceReply::replay_object_release(
            release_digest,
            receipt(0, 8, 4096, 8),
            8192,
            8
        )
        .is_none());
        let release_wrong_op =
            RawStoreWalkedReceiptEntry::for_test(ref_intent.mutation_intent(), 0, 8, 4096, 8);
        assert!(
            RawStoreServiceReply::replay_object_release(release, release_wrong_op, 8192, 8)
                .is_none()
        );
        assert!(RawStoreServiceReply::replay_object_release(
            release,
            receipt(0, 8, 4096, 8),
            8192,
            u64::MAX
        )
        .is_none());
        for status in [
            RawStoreProviderStatus::NotFound as u32,
            RawStoreProviderStatus::Conflict as u32,
        ] {
            let replay = RawStoreServiceReply::replay_object_release(
                release,
                receipt(status, 0, 0, 8),
                8192,
                8,
            )
            .unwrap();
            assert_eq!(replay.operation, RAW_STORE_OPERATION_RELEASE_OBJECT);
            assert_eq!(
                replay.status,
                RawStoreProviderStatus::from_raw(status).unwrap()
            );
            assert_eq!(replay.inline_words, [0, 0]);
            assert!(RawStoreServiceReply::replay_object_release(
                release,
                receipt(status, 1, 0, 8),
                8192,
                8
            )
            .is_none());
        }
        assert!(
            RawStoreServiceReply::replay_object_release(release, receipt(0, 8, 1, 8), 8192, 8)
                .is_none()
        );
        assert!(RawStoreServiceReply::replay_object_release(
            release,
            receipt(0, 8, 12288, 8),
            8192,
            8
        )
        .is_none());
        assert!(RawStoreServiceReply::replay_object_release(
            release,
            receipt(0, 8, 4096, 9),
            8192,
            8
        )
        .is_none());
    }
}
