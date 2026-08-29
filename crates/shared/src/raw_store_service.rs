//! Authority-free wire contract for the SYSTEM persistent raw-store interface.
//!
//! The provider derives `StoreDomainId` from the kernel-authenticated caller identity. Requests
//! never carry a domain, PID, workspace id, device address or physical offset. All calls are
//! direct `Start` invocations; delegation and caller drift fail before business-state lookup.

use crate::kernel_abi::{
    HandleType, InvocationResultEnvelope, KernelStatus, OperationId, RawHandle,
    ReceivedCallerIdentity, ReceivedInvocationEnvelope, ReceivedIssuerKind, ReceivedSubjectKind,
    BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE,
};
use crate::raw_store::{
    RawStoreDomainId, RawStoreSessionState, RAW_STORE_ARENA_OFFSET, RAW_STORE_FORMAT_VERSION,
    RAW_STORE_MAX_TRANSFER_BYTES, RAW_STORE_MINIMUM_CAPACITY_BYTES,
    RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES, RAW_STORE_PAGE_BYTES, RAW_STORE_SEGMENT_BYTES,
};
#[cfg(feature = "raw-store-format")]
use crate::raw_store::{RawStoreMutationIntent, RawStoreObjectPutIntent, RawStoreRefCasIntent};

pub const RAW_STORE_SERVICE_INTERFACE_ID: [u64; 2] = [0x534f_5352_4157_5354, 0x0000_0000_0000_0001];
pub const RAW_STORE_SERVICE_INTERFACE_REVISION: u32 = 1;
pub const RAW_STORE_SERVICE_OPERATION_SET_ID: u64 = 0x534f_5352_4157_0001;
pub const RAW_STORE_SERVICE_REPLY_SCHEMA_REVISION: u32 = 1;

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
pub const RAW_STORE_SERVICE_OPERATIONS: [OperationId; 10] = [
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
];

pub const RAW_STORE_SERVICE_MAX_OBJECT_BYTES: u64 = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES;
pub const RAW_STORE_SERVICE_MAX_CHUNK_BYTES: u64 = RAW_STORE_MAX_TRANSFER_BYTES;
pub const RAW_STORE_SESSION_OBSERVATION_BYTES: usize = 256;
pub const RAW_STORE_REF_OBSERVATION_BYTES: usize = 56;

const RAW_STORE_SESSION_OBSERVATION_MAGIC: [u8; 8] = *b"SOSRSES1";
const RAW_STORE_REF_OBSERVATION_MAGIC: [u8; 8] = *b"SOSRREF1";
const RAW_STORE_OBSERVATION_REVISION: u16 = 1;
pub const RAW_STORE_BOOT_DOMAIN_MAX_BINDINGS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreBootDomainBinding {
    pub root_role_id: u64,
    pub domain: RawStoreDomainId,
}

pub const fn raw_store_boot_domain_bindings_are_canonical(
    bindings: &[RawStoreBootDomainBinding],
) -> bool {
    if bindings.is_empty() || bindings.len() > RAW_STORE_BOOT_DOMAIN_MAX_BINDINGS {
        return false;
    }
    let mut index = 0;
    while index < bindings.len() {
        if bindings[index].root_role_id == 0
            || (index != 0 && bindings[index - 1].root_role_id >= bindings[index].root_role_id)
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

/// Resolve one boot caller to its persistent store domain. The caller supplies none of these
/// selectors; all identity fields came from the kernel Receive observation.
pub fn resolve_raw_store_boot_domain(
    caller: ReceivedCallerIdentity,
    active_boot_generation: u64,
    system_workspace_id: u64,
    bindings: &[RawStoreBootDomainBinding],
) -> Option<RawStoreDomainId> {
    if active_boot_generation == 0
        || system_workspace_id == 0
        || !raw_store_boot_domain_bindings_are_canonical(bindings)
        || !caller.is_well_formed()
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
        .find(|binding| binding.root_role_id == caller.subject_role)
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
            | RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
            | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
            | RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | RAW_STORE_OPERATION_ABORT_OBJECT_PUT
            | RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
            | RAW_STORE_OPERATION_RELEASE_OBJECT => Err(RawStoreServiceProtocolError::InvalidShape),
            _ => Err(RawStoreServiceProtocolError::UnsupportedOperation),
        }
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::DescribeSession { .. } => RAW_STORE_OPERATION_DESCRIBE_SESSION,
            Self::ReadObjectRange { .. } => RAW_STORE_OPERATION_READ_OBJECT_RANGE,
            Self::ReadRef { .. } => RAW_STORE_OPERATION_READ_REF,
            Self::DescribeCapacity => RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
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
            Self::BeginObjectPut {
                operation_id,
                expected_object_id,
                total_bytes,
            } => {
                operation_id != 0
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
                operation_id != 0
                    && is_buffer(buffer)
                    && chunk_bytes != 0
                    && chunk_bytes <= RAW_STORE_SERVICE_MAX_CHUNK_BYTES
                    && object_offset.checked_add(chunk_bytes).is_some()
                    && buffer_offset.checked_add(chunk_bytes).is_some()
            }
            Self::CommitObjectPut { operation_id } | Self::AbortObjectPut { operation_id } => {
                operation_id != 0
            }
            Self::CompareExchangeRef {
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            } => {
                operation_id != 0
                    && !words_are_zero(&ref_key)
                    && object_sequence_pair_is_valid(&expected_object_id, expected_ref_sequence)
                    && expected_ref_sequence != u64::MAX
                    && !(words_are_zero(&expected_object_id) && words_are_zero(&desired_object_id))
            }
            Self::ReleaseObject {
                operation_id,
                object_id,
            } => operation_id != 0 && !words_are_zero(&object_id),
        }
    }

    pub const fn required_buffer_rights(self) -> Option<u64> {
        match self {
            Self::DescribeSession { .. } | Self::ReadObjectRange { .. } | Self::ReadRef { .. } => {
                Some(BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE)
            }
            Self::WriteObjectChunk { .. } => Some(BUFFER_RIGHT_READ),
            Self::DescribeCapacity
            | Self::BeginObjectPut { .. }
            | Self::CommitObjectPut { .. }
            | Self::AbortObjectPut { .. }
            | Self::CompareExchangeRef { .. }
            | Self::ReleaseObject { .. } => None,
        }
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
        if status != RawStoreProviderStatus::Success {
            return if envelope.inline_words == [0, 0] {
                Self::failure(operation, status)
                    .ok_or(RawStoreServiceProtocolError::NonCanonicalReply)
            } else {
                Err(RawStoreServiceProtocolError::NonCanonicalReply)
            };
        }
        let [first, second] = envelope.inline_words;
        match request {
            RawStoreEndpointRequest::DescribeSession { .. }
                if second == RAW_STORE_SESSION_OBSERVATION_BYTES as u64 =>
            {
                Self::describe_session(first)
            }
            RawStoreEndpointRequest::ReadObjectRange {
                object_offset,
                requested_bytes,
                ..
            } if expected_read_bytes(object_offset, requested_bytes, first) == Some(second) => {
                Self::read_object_range(first, second)
            }
            RawStoreEndpointRequest::ReadRef { .. }
                if second == RAW_STORE_REF_OBSERVATION_BYTES as u64 =>
            {
                Self::read_ref(first)
            }
            RawStoreEndpointRequest::DescribeCapacity => Self::describe_capacity(first, second),
            RawStoreEndpointRequest::BeginObjectPut { total_bytes, .. }
                if second == total_bytes =>
            {
                Self::object_put_progress(operation, first, second)
            }
            RawStoreEndpointRequest::WriteObjectChunk {
                object_offset,
                chunk_bytes,
                ..
            } if object_offset.checked_add(chunk_bytes) == Some(first) => {
                Self::object_put_progress(operation, first, second)
            }
            RawStoreEndpointRequest::CommitObjectPut { .. } => {
                RawStoreCommitDisposition::from_raw(second)
                    .and_then(|disposition| Self::object_put_committed(first, disposition))
            }
            RawStoreEndpointRequest::AbortObjectPut { .. } if envelope.inline_words == [0, 0] => {
                Some(Self::object_put_aborted())
            }
            RawStoreEndpointRequest::CompareExchangeRef {
                expected_ref_sequence,
                ..
            } if first == second && second > expected_ref_sequence => {
                Self::ref_compared_exchange(first, second)
            }
            RawStoreEndpointRequest::ReleaseObject { .. } => Self::object_released(first, second),
            _ => None,
        }
        .ok_or(RawStoreServiceProtocolError::NonCanonicalReply)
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
/// Root offsets, segment addresses and device geometry are deliberately absent.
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
            })
        }
    }

    pub fn to_le_bytes(self) -> [u8; RAW_STORE_SESSION_OBSERVATION_BYTES] {
        let mut bytes = [0; RAW_STORE_SESSION_OBSERVATION_BYTES];
        bytes[..8].copy_from_slice(&RAW_STORE_SESSION_OBSERVATION_MAGIC);
        put_u16(&mut bytes, 8, RAW_STORE_OBSERVATION_REVISION);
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
        bytes
    }

    pub fn from_le_bytes(bytes: [u8; RAW_STORE_SESSION_OBSERVATION_BYTES]) -> Option<Self> {
        if bytes[..8] != RAW_STORE_SESSION_OBSERVATION_MAGIC
            || read_u16(&bytes, 8) != RAW_STORE_OBSERVATION_REVISION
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
        && (inline_count == 0 || envelope.inline_words[0] != 0)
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
            | RAW_STORE_OPERATION_BEGIN_OBJECT_PUT
            | RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK
            | RAW_STORE_OPERATION_COMMIT_OBJECT_PUT
            | RAW_STORE_OPERATION_ABORT_OBJECT_PUT
            | RAW_STORE_OPERATION_COMPARE_EXCHANGE_REF
            | RAW_STORE_OPERATION_RELEASE_OBJECT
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
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, ReceivedCallerIdentity, ReceivedIssuerKind, ReceivedSubjectKind,
        MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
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
        assert_eq!(write.required_buffer_rights(), Some(BUFFER_RIGHT_READ));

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
            RawStoreEndpointRequest::decode(envelope(OperationId(11), [0, 0], 0, &[], None,)),
            Err(RawStoreServiceProtocolError::UnsupportedOperation)
        );
    }

    #[test]
    fn boot_domain_resolution_uses_only_kernel_observed_identity() {
        let first = RawStoreDomainId::new(7).unwrap();
        let second = RawStoreDomainId::new(8).unwrap();
        let bindings = [
            RawStoreBootDomainBinding {
                root_role_id: 6,
                domain: first,
            },
            RawStoreBootDomainBinding {
                root_role_id: 7,
                domain: second,
            },
        ];
        assert!(raw_store_boot_domain_bindings_are_canonical(&bindings));
        assert_eq!(
            resolve_raw_store_boot_domain(caller(), 5, 1, &bindings),
            Some(first)
        );

        let mut drift = caller();
        drift.subject_primary = 4;
        drift.issuer_revision = 4;
        assert_eq!(resolve_raw_store_boot_domain(drift, 5, 1, &bindings), None);
        drift = caller();
        drift.workspace_id = 2;
        assert_eq!(resolve_raw_store_boot_domain(drift, 5, 1, &bindings), None);
        drift = caller();
        drift.subject_kind = ReceivedSubjectKind::User;
        drift.issuer_kind = ReceivedIssuerKind::Assembler;
        drift.subject_role = 0;
        assert_eq!(resolve_raw_store_boot_domain(drift, 5, 1, &bindings), None);

        let duplicate_domain = [
            bindings[0],
            RawStoreBootDomainBinding {
                root_role_id: 7,
                domain: first,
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
            resolve_raw_store_boot_domain(caller(), 5, 1, &duplicate_domain),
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
            assert_eq!(
                RawStoreServiceReply::decode(
                    request,
                    result(expected.status(), expected.inline_words()),
                ),
                Ok(expected)
            );
        }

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
        assert_eq!(RawStoreServiceReply::object_released(10, 1), None);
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
}
