//! Authority-free wire contract for SYSTEM MM service interfaces.
//!
//! This module never decides whether a caller is a driver and never resolves an AddressSpace.
//! It only gives the sealed Endpoint policy, Native clients and SYSTEM MM one canonical
//! interpretation of the bounded request/reply words.
//!
//! C4 revision 4 adds the Source factory while preserving anonymous terminal replay retention.
//! Sending a well-formed request
//! with a higher request id on the same authenticated caller stream relinquishes the replay
//! guarantee for lower terminal anonymous requests, even if admission of the new request
//! fails. A caller must resolve an uncertain result before advancing its request id if it
//! needs that result. Prepared/unknown operations retain their recovery records and charges.
//! Retiring a reply never releases live memory; ReleaseAnonymous is a separate operation.

use crate::{
    boot_root::ROOT_PAGE_BYTES,
    kernel_abi::{
        BulkBufferProfileKey, DmaWindowProfileKey, HandleType, InvocationDescriptorHeader,
        InvocationResultEnvelope, KernelStatus, OperationId, RawHandle, ReceivedInvocationEnvelope,
        VirtualLayoutReservationId, INVOCATION_DESCRIPTOR_OWN_GUARD, KERNEL_ABI_REVISION,
    },
};

/// Existing whole-object Source format ceiling, also consumed by pure catalog checkers.
/// Visibility does not enable the feature-gated Source factory operation schemas.
pub const MM_SOURCE_MAX_BYTES: u64 = 1 << 20;

pub const MM_SYSTEM_MEMORY_INTERFACE_ID: [u64; 2] = [0x534f_534d_4d50_524f, 0x0000_0000_0000_0001];
pub const C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION: u32 = 1;
pub const C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION: u32 = 5;
pub const C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID: u64 = 0x534f_534d_5052_0001;
pub const C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID: u64 = 0x534f_534d_5052_0005;
#[cfg(feature = "c4-memory-import")]
#[path = "memory_service_source.rs"]
mod source;
#[cfg(feature = "c4-memory-import")]
pub use source::*;
#[cfg(feature = "c4-memory-import")]
#[path = "memory_service_ordinary.rs"]
mod ordinary;
#[cfg(feature = "c4-memory-import")]
pub use ordinary::*;
#[cfg(feature = "c4-memory-import")]
pub const MM_SYSTEM_MEMORY_INTERFACE_REVISION: u32 = C4_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
#[cfg(not(feature = "c4-memory-import"))]
pub const MM_SYSTEM_MEMORY_INTERFACE_REVISION: u32 = C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
#[cfg(feature = "c4-memory-import")]
pub const MM_SYSTEM_MEMORY_OPERATION_SET_ID: u64 = C4_MM_SYSTEM_MEMORY_OPERATION_SET_ID;
#[cfg(not(feature = "c4-memory-import"))]
pub const MM_SYSTEM_MEMORY_OPERATION_SET_ID: u64 = C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID;
pub const MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT: OperationId = OperationId(1);
pub const MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT: OperationId = OperationId(2);
pub const MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW: OperationId = OperationId(3);
pub const MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW: OperationId = OperationId(4);
pub const MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS: OperationId = OperationId(5);
pub const MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS: OperationId = OperationId(6);
pub const MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS: OperationId = OperationId(7);
pub const MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS: OperationId = OperationId(8);
pub const MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE: OperationId = OperationId(9);
pub const MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE: OperationId = OperationId(10);
pub const MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE: OperationId = OperationId(11);
pub const MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE: OperationId = OperationId(12);
pub const MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE: OperationId = OperationId(13);
pub const MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN: OperationId = OperationId(14);
pub const MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY: OperationId = OperationId(15);
pub const MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL: OperationId = OperationId(16);
pub const MM_SYSTEM_MEMORY_BUFFER_DESCRIPTOR_BYTES: usize =
    InvocationDescriptorHeader::BYTE_LEN + 16;

/// Canonical provider-local operation subset. An empty subset authorizes no operation. This
/// validates the interface vocabulary only; the provider still binds the set to a current root.
pub const fn mm_system_memory_operations_are_canonical(operations: &[OperationId]) -> bool {
    mm_system_memory_operations_are_canonical_for_limit(
        operations,
        if cfg!(feature = "c4-memory-import") {
            16
        } else {
            4
        },
    )
}

/// Validate a vocabulary against an explicitly selected C3/C4 operation limit. Digest
/// constructors use this so their result does not depend on the compiling crate's feature set.
pub(crate) const fn mm_system_memory_operations_are_canonical_for_limit(
    operations: &[OperationId],
    max_operation: u64,
) -> bool {
    if max_operation != 4 && max_operation != 16 {
        return false;
    }
    if operations.len() > max_operation as usize {
        return false;
    }
    let mut index = 0;
    while index < operations.len() {
        let operation = operations[index].0;
        if operation == 0
            || operation > max_operation as u32
            || (index != 0 && operations[index - 1].0 >= operation)
        {
            return false;
        }
        index += 1;
    }
    true
}

/// Pointer-free value for the existing per-root operation roster. It is not a grant or a
/// wire format: Native roots cannot retain static slice pointers requiring runtime relocation.
/// Construction keeps the original canonical sorted vocabulary; iteration preserves its digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSystemMemoryOperations(u16);

impl MmSystemMemoryOperations {
    pub const EMPTY: Self = Self(0);

    pub const fn new(operations: &[OperationId]) -> Option<Self> {
        if !mm_system_memory_operations_are_canonical_for_limit(operations, 16) {
            return None;
        }
        let mut bits = 0;
        let mut index = 0;
        while index < operations.len() {
            bits |= 1 << (operations[index].0 - 1);
            index += 1;
        }
        Some(Self(bits))
    }

    pub const fn contains(self, operation: &OperationId) -> bool {
        operation.0 >= 1 && operation.0 <= 16 && self.0 & (1 << (operation.0 - 1)) != 0
    }

    pub const fn len(self) -> usize {
        self.0.count_ones() as usize
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn is_supported(self) -> bool {
        self.fits_vocabulary(if cfg!(feature = "c4-memory-import") {
            16
        } else {
            4
        })
    }

    pub(crate) const fn fits_vocabulary(self, max_operation: u64) -> bool {
        match max_operation {
            4 => self.0 & !0x000f == 0,
            16 => true,
            _ => false,
        }
    }

    pub fn iter(self) -> impl Iterator<Item = OperationId> {
        (1..=16)
            .map(OperationId)
            .filter(move |operation| self.contains(operation))
    }
}

#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmAnonymousReservationSpec {
    page_count: u32,
    alignment_log2: u8,
}

#[cfg(feature = "c4-memory-import")]
impl MmAnonymousReservationSpec {
    pub const fn new(page_count: u32, alignment_log2: u8) -> Option<Self> {
        let length = match (page_count as u64).checked_mul(ROOT_PAGE_BYTES) {
            Some(length) => length,
            None => return None,
        };
        if page_count == 0
            || alignment_log2 < MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2
            || alignment_log2 > MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2
            || length > MM_DEVICE_LAYOUT_MAX_BYTES
        {
            return None;
        }
        Some(Self {
            page_count,
            alignment_log2,
        })
    }

    pub const fn from_word(word: u64) -> Option<Self> {
        if word & !(SPEC_PAGE_COUNT_MASK | SPEC_ALIGNMENT_MASK) != 0 {
            return None;
        }
        Self::new(
            (word & SPEC_PAGE_COUNT_MASK) as u32,
            ((word & SPEC_ALIGNMENT_MASK) >> SPEC_ALIGNMENT_SHIFT) as u8,
        )
    }

    pub const fn to_word(self) -> u64 {
        self.page_count as u64 | ((self.alignment_log2 as u64) << SPEC_ALIGNMENT_SHIFT)
    }
    pub const fn page_count(self) -> u32 {
        self.page_count
    }
    pub const fn alignment_log2(self) -> u8 {
        self.alignment_log2
    }
    pub const fn length(self) -> u64 {
        self.page_count as u64 * ROOT_PAGE_BYTES
    }
}

#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmAnonymousPageRange {
    base_page: u64,
    page_count: u64,
}

#[cfg(feature = "c4-memory-import")]
impl MmAnonymousPageRange {
    pub const fn new(base_page: u64, page_count: u64) -> Option<Self> {
        if page_count == 0 {
            return None;
        }
        let end = match base_page.checked_add(page_count) {
            Some(v) => v,
            None => return None,
        };
        if end > u64::MAX / ROOT_PAGE_BYTES {
            return None;
        }
        Some(Self {
            base_page,
            page_count,
        })
    }
    pub const fn from_words(words: [u64; 2]) -> Option<Self> {
        Self::new(words[0], words[1])
    }
    pub const fn to_words(self) -> [u64; 2] {
        [self.base_page, self.page_count]
    }
    pub const fn base_page(self) -> u64 {
        self.base_page
    }
    pub const fn page_count(self) -> u64 {
        self.page_count
    }
}

pub const MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2: u8 = 12;
pub const MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2: u8 = 38;
pub const MM_DEVICE_LAYOUT_MAX_BYTES: u64 = 1u64 << MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2;

const SPEC_PAGE_COUNT_MASK: u64 = u32::MAX as u64;
const SPEC_ALIGNMENT_SHIFT: u32 = 32;
const SPEC_ALIGNMENT_MASK: u64 = 0xff << SPEC_ALIGNMENT_SHIFT;
const SPEC_WRITABLE: u64 = 1 << 40;
const SPEC_KNOWN_MASK: u64 = SPEC_PAGE_COUNT_MASK | SPEC_ALIGNMENT_MASK | SPEC_WRITABLE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmSystemMemoryRequestId(u64);

impl MmSystemMemoryRequestId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmDeviceLayoutSpec {
    page_count: u32,
    alignment_log2: u8,
    writable: bool,
}

impl MmDeviceLayoutSpec {
    pub const fn new(page_count: u32, alignment_log2: u8, writable: bool) -> Option<Self> {
        let length = match (page_count as u64).checked_mul(ROOT_PAGE_BYTES) {
            Some(length) => length,
            None => return None,
        };
        if page_count == 0
            || alignment_log2 < MM_DEVICE_LAYOUT_MIN_ALIGNMENT_LOG2
            || alignment_log2 > MM_DEVICE_LAYOUT_MAX_ALIGNMENT_LOG2
            || length > MM_DEVICE_LAYOUT_MAX_BYTES
        {
            return None;
        }
        Some(Self {
            page_count,
            alignment_log2,
            writable,
        })
    }

    pub const fn from_word(word: u64) -> Option<Self> {
        if word & !SPEC_KNOWN_MASK != 0 {
            return None;
        }
        Self::new(
            (word & SPEC_PAGE_COUNT_MASK) as u32,
            ((word & SPEC_ALIGNMENT_MASK) >> SPEC_ALIGNMENT_SHIFT) as u8,
            word & SPEC_WRITABLE != 0,
        )
    }

    pub const fn to_word(self) -> u64 {
        self.page_count as u64
            | ((self.alignment_log2 as u64) << SPEC_ALIGNMENT_SHIFT)
            | if self.writable { SPEC_WRITABLE } else { 0 }
    }

    pub const fn page_count(self) -> u32 {
        self.page_count
    }

    pub const fn length(self) -> u64 {
        self.page_count as u64 * ROOT_PAGE_BYTES
    }

    pub const fn alignment(self) -> u64 {
        1u64 << self.alignment_log2
    }

    pub const fn alignment_log2(self) -> u8 {
        self.alignment_log2
    }

    pub const fn writable(self) -> bool {
        self.writable
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryRequest {
    Reserve {
        request: MmSystemMemoryRequestId,
        spec: MmDeviceLayoutSpec,
    },
    Release {
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
    },
    AcquirePinnedDmaWindow {
        request: MmSystemMemoryRequestId,
        profile_key: DmaWindowProfileKey,
    },
    AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId,
        profile_key: BulkBufferProfileKey,
    },
    #[cfg(feature = "c4-memory-import")]
    ReserveAnonymous {
        request: MmSystemMemoryRequestId,
        spec: MmAnonymousReservationSpec,
    },
    #[cfg(feature = "c4-memory-import")]
    CommitAnonymous {
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
        range: MmAnonymousPageRange,
    },
    #[cfg(feature = "c4-memory-import")]
    DecommitAnonymous {
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
        range: MmAnonymousPageRange,
    },
    #[cfg(feature = "c4-memory-import")]
    ReleaseAnonymous {
        request: MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
    },
    #[cfg(feature = "c4-memory-import")]
    SourceFactory(MmSourceFactoryRequest),
    #[cfg(feature = "c4-memory-import")]
    Ordinary(MmOrdinaryRequest),
}

impl MmSystemMemoryRequest {
    pub fn decode(
        envelope: ReceivedInvocationEnvelope,
    ) -> Result<Self, MmSystemMemoryProtocolError> {
        #[cfg(feature = "c4-memory-import")]
        if (14..=16).contains(&envelope.operation.0) {return MmOrdinaryRequest::decode(envelope).map(Self::Ordinary);}
        #[cfg(feature = "c4-memory-import")]
        if (9..=13).contains(&envelope.operation.0) {
            return MmSourceFactoryRequest::decode(envelope).map(Self::SourceFactory);
        }
        if !envelope.is_well_formed()
            || !envelope.expects_reply
            || envelope.delegated
            || envelope.origin != envelope.current_sender
            || envelope.interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
            || envelope.inline_count != 2
            || envelope.attachment_count != 0
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        let request = MmSystemMemoryRequestId::new(envelope.inline_words[0])
            .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
        let descriptors_are_zero = envelope.descriptor_words.iter().all(|word| *word == 0);
        let descriptor_request = cfg!(feature = "c4-memory-import")
            && (envelope.operation == OperationId(6) || envelope.operation == OperationId(7));
        if (!descriptor_request && envelope.descriptor_word_count != 0)
            || (!descriptor_request && !descriptors_are_zero)
        {
            return Err(MmSystemMemoryProtocolError::InvalidShape);
        }
        match envelope.operation {
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT => {
                let spec = MmDeviceLayoutSpec::from_word(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::Reserve { request, spec })
            }
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT => {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::Release {
                    request,
                    reservation,
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW => {
                let profile_key = DmaWindowProfileKey::new(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::AcquirePinnedDmaWindow {
                    request,
                    profile_key,
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW => {
                let profile_key = BulkBufferProfileKey::new(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::AcquireBulkBufferWindow {
                    request,
                    profile_key,
                })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS => {
                if envelope.descriptor_word_count != 0 || !descriptors_are_zero {
                    return Err(MmSystemMemoryProtocolError::InvalidShape);
                }
                let spec = MmAnonymousReservationSpec::from_word(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::ReserveAnonymous { request, spec })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
            | MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS => {
                if envelope.descriptor_word_count as usize != 2
                    || envelope.descriptor_words[2..].iter().any(|word| *word != 0)
                {
                    return Err(MmSystemMemoryProtocolError::InvalidShape);
                }
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                let range = MmAnonymousPageRange::from_words([
                    envelope.descriptor_words[0],
                    envelope.descriptor_words[1],
                ])
                .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                if envelope.operation == MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS {
                    Ok(Self::CommitAnonymous {
                        request,
                        reservation,
                        range,
                    })
                } else {
                    Ok(Self::DecommitAnonymous {
                        request,
                        reservation,
                        range,
                    })
                }
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS => {
                if envelope.descriptor_word_count != 0 || !descriptors_are_zero {
                    return Err(MmSystemMemoryProtocolError::InvalidShape);
                }
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::InvalidField)?;
                Ok(Self::ReleaseAnonymous {
                    request,
                    reservation,
                })
            }
            _ => Err(MmSystemMemoryProtocolError::UnsupportedOperation),
        }
    }

    pub const fn request_id(self) -> MmSystemMemoryRequestId {
        match self {
            Self::Reserve { request, .. }
            | Self::Release { request, .. }
            | Self::AcquirePinnedDmaWindow { request, .. }
            | Self::AcquireBulkBufferWindow { request, .. } => request,
            #[cfg(feature = "c4-memory-import")]
            Self::ReserveAnonymous { request, .. }
            | Self::CommitAnonymous { request, .. }
            | Self::DecommitAnonymous { request, .. }
            | Self::ReleaseAnonymous { request, .. } => request,
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.request_id(),
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(ordinary) => ordinary.request_id(),
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserve { request, spec } => [request.raw(), spec.to_word()],
            Self::Release {
                request,
                reservation,
            } => [request.raw(), reservation.raw()],
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.inline_words(),
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(ordinary) => ordinary.inline_words(),
            Self::AcquirePinnedDmaWindow {
                request,
                profile_key,
            } => [request.raw(), profile_key.raw()],
            Self::AcquireBulkBufferWindow {
                request,
                profile_key,
            } => [request.raw(), profile_key.raw()],
            #[cfg(feature = "c4-memory-import")]
            Self::ReserveAnonymous { request, spec } => [request.raw(), spec.to_word()],
            #[cfg(feature = "c4-memory-import")]
            Self::CommitAnonymous {
                request,
                reservation,
                ..
            }
            | Self::DecommitAnonymous {
                request,
                reservation,
                ..
            }
            | Self::ReleaseAnonymous {
                request,
                reservation,
            } => [request.raw(), reservation.raw()],
        }
    }

    pub const fn descriptor_word_count(self) -> usize {
        match self {
            #[cfg(feature = "c4-memory-import")]
            Self::CommitAnonymous { .. } | Self::DecommitAnonymous { .. } => 2,
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.descriptor_word_count(),
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(ordinary) => ordinary.descriptor_word_count(),
            _ => 0,
        }
    }

    pub const fn attachment_count(self) -> u8 {
        match self {
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.buffer().is_some() as u8,
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(ordinary) => ordinary.attachment_count(),
            _ => 0,
        }
    }

    pub const fn descriptor_words(self) -> [u64; 2] {
        match self {
            #[cfg(feature = "c4-memory-import")]
            Self::CommitAnonymous { range, .. } | Self::DecommitAnonymous { range, .. } => {
                range.to_words()
            }
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.descriptor_words(),
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(_) => [0,0],
            _ => [0, 0],
        }
    }

    /// Canonical immutable control-buffer input for Commit/Decommit. Reserve, Release and the
    /// device/DMA/bulk methods have no descriptor. Snapshot these bytes through ProcessSelf;
    /// neither the source address nor this header becomes target-memory authority.
    pub fn encode_buffer_descriptor(
        self,
    ) -> Option<[u8; MM_SYSTEM_MEMORY_BUFFER_DESCRIPTOR_BYTES]> {
        self.encode_descriptor(None).map(|(bytes, _)| bytes)
    }

    /// The same MM business words plus an Own query admission guard. Reserve/Release carry
    /// only its 32-byte header; Commit/Decommit retain their exact two range words.
    #[cfg(feature = "c4-memory-import")]
    pub fn encode_guarded_buffer_descriptor(
        self,
        reply: RawHandle,
    ) -> Option<([u8; MM_SYSTEM_MEMORY_BUFFER_DESCRIPTOR_BYTES], usize)> {
        #[cfg(feature = "c4-memory-import")]
        if matches!(self, Self::SourceFactory(_) | Self::Ordinary(_)) { return None; }
        if !matches!(
            self,
            Self::ReserveAnonymous { .. }
                | Self::CommitAnonymous { .. }
                | Self::DecommitAnonymous { .. }
                | Self::ReleaseAnonymous { .. }
        ) || reply
            .decode()
            .is_none_or(|parts| parts.kind != HandleType::Reply)
        {
            return None;
        }
        self.encode_descriptor(Some(reply))
    }

    fn encode_descriptor(
        self,
        guard: Option<RawHandle>,
    ) -> Option<([u8; MM_SYSTEM_MEMORY_BUFFER_DESCRIPTOR_BYTES], usize)> {
        #[cfg(feature = "c4-memory-import")]
        if matches!(self, Self::SourceFactory(_) | Self::Ordinary(_)) { return None; }
        let words = self.descriptor_word_count();
        if words != 2 && guard.is_none() {
            return None;
        }
        let length = InvocationDescriptorHeader::BYTE_LEN + words * 8;
        let context = guard.map_or(0, RawHandle::raw);
        let header = InvocationDescriptorHeader {
            abi_revision: KERNEL_ABI_REVISION,
            header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
            flags: if guard.is_some() {
                INVOCATION_DESCRIPTOR_OWN_GUARD
            } else {
                0
            },
            word_count: words as u16,
            attachment_count: 0,
            words_offset: if words == 0 {
                0
            } else {
                InvocationDescriptorHeader::BYTE_LEN as u32
            },
            attachments_offset: 0,
            total_bytes: length as u32,
            context_handle_low: context as u32,
            context_handle_high: (context >> 32) as u32,
        };
        let mut bytes = [0u8; MM_SYSTEM_MEMORY_BUFFER_DESCRIPTOR_BYTES];
        bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
        for (index, word) in self.descriptor_words().into_iter().take(words).enumerate() {
            let start = InvocationDescriptorHeader::BYTE_LEN + index * 8;
            bytes[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        Some((bytes, length))
    }

    pub const fn operation(self) -> OperationId {
        match self {
            Self::Reserve { .. } => MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
            Self::Release { .. } => MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
            Self::AcquirePinnedDmaWindow { .. } => {
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            }
            Self::AcquireBulkBufferWindow { .. } => {
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            }
            #[cfg(feature = "c4-memory-import")]
            Self::ReserveAnonymous { .. } => MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS,
            #[cfg(feature = "c4-memory-import")]
            Self::CommitAnonymous { .. } => MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS,
            #[cfg(feature = "c4-memory-import")]
            Self::DecommitAnonymous { .. } => MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS,
            #[cfg(feature = "c4-memory-import")]
            Self::ReleaseAnonymous { .. } => MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS,
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory(source) => source.operation(),
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary(ordinary) => ordinary.operation(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryProtocolError {
    InvalidShape,
    InvalidField,
    UnsupportedOperation,
    NonCanonicalReply,
    Transport(KernelStatus),
    Delivery(KernelStatus),
}

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryProviderStatus {
    Success = 0,
    InvalidRequest = 1,
    NotAuthorized = 2,
    StaleRequest = 3,
    Pending = 4,
    CapacityExceeded = 5,
    WrongPhase = 6,
    Unavailable = 7,
}

impl MmSystemMemoryProviderStatus {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Success),
            1 => Some(Self::InvalidRequest),
            2 => Some(Self::NotAuthorized),
            3 => Some(Self::StaleRequest),
            4 => Some(Self::Pending),
            5 => Some(Self::CapacityExceeded),
            6 => Some(Self::WrongPhase),
            7 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmSystemMemoryReply {
    Reserved {
        reservation: VirtualLayoutReservationId,
        gva: u64,
    },
    Released {
        reservation: VirtualLayoutReservationId,
    },
    PinnedDmaWindow {
        buffer: RawHandle,
        gva: u64,
        length: u64,
    },
    BulkBufferWindow {
        buffer: RawHandle,
        gva: u64,
        length: u64,
    },
    #[cfg(feature = "c4-memory-import")]
    Committed {
        reservation: VirtualLayoutReservationId,
    },
    #[cfg(feature = "c4-memory-import")]
    Decommitted {
        reservation: VirtualLayoutReservationId,
    },
    #[cfg(feature = "c4-memory-import")]
    SourceFactory { operation: u64, state: MmSourceFactoryState, source: Option<RawHandle> },
    #[cfg(feature = "c4-memory-import")]
    Ordinary{creator_key:u64,state:MmOrdinaryState},
    #[cfg(feature = "c4-memory-import")]
    OrdinaryPrepared { creator_key: u64, address_space: RawHandle, metadata: RawHandle },
    Failed(MmSystemMemoryProviderStatus),
}

impl MmSystemMemoryReply {
    pub fn decode(
        operation: OperationId,
        envelope: InvocationResultEnvelope,
    ) -> Result<Self, MmSystemMemoryProtocolError> {
        if operation != MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
            && operation != MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
            && operation != MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
            && operation != MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW
            && !(cfg!(feature = "c4-memory-import") && operation.0 >= 5 && operation.0 <= 16)
        {
            return Err(MmSystemMemoryProtocolError::UnsupportedOperation);
        }
        if !envelope.is_well_formed() {
            return Err(MmSystemMemoryProtocolError::NonCanonicalReply);
        }
        if envelope.transport_status != KernelStatus::Success {
            return Err(MmSystemMemoryProtocolError::Transport(
                envelope.transport_status,
            ));
        }
        if envelope.delivery_status != KernelStatus::Success {
            return Err(MmSystemMemoryProtocolError::Delivery(
                envelope.delivery_status,
            ));
        }
        let status = MmSystemMemoryProviderStatus::from_raw(envelope.provider_status)
            .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
        if status != MmSystemMemoryProviderStatus::Success {
            return if envelope.inline_words == [0, 0]
                && envelope.result_attachment_count == 0
                && envelope.delivered_attachment_count == 0
                && envelope
                    .attachments
                    .iter()
                    .all(|handle| *handle == RawHandle::INVALID)
            {
                Ok(Self::Failed(status))
            } else {
                Err(MmSystemMemoryProtocolError::NonCanonicalReply)
            };
        }
        match operation {
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN | MM_SYSTEM_MEMORY_OPERATION_ORDINARY_QUERY | MM_SYSTEM_MEMORY_OPERATION_ORDINARY_CANCEL => {
                if envelope.inline_words[0] == 0 { return Err(MmSystemMemoryProtocolError::NonCanonicalReply); }
                let state = MmOrdinaryState::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                if state == MmOrdinaryState::Prepared {
                    if operation != MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
                        || envelope.result_attachment_count != 2 || envelope.delivered_attachment_count != 2
                        || envelope.attachments[0].decode().is_none_or(|h| h.kind != HandleType::AddressSpace)
                        || envelope.attachments[1].decode().is_none_or(|h| h.kind != HandleType::Buffer)
                        || envelope.attachments[2..].iter().any(|h| *h != RawHandle::INVALID)
                    { return Err(MmSystemMemoryProtocolError::NonCanonicalReply); }
                    return Ok(Self::OrdinaryPrepared { creator_key: envelope.inline_words[0],
                        address_space: envelope.attachments[0], metadata: envelope.attachments[1] });
                }
                if envelope.result_attachment_count != 0 || envelope.delivered_attachment_count != 0
                    || envelope.attachments.iter().any(|h| *h != RawHandle::INVALID)
                { return Err(MmSystemMemoryProtocolError::NonCanonicalReply); }
                Ok(Self::Ordinary { creator_key: envelope.inline_words[0], state })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_BEGIN_SOURCE | MM_SYSTEM_MEMORY_OPERATION_WRITE_SOURCE
                | MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE | MM_SYSTEM_MEMORY_OPERATION_QUERY_SOURCE
                | MM_SYSTEM_MEMORY_OPERATION_CANCEL_SOURCE => {
                let state = MmSourceFactoryState::from_raw(envelope.inline_words[1])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                if envelope.inline_words[0] == 0 { return Err(MmSystemMemoryProtocolError::NonCanonicalReply); }
                let source = if envelope.result_attachment_count == 1 && envelope.delivered_attachment_count == 1
                    && operation == MM_SYSTEM_MEMORY_OPERATION_SEAL_SOURCE && state == MmSourceFactoryState::Sealed
                    && envelope.attachments[0].decode().is_some_and(|parts| parts.kind == HandleType::Source) {
                    Some(envelope.attachments[0])
                } else if envelope.result_attachment_count == 0 && envelope.delivered_attachment_count == 0 {
                    None
                } else { return Err(MmSystemMemoryProtocolError::NonCanonicalReply); };
                Ok(Self::SourceFactory { operation: envelope.inline_words[0], state, source })
            }
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Reserved {
                    reservation,
                    gva: envelope.inline_words[1],
                })
            }
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Released { reservation })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_RESERVE_ANONYMOUS
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Reserved {
                    reservation,
                    gva: envelope.inline_words[1],
                })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_RELEASE_ANONYMOUS
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                Ok(Self::Released { reservation })
            }
            #[cfg(feature = "c4-memory-import")]
            MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS
            | MM_SYSTEM_MEMORY_OPERATION_DECOMMIT_ANONYMOUS
                if envelope.result_attachment_count == 0
                    && envelope.delivered_attachment_count == 0
                    && envelope
                        .attachments
                        .iter()
                        .all(|handle| *handle == RawHandle::INVALID)
                    && envelope.inline_words[1] == 0 =>
            {
                let reservation = VirtualLayoutReservationId::from_raw(envelope.inline_words[0])
                    .ok_or(MmSystemMemoryProtocolError::NonCanonicalReply)?;
                if operation == MM_SYSTEM_MEMORY_OPERATION_COMMIT_ANONYMOUS {
                    Ok(Self::Committed { reservation })
                } else {
                    Ok(Self::Decommitted { reservation })
                }
            }
            operation
                if (operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW
                    || operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW)
                    && envelope.result_attachment_count == 1
                    && envelope.delivered_attachment_count == 1
                    && envelope.inline_words[0] != 0
                    && envelope.inline_words[0] % ROOT_PAGE_BYTES == 0
                    && envelope.inline_words[1] != 0
                    && envelope.inline_words[1] % ROOT_PAGE_BYTES == 0
                    && envelope.inline_words[0]
                        .checked_add(envelope.inline_words[1])
                        .is_some()
                    && matches!(
                        envelope.attachments[0].decode(),
                        Some(parts) if parts.kind == HandleType::Buffer
                    ) =>
            {
                if operation == MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW {
                    Ok(Self::PinnedDmaWindow {
                        buffer: envelope.attachments[0],
                        gva: envelope.inline_words[0],
                        length: envelope.inline_words[1],
                    })
                } else {
                    Ok(Self::BulkBufferWindow {
                        buffer: envelope.attachments[0],
                        gva: envelope.inline_words[0],
                        length: envelope.inline_words[1],
                    })
                }
            }
            _ => Err(MmSystemMemoryProtocolError::NonCanonicalReply),
        }
    }

    pub const fn provider_status(self) -> MmSystemMemoryProviderStatus {
        match self {
            Self::Reserved { .. }
            | Self::Released { .. }
            | Self::PinnedDmaWindow { .. }
            | Self::BulkBufferWindow { .. } => MmSystemMemoryProviderStatus::Success,
            #[cfg(feature = "c4-memory-import")]
            Self::Committed { .. } | Self::Decommitted { .. } => {
                MmSystemMemoryProviderStatus::Success
            }
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory { .. } | Self::Ordinary { .. } | Self::OrdinaryPrepared { .. } => MmSystemMemoryProviderStatus::Success,
            Self::Failed(status) => status,
        }
    }

    pub const fn inline_words(self) -> [u64; 2] {
        match self {
            Self::Reserved { reservation, gva } => [reservation.raw(), gva],
            Self::Released { reservation } => [reservation.raw(), 0],
            Self::PinnedDmaWindow { gva, length, .. }
            | Self::BulkBufferWindow { gva, length, .. } => [gva, length],
            #[cfg(feature = "c4-memory-import")]
            Self::Committed { reservation } | Self::Decommitted { reservation } => {
                [reservation.raw(), 0]
            }
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory { operation, state, .. } => [operation, state as u64],
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary {creator_key,state} => [creator_key,state as u64],
            #[cfg(feature = "c4-memory-import")]
            Self::OrdinaryPrepared {creator_key,..} => [creator_key,MmOrdinaryState::Prepared as u64],
            Self::Failed(_) => [0, 0],
        }
    }

    pub const fn result_attachment(self) -> Option<RawHandle> {
        match self {
            Self::PinnedDmaWindow { buffer, .. } | Self::BulkBufferWindow { buffer, .. } => {
                Some(buffer)
            }
            Self::Reserved { .. } | Self::Released { .. } | Self::Failed(_) => None,
            #[cfg(feature = "c4-memory-import")]
            Self::Committed { .. } | Self::Decommitted { .. } => None,
            #[cfg(feature = "c4-memory-import")]
            Self::SourceFactory { source, .. } => source,
            #[cfg(feature = "c4-memory-import")]
            Self::Ordinary {..} | Self::OrdinaryPrepared { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::{
        AbsoluteDeadline, RawHandle, ReceivedCallerIdentity, ReceivedIssuerKind,
        ReceivedSubjectKind, MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
    };

    #[test]
    fn owned_operation_roster_preserves_all_subsets_and_rejects_noncanonical_inputs() {
        // Independent enumeration checks every C4 subset and C3 separation without pointers.
        assert_eq!(core::mem::size_of::<MmSystemMemoryOperations>(), 2);
        for mask in 0u16..=u16::MAX {
            let mut words = [OperationId(0); 16];
            let mut count = 0;
            for bit in 0..16 {
                if mask & (1 << bit) != 0 {
                    words[count] = OperationId(bit + 1);
                    count += 1;
                }
            }
            let set = MmSystemMemoryOperations::new(&words[..count]).unwrap();
            assert_eq!(set.len(), count);
            assert_eq!(set.is_empty(), count == 0);
            assert!(set.iter().eq(words[..count].iter().copied()));
            assert_eq!(set.fits_vocabulary(4), mask < 16);
            assert!(set.fits_vocabulary(16));
            // Only C3 limit4 and current C4 limit16 select a vocabulary. Unsupported limit13
            // says nothing about whether this particular subset contains an ordinary op.
            assert!(!set.fits_vocabulary(13));
            assert!(!set.fits_vocabulary(9));
            assert_eq!(
                set.is_supported(),
                cfg!(feature = "c4-memory-import") || mask < 16
            );
            for raw in 0..=17 {
                assert_eq!(
                    set.contains(&OperationId(raw)),
                    words[..count].contains(&OperationId(raw))
                );
            }
            assert!(!set.contains(&OperationId(u32::MAX)));
        }
        for words in [
            &[OperationId(0)][..],
            &[OperationId(17)],
            &[OperationId(1), OperationId(1)],
            &[OperationId(3), OperationId(1)],
        ] {
            assert_eq!(MmSystemMemoryOperations::new(words), None);
        }
    }

    fn caller() -> ReceivedCallerIdentity {
        ReceivedCallerIdentity {
            process_slot: 3,
            process_generation: 4,
            subject_kind: ReceivedSubjectKind::BootRoot,
            issuer_kind: ReceivedIssuerKind::BootServiceSet,
            workspace_generation: 1,
            subject_primary: 7,
            subject_role: 8,
            workspace_id: 9,
            package_instance_id: 10,
            issuer_revision: 7,
        }
    }

    fn envelope(operation: OperationId, words: [u64; 2]) -> ReceivedInvocationEnvelope {
        ReceivedInvocationEnvelope {
            expects_reply: true,
            delegated: false,
            interface_revision: MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            operation,
            inline_count: 2,
            descriptor_word_count: 0,
            attachment_count: 0,
            delegation_depth: 0,
            deadline: AbsoluteDeadline::new(100, 2),
            call_slot: 1,
            call_generation: 1,
            audit_trace_epoch: 1,
            audit_trace_sequence: 1,
            endpoint_slot: 9,
            endpoint_generation: 1,
            endpoint_epoch: 1,
            origin: caller(),
            current_sender: caller(),
            inline_words: words,
            descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
            attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        }
    }

    fn result(status: MmSystemMemoryProviderStatus, words: [u64; 2]) -> InvocationResultEnvelope {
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

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_guarded_anonymous_descriptors_have_exact_wire_shapes() {
        let request_id = MmSystemMemoryRequestId::new(9).unwrap();
        let reservation = VirtualLayoutReservationId::new(2, 4).unwrap();
        let spec = MmAnonymousReservationSpec::new(3, 12).unwrap();
        let range = MmAnonymousPageRange::new(7, 3).unwrap();
        let guard = RawHandle::new(8, 10, HandleType::Reply).unwrap();
        let wrong_kind = RawHandle::new(8, 10, HandleType::Endpoint).unwrap();

        let requests = [
            (
                MmSystemMemoryRequest::ReserveAnonymous {
                    request: request_id,
                    spec,
                },
                0usize,
                [0u64; 2],
                32usize,
            ),
            (
                MmSystemMemoryRequest::CommitAnonymous {
                    request: request_id,
                    reservation,
                    range,
                },
                2,
                range.to_words(),
                48,
            ),
            (
                MmSystemMemoryRequest::DecommitAnonymous {
                    request: request_id,
                    reservation,
                    range,
                },
                2,
                range.to_words(),
                48,
            ),
            (
                MmSystemMemoryRequest::ReleaseAnonymous {
                    request: request_id,
                    reservation,
                },
                0,
                [0u64; 2],
                32,
            ),
        ];

        for (request, word_count, words, descriptor_bytes) in requests {
            let (bytes, actual_len) = request.encode_guarded_buffer_descriptor(guard).unwrap();
            assert_eq!(actual_len, descriptor_bytes);
            let mut header_bytes = [0u8; InvocationDescriptorHeader::BYTE_LEN];
            header_bytes.copy_from_slice(&bytes[..InvocationDescriptorHeader::BYTE_LEN]);
            let header = InvocationDescriptorHeader::from_le_bytes(header_bytes);
            assert!(header.has_valid_fixed_fields());
            assert_eq!(header.abi_revision, KERNEL_ABI_REVISION);
            assert_eq!(
                header.header_bytes as usize,
                InvocationDescriptorHeader::BYTE_LEN
            );
            assert_eq!(header.flags, INVOCATION_DESCRIPTOR_OWN_GUARD);
            assert_eq!(header.word_count as usize, word_count);
            assert_eq!(header.attachment_count, 0);
            assert_eq!(header.words_offset, if word_count == 0 { 0 } else { 32 });
            assert_eq!(header.attachments_offset, 0);
            assert_eq!(header.total_bytes as usize, descriptor_bytes);
            assert_eq!(header.context_handle_low, guard.raw() as u32);
            assert_eq!(header.context_handle_high, (guard.raw() >> 32) as u32);
            assert_eq!(header.own_guard(), Some(guard));
            assert_eq!(header.delegation_parent(), None);
            if word_count == 2 {
                assert_eq!(&bytes[32..40], &words[0].to_le_bytes());
                assert_eq!(&bytes[40..48], &words[1].to_le_bytes());
            } else {
                assert_eq!(&bytes[32..], &[0; 16]);
            }

            // The pre-existing unguarded codec stays canonical: only Commit/Decommit have words.
            match request {
                MmSystemMemoryRequest::ReserveAnonymous { .. }
                | MmSystemMemoryRequest::ReleaseAnonymous { .. } => {
                    assert_eq!(request.encode_buffer_descriptor(), None);
                }
                MmSystemMemoryRequest::CommitAnonymous { .. }
                | MmSystemMemoryRequest::DecommitAnonymous { .. } => {
                    let unguarded = request.encode_buffer_descriptor().unwrap();
                    let mut unguarded_header_bytes = [0u8; InvocationDescriptorHeader::BYTE_LEN];
                    unguarded_header_bytes
                        .copy_from_slice(&unguarded[..InvocationDescriptorHeader::BYTE_LEN]);
                    let unguarded_header =
                        InvocationDescriptorHeader::from_le_bytes(unguarded_header_bytes);
                    assert!(unguarded_header.has_valid_fixed_fields());
                    assert_eq!(unguarded_header.flags, 0);
                    assert_eq!(unguarded_header.word_count, 2);
                    assert_eq!(unguarded_header.words_offset, 32);
                    assert_eq!(unguarded_header.total_bytes, 48);
                    assert_eq!(&unguarded[32..40], &words[0].to_le_bytes());
                    assert_eq!(&unguarded[40..48], &words[1].to_le_bytes());
                }
                _ => unreachable!(),
            }
        }

        let reserve = requests[0].0;
        assert!(reserve
            .encode_guarded_buffer_descriptor(wrong_kind)
            .is_none());
        assert!(reserve
            .encode_guarded_buffer_descriptor(RawHandle::INVALID)
            .is_none());
        let non_anonymous = MmSystemMemoryRequest::Reserve {
            request: request_id,
            spec: MmDeviceLayoutSpec::new(1, 12, false).unwrap(),
        };
        assert!(non_anonymous
            .encode_guarded_buffer_descriptor(guard)
            .is_none());
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_anonymous_codec_is_bounded_and_exact() {
        assert!(mm_system_memory_operations_are_canonical(&[
            OperationId(1),
            OperationId(2),
            OperationId(3),
            OperationId(4),
            OperationId(5),
            OperationId(6),
            OperationId(7),
            OperationId(8),
        ]));
        assert!(!mm_system_memory_operations_are_canonical(&[
            OperationId(1),
            OperationId(3),
            OperationId(2)
        ]));
        let spec = MmAnonymousReservationSpec::new(4, 16).unwrap();
        assert_eq!(
            MmAnonymousReservationSpec::from_word(spec.to_word()),
            Some(spec)
        );
        assert!(MmAnonymousReservationSpec::from_word(spec.to_word() | (1 << 40)).is_none());
        assert!(MmAnonymousReservationSpec::new(0, 16).is_none());
        assert!(MmAnonymousReservationSpec::new(1, 11).is_none());
        assert!(MmAnonymousReservationSpec::new(1, 39).is_none());
        assert!(MmAnonymousPageRange::new(u64::MAX / ROOT_PAGE_BYTES, 1).is_none());
        let range = MmAnonymousPageRange::new(7, 3).unwrap();
        assert_eq!(
            MmAnonymousPageRange::from_words(range.to_words()),
            Some(range)
        );
        let id = MmSystemMemoryRequestId::new(9).unwrap();
        let reservation = VirtualLayoutReservationId::new(2, 4).unwrap();
        let commit = MmSystemMemoryRequest::CommitAnonymous {
            request: id,
            reservation,
            range,
        };
        assert_eq!(commit.inline_words(), [id.raw(), reservation.raw()]);
        assert_eq!(commit.descriptor_word_count(), 2);
        assert_eq!(commit.descriptor_words(), range.to_words());
        let mut e = envelope(commit.operation(), commit.inline_words());
        e.descriptor_word_count = 2;
        e.descriptor_words[..2].copy_from_slice(&range.to_words());
        assert_eq!(MmSystemMemoryRequest::decode(e), Ok(commit));
        let mut trailing = e;
        trailing.descriptor_words[2] = 1;
        assert_eq!(
            MmSystemMemoryRequest::decode(trailing),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        let mut wrong_revision = e;
        wrong_revision.interface_revision = C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        assert_eq!(
            MmSystemMemoryRequest::decode(wrong_revision),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        let mut reply = result(
            MmSystemMemoryProviderStatus::Success,
            [reservation.raw(), 0],
        );
        assert_eq!(
            MmSystemMemoryReply::decode(commit.operation(), reply),
            Ok(MmSystemMemoryReply::Committed { reservation })
        );
        reply.inline_words[1] = 1;
        assert_eq!(
            MmSystemMemoryReply::decode(commit.operation(), reply),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmSystemMemoryReply::Committed { reservation }.inline_words(),
            [reservation.raw(), 0]
        );
    }

    #[cfg(not(feature = "c4-memory-import"))]
    #[test]
    fn c3_rejects_c4_operation_and_keeps_revision() {
        assert!(!mm_system_memory_operations_are_canonical(&[OperationId(
            5
        )]));
        assert_eq!(
            MM_SYSTEM_MEMORY_INTERFACE_REVISION,
            C3_MM_SYSTEM_MEMORY_INTERFACE_REVISION
        );
        assert_eq!(
            MM_SYSTEM_MEMORY_OPERATION_SET_ID,
            C3_MM_SYSTEM_MEMORY_OPERATION_SET_ID
        );
    }

    #[test]
    fn compact_spec_is_canonical_and_bounded_to_the_current_sv39_profile() {
        let spec = MmDeviceLayoutSpec::new(3, 16, true).unwrap();
        assert_eq!(MmDeviceLayoutSpec::from_word(spec.to_word()), Some(spec));
        assert_eq!(spec.length(), 3 * ROOT_PAGE_BYTES);
        assert_eq!(spec.alignment(), 1 << 16);
        assert_eq!(MmDeviceLayoutSpec::new(0, 16, false), None);
        assert_eq!(MmDeviceLayoutSpec::new(1, 11, false), None);
        assert_eq!(MmDeviceLayoutSpec::new(1, 39, false), None);
        assert_eq!(
            MmDeviceLayoutSpec::from_word(spec.to_word() | (1 << 63)),
            None
        );
    }

    #[test]
    fn requests_use_only_two_inline_words_and_reject_delegation_or_identity_drift() {
        let request = MmSystemMemoryRequest::Reserve {
            request: MmSystemMemoryRequestId::new(5).unwrap(),
            spec: MmDeviceLayoutSpec::new(2, 12, false).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(request.operation(), request.inline_words())),
            Ok(request)
        );
        let reservation = VirtualLayoutReservationId::new(2, 3).unwrap();
        let release = MmSystemMemoryRequest::Release {
            request: request.request_id(),
            reservation,
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(release.operation(), release.inline_words())),
            Ok(release)
        );
        let acquire = MmSystemMemoryRequest::AcquirePinnedDmaWindow {
            request: MmSystemMemoryRequestId::new(6).unwrap(),
            profile_key: DmaWindowProfileKey::new(7).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(acquire.operation(), acquire.inline_words())),
            Ok(acquire)
        );
        let mut zero_key = envelope(acquire.operation(), acquire.inline_words());
        zero_key.inline_words[1] = 0;
        assert_eq!(
            MmSystemMemoryRequest::decode(zero_key),
            Err(MmSystemMemoryProtocolError::InvalidField)
        );
        let bulk = MmSystemMemoryRequest::AcquireBulkBufferWindow {
            request: MmSystemMemoryRequestId::new(8).unwrap(),
            profile_key: BulkBufferProfileKey::new(9).unwrap(),
        };
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(bulk.operation(), bulk.inline_words())),
            Ok(bulk)
        );
        let mut zero_bulk_key = envelope(bulk.operation(), bulk.inline_words());
        zero_bulk_key.inline_words[1] = 0;
        assert_eq!(
            MmSystemMemoryRequest::decode(zero_bulk_key),
            Err(MmSystemMemoryProtocolError::InvalidField)
        );

        let mut delegated = envelope(request.operation(), request.inline_words());
        delegated.delegated = true;
        delegated.delegation_depth = 1;
        assert_eq!(
            MmSystemMemoryRequest::decode(delegated),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        let mut forged = envelope(request.operation(), request.inline_words());
        forged.current_sender.process_generation += 1;
        assert_eq!(
            MmSystemMemoryRequest::decode(forged),
            Err(MmSystemMemoryProtocolError::InvalidShape)
        );
        assert_eq!(
            MmSystemMemoryRequest::decode(envelope(OperationId(99), request.inline_words())),
            Err(MmSystemMemoryProtocolError::UnsupportedOperation)
        );
    }

    #[test]
    fn replies_keep_provider_failures_separate_and_publish_no_partial_result() {
        let reservation = VirtualLayoutReservationId::new(1, 2).unwrap();
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Success,
                    [reservation.raw(), 0x8000],
                ),
            ),
            Ok(MmSystemMemoryReply::Reserved {
                reservation,
                gva: 0x8000,
            })
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Success,
                    [reservation.raw(), 0],
                ),
            ),
            Ok(MmSystemMemoryReply::Released { reservation })
        );
        let buffer = RawHandle::new(9, 3, HandleType::Buffer).unwrap();
        let mut dma_result = result(MmSystemMemoryProviderStatus::Success, [0x9000, 0x2000]);
        dma_result.result_attachment_count = 1;
        dma_result.delivered_attachment_count = 1;
        dma_result.attachments[0] = buffer;
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                dma_result,
            ),
            Ok(MmSystemMemoryReply::PinnedDmaWindow {
                buffer,
                gva: 0x9000,
                length: 0x2000,
            })
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_BULK_BUFFER_WINDOW,
                dma_result,
            ),
            Ok(MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva: 0x9000,
                length: 0x2000,
            })
        );
        let mut wrong_type = dma_result;
        wrong_type.attachments[0] = RawHandle::new(9, 3, HandleType::Process).unwrap();
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                wrong_type,
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        let mut missing_attachment = dma_result;
        missing_attachment.result_attachment_count = 0;
        missing_attachment.delivered_attachment_count = 0;
        missing_attachment.attachments[0] = RawHandle::INVALID;
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_ACQUIRE_PINNED_DMA_WINDOW,
                missing_attachment,
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(MmSystemMemoryProviderStatus::Pending, [0, 0]),
            ),
            Ok(MmSystemMemoryReply::Failed(
                MmSystemMemoryProviderStatus::Pending
            ))
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT,
                result(
                    MmSystemMemoryProviderStatus::Pending,
                    [reservation.raw(), 0]
                ),
            ),
            Err(MmSystemMemoryProtocolError::NonCanonicalReply)
        );
        assert_eq!(
            MmSystemMemoryReply::decode(
                OperationId(99),
                result(MmSystemMemoryProviderStatus::Pending, [0, 0]),
            ),
            Err(MmSystemMemoryProtocolError::UnsupportedOperation)
        );

        let mut failed = result(MmSystemMemoryProviderStatus::Success, [0, 0]);
        failed.transport_status = KernelStatus::ProviderDead;
        assert_eq!(
            MmSystemMemoryReply::decode(MM_SYSTEM_MEMORY_OPERATION_RESERVE_DEVICE_LAYOUT, failed),
            Err(MmSystemMemoryProtocolError::Transport(
                KernelStatus::ProviderDead
            ))
        );
        assert_eq!(MAX_INLINE_WORDS, 2);
    }
}
